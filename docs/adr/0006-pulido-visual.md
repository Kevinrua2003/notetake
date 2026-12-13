# 0006 — Pulido visual y movimiento

## Contexto

La app tenía una identidad estable (Inter, Ocean Depths, un solo acento teal)
pero radios desparejos (4, 6 y 8 px según el widget), sin sombras, menús y
modales sin íconos y transiciones solo en los widgets estándar de egui. El
buscador, las filas, las tabs y los estados vacíos no tenían apoyos visuales, y
el único movimiento propio era el destello del guardado.

El pedido: suavizar bordes, mejorar márgenes y espaciado, sumar íconos en los
elementos fijos y animar las transiciones.

## Decisión

### Formas y profundidad

- Dos radios: 8 px para controles (botones, tabs, filas, hover de íconos) y
  12 px para superficies elevadas (menús, popups, modales, píldora de formato).
  Viven en `style::RADIUS_CONTROL` y `style::RADIUS_SURFACE`.
- Sombras suaves solo en capas flotantes (`window_shadow` y `popup_shadow`, más
  la píldora). Filas, tabs y paneles siguen planos.
- Se permite retocar hairlines, hover/pressed y opacidades, sin cambiar la
  paleta Ocean Depths ni bajar los umbrales del test de contraste.

### Espaciado

Más aire en contenedores sin agrandar la densidad de lectura: sidebar con
margen 12, filas con padding 12 pero alto 40/44, tabs con padding 12×6, menús
con margen 10 y ancho mínimo 210, modales con margen 18, `item_spacing` 10×8 y
`button_padding` 10×5. Sidebar (280 px) y columna de lectura (700 px) quedan
intactas.

### Íconos

Todos se dibujan en `paint_icon` con trazo de 1.5 px. Se suman `Search`,
`Notebook`, `Folder`, `Note`, `Pencil`, `Warning` y `Refresh` para buscador,
filas, estados vacíos y títulos de modales. Las filas de cuaderno usan carpeta
y las de nota, documento; las tabs no llevan ícono. Los menús, el menú
contextual, el botón de tres puntos y los botones de texto de los modales
siguen sin íconos.
Los íconos que acompañan texto son decorativos; la «×» de los modales es un
botón real con tooltip y nombre accesible.

### Movimiento

- Duraciones de 100–140 ms y curva de salida suave. Hover y presión se
  interpolan por frame con `stable_dt`, guardando el valor previo por `Id`; no
  se usa el `AnimationManager` para no saltar en el primer frame.
- Menús, popups y modales funden la entrada; el cierre es instantáneo porque el
  ciclo de vida lo maneja egui.
- El cambio de vista funde el panel nuevo con `Ui::set_opacity`; no se dibuja la
  vista saliente, así que no hay doble render del preview ni doble mutación del
  cuerpo. No se animan anchos ni el divisor.
- El cambio de tema funde un overlay con el color del tema saliente, por encima
  de los paneles y debajo de modales.
- Al arrancar no se anima nada.

### Movimiento reducido

Se ejecuta una vez `gsettings get org.gnome.desktop.interface
enable-animations`; si devuelve `false`, `style.animation_time` queda en 0 y los
helpers devuelven el estado final. Si `gsettings` falta o falla, las animaciones
siguen activas. No hay ajuste en `app.ron` ni sondeo en vivo.

### Verificación

La suite existente sigue siendo la red: no se agregan snapshots porque la
decisión fue revisar a ojo. En tests, `system_reduced_motion` devuelve `true`
para que `egui_kittest` no tenga que esperar frames de animación.

## Consecuencias

- El primer frame de un menú o modal abierto puede verse con opacidad 0 y
  aparecer al frame siguiente; es el costo de animar sin un contenedor propio.
- El crossfade es un fundido de entrada, no un cruce entre dos vistas vivas.
- La detección de movimiento reducido es específica de GNOME; en KDE o
  instalaciones sin `gsettings` las animaciones quedan activas.
- Los íconos de fila y tab recortan unos 24 px de ancho útil; el truncado sigue
  funcionando y la tab puede scrollear.
- `style::install` ahora recibe el flag de movimiento reducido; cualquier
  llamador nuevo debe pasarlo.

## Alternativas rechazadas

- Set SVG o fuente de íconos: suma dependencia y cambia el pipeline de dibujo.
- Sombras en filas, tabs y botones: ensucia la lectura y compite con la regla
  teal de selección.
- Animar anchos, divisor o reflow: más caro y con riesgo de doble render.
- Interpolar colores del tema widget por widget: el overlay logra el mismo
  efecto con una sola capa.
- Ajuste manual de animaciones en Ajustes: la preferencia del sistema alcanza y
  evita otro estado persistido.
- Leer `gsettings` en cada frame o suscribirse a D-Bus: complejidad sin
  beneficio para un cambio que se hace una vez por sesión.
