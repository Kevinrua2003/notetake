# notetake

App de notas de escritorio, personal y minimalista. Rust + egui/eframe.

Una nota = una carpeta con un `note.md` adentro, dentro de un cuaderno. El título
es el nombre de la carpeta y el cuaderno agrupa notas en un solo nivel. Búsqueda
en vivo, tabs y guardado manual. Nada más.

## Uso

```bash
cargo run --release
```

Ventana inicial 1000x700. Al arrancar abre las mismas tabs de la sesión anterior
y el último cuaderno elegido.

La barra de título y los botones de ventana los dibuja la app: arrastrá la barra
para mover la ventana, doble clic para maximizar y arrastrá un borde para
redimensionar. La hamburguesa de la izquierda abre los ajustes: tema
(claro/oscuro/sistema), orden de la lista (alfabético/reciente) y acceso a la
carpeta de datos y a la papelera.

El sidebar tiene dos vistas. La de notas muestra arriba el cuaderno actual y una
flecha para volver a la lista de cuadernos. La de cuadernos lista todos con su
cantidad de notas y un menú de 3 puntos para renombrar o eliminar. El buscador y
`Ctrl+F` filtran la vista visible (cuadernos o notas), y el `+` crea una nota o un
cuaderno según la vista. Al arrancar abre las notas del último cuaderno usado.

Elegir un cuaderno solo filtra el sidebar: la nota abierta sigue en su tab aunque
sea de otro cuaderno. Si todavía no hay cuadernos, la app muestra un estado vacío
con «Crear cuaderno».

Eliminar un cuaderno mueve su carpeta completa a `_trash/` y el modal avisa que se
eliminan todas sus notas. Borrar una nota también pide confirmación; si tiene
cambios sin guardar, ofrece «Cancelar / Guardar y mover / Descartar y mover».

La interfaz usa Inter (incrustada, sin dependencias del sistema) y la paleta Ocean
Depths (navy, teal, seafoam y cream) con un único acento teal. El cuerpo se escribe
en una columna de 700 px centrada,
las filas de la lista muestran título y primera línea, y el punto teal junto al
nombre indica cambios sin guardar. La nota abierta se marca con una regla teal
en el margen izquierdo; en el modal, «Guardar» es la acción primaria.

Los controles usan esquinas de 8 px y las superficies flotantes (menús, modales y
la píldora de formato) de 12 px, con una sombra suave solo en esas capas. El
buscador lleva lupa, las filas ícono de carpeta o nota y cada modal un ícono en
el título más una «×» para cerrar. Los íconos
son trazos de 1.5 px dibujados en código, sin fuente ni dependencia extra.

Hover, selección, entradas de menús y modales y los cambios de vista y de tema se
animan en 100–140 ms. La app respeta «reducir movimiento» de GNOME: lee
`enable-animations` con `gsettings` al arrancar y, si está apagado, todo cambia de
inmediato. No se sondea en vivo: cambiar la preferencia requiere reiniciar.

| Atajo | Acción |
|---|---|
| `Ctrl+N` | Nueva nota en el cuaderno elegido y renombre inline de la fila |
| `Ctrl+S` | Guardar el cuerpo de la nota abierta |
| `Ctrl+F` | Foco al buscador del cuaderno elegido |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copiar, cortar y pegar texto |
| `Ctrl+B` / `Ctrl+I` | Negrita y cursiva sobre la selección o el cursor |
| `Esc` | Cancela el renombre inline; si no hay, limpia la búsqueda; si no, vuelve al editor |
| `Ctrl+W` | Cerrar el tab actual |
| `Ctrl+Shift+P` | Alterna la vista previa de markdown |
| `Ctrl+Shift+D` | Alterna la vista dividida (editor y preview) |
| `Ctrl+rueda` | Acerca o aleja el texto del editor (70–200 %) |

Click en una nota de la lista la abre en un tab. El lápiz de la fila renombra
inline (`Enter` confirma, `Esc` cancela, perder foco confirma) y el renombre se
aplica en disco al instante. El `×` de la fila aparece al pasar el mouse y pide
confirmación antes de mandar la nota a `_trash/`.

Click derecho abre un menú contextual: en el editor, Cortar / Copiar / Pegar /
Seleccionar todo, más Compartir como .zip… y Abrir carpeta de la nota; en una fila
de la lista, Abrir / Renombrar / Mover a cuaderno / Compartir como .zip… / Abrir
carpeta de la nota / Mover a papelera. Las mismas acciones están en el menú de 3
puntos de la fila.

«Compartir como .zip…» pide dónde guardar (arranca en el home) y arma un zip con
una carpeta nombrada como el título de la nota y todo su contenido adentro, de
forma recursiva, incluidos ocultos y `note.md.tmp`. Se comprime el estado en disco:
los cambios sin guardar no viajan. Después abre la carpeta donde quedó el zip.
«Abrir carpeta de la nota» abre `<cuaderno>/<nota>/` en el gestor de archivos.

Un grupo de íconos flotantes arriba a la derecha del editor cambia cómo se ve la
nota. El de columnas abre la **vista dividida** (editor a la izquierda, markdown
renderizado a la derecha; el divisor se arrastra entre 35 % y 65 %). El del ojo
abre la **vista previa** completa, con la columna de lectura de 700 px centrada y
el sidebar y los tabs a la vista. Volver a tocar el modo activo devuelve al
editor, igual que `Esc`. El modo y el ancho del divisor se recuerdan al reiniciar.

Los botones `−` y `+` agrandan o achican el texto del editor entre 70 % y 200 %
en pasos de 10 %, igual que `Ctrl+rueda` sobre el panel de escritura. El nivel de
zoom también se recuerda al reiniciar.

Arriba a la izquierda del panel de escritura flota una píldora de formato con
íconos que insertan markdown sin conocer la sintaxis: encabezados H1–H6 en un
desplegable, negrita, cursiva, tachado, código en línea y en bloque, cita,
listas (viñetas, numerada y de tareas), enlace, imagen, tabla y separador
horizontal. Actúa sobre la selección; sin selección, sobre la línea o el cursor.
Los prefijos reemplazan los que ya existan y las marcas inline alternan: aplicar
negrita dos veces la quita, igual que repetir el tipo de lista. La selección se
mantiene, el foco vuelve al editor y cada acción se deshace con `Ctrl+Z` y deja
la nota sucia hasta `Ctrl+S`.

El botón de imagen pide un archivo, lo copia a `assets/` dentro de la carpeta de
la nota (con sufijo `-2`, `-3` ante colisión) y escribe
`![nombre](assets/archivo.png)`. El de enlace envuelve el texto seleccionado y
deja la URL seleccionada para escribir encima. La barra solo aparece en el
editor: en vista dividida queda sobre el panel izquierdo y en vista previa no
existe.

El preview renderiza CommonMark + GFM (títulos, listas, tablas, tachado, citas,
código con resaltado y listas de tareas). Los checkboxes de tareas se pueden
tildar desde el preview: reescriben `note.md` y marcan la nota como sucia. Respeta
los saltos de línea simples, resuelve imágenes relativas a la carpeta de la nota y
abre los links en el navegador. Muestra el buffer en vivo, incluidos los cambios
sin guardar.

Si hay cambios sin guardar, al cerrar el tab (o la ventana) aparece un modal
Guardar / Descartar / Cancelar.

## Dónde se guardan las notas

En este orden:

1. `$NOTETAKE_DIR`
2. `$XDG_DATA_HOME/notetake`
3. `$HOME/.local/share/notetake`

```
<data>/general/
          .notebook       # marcador de cuaderno vacío
          comprar-cafe/
                    note.md     # solo el cuerpo, texto plano
<data>/_trash/        # notas y cuadernos borrados, recuperables a mano
```

- Cada nota vive dentro de un cuaderno; las notas sueltas en la raíz no se leen.
- Un cuaderno es una carpeta directa con `.notebook` o con al menos una nota.
- El título es el nombre de la carpeta: `Mi Nota` se guarda como `mi-nota`.
  La unicidad es por cuaderno.
- `note.md` guarda solo el cuerpo; no hay frontmatter ni título duplicado.
- Carpetas sin `note.md`, cuadernos vacíos sin marcador y nombres que empiezan con
  `_` o `.` se ignoran.
- Borrar una nota mueve su carpeta a `_trash/<nota>`. Borrar un cuaderno mueve la
  carpeta completa a `_trash/<cuaderno>/`. Mover la carpeta de vuelta la recupera.
- Los cuadernos no se anidan. Para migrar notas viejas, creá un cuaderno y mové
  las carpetas de notas adentro a mano; la app no migra la raíz.

Para usar una carpeta sincronizada (Dropbox, Nextcloud, etc.):

```bash
NOTETAKE_DIR=~/Nextcloud/notas cargo run --release
```

## Qué no hace

Recordatorios, notificaciones, adjuntos gestionados por la app, tags, cuadernos
anidados, edición WYSIWYG, sincronización propia, cifrado. El layout de
carpeta-por-nota deja lugar para adjuntos más adelante.

## Desarrollo

```bash
cargo test            # 128: 17 storage + 20 workspace + 6 cierre + 4 widgets + 44 UI + 4 actualizaciones + 1 contraste + 32 formato
cargo run             # datos reales
NOTETAKE_DIR=/tmp/notetake-dev cargo run   # sandbox
```

- `src/style.rs` — identidad visual: fuente Inter, escala, paleta Ocean Depths
  claro/oscuro, acento y métricas (ancho de lectura, sidebar, barra de título).
- `src/store.rs` — acceso a disco sin dependencias: descubrir cuadernos y notas,
  leer, guardar atómico (`note.md.tmp` + `rename`), renombrar, mover entre
  cuadernos, mover a `_trash`, títulos exactos y fold de acentos.
- `src/workspace.rs` — notas, cuadernos, tabs, foco, cambios sin guardar y renombre
  con `NoteId` estable: los índices no salen del módulo. Es dueño del disco
  (crear, guardar, renombrar, mover, papelera y reconciliación al recuperar foco).
- `src/closing.rs` — máquina del cierre: un solo estado (preguntando, cerrando o
  relanzando) en vez de tres banderas sueltas.
- `src/ui.rs` — widgets dibujados a mano: íconos, botón de acento, título con el
  punto de «sin guardar» y recorte del snippet de la fila.
- `src/app.rs` — UI egui y estado de vista: barra de título propia, ajustes
  (tema, orden y carpetas), vistas de cuadernos y notas, búsqueda, menús
  contextuales, modos editor/dividido/preview y modales (incluidas las
  confirmaciones de borrado).
- `src/format.rs` — transformaciones de markdown de la barra de formato:
  encabezados, marcas inline, citas, listas, código, tabla, enlace y separador.
  Funciones puras sobre el cuerpo y la selección, con tests propios.
- `src/preview.rs` — markdown: saltos simples, imágenes locales, render con
  `egui_commonmark`, checkboxes de tareas y sincronización de scroll.
- `src/share.rs` — compartir: zip recursivo de la carpeta de la nota y diálogo de
  guardado con rfd (portal XDG).
- `src/update.rs` — chequeo e instalación desde GitHub Releases (solo Linux).
- `src/main.rs` — arranque, resolución del data dir, ventana e icono.
- `CONTEXT.md` — vocabulario del dominio; las decisiones están en `docs/adr/`.
- `assets/icon.png` — icono de la app (512 px, esquinas redondeadas).
- `assets/notetake.desktop` — entrada de escritorio para el icono del dock.
- `assets/InterVariable.ttf` — fuente incrustada; licencia OFL en
  `assets/Inter-OFL.txt`.

Los tests de UI usan `egui_kittest`: corren la UI real sin compositor y uno de
ellos renderiza snapshots con wgpu.

### Icono en el dock (Linux/Wayland)

`with_icon` cubre X11 y Windows. En Wayland el compositor ignora el icono de
ventana y busca `notetake.desktop` por el `app_id` (`notetake`).

GNOME descarta las entradas cuyo `Exec` no exista en `PATH`, y ahí vuelve al
icono genérico: con solo `cargo run` el binario no está instalado. Instalalo una
vez:

```bash
cargo install --path . --root ~/.local
mkdir -p ~/.local/share/icons/hicolor/512x512/apps
cp assets/icon.png ~/.local/share/icons/hicolor/512x512/apps/notetake.png
cp assets/notetake.desktop ~/.local/share/applications/
gtk-update-icon-cache -f -t ~/.local/share/icons/hicolor
update-desktop-database ~/.local/share/applications
```

Con eso el icono aparece también al correr `cargo run`, porque la asociación es
por `app_id` y no por el ejecutable. Si el dock sigue mostrando el genérico,
cerrar sesión una vez: GNOME cachea las entradas al iniciar.

### Versionado y releases

SemVer con una sola fuente de verdad: `version` en `Cargo.toml`. El tag es `v`
más esa misma versión.

| Cambio | Bump | Tag |
|---|---|---|
| Fix compatible | patch (`0.1.0` → `0.1.1`) | `v0.1.1` |
| Feature compatible | minor (`0.1.1` → `0.2.0`) | `v0.2.0` |
| Breaking change | major (`0.2.0` → `1.0.0`) | `v1.0.0` |

Antes de 1.0.0 un breaking change puede ir en el minor.

El release es automático: al cambiar `version` en `Cargo.toml` y pushear a
`main`, el workflow corre los tests, construye el `.deb` con cargo-deb y crea
el tag `vX.Y.Z` y el Release (con las notas que genera GitHub y el `.deb` como
asset), siempre que ese tag todavía no exista. No hace falta taggear a mano.

```bash
cargo set-version 0.3.0   # cargo-edit; o editar Cargo.toml y correr cargo build
git commit -am "chore: release v0.3.0"
git push origin main      # el workflow crea v0.3.0 y publica el Release
```

Los push a `main` con una versión ya publicada no hacen nada. Si un release
falla, se reintenta en el próximo push (el tag recién se crea cuando el build
termina bien). También se puede taggear y pushear a mano: el workflow valida
que el tag coincida con `Cargo.toml`.

El tag lo crea el workflow con `GITHUB_TOKEN`, que no dispara otros workflows;
por eso el build y la publicación viven en la misma corrida.

`.github/workflows/ci.yml` corre los tests en cada push a `main` y en PRs.

### Actualizaciones desde la app

El último ítem de los ajustes es «Buscar actualizaciones». Abre un modal que
consulta `releases/latest` en GitHub y compara el tag con `version` de
`Cargo.toml`, mostrando un spinner mientras busca. Si ya está al día, lo dice.
Si hay una release nueva, el mismo modal ofrece «Actualizar»: descarga el
`.deb`, lo aplica (spinner durante la instalación) y después ofrece «Reiniciar
ahora» (con el modal de cambios sin guardar de por medio). Mientras busca o
instala, el modal no se puede cerrar.

- Instalado como `.deb` (`/usr/bin/notetake`): `pkexec apt-get install` y el
  diálogo de contraseña del sistema.
- Instalado con `cargo install --root ~/.local`: extrae el binario del `.deb`
  con `dpkg-deb` y reemplaza `~/.local/bin/notetake`.
- Corriendo con `cargo run`: el ítem queda deshabilitado.

El chequeo es manual: nada de red al arrancar. Si una instalación falla, el
`.deb` queda en el temporal para instalarlo a mano y el error se muestra dentro
del modal, con «Reintentar».

## Licencia

MIT (ver [`LICENSE`](LICENSE)). La tipografía Inter es de la SIL Open Font
License, ver `assets/Inter-OFL.txt`.

## Límites conocidos

- Guardado solo con `Ctrl+S`: si el proceso muere, se pierde el texto sin guardar.
- Renombrar una carpeta rompe enlaces externos a esa ruta (los adjuntos internos
  seguirán funcionando, porque son relativos).
- Sin adjuntos todavía: la estructura ya los soporta, la UI no.
- Los cuadernos no se anidan. Las notas sueltas en la raíz del data dir no se
  migran solas: hay que moverlas a un cuaderno a mano.
- La barra de título es propia, así que no sigue el tema del escritorio y en
  Wayland depende de que el compositor acepte la ventana sin decoración nativa.
- Tema, orden, cuaderno elegido y sesión se guardan en el `app.ron` de eframe; si
  matás el proceso a mano justo después de cambiarlos, se pierde el cambio (la UI
  igual lo aplica en esa sesión).
- «Compartir como .zip…» depende de `xdg-desktop-portal` para el diálogo; sin
  portal el diálogo no aparece y no hay aviso (rfd no distingue cancelar de fallo).
- Los fundidos de menús y modales animan la entrada; el cierre es instantáneo
  porque el ciclo de vida lo maneja egui. El cambio de vista funde el panel
  nuevo, no dibuja dos vistas a la vez.
- «Reducir movimiento» se detecta solo por `gsettings` de GNOME al arrancar. En
  otros escritorios o instalaciones sin `gsettings` las animaciones siguen
  activas.
- El respeto de saltos simples en el preview se hace preprocesando una copia del
  markdown. Los bloques de código cercados e indentados quedan intactos, pero
  casos raros (HTML en bloque, definiciones de referencia) podrían cambiar.
- Las imágenes del preview solo se cargan desde la carpeta de la nota; las URLs
  remotas no. Los links `#ancla` internos tampoco navegan.
- El preview renderiza el documento completo por frame, sin virtualización: en
  notas muy grandes puede sentirse lento.
- Los checkboxes de tareas del preview no tienen nombre accesible para lectores
  de pantalla.
- `egui_commonmark` queda en 0.26 porque la 0.27 exige egui 0.38.
- Las actualizaciones confían en HTTPS: no se verifica checksum del `.deb`.
- Actualizar un `.deb` depende de `pkexec` y `apt-get`; un `cargo install` en
  `~/.local`, de `dpkg-deb`.
