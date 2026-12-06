//! Vista previa de markdown: preprocesado del cuerpo y render con
//! `egui_commonmark`.
//!
//! El render nunca toca el `note.md`. Trabaja sobre una copia preparada que
//! respeta los saltos simples y reemplaza las imágenes locales faltantes por su
//! texto alternativo. Esa copia lleva un mapa de bytes a bytes para poder
//! traducir de vuelta los cambios de los checkboxes de tareas.

use std::path::Path;

use eframe::egui;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};

use crate::style;
use crate::workspace::NoteId;

/// Copia lista para renderizar, con el mapa de bytes hacia el cuerpo original.
pub struct Prepared {
    text: String,
    /// `map[i]` es el byte del cuerpo original que corresponde al byte `i`.
    /// Tiene un elemento extra para el final del texto.
    map: Vec<usize>,
}

/// Estado del preview de la nota activa.
pub struct State {
    cache: CommonMarkCache,
    note: Option<NoteId>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            cache: CommonMarkCache::default(),
            note: None,
        }
    }
}

impl State {
    /// El cache es por nota: cambiar de tab descarta hooks y estado viejo.
    pub fn ensure(&mut self, id: NoteId) {
        if self.note != Some(id) {
            self.note = Some(id);
            self.cache = CommonMarkCache::default();
        }
    }

    /// Renderiza el cuerpo y devuelve si un checkbox lo modificó.
    pub fn show(&mut self, ui: &mut egui::Ui, dir: &Path, body: &mut String) -> bool {
        let mut prepared = prepare(body, dir);
        let before = prepared.text.clone();

        let response = CommonMarkViewer::new()
            .default_implicit_uri_scheme(file_scheme(dir))
            .max_image_width(Some(style::READING_WIDTH as usize))
            .show_alt_text_on_hover(true)
            .show_mut(ui, &mut self.cache, &mut prepared.text);

        if !response.response.changed() {
            return false;
        }
        let Some((start, end, replacement)) = diff(&before, &prepared.text) else {
            return false;
        };
        let orig_start = prepared.map.get(start).copied().unwrap_or(body.len());
        let orig_end = prepared.map.get(end).copied().unwrap_or(body.len());
        if orig_start > orig_end {
            return false;
        }
        body.replace_range(orig_start..orig_end, &replacement);
        true
    }
}

/// Métricas de un `ScrollArea`, para la sincronización proporcional.
#[derive(Clone, Copy, Default)]
pub struct Metrics {
    pub offset: f32,
    pub content: f32,
    pub viewport: f32,
}

impl Metrics {
    pub fn fraction(self) -> f32 {
        let extent = (self.content - self.viewport).max(0.0);
        if extent <= 0.0 {
            0.0
        } else {
            (self.offset / extent).clamp(0.0, 1.0)
        }
    }

    /// Offset equivalente en el otro panel para la misma fracción.
    pub fn target(self, other: Self) -> f32 {
        let extent = (other.content - other.viewport).max(0.0);
        self.fraction() * extent
    }
}

/// Copia el cuerpo agregando hard breaks donde había saltos simples, salvo
/// dentro de bloques de código, y resuelve imágenes locales faltantes.
pub fn prepare(body: &str, dir: &Path) -> Prepared {
    let mut out = String::with_capacity(body.len() + body.len() / 8);
    let mut map: Vec<usize> = Vec::with_capacity(body.len() + 8);
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut base = 0;
    let mut fence: Option<String> = None;

    for (index, line) in lines.iter().enumerate() {
        // El render normaliza CRLF a LF: la copia no se guarda.
        let (content, newline) = match line.strip_suffix('\n') {
            Some(content) => (content.strip_suffix('\r').unwrap_or(content), true),
            None => (*line, false),
        };
        let trimmed = content.trim_start();
        let is_fence_line = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        let in_fence = fence.is_some();

        if in_fence {
            push_copy(&mut out, &mut map, content, base);
            if is_fence_line {
                fence = None;
            }
        } else if is_fence_line {
            fence = Some(trimmed.chars().take(3).collect());
            push_copy(&mut out, &mut map, content, base);
        } else if is_code_indented(content) {
            push_copy(&mut out, &mut map, content, base);
        } else {
            let (rewritten, line_map) = rewrite_images(content, base, dir);
            out.push_str(&rewritten);
            map.extend(line_map);

            if newline && needs_hard_break(content, lines.get(index + 1).copied()) {
                // Dos espacios convierten el salto simple en hard break.
                out.push_str("  ");
                map.extend([base + content.len(); 2]);
            }
        }

        if newline {
            out.push('\n');
            map.push(base + content.len());
        }
        base += line.len();
    }
    map.push(body.len());

    Prepared { text: out, map }
}

fn needs_hard_break(content: &str, next: Option<&str>) -> bool {
    if content.trim().is_empty() {
        return false;
    }
    if content.ends_with("  ") || content.ends_with('\\') {
        return false;
    }
    let Some(next) = next else {
        return false;
    };
    let next = next.strip_suffix('\n').unwrap_or(next);
    if next.trim().is_empty() {
        return false;
    }
    // No hace falta dentro de un bloque cercado que empieza en la línea siguiente.
    let next_trimmed = next.trim_start();
    !(next_trimmed.starts_with("```") || next_trimmed.starts_with("~~~"))
}

fn is_code_indented(line: &str) -> bool {
    !line.trim().is_empty() && (line.starts_with("    ") || line.starts_with('\t'))
}

fn push_copy(out: &mut String, map: &mut Vec<usize>, text: &str, base: usize) {
    for (offset, ch) in text.char_indices() {
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf);
        out.push_str(encoded);
        map.extend(std::iter::repeat_n(base + offset, encoded.len()));
    }
}

/// Reemplaza `![alt](ruta)` por `alt` cuando la imagen local no existe.
fn rewrite_images(line: &str, base: usize, dir: &Path) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(line.len());
    let mut map = Vec::with_capacity(line.len());
    let mut i = 0;

    while i < line.len() {
        if line.as_bytes()[i] == b'!' && line.as_bytes().get(i + 1) == Some(&b'[') {
            if let Some((alt, dest, end)) = parse_image(line, i)
                && is_missing_local(dest, dir)
            {
                let mut buf = [0u8; 4];
                for ch in alt.chars() {
                    let encoded = ch.encode_utf8(&mut buf);
                    out.push_str(encoded);
                    map.extend(std::iter::repeat_n(base + i, encoded.len()));
                }
                i = end;
                continue;
            }
        }
        let ch = line[i..].chars().next().expect("índice en char boundary");
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf);
        out.push_str(encoded);
        map.extend(std::iter::repeat_n(base + i, encoded.len()));
        i += encoded.len();
    }
    (out, map)
}

/// `![alt](destino)` → (alt, destino, fin). Sin títulos ni paréntesis anidados.
fn parse_image(line: &str, start: usize) -> Option<(&str, &str, usize)> {
    let rest = line.get(start..)?;
    let after = rest.strip_prefix("![")?;
    let alt_end = after.find("](")?;
    let alt = &after[..alt_end];
    let dest_start = start + 2 + alt_end + 2;
    let dest_rest = line.get(dest_start..)?;
    let dest_end = dest_rest.find(')')?;
    let dest = &dest_rest[..dest_end];
    Some((alt, dest, dest_start + dest_end + 1))
}

fn is_missing_local(dest: &str, dir: &Path) -> bool {
    let dest = dest.trim();
    // Descarta el título opcional: `![](foto.png "título")`.
    let dest = if let Some(inner) = dest.strip_prefix('<') {
        inner.split('>').next().unwrap_or(inner)
    } else {
        dest.split_whitespace().next().unwrap_or(dest)
    };
    if dest.is_empty() || dest.starts_with('#') || dest.contains("://") || dest.starts_with("data:")
    {
        return false;
    }
    let path = Path::new(dest);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    };
    !path.is_file()
}

/// URI `file://` del directorio de la nota, con el path percent-encoded.
pub fn file_scheme(dir: &Path) -> String {
    let absolute = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut path = absolute.to_string_lossy().into_owned();
    if !path.ends_with('/') {
        path.push('/');
    }
    format!("file://{}", encode_path(&path))
}

fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Cambio mínimo entre dos textos: (inicio, fin en el viejo, reemplazo).
fn diff(before: &str, after: &str) -> Option<(usize, usize, String)> {
    let old = before.as_bytes();
    let new = after.as_bytes();
    let mut start = 0;
    while start < old.len() && start < new.len() && old[start] == new[start] {
        start += 1;
    }
    while start > 0 && !before.is_char_boundary(start) {
        start -= 1;
    }

    let mut end_old = old.len();
    let mut end_new = new.len();
    while end_old > start && end_new > start && old[end_old - 1] == new[end_new - 1] {
        end_old -= 1;
        end_new -= 1;
    }
    while end_old < old.len() && !before.is_char_boundary(end_old) {
        end_old += 1;
    }
    while end_new < new.len() && !after.is_char_boundary(end_new) {
        end_new += 1;
    }

    if start == end_old && start == end_new {
        return None;
    }
    Some((start, end_old, after[start..end_new].to_owned()))
}
