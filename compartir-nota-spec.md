# Spec — Compartir una nota como .zip y abrir su carpeta

Estado: borrador para implementar. No hay cambios de código todavía.

## 1. Pedido original

Agregar al menú contextual de una nota:

1. **Compartir**: generar un comprimido que adentro tenga la carpeta de la nota con
   su `note.md`.
2. **Abrir carpeta de la nota**: abrir una ventana del sistema mostrando la carpeta
   donde vive la nota.

## 2. Contexto del proyecto (lo que ya existe)

- Rust + egui/eframe, UI en español, Linux como plataforma objetivo (`.deb`).
- Una nota es `<data>/<cuaderno>/<nota>/note.md`; `Note.dir` ya es la ruta de la
  carpeta de la nota (`src/store.rs:18-29`).
- `note_menu()` (`src/app.rs:1915-1940`) es el menú compartido por el click derecho
  de la fila y el botón de 3 puntos. Hoy devuelve
  `NoteAction::{Open, Rename, MoveTo, Delete}` y no tiene separadores.
- `open_folder()` (`src/app.rs:1866-1886`) abre una carpeta con `xdg-open` y cae a
  `gio open`. Es Linux-only y ya se usa para «Abrir carpeta de datos» y «Abrir
  papelera».
- El menú del editor es `editor_context_menu()` (`src/app.rs:1943+`): Cortar /
  Copiar / Pegar / Seleccionar todo, y hoy devuelve `bool` (si cambió el cuerpo).
- Los errores hoy se muestran como una línea roja bajo las tabs
  (`src/app.rs:1311-1314`), leyendo `self.error`.
- Los modales existentes usan `egui::Modal` con `ui.set_max_width(380.0)` y
  `accent_button` para la acción primaria (`src/app.rs:1408`, `1548`, `1643`, `1700`).
- `store.rs` se declara «sin dependencias: solo `std`»; el zip no debería meter
  dependencias ahí.
- `Cargo.toml`: `rust-version = "1.95"`, `edition = "2024"`. Sin `chrono`/`time`.
- Tests actuales de UI con `egui_kittest`; `cargo test` corre 82 tests.

## 3. Decisiones tomadas (entrevista)

| Tema | Decisión |
|---|---|
| Destino del zip | Diálogo «Guardar como» del sistema |
| Formato | ZIP (`.zip`) |
| Nombre por defecto | `titulo-AAAA-MM-DD.zip` (título exacto + fecha local) |
| Cambios sin guardar | Se comprime **el estado en disco**; no se guarda antes; sin aviso especial |
| Contenido | **Todo** el contenido de la carpeta de la nota, recursivo, incluidos ocultos y `note.md.tmp` |
| Carpeta dentro del zip | El **título exacto** de la nota (mayúsculas, espacios y acentos tal cual) |
| Menús | Fila (click derecho + 3 puntos) **y** editor de la nota abierta |
| Después de comprimir | Abrir la carpeta que contiene el zip |
| Cancelar diálogo | Silencio total |
| Errores | Modal genérico (nuevo mecanismo reutilizable) |
| Ruta inicial del diálogo | `$HOME` |
| Backend del picker | `rfd` con features por defecto |
| Compresión | Síncrona, en el hilo de UI |
| Hilos/estado extra | Ninguno |
| Plataforma de «Abrir carpeta» | Linux-only, reusando `open_folder` |
| Symlinks | Seguir los que apuntan a archivos regulares; symlink roto se saltea con aviso |
| Tests | Sin tests nuevos |

## 4. Dependencias nuevas

### `rfd = "0.18"`

- Features por defecto: `["xdg-portal", "wayland"]` (verificado con `cargo info`).
  **No** agrega GTK ni cambia los `depends` del `.deb`.
- Requiere `xdg-desktop-portal` en tiempo de ejecución.
- `rust-version = 1.92`, compatible con el 1.95 del proyecto.
- API síncrona elegida: `rfd::FileDialog::new()...save_file()`.
- Se llama en el hilo de UI; con el backend portal, rfd bloquea internamente hasta
  que responde el portal. Aceptado (la compresión y el diálogo son acciones
  puntuales).

### `zip = { version = "9", default-features = false, features = ["deflate-flate2"] }`

- `zip` 9.9.0 trae por defecto `aes-crypto`, `bzip2`, `deflate64`, `deflate`,
  `lzma`, `ppmd`, `time`, `zstd` y `xz`. Hay que desactivarlas para no inflar el
  binario y el build.
- `deflate-flate2` usa `flate2`. Alternativa si se quiere cero C: `deflate-zopfli`
  (más lento) o `Stored` sin features (sin compresión real).
- API prevista: `zip::ZipWriter::new(File)`, `SimpleFileOptions` /
  `FileOptions::default().compression_method(CompressionMethod::Deflated)`,
  `start_file`, `write_all`, `finish`.

### Fecha local sin dependencias

El proyecto no tiene helper de fecha. Opciones:

- **Recomendada:** `std::process::Command::new("date").arg("+%F")`, coherente con
  el resto del proyecto (ya invoca `xdg-open`, `gio`, `pkexec`, `dpkg-deb`, `sh`) y
  Linux-only. Si falla, calcular la fecha UTC desde `SystemTime` con aritmética de
  días desde la época (algoritmo civil-from-days) como respaldo.
- Alternativa: agregar `jiff` o `time` solo para formatear; se descarta por peso
  frente a una llamada de shell.

## 5. Módulo nuevo: `src/share.rs`

No meter zip ni rfd en `store.rs` (rompe su regla de solo `std`). `share.rs` es
dueño de:

```rust
/// Nombres de archivo que no deberían viajar en un zip compartido.
/// (Hoy no se filtran: se incluye todo, por decisión de producto.)

/// `titulo-AAAA-MM-DD.zip`, con el título exacto de la nota.
pub fn default_file_name(title: &str, today: &str) -> String;

/// Fecha local `AAAA-MM-DD`; `date +%F` y respaldo UTC.
pub fn today() -> String;

/// Carpeta inicial del diálogo.
pub fn default_dir() -> PathBuf; // $HOME

/// Comprime `note.dir` en `target`, con una carpeta raíz llamada `root_name`.
/// Devuelve las rutas que se saltearon (symlinks rotos, no-UTF8, permisos).
pub fn zip_note(note_dir: &Path, root_name: &str, target: &Path) -> io::Result<Vec<PathBuf>>;

/// Abre el diálogo y devuelve la ruta elegida. `None` = cancelado o sin portal.
pub fn ask_where(note: &Note) -> Option<PathBuf>;
```

Notas de implementación:

- Recorrido recursivo con `fs::read_dir`, entradas ordenadas para que el zip sea
  determinista en lo posible.
- Cada entrada del zip lleva como prefijo `<root_name>/` y la ruta relativa a
  `note_dir`.
- `symlink_metadata` para detectar symlinks; si el destino es archivo regular se
  comprime el contenido apuntado; si es directorio o está roto se saltea y se
  agrega a la lista de advertencias.
- Nombres no-UTF8: `zip` necesita nombres válidos; se saltean y se reportan.
- Escritura atómica: generar `<target>.tmp` y `fs::rename` al final, igual que
  `store::write_atomic`. Si el rename falla, borrar el `.tmp` en lo posible.
- La carpeta raíz dentro del zip usa `note.title` tal cual (no el nombre de carpeta
  saneado ni un slug).

## 6. Flujo de «Compartir como .zip…»

1. `note_menu` devuelve `NoteAction::Share(id)` desde la fila, o el menú del editor
   devuelve la acción equivalente para la nota activa.
2. En `App`, resolver `note = self.workspace.note(id)`.
   - Si no existe o `note.dir` no está en disco → modal de error
     («La nota ya no está en disco»). No reconciliar automáticamente.
   - Si falta `note.dir/note.md` → modal de error.
3. `share::ask_where(note)`:
   - `FileDialog::new()`
     `.set_directory(share::default_dir())` (`$HOME`)
     `.set_file_name(share::default_file_name(&note.title, &share::today()))`
     `.add_filter("Archivo ZIP", &["zip"])`
     `.save_file()`
4. `None` → no hacer nada, sin mensaje.
5. `Some(target)`:
   - Llamar `share::zip_note(&note.dir, &note.title, &target)`.
   - `Err` → modal de error: «No se pudo compartir: {err}».
   - `Ok(warnings)` sin advertencias → abrir la carpeta contenedora del zip con
     `open_folder(target.parent())`. Si abrir falla, el zip igual existe: modal de
     error «Se creó el zip, pero no se pudo abrir la carpeta: {err}».
   - `Ok(warnings)` con advertencias → mismo flujo de apertura y, además, un modal
     de aviso que liste las rutas salteadas (reusa el mecanismo del modal de error
     con un título distinto, p. ej. «Compartida con advertencias»).
6. Sin spinner ni estado persistido: todo síncrono.

### Nombre por defecto

- Título exacto de la nota: `Mi Nota` → `Mi Nota-2026-12-06.zip`.
- La fecha es local, formato `%F` (`AAAA-MM-DD`).
- No se agregan sufijos `-2`/`-3`: si el archivo existe, el diálogo del sistema
  pide confirmación de sobrescritura.
- El título ya es un nombre de carpeta válido en disco (no contiene `/`), así que
  no hace falta sanear para el nombre del archivo. Igual conviene descartar
  caracteres que `sanitize_title` ya impide.

## 7. Flujo de «Abrir carpeta de la nota»

1. Acción `NoteAction::OpenFolder(id)` desde ambos menús.
2. Resolver la nota; si no existe o `note.dir` no es un directorio → modal de error.
3. `open_folder(&note.dir)` (helper existente).
4. Si `xdg-open` y `gio` fallan → modal de error con el detalle.
5. No selecciona `note.md` en el gestor: solo abre la carpeta (decisión tomada).

## 8. Menús

Orden final de `note_menu`:

```
Abrir
Renombrar
Mover a cuaderno            (solo si hay más de un cuaderno)
Compartir como .zip…
Abrir carpeta de la nota
──────────
Mover a papelera
```

- Etiquetas exactas: «Compartir como .zip…» (con puntos suspensivos, porque abre un
  diálogo) y «Abrir carpeta de la nota».
- Se agrega un `ui.separator()` antes de «Mover a papelera» para separar lo
  destructivo.
- `NoteAction` suma `Share(NoteId)` y `OpenFolder(NoteId)` (o variantes sin id si el
  menú ya está atado a la nota).
- El menú del editor agrega, después de «Seleccionar todo», un separador y las dos
  opciones, aplicadas a la nota activa. `editor_context_menu` hoy devuelve `bool`;
  pasa a devolver una estructura pequeña, p. ej.
  `struct EditorMenu { body_changed: bool, action: Option<EditorAction> }`, para no
  perder el cambio de cuerpo. No mostrar las opciones si no hay nota activa.
- Los 3 puntos de la fila y el click derecho comparten `note_menu`, así que ambos
  reciben las opciones sin duplicar código.

## 9. Modal genérico de errores

Decisión: migrar **todos** los usos actuales de `self.error` a un modal genérico y
eliminar la línea roja bajo las tabs.

Diseño:

```rust
struct ErrorDialog {
    heading: String,   // «No se pudo guardar», «Compartida con advertencias», …
    detail: String,    // mensaje + causa
    dismiss: String,   // «Cerrar»
}
// App: error: Option<String>  ->  error: Option<ErrorDialog>
```

- `egui::Modal` con id único `"error"`, ancho máximo 380, heading + label con
  `ui.weak`/wrap + botón «Cerrar» (`accent_button`).
- Cerrar con el botón, `Esc` o click afuera.
- Un helper `fn fail(&mut self, heading: impl Into<String>, detail: impl Into<String>)`
  centraliza el patrón y evita concatenar strings a mano.
- Migran: crear nota, renombrar, guardar, mover, papelera (nota y cuaderno), abrir
  carpeta de datos, crear papelera, reiniciar, abrir carpeta de nota, compartir.
- **No** migran: `prompt_error` (error inline del modal de nombre de cuaderno) ni
  `UpdateState::Failed` (vive dentro del modal de actualizaciones).
- Los `self.error = None` que hoy limpian el estado pasan a `self.error = None` sobre
  el nuevo tipo; revisar cada sitio para no dejar la barra vieja.
- Cuidado con el modal de «cambios sin guardar»: hoy guarda `let error = self.error.clone()`
  y lo muestra adentro. Al migrar, ese modal deja de mostrar el error; el modal de
  error se dibuja aparte (encima o después). Verificar que guardar desde ese modal y
  fallar siga mostrando el error y manteniendo el modal abierto para reintentar.
- Tests de UI existentes que buscan texto de error en la barra podrían romperse;
  revisar `cargo test` y actualizar las aserciones al modal (esto no es «test
  nuevo», es mantenimiento de los existentes).

## 10. Cambios por archivo

| Archivo | Cambio |
|---|---|
| `Cargo.toml` | `rfd = "0.18"` y `zip` con `default-features = false, features = ["deflate-flate2"]` |
| `src/share.rs` | Nuevo módulo: nombre por defecto, fecha, zip recursivo, diálogo |
| `src/main.rs` | `mod share;` |
| `src/app.rs` | `NoteAction::{Share, OpenFolder}`, ítems de menú, acciones, apertura de carpeta, `ErrorDialog` y migración de errores, firma de `editor_context_menu` |
| `README.md` | Documentar las dos opciones del menú y el flujo de compartir (diálogo, estado guardado, zip plano) |
| `CONTEXT.md` | Opcional: agregar «Compartir» y «Zip de la nota» al vocabulario |
| `docs/adr/` | Opcional: ADR si se quiere fijar el uso de zip + portal como decisión |

No hace falta tocar `store.rs`, `workspace.rs`, `style.rs` ni `closing.rs`.

## 11. Estructura del zip

```
Mi Nota-2026-12-06.zip
└── Mi Nota/
    ├── note.md
    ├── note.md.tmp        (si quedó de un guardado interrumpido: SÍ se incluye)
    ├── .oculto            (SÍ se incluye)
    └── adjuntos/
        └── foto.png       (recursivo)
```

- La carpeta raíz se llama igual que el título de la nota, sin sanear.
- El `.md` conserva su nombre real `note.md`.
- No se agrega el marcador `.notebook` ni metadatos del cuaderno.
- El nombre del zip no incluye el cuaderno.

## 12. Edge cases y manejo

| Caso | Comportamiento |
|---|---|
| Nota sucia | Se comprime lo que está en disco; sin aviso ni guardado previo |
| Nota/folder borrado por fuera | Modal de error, sin reconciliar |
| Falta `note.md` | Modal de error |
| Título con acentos/espacios | Se respeta en el nombre del zip y en la carpeta interna |
| Archivo destino ya existe | El diálogo del sistema confirma; el zip se reemplaza con rename atómico |
| Cancelar el diálogo | Silencio |
| Portal XDG ausente | Ver «Conflicto abierto» abajo |
| Symlink a archivo | Se sigue y se comprime el contenido |
| Symlink a directorio / roto | Se saltea y se reporta como advertencia |
| Nombre no-UTF8 | Se saltea y se reporta |
| Error de permisos al leer | Se reporta y se aborta el zip (o se saltea la entrada: definir en implementación) |
| Carpeta muy grande | Bloquea la UI; aceptado |
| Falla `xdg-open`/`gio` al abrir | Modal de error; el zip ya creado se conserva |
| `$HOME` vacío | Fallback a `std::env::temp_dir()` o a la carpeta de la nota |

## 13. Conflicto abierto detectado

`rfd::FileDialog::save_file()` devuelve `Option<PathBuf>` y **no distingue** entre
«el usuario canceló» y «el portal no está disponible». Las decisiones de la
entrevista piden silencio al cancelar y modal de error si el picker no está
disponible, y ambas son indistinguibles con rfd 0.18.

Opciones para resolverlo al implementar:

1. **Aceptar la limitación** (recomendada para el alcance): `None` = silencio, y
   documentar en README que sin `xdg-desktop-portal` el diálogo no aparece.
2. Pre-flight barato: comprobar que exista `org.freedesktop.portal.Desktop` en el
   bus de sesión antes de abrir; si no está, modal de error. Requiere invocar
   `dbus-send`/`busctl` o sumar `zbus` (demasiado para este alcance).
3. Usar un fork con `try_save_file` (`deka-rfd`), que no se quiere como dependencia.

Si no hay preferencia, implementar la opción 1 y dejarlo anotado en «Límites
conocidos».

## 14. Verificación

- `cargo build` (compila con las features nuevas de zip/rfd).
- `cargo test` completo: los 82 existentes deben seguir pasando; ajustar solo los
  que asumen la barra de error.
- Prueba manual con sandbox:

```bash
NOTETAKE_DIR=/tmp/notetake-dev cargo run
```

  - Click derecho en una nota → ver las dos opciones.
  - 3 puntos → mismas opciones.
  - Click derecho en el editor → mismas opciones.
  - Compartir: diálogo abre en `$HOME`, nombre `titulo-AAAA-MM-DD.zip`; elegir ruta;
    se abre la carpeta contenedora; `unzip -l` muestra `<título>/note.md`.
  - Nota con subcarpeta y archivo oculto: aparecen en el zip.
  - Editar sin guardar y compartir: el zip tiene el texto viejo.
  - Cancelar: no pasa nada.
  - Abrir carpeta: se abre `<data>/<cuaderno>/<nota>/`.
  - Borrar la carpeta por fuera y usar las opciones: modal de error.

No se agregan tests nuevos (decisión de la entrevista).

## 15. Fuera de alcance

- Compartir un cuaderno completo o varias notas.
- Elegir formato (tar.gz) o nivel de compresión desde la UI.
- Adjuntos o cifrado del zip.
- Subir a la nube, mail o portapapeles.
- Atajos de teclado nuevos.
- Recordar la última carpeta usada en `app.ron`.
- Seleccionar `note.md` en el gestor (D-Bus FileManager1).
- Soporte macOS/Windows para abrir carpetas.
- Barra de progreso o compresión en background.
