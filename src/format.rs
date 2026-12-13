//! Transformaciones de markdown para la barra de formato del editor.
//!
//! Las funciones son puras: reciben el cuerpo y la selección (índices de
//! caracteres) y devuelven el cuerpo nuevo con la selección a restaurar. La UI
//! y el estado sucio viven en `app.rs`.

use eframe::egui::text::CCursor;
use eframe::egui::text_selection::CCursorRange;

/// Resultado de aplicar formato: cuerpo nuevo y selección posterior.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Edit {
    pub body: String,
    pub selection: Option<CCursorRange>,
}

impl Edit {
    fn unchanged(body: &str, selection: Option<CCursorRange>) -> Self {
        Self {
            body: body.to_owned(),
            selection,
        }
    }
}

/// Nivel de encabezado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heading {
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
}

impl Heading {
    pub const ALL: [Self; 6] = [Self::H1, Self::H2, Self::H3, Self::H4, Self::H5, Self::H6];

    pub fn level(self) -> usize {
        match self {
            Self::H1 => 1,
            Self::H2 => 2,
            Self::H3 => 3,
            Self::H4 => 4,
            Self::H5 => 5,
            Self::H6 => 6,
        }
    }

    pub fn label(self) -> String {
        format!("Encabezado {}", self.level())
    }

    /// Marca markdown del nivel (`#`, `##`, …).
    pub fn mark(self) -> String {
        "#".repeat(self.level())
    }
}

/// Marca inline que envuelve texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineMark {
    Bold,
    Italic,
    Strikethrough,
}

impl InlineMark {
    fn delimiters(self) -> (&'static str, &'static str) {
        match self {
            Self::Bold => ("**", "**"),
            Self::Italic => ("*", "*"),
            Self::Strikethrough => ("~~", "~~"),
        }
    }
}

/// Tipo de lista.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListKind {
    Bullet,
    Numbered,
    Task,
}

impl ListKind {
    fn prefix(self, number: usize) -> String {
        match self {
            Self::Bullet => "- ".to_owned(),
            Self::Numbered => format!("{number}. "),
            Self::Task => "- [ ] ".to_owned(),
        }
    }
}

/// Formato vigente en el cursor, para pintar los botones activos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Marks {
    pub heading: Option<Heading>,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub inline_code: bool,
    pub quote: bool,
    pub list: Option<ListKind>,
}

fn chars_of(text: &str) -> Vec<char> {
    text.chars().collect()
}

fn string_of(chars: &[char]) -> String {
    chars.iter().collect()
}

fn bounds(selection: Option<CCursorRange>, len: usize) -> (usize, usize) {
    let Some(range) = selection else {
        return (0, 0);
    };
    let [a, b] = range.sorted_cursors();
    let a: usize = a.index.into();
    let b: usize = b.index.into();
    (a.min(len), b.min(len))
}

/// Rangos `[inicio, fin)` sin el salto de línea de cada línea del texto.
fn line_ranges(chars: &[char]) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (i, ch) in chars.iter().enumerate() {
        if *ch == '\n' {
            lines.push((start, i));
            start = i + 1;
        }
    }
    lines.push((start, chars.len()));
    lines
}

/// Índices de las líneas que toca la selección.
fn affected_lines(lines: &[(usize, usize)], min: usize, max: usize) -> Vec<usize> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, (start, end))| {
            if min == max {
                *start <= min && min <= *end
            } else {
                *start < max && *end >= min
            }
        })
        .map(|(index, _)| index)
        .collect()
}

fn content_of(chars: &[char], line: (usize, usize)) -> &[char] {
    &chars[line.0..line.1]
}

fn is_blank(content: &[char]) -> bool {
    content.iter().all(|ch| ch.is_whitespace())
}

fn indent_len(content: &[char]) -> usize {
    content
        .iter()
        .take_while(|ch| matches!(ch, ' ' | '\t'))
        .count()
}

/// Prefijo de encabezado al inicio del contenido: `(largos, nivel)`.
fn heading_prefix(content: &[char]) -> Option<(usize, usize)> {
    let level = content.iter().take_while(|ch| **ch == '#').count();
    if (1..=6).contains(&level) && content.get(level) == Some(&' ') {
        Some((level + 1, level))
    } else {
        None
    }
}

/// Prefijo de cita `>` con espacio opcional.
fn quote_prefix(content: &[char]) -> Option<usize> {
    if content.first() != Some(&'>') {
        return None;
    }
    Some(if content.get(1) == Some(&' ') { 2 } else { 1 })
}

/// Prefijo de lista: tipo y largo.
fn list_prefix(content: &[char]) -> Option<(ListKind, usize)> {
    let marker = content.first()?;
    if !matches!(marker, '-' | '*' | '+') || content.get(1) != Some(&' ') {
        return None;
    }
    // Tarea: `- [ ] ` o `- [x] `.
    if content.get(2) == Some(&'[')
        && content.get(4) == Some(&']')
        && content.get(5) == Some(&' ')
        && matches!(content.get(3), Some(' ' | 'x' | 'X'))
    {
        return Some((ListKind::Task, 6));
    }
    Some((ListKind::Bullet, 2))
}

/// Prefijo de lista numerada `1. `.
fn numbered_prefix(content: &[char]) -> Option<usize> {
    let digits = content.iter().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    if content.get(digits) == Some(&'.') && content.get(digits + 1) == Some(&' ') {
        Some(digits + 2)
    } else {
        None
    }
}

/// Cualquier marca de lista (viñeta, numerada o tarea).
fn any_list_prefix(content: &[char]) -> Option<(ListKind, usize)> {
    list_prefix(content).or_else(|| numbered_prefix(content).map(|len| (ListKind::Numbered, len)))
}

/// Prefijo a escribir en una línea: texto nuevo y cuántos caracteres del
/// contenido se descartan.
struct Prefix {
    text: String,
    skip: usize,
}

/// Reconstruye el cuerpo aplicando `next` a las líneas afectadas.
///
/// `next` recibe el contenido de la línea (sin indentación) y devuelve `None`
/// para dejarla igual. La indentación se conserva antes del prefijo.
fn with_prefix(
    body: &str,
    selection: Option<CCursorRange>,
    mut next: impl FnMut(&[char]) -> Option<Prefix>,
) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());
    let lines = line_ranges(&chars);
    let affected = affected_lines(&lines, min, max);

    let mut out: Vec<char> = Vec::with_capacity(chars.len() + 16);
    let mut selected: Option<(usize, usize)> = None;
    let mut applied = false;

    for (index, line) in lines.iter().enumerate() {
        let content = content_of(&chars, *line);
        let indent = indent_len(content);
        let content = &content[indent..];
        let blank = is_blank(content);

        let prefix = if affected.contains(&index) && !blank {
            next(content)
        } else {
            None
        };

        if let Some(prefix) = prefix {
            out.extend_from_slice(&chars[line.0..line.0 + indent]);
            out.extend(prefix.text.chars());
            let start = out.len();
            let skip = prefix.skip.min(content.len());
            out.extend_from_slice(&content[skip..]);
            let (first, last) = selected.unwrap_or((start, start));
            selected = Some((first.min(start), last.max(out.len())));
            applied = true;
        } else {
            out.extend_from_slice(&chars[line.0..line.1]);
        }
        if line.1 < chars.len() {
            out.push('\n');
        }
    }

    if !applied {
        return Edit::unchanged(body, selection);
    }

    let selection = selected
        .map(|(start, end)| CCursorRange::two(CCursor::new(start), CCursor::new(end.max(start))));
    Edit {
        body: string_of(&out),
        selection,
    }
}

/// Aplica un nivel de encabezado a todas las líneas seleccionadas.
pub(crate) fn heading(body: &str, selection: Option<CCursorRange>, level: Heading) -> Edit {
    let mark = level.mark();
    with_prefix(body, selection, |content| {
        let skip = heading_prefix(content).map_or(0, |(len, _)| len);
        Some(Prefix {
            text: format!("{mark} "),
            skip,
        })
    })
}

/// Envuelve la selección con una marca inline, o la quita si ya está envuelta.
pub(crate) fn inline(body: &str, selection: Option<CCursorRange>, mark: InlineMark) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());
    let (open, close) = mark.delimiters();

    // Sin selección: par vacío con el cursor en el medio.
    if min == max {
        let before = string_of(&chars[..min]);
        let after = string_of(&chars[min..]);
        let new = format!("{before}{open}{close}{after}");
        let cursor = min + open.chars().count();
        return Edit {
            body: new,
            selection: Some(CCursorRange::one(CCursor::new(cursor))),
        };
    }

    let open_chars: Vec<char> = open.chars().collect();
    let close_chars: Vec<char> = close.chars().collect();

    // Alternativa `_…_` para cursiva.
    let already = |open_chars: &[char], close_chars: &[char]| {
        let open_len = open_chars.len();
        let close_len = close_chars.len();
        min >= open_len
            && max + close_len <= chars.len()
            && chars[min - open_len..min] == *open_chars
            && chars[max..max + close_len] == *close_chars
    };

    let mut toggle: Option<(usize, usize)> = None;
    if already(&open_chars, &close_chars) {
        toggle = Some((open_chars.len(), close_chars.len()));
    } else if mark == InlineMark::Italic {
        let underscore: Vec<char> = "_".chars().collect();
        if already(&underscore, &underscore) {
            toggle = Some((1, 1));
        }
    }

    if let Some((open_len, close_len)) = toggle {
        let before = string_of(&chars[..min - open_len]);
        let inner = string_of(&chars[min..max]);
        let after = string_of(&chars[max + close_len..]);
        return Edit {
            body: format!("{before}{inner}{after}"),
            selection: Some(CCursorRange::two(
                CCursor::new(min - open_len),
                CCursor::new(max - open_len),
            )),
        };
    }

    let before = string_of(&chars[..min]);
    let inner = string_of(&chars[min..max]);
    let after = string_of(&chars[max..]);
    let offset = open.chars().count();
    Edit {
        body: format!("{before}{open}{inner}{close}{after}"),
        selection: Some(CCursorRange::two(
            CCursor::new(min + offset),
            CCursor::new(max + offset),
        )),
    }
}

/// Código inline. En selecciones multilínea aplica un span por línea.
pub(crate) fn inline_code(body: &str, selection: Option<CCursorRange>) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());
    if min == max {
        let before = string_of(&chars[..min]);
        let after = string_of(&chars[min..]);
        return Edit {
            body: format!("{before}``{after}"),
            selection: Some(CCursorRange::one(CCursor::new(min + 1))),
        };
    }

    let selected = string_of(&chars[min..max]);
    if selected.contains('\n') {
        return inline_code_per_line(body, min, max);
    }

    // Fence más largo si la selección ya tiene backticks.
    let longest = selected
        .split(|ch| ch != '`')
        .map(|run| run.chars().count())
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let inner = &selected;
    if chars[min.saturating_sub(fence.len())..min] == *fence.chars().collect::<Vec<_>>()
        && chars[max..(max + fence.len()).min(chars.len())] == *fence.chars().collect::<Vec<_>>()
    {
        let before = string_of(&chars[..min - fence.len()]);
        let after = string_of(&chars[max + fence.len()..]);
        return Edit {
            body: format!("{before}{inner}{after}"),
            selection: Some(CCursorRange::two(
                CCursor::new(min - fence.len()),
                CCursor::new(max - fence.len()),
            )),
        };
    }

    let before = string_of(&chars[..min]);
    let after = string_of(&chars[max..]);
    Edit {
        body: format!("{before}{fence}{inner}{fence}{after}"),
        selection: Some(CCursorRange::two(
            CCursor::new(min + fence.len()),
            CCursor::new(max + fence.len()),
        )),
    }
}

/// Un span de código por línea no vacía.
fn inline_code_per_line(body: &str, min: usize, max: usize) -> Edit {
    let chars = chars_of(body);
    let lines = line_ranges(&chars);
    let mut out: Vec<char> = Vec::with_capacity(chars.len() + 8);
    let mut first = None;
    let mut last = 0;

    for line in &lines {
        // Solo las líneas que toca la selección.
        let touched = line.0 < max && line.1 >= min;
        let content = content_of(&chars, *line);
        if touched && !is_blank(content) {
            out.push('`');
            let start = out.len();
            out.extend(content.iter());
            out.push('`');
            if first.is_none() {
                first = Some(start);
            }
            last = out.len() - 1;
        } else {
            out.extend_from_slice(content);
        }
        if line.1 < chars.len() {
            out.push('\n');
        }
    }

    let Some(first) = first else {
        return Edit::unchanged(body, None);
    };
    Edit {
        body: string_of(&out),
        selection: Some(CCursorRange::two(
            CCursor::new(first),
            CCursor::new(last.max(first)),
        )),
    }
}

/// Cita en bloque a todas las líneas seleccionadas; alterna si ya lo son.
pub(crate) fn quote(body: &str, selection: Option<CCursorRange>) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());
    let lines = line_ranges(&chars);
    let affected = affected_lines(&lines, min, max);
    let non_blank: Vec<&[char]> = affected
        .iter()
        .map(|&index| content_of(&chars, lines[index]))
        .filter(|content| !is_blank(content))
        .collect();
    let remove = !non_blank.is_empty()
        && non_blank
            .iter()
            .all(|content| quote_prefix(content).is_some());

    with_prefix(body, selection, |content| {
        let prefix = quote_prefix(content);
        if remove {
            Some(Prefix {
                text: String::new(),
                skip: prefix.unwrap_or(0),
            })
        } else if prefix.is_some() {
            None
        } else {
            Some(Prefix {
                text: "> ".to_owned(),
                skip: 0,
            })
        }
    })
}

/// Lista a todas las líneas seleccionadas; alterna o convierte entre tipos.
pub(crate) fn list(body: &str, selection: Option<CCursorRange>, kind: ListKind) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());
    let lines = line_ranges(&chars);
    let affected = affected_lines(&lines, min, max);
    let non_blank: Vec<usize> = affected
        .iter()
        .copied()
        .filter(|&index| !is_blank(content_of(&chars, lines[index])))
        .collect();
    let all_target = !non_blank.is_empty()
        && non_blank.iter().all(|&index| {
            any_list_prefix(content_of(&chars, lines[index]))
                .is_some_and(|(found, _)| found == kind)
        });

    let mut number = 1;
    with_prefix(body, selection, |content| {
        let existing = any_list_prefix(content);
        if all_target {
            return Some(Prefix {
                text: String::new(),
                skip: existing.map_or(0, |(_, len)| len),
            });
        }
        let text = if kind == ListKind::Numbered {
            let text = kind.prefix(number);
            number += 1;
            text
        } else {
            kind.prefix(0)
        };
        Some(Prefix {
            text,
            skip: existing.map_or(0, |(_, len)| len),
        })
    })
}

/// Inserta un bloque en `pos` garantizando líneas propias.
/// Devuelve el cuerpo nuevo y el índice de caracteres donde empieza el bloque.
fn insert_block(body: &str, pos: usize, block: &str) -> (String, usize) {
    let chars = chars_of(body);
    let before = string_of(&chars[..pos]);
    let after = string_of(&chars[pos..]);
    let lead = if before.is_empty() || before.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let trail = if after.is_empty() || after.starts_with('\n') {
        ""
    } else {
        "\n"
    };
    let start = pos + lead.chars().count();
    (format!("{before}{lead}{block}{trail}{after}"), start)
}

/// Bloque de código con fences simples. Con selección envuelve el texto.
pub(crate) fn code_block(body: &str, selection: Option<CCursorRange>) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());

    if max > min {
        let before = string_of(&chars[..min]);
        let selected = string_of(&chars[min..max]);
        let after = string_of(&chars[max..]);
        let lead = if before.is_empty() || before.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        let trail = if after.is_empty() || after.starts_with('\n') {
            "\n"
        } else {
            "\n\n"
        };
        let offset = lead.chars().count() + "```\n".chars().count();
        return Edit {
            body: format!("{before}{lead}```\n{selected}\n```{trail}{after}"),
            selection: Some(CCursorRange::two(
                CCursor::new(min + offset),
                CCursor::new(max + offset),
            )),
        };
    }

    let (new, start) = insert_block(body, min, "```\n\n```\n");
    // Cursor en la línea vacía del medio.
    let cursor = start + "```\n".chars().count();
    Edit {
        body: new,
        selection: Some(CCursorRange::one(CCursor::new(cursor))),
    }
}

/// Tabla de 3×2 con la primera celda seleccionada.
pub(crate) fn table(body: &str, selection: Option<CCursorRange>) -> Edit {
    let chars = chars_of(body);
    let (min, _) = bounds(selection, chars.len());
    let block =
        "| Columna 1 | Columna 2 | Columna 3 |\n| --- | --- | --- |\n| Texto | Texto | Texto |\n";
    let (new, start) = insert_block(body, min, block);
    let cell = start + "| ".chars().count();
    Edit {
        body: new,
        selection: Some(CCursorRange::two(
            CCursor::new(cell),
            CCursor::new(cell + "Columna 1".chars().count()),
        )),
    }
}

/// Separador horizontal en línea propia.
pub(crate) fn horizontal_rule(body: &str, selection: Option<CCursorRange>) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());
    let lines = line_ranges(&chars);

    if min == max
        && let Some(&(start, end)) = lines
            .iter()
            .find(|(start, end)| *start <= min && min <= *end)
        && is_blank(&chars[start..end])
    {
        let before = string_of(&chars[..start]);
        let after = string_of(&chars[end..]);
        return Edit {
            body: format!("{before}---{after}"),
            selection: Some(CCursorRange::one(CCursor::new(start + 3))),
        };
    }

    let pos = if max > min { max } else { min };
    let (new, start) = insert_block(body, pos, "---\n");
    Edit {
        body: new,
        selection: Some(CCursorRange::one(CCursor::new(start + 3))),
    }
}

/// Enlace `[texto](url)`. Con selección deja la URL seleccionada.
pub(crate) fn link(body: &str, selection: Option<CCursorRange>) -> Edit {
    let chars = chars_of(body);
    let (min, max) = bounds(selection, chars.len());

    if max > min {
        let selected = string_of(&chars[min..max]);
        // Enlace existente: seleccionar la URL.
        if let Some(inner) = selected.strip_prefix('[')
            && let Some((label, url)) = inner.split_once("](")
            && let Some(url) = url.strip_suffix(')')
        {
            let start = min + 1 + label.chars().count() + 2;
            return Edit {
                body: body.to_owned(),
                selection: Some(CCursorRange::two(
                    CCursor::new(start),
                    CCursor::new(start + url.chars().count()),
                )),
            };
        }
        let before = string_of(&chars[..min]);
        let after = string_of(&chars[max..]);
        let url_start = min + 1 + selected.chars().count() + 2;
        return Edit {
            body: format!("{before}[{selected}](url){after}"),
            selection: Some(CCursorRange::two(
                CCursor::new(url_start),
                CCursor::new(url_start + 3),
            )),
        };
    }

    let before = string_of(&chars[..min]);
    let after = string_of(&chars[min..]);
    Edit {
        body: format!("{before}[texto](url){after}"),
        selection: Some(CCursorRange::two(
            CCursor::new(min + 1),
            CCursor::new(min + 1 + "texto".chars().count()),
        )),
    }
}

/// Imagen `![alt](ruta)` en el cursor, con el alt seleccionado.
pub(crate) fn image(body: &str, selection: Option<CCursorRange>, path: &str, alt: &str) -> Edit {
    let chars = chars_of(body);
    let (min, _) = bounds(selection, chars.len());
    let before = string_of(&chars[..min]);
    let after = string_of(&chars[min..]);
    let marker = format!("![{alt}]({path})");
    let alt_start = min + 2;
    Edit {
        body: format!("{before}{marker}{after}"),
        selection: Some(CCursorRange::two(
            CCursor::new(alt_start),
            CCursor::new(alt_start + alt.chars().count()),
        )),
    }
}

/// Marcas vigentes en el cursor, para los botones activos.
pub(crate) fn marks(body: &str, selection: Option<CCursorRange>) -> Marks {
    let chars = chars_of(body);
    let len = chars.len();
    let Some(range) = selection else {
        return Marks::default();
    };
    let cursor: usize = range.primary.index.into();
    let cursor = cursor.min(len);
    let lines = line_ranges(&chars);
    let Some(&(start, end)) = lines
        .iter()
        .find(|(start, end)| *start <= cursor && cursor <= *end)
    else {
        return Marks::default();
    };
    let content = &chars[start..end];
    let before = string_of(&content[..(cursor - start).min(content.len())]);

    let heading = heading_prefix(content)
        .and_then(|(_, level)| Heading::ALL.iter().copied().find(|h| h.level() == level));
    let list = any_list_prefix(content).map(|(kind, _)| kind);

    let count = |needle: &str| before.matches(needle).count();
    let bold = count("**") % 2 == 1;
    let rest = before.replace("**", "");
    let italic = rest.matches('*').count() % 2 == 1 || rest.matches('_').count() % 2 == 1;
    let strikethrough = count("~~") % 2 == 1;
    let inline_code = count("`") % 2 == 1;

    Marks {
        heading,
        bold,
        italic,
        strikethrough,
        inline_code,
        quote: quote_prefix(content).is_some(),
        list,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(min: usize, max: usize) -> Option<CCursorRange> {
        Some(CCursorRange::two(CCursor::new(min), CCursor::new(max)))
    }

    fn cursor(index: usize) -> Option<CCursorRange> {
        Some(CCursorRange::one(CCursor::new(index)))
    }

    fn selected_text(edit: &Edit) -> &str {
        edit.selection
            .expect("debería quedar una selección")
            .slice_str(&edit.body)
    }

    #[test]
    fn encabezado_antepone_el_nivel() {
        let edit = heading("hola\n", sel(0, 4), Heading::H2);
        assert_eq!(edit.body, "## hola\n");
        assert_eq!(selected_text(&edit), "hola");
    }

    #[test]
    fn encabezado_reemplaza_el_nivel_existente() {
        let edit = heading("### hola\n", sel(0, 9), Heading::H1);
        assert_eq!(edit.body, "# hola\n");
    }

    #[test]
    fn encabezado_aplica_a_todas_las_lineas() {
        let edit = heading("uno\ndos\n", sel(0, 8), Heading::H3);
        assert_eq!(edit.body, "### uno\n### dos\n");
        assert_eq!(selected_text(&edit), "uno\n### dos");
    }

    #[test]
    fn encabezado_sin_seleccion_usa_la_linea_del_cursor() {
        let edit = heading("uno\ndos\n", cursor(5), Heading::H1);
        assert_eq!(edit.body, "uno\n# dos\n");
    }

    #[test]
    fn encabezado_omite_lineas_vacias() {
        let edit = heading("uno\n\ndos\n", sel(0, 9), Heading::H2);
        assert_eq!(edit.body, "## uno\n\n## dos\n");
    }

    #[test]
    fn negrita_envuelve_y_mantiene_la_seleccion() {
        let edit = inline("hola mundo", sel(0, 4), InlineMark::Bold);
        assert_eq!(edit.body, "**hola** mundo");
        assert_eq!(selected_text(&edit), "hola");
    }

    #[test]
    fn negrita_alterna_si_ya_esta_envuelta() {
        let edit = inline("**hola**", sel(2, 6), InlineMark::Bold);
        assert_eq!(edit.body, "hola");
        assert_eq!(selected_text(&edit), "hola");
    }

    #[test]
    fn negrita_sin_seleccion_inserta_el_par_vacio() {
        let edit = inline("hola", cursor(4), InlineMark::Bold);
        assert_eq!(edit.body, "hola****");
        let [a, b] = edit.selection.unwrap().sorted_cursors();
        let (a, b): (usize, usize) = (a.index.into(), b.index.into());
        assert_eq!((a, b), (6, 6));
    }

    #[test]
    fn negrita_multilinea_envuelve_todo_el_bloque() {
        let edit = inline("uno\ndos", sel(0, 7), InlineMark::Bold);
        assert_eq!(edit.body, "**uno\ndos**");
        assert_eq!(selected_text(&edit), "uno\ndos");
    }

    #[test]
    fn cursiva_quita_guiones_bajos_existentes() {
        let edit = inline("_hola_", sel(1, 5), InlineMark::Italic);
        assert_eq!(edit.body, "hola");
    }

    #[test]
    fn tachado_envuelve() {
        let edit = inline("chau", sel(0, 4), InlineMark::Strikethrough);
        assert_eq!(edit.body, "~~chau~~");
    }

    #[test]
    fn codigo_inline_envuelve() {
        let edit = inline_code("hola", sel(0, 4));
        assert_eq!(edit.body, "`hola`");
        assert_eq!(selected_text(&edit), "hola");
    }

    #[test]
    fn codigo_inline_alterna() {
        let edit = inline_code("`hola`", sel(1, 5));
        assert_eq!(edit.body, "hola");
    }

    #[test]
    fn codigo_inline_multilinea_aplica_por_linea() {
        let edit = inline_code("uno\ndos", sel(0, 7));
        assert_eq!(edit.body, "`uno`\n`dos`");
        assert_eq!(selected_text(&edit), "uno`\n`dos");
    }

    #[test]
    fn cita_antepone_y_alterna() {
        let edit = quote("uno\ndos\n", sel(0, 8));
        assert_eq!(edit.body, "> uno\n> dos\n");
        let edit = quote("> uno\n> dos\n", sel(0, 12));
        assert_eq!(edit.body, "uno\ndos\n");
    }

    #[test]
    fn cita_agrega_solo_a_las_lineas_sin_marca() {
        let edit = quote("> uno\ndos\n", sel(0, 11));
        assert_eq!(edit.body, "> uno\n> dos\n");
    }

    #[test]
    fn lista_de_vinetas_antepone_y_alterna() {
        let edit = list("uno\ndos\n", sel(0, 8), ListKind::Bullet);
        assert_eq!(edit.body, "- uno\n- dos\n");
        let edit = list("- uno\n- dos\n", sel(0, 12), ListKind::Bullet);
        assert_eq!(edit.body, "uno\ndos\n");
    }

    #[test]
    fn lista_numerada_numera_secuencial() {
        let edit = list("uno\ndos\ntres\n", sel(0, 13), ListKind::Numbered);
        assert_eq!(edit.body, "1. uno\n2. dos\n3. tres\n");
    }

    #[test]
    fn lista_convierte_entre_tipos() {
        let edit = list("- uno\n- dos\n", sel(0, 12), ListKind::Task);
        assert_eq!(edit.body, "- [ ] uno\n- [ ] dos\n");
        let edit = list("- [ ] uno\n", sel(0, 10), ListKind::Bullet);
        assert_eq!(edit.body, "- uno\n");
    }

    #[test]
    fn bloque_de_codigo_sin_seleccion_deja_el_cursor_adentro() {
        let edit = code_block("hola", cursor(4));
        assert_eq!(edit.body, "hola\n```\n\n```\n");
        let [a, _] = edit.selection.unwrap().sorted_cursors();
        let a: usize = a.index.into();
        assert_eq!(edit.body.chars().skip(a).collect::<String>(), "\n```\n");
    }

    #[test]
    fn bloque_de_codigo_envuelve_la_seleccion() {
        let edit = code_block("uno\ndos", sel(0, 7));
        assert_eq!(edit.body, "```\nuno\ndos\n```\n");
        assert_eq!(selected_text(&edit), "uno\ndos");
    }

    #[test]
    fn tabla_inserta_la_plantilla_y_selecciona_la_primera_celda() {
        let edit = table("", cursor(0));
        assert_eq!(selected_text(&edit), "Columna 1");
        assert!(edit.body.contains("| --- | --- | --- |"));
    }

    #[test]
    fn tabla_separa_del_texto_anterior() {
        let edit = table("hola", cursor(4));
        assert!(edit.body.starts_with("hola\n| Columna 1"));
    }

    #[test]
    fn separador_reemplaza_una_linea_vacia() {
        let edit = horizontal_rule("uno\n\n", cursor(4));
        assert_eq!(edit.body, "uno\n---\n");
    }

    #[test]
    fn separador_se_inserta_en_linea_propia() {
        let edit = horizontal_rule("uno", cursor(3));
        assert_eq!(edit.body, "uno\n---\n");
    }

    #[test]
    fn enlace_con_seleccion_selecciona_la_url() {
        let edit = link("hola mundo", sel(0, 4));
        assert_eq!(edit.body, "[hola](url) mundo");
        assert_eq!(selected_text(&edit), "url");
    }

    #[test]
    fn enlace_sin_seleccion_selecciona_el_texto() {
        let edit = link("", cursor(0));
        assert_eq!(edit.body, "[texto](url)");
        assert_eq!(selected_text(&edit), "texto");
    }

    #[test]
    fn enlace_existente_selecciona_su_url() {
        let edit = link("[hola](https://ejemplo.com)", sel(0, 27));
        assert_eq!(edit.body, "[hola](https://ejemplo.com)");
        assert_eq!(selected_text(&edit), "https://ejemplo.com");
    }

    #[test]
    fn imagen_inserta_el_enlace_y_selecciona_el_alt() {
        let edit = image("hola ", cursor(5), "assets/foto.png", "foto");
        assert_eq!(edit.body, "hola ![foto](assets/foto.png)");
        assert_eq!(selected_text(&edit), "foto");
    }

    #[test]
    fn marcas_detectan_el_formato_del_cursor() {
        let body = "## **uno** y `dos`\n";
        let activos = marks(body, cursor(5));
        assert_eq!(activos.heading, Some(Heading::H2));
        assert!(activos.bold);
        let activos = marks(body, cursor(17));
        assert!(activos.inline_code);
    }

    #[test]
    fn marcas_detectan_lista_y_cita() {
        let activos = marks("- [ ] tarea\n", cursor(6));
        assert_eq!(activos.list, Some(ListKind::Task));
        let activos = marks("> cita\n", cursor(3));
        assert!(activos.quote);
    }

    #[test]
    fn indices_con_acentos_no_parten_caracteres() {
        let edit = inline("café ñandú", sel(0, 4), InlineMark::Bold);
        assert_eq!(edit.body, "**café** ñandú");
        assert_eq!(selected_text(&edit), "café");
    }
}
