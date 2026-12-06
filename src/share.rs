//! Compartir una nota: un `.zip` con la carpeta de la nota adentro.
//!
//! El zip se arma en un archivo temporal y se renombra al final, igual que el
//! guardado atómico de `store`. La carpeta raíz del comprimido es el título de la
//! nota tal cual se ve en la app, no el nombre saneado.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// `titulo-AAAA-MM-DD.zip`. El título ya es un nombre de carpeta válido en disco.
pub fn default_file_name(title: &str, today: &str) -> String {
    format!("{title}-{today}.zip")
}

/// Fecha local `AAAA-MM-DD`. `date +%F` es coherente con el resto del proyecto
/// (Linux-only); sin él, cae a la fecha UTC calculada desde `SystemTime`.
pub fn today() -> String {
    let output = std::process::Command::new("date").arg("+%F").output();
    if let Ok(output) = output
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !text.is_empty() {
            return text;
        }
    }
    utc_today()
}

/// Carpeta inicial del diálogo: `$HOME`, con el temporal como último recurso.
pub fn default_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// Pregunta dónde guardar. `None` es cancelar (o un portal que no responde).
pub fn ask_where(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_directory(default_dir())
        .set_file_name(default_file_name(title, &today()))
        .add_filter("Archivo ZIP", &["zip"])
        .save_file()
}

/// Comprime `note_dir` en `target` bajo una carpeta llamada `root_name`.
///
/// Incluye todo el contenido, recursivo, también ocultos y temporales. Devuelve
/// las rutas que se saltearon: symlinks a directorios o rotos, entradas que no
/// son archivos y nombres que no son UTF-8.
pub fn zip_note(note_dir: &Path, root_name: &str, target: &Path) -> io::Result<Vec<PathBuf>> {
    let tmp = tmp_path(target);
    let file = File::create(&tmp)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut skipped = Vec::new();

    if let Err(err) = add_root(&mut zip, root_name, options)
        .and_then(|()| add_entries(&mut zip, note_dir, root_name, options, &mut skipped))
    {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = zip.finish() {
        let _ = fs::remove_file(&tmp);
        return Err(io::Error::other(err));
    }

    if let Err(err) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(skipped)
}

fn add_root(
    zip: &mut ZipWriter<File>,
    root_name: &str,
    options: SimpleFileOptions,
) -> io::Result<()> {
    zip.add_directory(format!("{root_name}/"), options)
        .map_err(io::Error::other)
}

/// Recorre `dir` y agrega cada entrada como `<prefix>/<nombre>`.
fn add_entries(
    zip: &mut ZipWriter<File>,
    dir: &Path,
    prefix: &str,
    options: SimpleFileOptions,
    skipped: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    entries.sort();

    for path in entries {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            skipped.push(path);
            continue;
        };
        let entry_name = format!("{prefix}/{name}");

        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => {
                skipped.push(path);
                continue;
            }
        };

        if meta.file_type().is_symlink() {
            // Solo se siguen los enlaces a archivos regulares: un symlink a un
            // directorio podría meter un ciclo o contenido fuera de la nota.
            match fs::metadata(&path) {
                Ok(target) if target.is_file() => {
                    write_file(zip, &path, &entry_name, options)?;
                }
                _ => skipped.push(path),
            }
        } else if meta.is_dir() {
            zip.add_directory(format!("{entry_name}/"), options)
                .map_err(io::Error::other)?;
            add_entries(zip, &path, &entry_name, options, skipped)?;
        } else if meta.is_file() {
            write_file(zip, &path, &entry_name, options)?;
        } else {
            // FIFOs, sockets y dispositivos no tienen contenido que compartir.
            skipped.push(path);
        }
    }
    Ok(())
}

fn write_file(
    zip: &mut ZipWriter<File>,
    path: &Path,
    name: &str,
    options: SimpleFileOptions,
) -> io::Result<()> {
    zip.start_file(name.to_owned(), options)
        .map_err(io::Error::other)?;
    let mut file = File::open(path)?;
    io::copy(&mut file, zip)?;
    Ok(())
}

fn tmp_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    target.with_file_name(name)
}

fn utc_today() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Días desde la época a fecha civil (algoritmo de Howard Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}
