# 0005 — Barra flotante de formato markdown

## Contexto

Escribir markdown a mano exige recordar la sintaxis de encabezados, listas,
código o enlaces. El editor ya tenía el markdown en texto plano, un preview
CommonMark + GFM y un menú contextual que sabe leer y reescribir la selección
del `TextEdit`, pero ninguna forma de insertar sintaxis sin escribirla.

El pedido original: un panel dentro del editor con botones para editar el
contenido, empezando por un desplegable de encabezados que modifique el texto
seleccionado, más otras acciones útiles.

## Decisión

Una píldora flotante arriba a la izquierda del panel de escritura, con íconos
dibujados a mano y tooltips en español. Solo existe en el modo editor; en vista
dividida queda sobre el panel izquierdo y en vista previa no se dibuja. No se
puede ocultar ni se persiste: no agrega estado a `app.ron`.

Acciones: encabezados H1–H6 (desplegable), negrita, cursiva, tachado, código en
línea y en bloque, cita, listas (viñetas, numerada y de tareas), enlace, imagen,
tabla 3×2 y separador horizontal. `Ctrl+B` y `Ctrl+I` hacen lo mismo que sus
botones. No hay atajos para el resto.

Las transformaciones viven en `src/format.rs` como funciones puras sobre el
cuerpo y la selección (`CCursorRange`, índices de caracteres), con tests
propios. `app.rs` solo captura la selección, aplica el resultado al workspace,
guarda el estado del `TextEdit` y devuelve el foco.

Reglas de edición:

- Con selección, las marcas inline envuelven todo el bloque; sin selección,
  insertan una plantilla con el cursor adentro. El código inline es la
  excepción: en selecciones multilínea aplica un span por línea.
- Los prefijos de bloque (encabezado, cita, lista) reemplazan el prefijo
  existente en lugar de duplicarlo y omiten líneas vacías.
- Las marcas inline y las listas alternan: aplicar dos veces quita el formato.
  Los encabezados no: aplicar el mismo nivel lo deja igual.
- El enlace deja la URL seleccionada; la imagen copia el archivo a `assets/`
  dentro de la nota y escribe el enlace relativo.
- Toda acción marca la nota como sucia; el guardado sigue siendo manual.

El undo de formato usa una pila propia en `App` con el cuerpo anterior y la
selección previa. Mientras la pila tiene una entrada válida, `Ctrl+Z` se consume
antes de que el `TextEdit` lo vea; si el cuerpo cambió por otra vía (tecleo o
undo nativo), la pila se descarta. No se intentó inyectar las ediciones en el
`Undoer` de egui porque el estado es privado y el throttling por tiempo no
garantiza un paso por acción.

## Consecuencias

- La franja que reserva `editor_view` arriba del texto depende de la altura
  real de la píldora, que envuelve a más filas cuando el panel es angosto (vista
  dividida). El alto ya no es el `28.0` fijo de los botones de modo.
- La selección se guarda cada frame antes del `TextEdit`; si el usuario hace
  click en la barra, se usa la selección previa y no la que egui colapsa.
- `Ctrl+Z` deshace la última acción de la barra, pero una acción después de
  teclear no se puede deshacer en orden estricto con el undo nativo. Alcanza
  para el uso normal y está documentado como límite.
- Copiar una imagen es un efecto en disco que `Ctrl+Z` no revierte; solo vuelve
  el enlace del cuerpo.
- Los íconos nuevos son trazos en `paint_icon`; no se agregó una fuente de
  íconos ni dependencias.
- `src/format.rs` queda cubierto por tests unitarios y la barra por tests de UI
  con `egui_kittest`.

## Alternativas rechazadas

- Barra fija arriba del texto: ocupa alto permanente y compite con las tabs.
- Un único botón que abra un menú con todas las acciones: menos descubrible y
  más pasos para lo más usado (negrita, encabezados, listas).
- Pegar la barra a los íconos de modo arriba a la derecha: mezcla formato con
  vista (dividido/preview) y zoom.
- Edición WYSIWYG: cambia el modelo de la app (texto plano y preview) y el
  alcance del pedido.
- Atajos `Ctrl+1…6` para encabezados: se descartó para no chocar con otros usos
  del escritorio y mantener la barra como camino principal.
- Copiar imágenes a la raíz de la nota: mezcla adjuntos con `note.md`; `assets/`
  deja lugar a futuro.
- Renumerar listas existentes al aplicar formato: complica el texto sin un caso
  claro; la numeración se recalcula solo en las líneas afectadas.
