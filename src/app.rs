use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;

use crate::closing::{Action, Closing, Intent};
use crate::format::{self, Heading, InlineMark, ListKind};
use crate::preview;
use crate::share;
use crate::store;
use crate::style;
use crate::ui::{
    Icon, accent_button, empty_icon, hover_amount, icon_button, mode_button, nav_button,
    paint_icon, snippet, snippet_markdown, title_job,
};
use crate::update::{self, InstallKind};
use crate::workspace::{NoteId, Order, Workspace};

/// Clave usada en el storage de eframe.
const STORAGE_KEY: &str = "notetake";

/// Límites del divisor de la vista dividida.
const SPLIT_MIN: f32 = 0.35;
const SPLIT_MAX: f32 = 0.65;

/// Límites y paso del zoom del editor, en tanto por uno.
const ZOOM_MIN: f32 = 0.7;
const ZOOM_MAX: f32 = 2.0;
const ZOOM_STEP: f32 = 0.1;

/// Medidas de la píldora de formato.
const FORMAT_BUTTON: f32 = 26.0;
const FORMAT_GAP: f32 = 4.0;
const FORMAT_BUTTONS: usize = 14;
const FORMAT_MARGIN_X: f32 = 20.0;
const FORMAT_MARGIN_Y: f32 = 8.0;
/// Espacio reservado a la derecha para `mode_buttons`.
const MODE_BUTTONS_WIDTH: f32 = 156.0;

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Persisted {
    #[serde(default)]
    tabs: Vec<String>,
    #[serde(default)]
    active: Option<String>,
    #[serde(default)]
    notebook: Option<String>,
    #[serde(default)]
    theme: Theme,
    #[serde(default)]
    order: Order,
    #[serde(default)]
    view_mode: ViewMode,
    #[serde(default = "half_split")]
    split_fraction: f32,
    #[serde(default = "full_zoom")]
    editor_zoom: f32,
}

fn half_split() -> f32 {
    0.5
}

fn full_zoom() -> f32 {
    1.0
}

/// Tema de la app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// Qué ve el panel central.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum ViewMode {
    #[default]
    Editor,
    Split,
    Preview,
}

impl Theme {
    const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    fn label(self) -> &'static str {
        match self {
            Self::System => "Sistema",
            Self::Light => "Claro",
            Self::Dark => "Oscuro",
        }
    }

    fn preference(self) -> egui::ThemePreference {
        match self {
            Self::System => egui::ThemePreference::System,
            Self::Light => egui::ThemePreference::Light,
            Self::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// Acción de la barra de formato, antes de tocar el cuerpo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormatAction {
    Heading(Heading),
    Bold,
    Italic,
    Strikethrough,
    InlineCode,
    Quote,
    Bullet,
    Numbered,
    Task,
    CodeBlock,
    Table,
    Rule,
    Link,
    Image,
}

/// Última acción de formato, para deshacerla con `Ctrl+Z`.
struct FormatUndo {
    id: NoteId,
    before: String,
    after: String,
    selection_before: Option<egui::text_selection::CCursorRange>,
}

/// Id estable del `TextEdit` del cuerpo.
fn editor_id() -> egui::Id {
    egui::Id::unique("cuerpo-editor")
}

/// Curva de salida suave para los fundidos.
fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t)
}

/// Progreso 0..1 de un elemento que se abre con fundido.
///
/// La primera vez que se ve abierto arranca en 0; con `duration <= 0` (movimiento
/// reducido) devuelve 1 de inmediato.
fn fade_in(ctx: &egui::Context, id: egui::Id, open: bool, duration: f32) -> f32 {
    if duration <= 0.0 {
        return 1.0;
    }
    let open_key = id.with("fade-abierto");
    let start_key = id.with("fade-inicio");
    let now = ctx.input(|input| input.time);
    let was_open = ctx
        .data(|data| data.get_temp::<bool>(open_key))
        .unwrap_or(false);

    if !open {
        if was_open {
            ctx.data_mut(|data| data.insert_temp(open_key, false));
        }
        return 1.0;
    }
    if !was_open {
        ctx.data_mut(|data| {
            data.insert_temp(open_key, true);
            data.insert_temp(start_key, now);
        });
        ctx.request_repaint();
        return 0.0;
    }

    let start = ctx
        .data(|data| data.get_temp::<f64>(start_key))
        .unwrap_or(now);
    let progress = ease_out(((now - start) / duration as f64) as f32);
    if progress < 1.0 {
        ctx.request_repaint();
    }
    progress
}

/// «Reducir movimiento» del sistema, leído una sola vez.
fn system_reduced_motion() -> bool {
    if cfg!(test) {
        // Los tests no dependen de gsettings ni de esperar frames de animación.
        return true;
    }
    static CACHE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| {
        std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "enable-animations"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "false")
            .unwrap_or(false)
    })
}

/// Clave donde se guarda la última selección del editor.
fn format_selection_key() -> egui::Id {
    editor_id().with("seleccion-formato")
}

/// Ancho disponible para la píldora, sin pisar los botones de modo.
fn format_width(panel_width: f32) -> f32 {
    (panel_width - FORMAT_MARGIN_X - MODE_BUTTONS_WIDTH).max(FORMAT_BUTTON)
}

fn format_per_row(width: f32) -> usize {
    let inner = (width - 12.0).max(FORMAT_BUTTON);
    (((inner + FORMAT_GAP) / (FORMAT_BUTTON + FORMAT_GAP)).floor() as usize).max(1)
}

/// Alto real de la píldora según cuántas filas ocupe.
fn format_bar_height(width: f32) -> f32 {
    let rows = FORMAT_BUTTONS.div_ceil(format_per_row(width));
    rows as f32 * FORMAT_BUTTON + (rows.saturating_sub(1)) as f32 * FORMAT_GAP + 8.0
}

#[derive(Clone, Copy)]
enum Choice {
    Save,
    Discard,
    Cancel,
}

/// Eliminación pendiente de confirmación.
#[derive(Clone)]
enum Confirm {
    Note(NoteId),
    Notebook(String),
}

#[derive(Clone, Copy)]
enum ConfirmAction {
    Cancel,
    TrashNote,
    SaveAndTrashNote,
    TrashNotebook,
}

/// Error mostrado en el modal genérico.
#[derive(Clone)]
struct ErrorDialog {
    heading: String,
    detail: String,
}

/// Alta o renombre de cuaderno pendiente de nombre.
#[derive(Clone)]
enum Prompt {
    CreateNotebook,
    RenameNotebook(String),
}

/// Qué lista muestra el sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SidebarView {
    #[default]
    Notes,
    Notebooks,
}

/// Chequeo de actualizaciones. El trabajo de red corre en un thread aparte y
/// deja el resultado en el canal.
enum UpdateState {
    Idle,
    Checking(Receiver<Result<Option<update::Release>, String>>),
    UpToDate,
    Available(update::Release),
    Installing(Receiver<Result<String, String>>),
    Installed(String),
    Failed(String),
}

/// Lo que el modal necesita mostrar, sin arrastrar los canales.
#[derive(Clone)]
enum UpdateView {
    Idle,
    Checking,
    UpToDate,
    Available(String),
    Installing,
    Installed(String),
    Failed(String),
}

impl UpdateState {
    fn view(&self) -> UpdateView {
        match self {
            Self::Idle => UpdateView::Idle,
            Self::Checking(_) => UpdateView::Checking,
            Self::UpToDate => UpdateView::UpToDate,
            Self::Available(release) => UpdateView::Available(release.tag.clone()),
            Self::Installing(_) => UpdateView::Installing,
            Self::Installed(tag) => UpdateView::Installed(tag.clone()),
            Self::Failed(err) => UpdateView::Failed(err.clone()),
        }
    }
}

#[derive(Clone, Copy)]
enum UpdateAction {
    Check,
    Install,
    Restart,
}

pub struct App {
    workspace: Workspace,
    search: String,
    /// Cuaderno visible en el sidebar; independiente de la nota abierta.
    notebook: Option<String>,
    /// Lista de cuadernos o notas del cuaderno elegido.
    sidebar: SidebarView,
    error: Option<ErrorDialog>,
    hovered_row: Option<NoteId>,
    hovered_tab: Option<NoteId>,
    focus_search: bool,
    /// Texto del renombre inline; el id en edición vive en el workspace.
    rename_text: String,
    rename_focus: bool,
    /// Eliminación esperando confirmación.
    confirm: Option<Confirm>,
    /// Cuaderno esperando nombre.
    prompt: Option<Prompt>,
    prompt_text: String,
    prompt_focus: bool,
    prompt_error: Option<String>,
    theme: Theme,
    order: Order,
    mode: ViewMode,
    split_fraction: f32,
    editor_zoom: f32,
    /// Resto de rueda acumulado para el zoom por pasos.
    zoom_wheel: f32,
    /// Acciones de formato deshacibles, de la más vieja a la más nueva.
    format_undo: Vec<FormatUndo>,
    /// El próximo frame devuelve el foco al editor.
    focus_editor: bool,
    /// El escritorio pide reducir el movimiento.
    reduced_motion: bool,
    /// Inicio del fundido al cambiar de vista.
    view_fade: Option<std::time::Instant>,
    /// Inicio del fundido de tema, con el color del tema saliente.
    theme_fade: Option<(egui::Color32, std::time::Instant)>,
    /// Inicio del fundido del modal abierto.
    modal_fade: Option<std::time::Instant>,
    /// Había un modal abierto en el frame anterior.
    modal_was_open: bool,
    preview: preview::State,
    last_editor_scroll: preview::Metrics,
    last_preview_scroll: preview::Metrics,
    pending_editor_scroll: Option<f32>,
    /// Último tema aplicado al contexto, para no tocar las opciones cada frame.
    applied_theme: Option<Theme>,
    /// Momento del último guardado, para el destello del tab.
    saved_flash: Option<std::time::Instant>,
    maximized: bool,
    closing: Closing,
    was_focused: bool,
    update: UpdateState,
    /// El modal de actualizaciones está abierto.
    update_modal: bool,
    /// Detectado una vez: `cargo run` no se puede reemplazar solo.
    install_kind: InstallKind,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, data_dir: PathBuf) -> Self {
        let mut app = Self::load(data_dir);

        if let Some(storage) = cc.storage
            && let Some(persisted) = eframe::get_value::<Persisted>(storage, STORAGE_KEY)
        {
            app.restore(persisted);
        }

        // El estilo debe estar listo antes del primer frame: el Ui raíz se crea
        // con el estilo vigente y una nota restaurada ya pide el estilo "editor".
        egui_extras::install_image_loaders(&cc.egui_ctx);
        style::install(&cc.egui_ctx, app.reduced_motion);
        cc.egui_ctx.set_theme(app.theme.preference());
        app.applied_theme = Some(app.theme);

        app
    }

    fn load(data_dir: PathBuf) -> Self {
        let workspace = Workspace::load(data_dir);
        let notebook = workspace.notebooks().first().cloned();
        Self {
            workspace,
            notebook,
            sidebar: SidebarView::default(),
            search: String::new(),
            error: None,
            hovered_row: None,
            hovered_tab: None,
            focus_search: false,
            rename_text: String::new(),
            rename_focus: false,
            confirm: None,
            prompt: None,
            prompt_text: String::new(),
            prompt_focus: false,
            prompt_error: None,
            theme: Theme::default(),
            order: Order::default(),
            mode: ViewMode::default(),
            split_fraction: 0.5,
            editor_zoom: full_zoom(),
            zoom_wheel: 0.0,
            format_undo: Vec::new(),
            focus_editor: false,
            reduced_motion: system_reduced_motion(),
            view_fade: None,
            theme_fade: None,
            modal_fade: None,
            modal_was_open: false,
            preview: preview::State::default(),
            last_editor_scroll: preview::Metrics::default(),
            last_preview_scroll: preview::Metrics::default(),
            pending_editor_scroll: None,
            applied_theme: None,
            saved_flash: None,
            maximized: false,
            closing: Closing::Idle,
            was_focused: true,
            update: UpdateState::Idle,
            update_modal: false,
            install_kind: update::install_kind(),
        }
    }

    fn restore(&mut self, persisted: Persisted) {
        self.theme = persisted.theme;
        self.order = persisted.order;
        self.mode = persisted.view_mode;
        self.split_fraction = persisted.split_fraction.clamp(SPLIT_MIN, SPLIT_MAX);
        self.set_editor_zoom(persisted.editor_zoom);
        self.notebook = persisted
            .notebook
            .filter(|name| self.workspace.notebooks().contains(name))
            .or_else(|| self.workspace.notebooks().first().cloned());
        self.workspace.restore(persisted.tabs, persisted.active);
    }

    /// Si el cuaderno elegido desapareció del disco, cae al primero.
    fn sync_notebook(&mut self) {
        if self
            .notebook
            .as_ref()
            .is_none_or(|name| !self.workspace.notebooks().contains(name))
        {
            self.notebook = self.workspace.notebooks().first().cloned();
        }
    }

    fn request_close_tab(&mut self, id: NoteId) {
        if self.workspace.is_dirty(id) {
            self.closing.ask(id, Intent::Tab);
        } else {
            self.workspace.close(id);
        }
    }

    fn new_note(&mut self) {
        self.commit_rename();
        let Some(notebook) = self.notebook.clone() else {
            self.fail(
                "No se pudo crear la nota",
                "Creá un cuaderno antes de crear una nota.",
            );
            return;
        };
        match self.workspace.create(&notebook) {
            Ok(id) => {
                self.workspace.open(id);
                self.sidebar = SidebarView::Notes;
                self.start_rename(id);
                self.error = None;
            }
            Err(err) => self.fail("No se pudo crear la nota", err.to_string()),
        }
    }

    fn start_rename(&mut self, id: NoteId) {
        self.workspace.start_rename(id);
        if let Some(note) = self.workspace.note(id) {
            self.rename_text = note.title.clone();
        }
        self.rename_focus = true;
    }

    /// Confirma el renombre inline. Vacío o sin cambios no hace nada.
    fn commit_rename(&mut self) {
        let title = std::mem::take(&mut self.rename_text).trim().to_owned();
        match self.workspace.commit_rename(&title) {
            Ok(()) => self.error = None,
            Err(err) => self.fail("No se pudo renombrar", err.to_string()),
        }
    }

    fn request_close_window(&mut self, ctx: &egui::Context) {
        match self.workspace.dirty_tab() {
            Some(id) => self.closing.ask(id, Intent::Window),
            None => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn toggle_maximized(&mut self, ctx: &egui::Context) {
        self.maximized = !self.maximized;
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(self.maximized));
    }

    fn save_note(&mut self, id: NoteId) -> Result<(), String> {
        self.workspace.save(id).map_err(|err| err.to_string())?;
        self.saved_flash = Some(std::time::Instant::now());
        Ok(())
    }

    fn save_current(&mut self, id: NoteId) {
        if !self.workspace.is_dirty(id) {
            return;
        }
        match self.save_note(id) {
            Ok(()) => self.error = None,
            Err(err) => self.fail("No se pudo guardar", err.to_string()),
        }
    }

    /// Modal genérico de errores. Reemplaza la vieja línea roja bajo las tabs.
    fn fail(&mut self, heading: impl Into<String>, detail: impl Into<String>) {
        self.error = Some(ErrorDialog {
            heading: heading.into(),
            detail: detail.into(),
        });
    }

    fn trash_note(&mut self, id: NoteId) -> bool {
        match self.workspace.trash(id) {
            Ok(()) => true,
            Err(err) => {
                self.fail("No se pudo mover a la papelera", err.to_string());
                false
            }
        }
    }

    fn request_delete_note(&mut self, id: NoteId) {
        self.error = None;
        self.confirm = Some(Confirm::Note(id));
    }

    fn request_delete_notebook(&mut self, notebook: String) {
        self.error = None;
        self.confirm = Some(Confirm::Notebook(notebook));
    }

    fn request_create_notebook(&mut self) {
        self.prompt = Some(Prompt::CreateNotebook);
        self.prompt_text.clear();
        self.prompt_focus = true;
        self.prompt_error = None;
    }

    fn request_rename_notebook(&mut self, notebook: String) {
        self.prompt_text = notebook.clone();
        self.prompt = Some(Prompt::RenameNotebook(notebook));
        self.prompt_focus = true;
        self.prompt_error = None;
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.closing.is_asking() {
            return;
        }

        let mut new_note = false;
        let mut save = false;
        let mut focus_search = false;
        let mut close_tab = false;
        let mut clear_search = false;
        let mut exit_preview = false;
        let mut toggle_preview = false;
        let mut toggle_split = false;
        let mut format_action = None;
        let mut undo_format = false;
        let has_note = self.workspace.active().is_some();
        let no_modal = self.confirm.is_none()
            && self.prompt.is_none()
            && !self.update_modal
            && self.error.is_none();
        let editor_focused = ctx.memory(|memory| memory.focused()) == Some(editor_id());

        ctx.input_mut(|input| {
            let mode_keys = egui::Modifiers {
                command: true,
                shift: true,
                ..Default::default()
            };
            let format_ok = has_note
                && self.mode != ViewMode::Preview
                && no_modal
                && self.workspace.editing().is_none()
                && editor_focused;
            if format_ok {
                if !self.format_undo.is_empty()
                    && input.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)
                {
                    undo_format = true;
                }
                if !undo_format {
                    if input.consume_key(egui::Modifiers::COMMAND, egui::Key::B) {
                        format_action = Some(FormatAction::Bold);
                    } else if input.consume_key(egui::Modifiers::COMMAND, egui::Key::I) {
                        format_action = Some(FormatAction::Italic);
                    }
                }
            }
            new_note = input.consume_key(egui::Modifiers::COMMAND, egui::Key::N);
            save = input.consume_key(egui::Modifiers::COMMAND, egui::Key::S);
            focus_search = input.consume_key(egui::Modifiers::COMMAND, egui::Key::F);
            close_tab = input.consume_key(egui::Modifiers::COMMAND, egui::Key::W);
            toggle_preview = input.consume_key(mode_keys, egui::Key::P);
            toggle_split = input.consume_key(mode_keys, egui::Key::D);
            // Con búsqueda vacía el Esc queda para que egui cierre menús y popups.
            clear_search = (self.workspace.editing().is_some() || !self.search.is_empty())
                && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            exit_preview = self.mode != ViewMode::Editor
                && no_modal
                && !clear_search
                && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
        });

        if undo_format {
            self.undo_format(ctx);
        }
        if let (Some(action), Some(id)) = (format_action, self.workspace.active()) {
            self.apply_format_action(ctx, id, action);
        }
        if new_note {
            self.new_note();
        }
        if save && let Some(id) = self.workspace.active() {
            self.save_current(id);
        }
        if focus_search {
            self.focus_search = true;
        }
        if clear_search {
            if self.workspace.editing().is_some() {
                // Esc cancela la edición inline antes que la búsqueda.
                self.workspace.cancel_rename();
                self.rename_text.clear();
            } else {
                self.search.clear();
            }
        }
        if close_tab && let Some(id) = self.workspace.active() {
            self.request_close_tab(id);
        }
        if has_note {
            if toggle_preview {
                let next = if self.mode == ViewMode::Preview {
                    ViewMode::Editor
                } else {
                    ViewMode::Preview
                };
                self.change_mode(next);
            }
            if toggle_split {
                let next = if self.mode == ViewMode::Split {
                    ViewMode::Editor
                } else {
                    ViewMode::Split
                };
                self.change_mode(next);
            }
        }
        if exit_preview {
            self.change_mode(ViewMode::Editor);
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        if self.closing.is_asking() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        if let Some(id) = self.workspace.dirty_tab() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing.ask(id, Intent::Window);
        }
        // Sin tabs sucios: no se cancela, eframe cierra la ventana.
    }

    fn rescan_on_focus(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|input| input.viewport().focused).unwrap_or(false);
        if focused && !self.was_focused {
            self.workspace.reconcile();
            self.sync_notebook();
        }
        self.was_focused = focused;
    }

    /// Después del modal: cierra el tab o sigue con la próxima nota sucia.
    fn advance(&mut self, id: NoteId, intent: Intent) {
        match intent {
            Intent::Tab => self.workspace.close(id),
            Intent::Window | Intent::Restart => match self.workspace.dirty_tab() {
                Some(next) => self.closing.ask(next, intent),
                None if intent == Intent::Restart => self.closing.finish(Action::Relaunch),
                None => self.closing.finish(Action::CloseWindow),
            },
        }
    }

    /// Toma la respuesta del modal y sigue el cierre.
    fn advance_resolved(&mut self) {
        if let Some((id, intent)) = self.closing.resolved() {
            self.advance(id, intent);
        }
    }

    /// Líneas de 1 px bajo la barra de título y a la derecha del sidebar.
    fn paint_hairlines(&self, ui: &egui::Ui) {
        let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
        let rect = ui.max_rect();
        let top = rect.top() + style::TITLE_HEIGHT;
        ui.painter().hline(rect.x_range(), top, stroke);
        ui.painter().vline(
            rect.left() + style::SIDEBAR_WIDTH,
            egui::Rangef::new(top, rect.bottom()),
            stroke,
        );
    }

    fn title_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("barra-titulo")
            .exact_size(style::TITLE_HEIGHT)
            .frame(
                egui::Frame::NONE
                    .fill(ui.visuals().faint_bg_color)
                    .inner_margin(egui::Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| {
                let bar = ui.max_rect();
                // El fondo arrastra la ventana; los botones se dibujan encima.
                let drag = ui.interact(
                    bar,
                    egui::Id::unique("arrastre-ventana"),
                    egui::Sense::click_and_drag(),
                );

                ui.horizontal_centered(|ui| {
                    ui.add_space(style::SPACE_XS);
                    self.settings_button(ui);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if icon_button(ui, Icon::Close, 30.0, "Cerrar", true).clicked() {
                            self.request_close_window(ui.ctx());
                        }
                        let (icon, tip) = if self.maximized {
                            (Icon::Restore, "Restaurar")
                        } else {
                            (Icon::Maximize, "Maximizar")
                        };
                        if icon_button(ui, icon, 30.0, tip, false).clicked() {
                            self.toggle_maximized(ui.ctx());
                        }
                        if icon_button(ui, Icon::Minimize, 30.0, "Minimizar", false).clicked() {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        ui.add_space(style::SPACE_XS);
                    });
                });

                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    self.toggle_maximized(ui.ctx());
                }
            });
    }

    fn settings_button(&mut self, ui: &mut egui::Ui) {
        let response = icon_button(ui, Icon::Menu, 30.0, "Ajustes", false);
        if egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response)) {
            ui.painter().rect_filled(
                response.rect,
                4.0,
                ui.visuals().widgets.hovered.weak_bg_fill,
            );
            paint_icon(
                ui.painter(),
                Icon::Menu,
                response.rect,
                ui.visuals().strong_text_color(),
            );
        }

        let mut theme = self.theme;
        let mut order = self.order;
        let mut open_data = false;
        let mut open_trash = false;
        let kind = self.install_kind;
        let mut check = false;
        let popup_id = egui::Popup::default_response_id(&response);
        if !egui::Popup::is_id_open(ui.ctx(), popup_id) {
            fade_in(ui.ctx(), popup_id, false, self.motion_fast());
        }

        egui::Popup::menu(&response).show(|ui| {
            let fade = fade_in(ui.ctx(), popup_id, true, self.motion_fast());
            ui.set_opacity(fade);
            ui.set_min_width(210.0);
            ui.menu_button("Tema", |ui| {
                for option in Theme::ALL {
                    if ui.radio(theme == option, option.label()).clicked() {
                        theme = option;
                        ui.close();
                    }
                }
            });
            ui.menu_button("Orden", |ui| {
                for option in Order::ALL {
                    if ui.radio(order == option, option.label()).clicked() {
                        order = option;
                        ui.close();
                    }
                }
            });
            ui.separator();
            if ui.button("Abrir carpeta de datos").clicked() {
                open_data = true;
                ui.close();
            }
            if ui.button("Abrir papelera").clicked() {
                open_trash = true;
                ui.close();
            }
            ui.separator();
            match kind {
                InstallKind::Unsupported => {
                    ui.add_enabled(false, egui::Button::new("Buscar actualizaciones"))
                        .on_disabled_hover_text("Build de desarrollo o ruta no reconocida");
                }
                _ => {
                    if ui.button("Buscar actualizaciones").clicked() {
                        check = true;
                        ui.close();
                    }
                }
            }
        });

        self.theme = theme;
        self.order = order;
        if open_data {
            let dir = self.workspace.data_dir().to_path_buf();
            self.open_dir(&dir);
        }
        if open_trash {
            self.open_trash();
        }
        if check {
            self.update_modal = true;
            self.start_check(ui.ctx());
        }
    }

    fn open_dir(&mut self, path: &Path) {
        if let Err(err) = open_folder(path) {
            self.fail(
                "No se pudo abrir la carpeta",
                format!("«{}»: {err}", path.display()),
            );
        }
    }

    fn open_trash(&mut self) {
        let trash = store::trash_dir(self.workspace.data_dir());
        match std::fs::create_dir_all(&trash) {
            Ok(()) => self.open_dir(&trash),
            Err(err) => self.fail("No se pudo crear la papelera", err.to_string()),
        }
    }

    /// Comprime la nota en el zip que elija el usuario y abre su carpeta.
    fn share_note(&mut self, id: NoteId) {
        let Some((dir, title)) = self
            .workspace
            .note(id)
            .map(|note| (note.dir.clone(), note.title.clone()))
        else {
            self.fail("No se pudo compartir", "La nota ya no está en disco.");
            return;
        };
        if !dir.is_dir() {
            self.fail(
                "No se pudo compartir",
                format!("La carpeta «{}» ya no existe.", dir.display()),
            );
            return;
        }
        if !dir.join("note.md").is_file() {
            self.fail(
                "No se pudo compartir",
                format!("La nota no tiene note.md en «{}».", dir.display()),
            );
            return;
        }

        // La nota se comparte tal como está en disco: no se guarda antes.
        let Some(target) = share::ask_where(&title) else {
            return;
        };

        match share::zip_note(&dir, &title, &target) {
            Ok(skipped) => {
                let parent = target
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from("."));
                let open_err = open_folder(&parent).err();
                if !skipped.is_empty() {
                    let list = skipped
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.fail(
                        "Compartida con advertencias",
                        format!("Se creó «{}», pero se saltearon:\n{list}", target.display()),
                    );
                } else if let Some(err) = open_err {
                    self.fail(
                        "No se pudo abrir la carpeta",
                        format!(
                            "El zip se creó en «{}», pero no se pudo abrir su carpeta: {err}",
                            target.display()
                        ),
                    );
                }
            }
            Err(err) => self.fail("No se pudo compartir", err.to_string()),
        }
    }

    /// Abre la carpeta de la nota en el gestor de archivos.
    fn open_note_folder(&mut self, id: NoteId) {
        let Some(dir) = self.workspace.note(id).map(|note| note.dir.clone()) else {
            self.fail(
                "No se pudo abrir la carpeta",
                "La nota ya no está en disco.",
            );
            return;
        };
        if !dir.is_dir() {
            self.fail(
                "No se pudo abrir la carpeta",
                format!("La carpeta «{}» ya no existe.", dir.display()),
            );
            return;
        }
        if let Err(err) = open_folder(&dir) {
            self.fail(
                "No se pudo abrir la carpeta",
                format!("«{}»: {err}", dir.display()),
            );
        }
    }

    /// Recoge el resultado del thread de red y repinta mientras espera.
    fn poll_update(&mut self, ctx: &egui::Context) {
        let state = std::mem::replace(&mut self.update, UpdateState::Idle);
        self.update = match state {
            UpdateState::Checking(rx) => match rx.try_recv() {
                Ok(Ok(Some(release))) => UpdateState::Available(release),
                Ok(Ok(None)) => UpdateState::UpToDate,
                Ok(Err(err)) => UpdateState::Failed(err),
                Err(TryRecvError::Empty) => UpdateState::Checking(rx),
                Err(TryRecvError::Disconnected) => {
                    UpdateState::Failed("El chequeo de actualizaciones se cortó.".into())
                }
            },
            UpdateState::Installing(rx) => match rx.try_recv() {
                Ok(Ok(tag)) => UpdateState::Installed(tag),
                Ok(Err(err)) => UpdateState::Failed(err),
                Err(TryRecvError::Empty) => UpdateState::Installing(rx),
                Err(TryRecvError::Disconnected) => {
                    UpdateState::Failed("La instalación se cortó.".into())
                }
            },
            other => other,
        };

        if matches!(
            self.update,
            UpdateState::Checking(_) | UpdateState::Installing(_)
        ) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn start_check(&mut self, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::check());
            ctx.request_repaint();
        });
        self.error = None;
        self.update = UpdateState::Checking(rx);
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        let UpdateState::Available(release) = &self.update else {
            return;
        };
        let (tag, url, kind) = (
            release.tag.clone(),
            release.deb_url.clone(),
            self.install_kind,
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::install(&url, kind).map(|()| tag));
            ctx.request_repaint();
        });
        self.error = None;
        self.update = UpdateState::Installing(rx);
    }

    /// Reinicia con el binario nuevo; si hay cambios sin guardar, primero pasa
    /// por el modal de cierre.
    fn request_restart(&mut self) {
        match self.workspace.dirty_tab() {
            Some(id) => self.closing.ask(id, Intent::Restart),
            None => self.closing.finish(Action::Relaunch),
        }
    }

    /// Abre el binario nuevo y deja que eframe cierre y guarde esta instancia.
    fn relaunch(&mut self) {
        let launched = update::exe_path()
            .map_err(|err| err.to_string())
            .and_then(|exe| {
                // La espera deja que eframe guarde app.ron antes de abrir la nueva
                // instancia; sin ella las dos leen y escriben el mismo estado.
                let script = format!("sleep 0.5; exec '{}'", exe.display());
                std::process::Command::new("sh")
                    .args(["-c", &script])
                    .spawn()
                    .map(|_| ())
                    .map_err(|err| err.to_string())
            });
        match launched {
            Ok(()) => self.closing.finish(Action::CloseWindow),
            Err(err) => {
                self.closing.cancel();
                self.fail("No se pudo reiniciar", err.to_string());
            }
        }
    }

    fn tabs_bar(&mut self, ui: &mut egui::Ui) {
        if self.workspace.tabs().is_empty() {
            self.hovered_tab = None;
            return;
        }

        let mut close_tab = None;
        let mut hovered_tab = None;
        let prev_hover = self.hovered_tab;

        ui.add_space(6.0);
        egui::ScrollArea::horizontal()
            .id_salt("tabs")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for id in self.workspace.tabs().to_vec() {
                        let (close, hovered) = self.tab_pill(ui, id, prev_hover);
                        close_tab = close_tab.or(close);
                        if hovered {
                            hovered_tab = Some(id);
                        }
                    }
                });
            });
        ui.add_space(6.0);

        self.hovered_tab = hovered_tab;
        if let Some(id) = close_tab {
            self.request_close_tab(id);
        }
    }

    /// Un tab: nombre y `×` dentro del mismo recuadro. Devuelve (cerrar, hovered).
    fn tab_pill(
        &mut self,
        ui: &mut egui::Ui,
        id: NoteId,
        prev_hover: Option<NoteId>,
    ) -> (Option<NoteId>, bool) {
        let Some(note) = self.workspace.note(id) else {
            return (None, false);
        };
        let active = self.workspace.active() == Some(id);
        let title = note.title.clone();
        let notebook = note.notebook.clone();
        let dirty = self.workspace.is_dirty(id);
        let show_close = active || prev_hover == Some(id);

        let t = hover_amount(
            ui,
            egui::Id::unique(("tab-activo", id)),
            if active || prev_hover == Some(id) {
                1.0
            } else {
                0.0
            },
        );
        let base = if active {
            style::active_fill(ui.visuals())
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        let fill = base.gamma_multiply(t);
        let mut close = None;

        let response = egui::Frame::new()
            .fill(fill)
            .corner_radius(style::RADIUS_CONTROL)
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                // 200 = 180 de texto + márgenes + el `×`.
                ui.set_max_width(216.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let color = if active {
                        ui.visuals().text_color()
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    let name = ui
                        .add(
                            egui::Label::new(title_job(
                                &title,
                                color,
                                12.5,
                                dirty.then(|| style::accent(ui.visuals())),
                            ))
                            .truncate()
                            .sense(egui::Sense::click()),
                        )
                        .on_hover_text(format!("{notebook}/{title}"));
                    if name.clicked() {
                        self.workspace.open(id);
                    }
                    if show_close
                        && icon_button(ui, Icon::Close, 16.0, "Cerrar tab", false).clicked()
                    {
                        close = Some(id);
                    }
                });
            })
            .response;

        if active && let Some(start) = self.saved_flash {
            let elapsed = start.elapsed().as_millis() as u64;
            if elapsed < style::SAVE_FLASH_MS {
                let alpha = 1.0 - elapsed as f32 / style::SAVE_FLASH_MS as f32;
                ui.painter().rect_filled(
                    response.rect,
                    6.0,
                    style::accent(ui.visuals()).gamma_multiply(0.3 * alpha),
                );
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
            }
        }

        (close, response.container_contains_pointer())
    }

    fn notes_panel(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        let mut delete = None;
        let mut rename = None;
        let mut move_to = None;
        let mut select = None;
        let mut create_notebook = false;
        let mut rename_notebook = None;
        let mut delete_notebook = None;
        let mut commit = false;
        let mut back = false;
        let mut open_trash = false;
        let mut share = None;
        let mut open_note_folder = None;
        let mut hovered = self.hovered_row;

        egui::Panel::left("notas")
            .exact_size(style::SIDEBAR_WIDTH)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(ui.visuals().faint_bg_color)
                    .inner_margin(egui::Margin::symmetric(12, 12)),
            )
            .show(ui, |ui| {
                let current = self.notebook.clone();
                let notebooks = self.workspace.notebooks().to_vec();
                let show_notebooks = self.sidebar == SidebarView::Notebooks || current.is_none();

                ui.horizontal(|ui| {
                    let button_w = 26.0;
                    let search_w = (ui.available_width() - button_w - 6.0).max(60.0);
                    let search = ui.add_sized(
                        egui::vec2(search_w, 26.0),
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(if show_notebooks {
                                "Buscar cuaderno…"
                            } else {
                                "Buscar…  (Ctrl+F)"
                            })
                            .margin(egui::Margin {
                                left: 24,
                                right: 6,
                                top: 4,
                                bottom: 4,
                            })
                            .desired_width(search_w),
                    );
                    let icon_rect = egui::Rect::from_center_size(
                        egui::pos2(search.rect.left() + 12.0, search.rect.center().y),
                        egui::vec2(14.0, 14.0),
                    );
                    paint_icon(
                        ui.painter(),
                        Icon::Search,
                        icon_rect,
                        ui.visuals().weak_text_color(),
                    );
                    if std::mem::take(&mut self.focus_search) {
                        search.request_focus();
                    }
                    let (tip, new_notebook) = if show_notebooks {
                        ("Nuevo cuaderno", true)
                    } else {
                        ("Nueva nota (Ctrl+N)", false)
                    };
                    if icon_button(ui, Icon::Plus, 26.0, tip, false).clicked() {
                        if new_notebook {
                            create_notebook = true;
                        } else {
                            self.new_note();
                        }
                    }
                });
                ui.add_space(4.0);

                if !show_notebooks && let Some(name) = &current {
                    if nav_button(ui, Icon::Back, name, "Cuadernos").clicked() {
                        back = true;
                    }
                    ui.add_space(4.0);
                }

                egui::Panel::bottom("papelera")
                    .show_separator_line(false)
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        if nav_button(ui, Icon::Trash, "Papelera", "Papelera").clicked() {
                            open_trash = true;
                        }
                    });

                if show_notebooks {
                    let query = store::fold(self.search.trim());
                    // La regla del cuaderno actual vive en el margen.
                    let rail_x = ui.max_rect().left() - 5.0;

                    egui::ScrollArea::vertical()
                        .id_salt("lista-cuadernos")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut visibles = 0;

                            for name in notebooks.iter().filter(|name| {
                                query.is_empty() || store::fold(name).contains(&query)
                            }) {
                                visibles += 1;
                                let count = self.workspace.notebook_len(name);
                                let is_active = current.as_deref() == Some(name.as_str());
                                let bg = ui.painter().add(egui::Shape::Noop);
                                let row = ui
                                    .scope_builder(
                                        egui::UiBuilder::new().sense(egui::Sense::click()),
                                        |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.set_min_height(40.0);
                                            egui::Frame::NONE
                                                .inner_margin(egui::Margin {
                                                    left: 12,
                                                    right: 12,
                                                    top: 0,
                                                    bottom: 0,
                                                })
                                                .show(ui, |ui| {
                                                    egui::Sides::new()
                                                        .height(40.0)
                                                        .shrink_left()
                                                        .show(
                                                            ui,
                                                            |ui| {
                                                                ui.with_layout(
                                                                    egui::Layout::left_to_right(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        ui.spacing_mut()
                                                                            .item_spacing
                                                                            .x = 8.0;
                                                                        let (icon_rect, _) =
                                                                            ui.allocate_exact_size(
                                                                                egui::vec2(
                                                                                    36.0, 36.0,
                                                                                ),
                                                                                egui::Sense::hover(),
                                                                            );
                                                                        paint_icon(
                                                                            ui.painter(),
                                                                            Icon::Folder,
                                                                            icon_rect,
                                                                            ui.visuals()
                                                                                .weak_text_color(),
                                                                        );
                                                                        ui.add(
                                                                            egui::Label::new(
                                                                                egui::RichText::new(name),
                                                                            )
                                                                            .truncate()
                                                                            .selectable(false),
                                                                        );
                                                                    },
                                                                );
                                                            },
                                                            |ui| {
                                                                let response = icon_button(
                                                                    ui,
                                                                    Icon::More,
                                                                    20.0,
                                                                    "Más acciones",
                                                                    false,
                                                                );
                                                                let popup_id =
                                                                    egui::Popup::default_response_id(
                                                                        &response,
                                                                    );
                                                                if !egui::Popup::is_id_open(
                                                                    ui.ctx(),
                                                                    popup_id,
                                                                ) {
                                                                    fade_in(
                                                                        ui.ctx(),
                                                                        popup_id,
                                                                        false,
                                                                        self.motion_fast(),
                                                                    );
                                                                }
                                                                egui::Popup::menu(&response).show(
                                                                    |ui| {
                                                                        let fade = fade_in(
                                                                            ui.ctx(),
                                                                            popup_id,
                                                                            true,
                                                                            self.motion_fast(),
                                                                        );
                                                                        ui.set_opacity(fade);
                                                                        match notebook_menu(ui) {
                                                                            Some(
                                                                                NotebookAction::Rename,
                                                                            ) => {
                                                                                rename_notebook =
                                                                                    Some(name.clone())
                                                                            }
                                                                            Some(
                                                                                NotebookAction::Delete,
                                                                            ) => {
                                                                                delete_notebook =
                                                                                    Some(name.clone())
                                                                            }
                                                                            None => {}
                                                                        }
                                                                    },
                                                                );
                                                                let notes = match count {
                                                                    0 => "Sin notas".to_owned(),
                                                                    1 => "1 nota".to_owned(),
                                                                    n => format!("{n} notas"),
                                                                };
                                                                ui.add(egui::Label::new(
                                                                    egui::RichText::new(notes)
                                                                        .small()
                                                                        .weak(),
                                                                ));
                                                            },
                                                        );
                                                });
                                        },
                                    )
                                    .response;

                                let t = hover_amount(
                                    ui,
                                    egui::Id::unique(("fila-cuaderno", name.as_str())),
                                    if row.hovered() || is_active { 1.0 } else { 0.0 },
                                );
                                if t > 0.001 {
                                    let fill = if is_active {
                                        style::active_fill(ui.visuals())
                                    } else {
                                        ui.visuals().widgets.hovered.weak_bg_fill
                                    };
                                    ui.painter().set(
                                        bg,
                                        egui::Shape::rect_filled(
                                            row.rect,
                                            style::RADIUS_CONTROL,
                                            fill.gamma_multiply(t),
                                        ),
                                    );
                                    if is_active {
                                        let rule = egui::Rect::from_min_size(
                                            egui::pos2(rail_x, row.rect.center().y - 9.0),
                                            egui::vec2(2.0, 18.0),
                                        );
                                        ui.painter().rect_filled(
                                            rule,
                                            1.0,
                                            style::accent(ui.visuals()).gamma_multiply(t),
                                        );
                                    }
                                }
                                if row.clicked() {
                                    select = Some(Some(name.clone()));
                                }
                                row.container_context_menu(|ui| match notebook_menu(ui) {
                                    Some(NotebookAction::Rename) => {
                                        rename_notebook = Some(name.clone())
                                    }
                                    Some(NotebookAction::Delete) => {
                                        delete_notebook = Some(name.clone())
                                    }
                                    None => {}
                                });
                            }

                            if visibles == 0 {
                                ui.add_space(style::SPACE_SM);
                                ui.vertical_centered(|ui| {
                                    if notebooks.is_empty() {
                                        empty_icon(ui, Icon::Folder, 30.0);
                                        ui.add_space(6.0);
                                        ui.weak("Todavía no hay cuadernos.");
                                        ui.add_space(4.0);
                                        if ui.button("Crear cuaderno").clicked() {
                                            create_notebook = true;
                                        }
                                    } else {
                                        empty_icon(ui, Icon::Search, 30.0);
                                        ui.add_space(6.0);
                                        ui.weak(format!(
                                            "Sin resultados para «{}».",
                                            self.search.trim()
                                        ));
                                    }
                                });
                            }
                        });
                    return;
                }

                let notebook = self.notebook.clone();
                let ids = notebook
                    .as_deref()
                    .map(|name| self.workspace.visible(self.order, &self.search, name))
                    .unwrap_or_default();

                // La regla de la nota activa vive en el margen, no sobre el texto.
                let rail_x = ui.max_rect().left() - 5.0;

                egui::ScrollArea::vertical()
                    .id_salt("lista-notas")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        hovered = None;
                        let mut visibles = 0;

                        for id in ids {
                            visibles += 1;

                            if self.workspace.editing() == Some(id) {
                                let response = ui.add(
                                    egui::TextEdit::singleline(&mut self.rename_text)
                                        .id(ui.make_persistent_id(("renombrar", id)))
                                        .hint_text("Nombre de la nota")
                                        .desired_width(f32::INFINITY),
                                );
                                if self.rename_focus {
                                    response.request_focus();
                                    // Texto seleccionado: escribir encima reemplaza.
                                    if let Some(mut state) =
                                        egui::text_edit::TextEditState::load(ui.ctx(), response.id)
                                    {
                                        let end = egui::text::CCursor::new(
                                            self.rename_text.chars().count(),
                                        );
                                        state.cursor.set_char_range(Some(
                                            egui::text_selection::CCursorRange::two(
                                                egui::text::CCursor::new(0),
                                                end,
                                            ),
                                        ));
                                        state.store(ui.ctx(), response.id);
                                    }
                                    self.rename_focus = false;
                                } else if response.lost_focus() {
                                    commit = true;
                                }
                                continue;
                            }

                            let Some(note) = self.workspace.note(id) else {
                                continue;
                            };
                            let dirty = self.workspace.is_dirty(id);
                            let snippet = if self.mode == ViewMode::Editor {
                                snippet(&note.body)
                            } else {
                                snippet_markdown(&note.body)
                            };
                            let is_active = self.workspace.active() == Some(id);
                            let show_close = hovered == Some(id);
                            let note_notebook = note.notebook.clone();

                            let bg = ui.painter().add(egui::Shape::Noop);
                            let row = ui
                                .scope_builder(
                                    egui::UiBuilder::new().sense(egui::Sense::click()),
                                    |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.set_min_height(44.0);
                                        ui.add_space(4.0);
                                        egui::Frame::NONE
                                            .inner_margin(egui::Margin {
                                                left: 12,
                                                right: 12,
                                                top: 0,
                                                bottom: 0,
                                            })
                                            .show(ui, |ui| {
                                                egui::Sides::new().shrink_left().show(
                                                    ui,
                                                    |ui| {
                                                        ui.with_layout(
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.spacing_mut()
                                                                    .item_spacing
                                                                    .x = 8.0;
                                                                let (icon_rect, _) = ui
                                                                    .allocate_exact_size(
                                                                    egui::vec2(36.0, 36.0),
                                                                    egui::Sense::hover(),
                                                                );
                                                                paint_icon(
                                                                    ui.painter(),
                                                                    Icon::Note,
                                                                    icon_rect,
                                                                    ui.visuals()
                                                                        .weak_text_color(),
                                                                );
                                                                ui.vertical(|ui| {
                                                                    ui.spacing_mut()
                                                                        .item_spacing
                                                                        .y = 2.0;
                                                                    let color =
                                                                        ui.visuals().text_color();
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            title_job(
                                                                                &note.title,
                                                                                color,
                                                                                13.5,
                                                                                dirty.then(|| {
                                                                                    style::accent(ui.visuals())
                                                                                }),
                                                                            ),
                                                                        )
                                                                        .truncate()
                                                                        .selectable(false),
                                                                    );
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            egui::RichText::new(&snippet)
                                                                                .small()
                                                                                .weak(),
                                                                        )
                                                                        .truncate()
                                                                        .selectable(false),
                                                                    );
                                                                });
                                                            },
                                                        );
                                                    },
                                                    |ui| {
                                                        let response = icon_button(
                                                            ui,
                                                            Icon::More,
                                                            20.0,
                                                            "Más acciones",
                                                            false,
                                                        );
                                                        if egui::Popup::is_id_open(
                                                            ui.ctx(),
                                                            egui::Popup::default_response_id(
                                                                &response,
                                                            ),
                                                        ) {
                                                            ui.painter().rect_filled(
                                                                response.rect,
                                                                4.0,
                                                                ui.visuals()
                                                                    .widgets
                                                                    .hovered
                                                                    .weak_bg_fill,
                                                            );
                                                            paint_icon(
                                                                ui.painter(),
                                                                Icon::More,
                                                                response.rect,
                                                                ui.visuals().strong_text_color(),
                                                            );
                                                        }
                                                        let popup_id = egui::Popup::default_response_id(&response);
                                                        if !egui::Popup::is_id_open(
                                                            ui.ctx(),
                                                            popup_id,
                                                        ) {
                                                            fade_in(
                                                                ui.ctx(),
                                                                popup_id,
                                                                false,
                                                                self.motion_fast(),
                                                            );
                                                        }
                                                        egui::Popup::menu(&response).show(|ui| {
                                                            let fade = fade_in(
                                                                ui.ctx(),
                                                                popup_id,
                                                                true,
                                                                self.motion_fast(),
                                                            );
                                                            ui.set_opacity(fade);
                                                            match note_menu(
                                                                ui,
                                                                &note_notebook,
                                                                self.workspace.notebooks(),
                                                            ) {
                                                                Some(NoteAction::Open) => {
                                                                    open = Some(id)
                                                                }
                                                                Some(NoteAction::Rename) => {
                                                                    rename = Some(id)
                                                                }
                                                                Some(NoteAction::MoveTo(name)) => {
                                                                    move_to = Some((id, name))
                                                                }
                                                                Some(NoteAction::Share) => {
                                                                    share = Some(id)
                                                                }
                                                                Some(NoteAction::OpenFolder) => {
                                                                    open_note_folder = Some(id)
                                                                }
                                                                Some(NoteAction::Delete) => {
                                                                    delete = Some(id)
                                                                }
                                                                None => {}
                                                            }
                                                        });
                                                        if show_close {
                                                            if icon_button(
                                                                ui,
                                                                Icon::Close,
                                                                20.0,
                                                                "Mover a papelera",
                                                                true,
                                                            )
                                                            .clicked()
                                                            {
                                                                delete = Some(id);
                                                            }
                                                        } else {
                                                            // Reserva el lugar del `×` para que los 3 puntos no salten.
                                                            ui.add_space(20.0);
                                                        }
                                                    },
                                                );
                                            });
                                    },
                                )
                                .response;

                            if row.hovered() {
                                hovered = Some(id);
                            }
                            let t = hover_amount(
                                ui,
                                egui::Id::unique(("fila-nota", id)),
                                if row.hovered() || is_active { 1.0 } else { 0.0 },
                            );
                            if t > 0.001 {
                                let fill = if is_active {
                                    style::active_fill(ui.visuals())
                                } else {
                                    ui.visuals().widgets.hovered.weak_bg_fill
                                };
                                ui.painter().set(
                                    bg,
                                    egui::Shape::rect_filled(
                                        row.rect,
                                        style::RADIUS_CONTROL,
                                        fill.gamma_multiply(t),
                                    ),
                                );
                                if is_active {
                                    let rule = egui::Rect::from_min_size(
                                        egui::pos2(rail_x, row.rect.center().y - 9.0),
                                        egui::vec2(2.0, 18.0),
                                    );
                                    ui.painter().rect_filled(
                                        rule,
                                        1.0,
                                        style::accent(ui.visuals()).gamma_multiply(t),
                                    );
                                }
                            }
                            if row.clicked() {
                                open = Some(id);
                            }
                            row.container_context_menu(|ui| {
                                match note_menu(ui, &note_notebook, self.workspace.notebooks()) {
                                    Some(NoteAction::Open) => open = Some(id),
                                    Some(NoteAction::Rename) => rename = Some(id),
                                    Some(NoteAction::MoveTo(name)) => move_to = Some((id, name)),
                                    Some(NoteAction::Share) => share = Some(id),
                                    Some(NoteAction::OpenFolder) => open_note_folder = Some(id),
                                    Some(NoteAction::Delete) => delete = Some(id),
                                    None => {}
                                }
                            });
                        }

                        if visibles == 0 {
                            ui.add_space(style::SPACE_SM);
                            match notebook.as_deref() {
                                None => {
                                    empty_icon(ui, Icon::Folder, 30.0);
                                    ui.add_space(6.0);
                                    ui.weak("Todavía no hay cuadernos.");
                                    ui.add_space(4.0);
                                    if ui.button("Crear cuaderno").clicked() {
                                        create_notebook = true;
                                    }
                                }
                                Some(name)
                                    if self.workspace.notebook_len(name) == 0
                                        && self.search.is_empty() =>
                                {
                                    empty_icon(ui, Icon::Note, 30.0);
                                    ui.add_space(6.0);
                                    ui.weak("Todavía no hay notas.");
                                    ui.add_space(4.0);
                                    ui.weak(egui::RichText::new("Ctrl+N crea la primera").small());
                                }
                                Some(_) => {
                                    empty_icon(ui, Icon::Search, 30.0);
                                    ui.add_space(6.0);
                                    ui.weak(format!(
                                        "Sin resultados para «{}».",
                                        self.search.trim()
                                    ));
                                }
                            }
                        }
                    });
            });

        self.hovered_row = hovered;
        if open_trash {
            self.open_trash();
        }
        if back {
            self.sidebar = SidebarView::Notebooks;
            self.search.clear();
        }
        if let Some(notebook) = select {
            self.notebook = notebook;
            self.sidebar = SidebarView::Notes;
            self.search.clear();
        }
        if let Some(id) = open {
            self.workspace.open(id);
        }
        if let Some(id) = share {
            self.share_note(id);
        }
        if let Some(id) = open_note_folder {
            self.open_note_folder(id);
        }
        if let Some(id) = delete {
            self.request_delete_note(id);
        }
        if let Some((id, notebook)) = move_to
            && let Err(err) = self.workspace.move_note(id, &notebook)
        {
            self.fail("No se pudo mover la nota", err.to_string());
        }
        if let Some(notebook) = rename_notebook {
            self.request_rename_notebook(notebook);
        }
        if let Some(notebook) = delete_notebook {
            self.request_delete_notebook(notebook);
        }
        if create_notebook {
            self.request_create_notebook();
        }
        if let Some(id) = rename {
            self.commit_rename();
            self.start_rename(id);
        } else if commit {
            self.commit_rename();
        }
    }

    fn editor_panel(&mut self, ui: &mut egui::Ui) {
        let opacity = self.view_opacity(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| {
            self.tabs_bar(ui);
            ui.separator();
            ui.set_opacity(opacity);

            let Some(id) = self.workspace.active() else {
                ui.allocate_ui_with_layout(
                    ui.available_size(),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.add_space(ui.available_height() * 0.36);
                        empty_icon(ui, Icon::Note, 34.0);
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Ninguna nota abierta")
                                .size(15.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("Elegí una nota de la lista o creá una con Ctrl+N")
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                    },
                );
                return;
            };

            let content_rect = ui.available_rect_before_wrap();
            match self.mode {
                ViewMode::Editor => {
                    self.editor_view(ui, id, None);
                    self.formatting_bar(ui, id, content_rect);
                }
                ViewMode::Preview => {
                    self.preview_view(ui, id, None, true);
                }
                ViewMode::Split => self.split_view(ui, id),
            }
            self.mode_buttons(ui, content_rect);
        });
    }

    /// Editor de texto. Devuelve métricas de scroll cuando se piden para el split.
    fn editor_view(
        &mut self,
        ui: &mut egui::Ui,
        id: NoteId,
        scroll_offset: Option<f32>,
    ) -> Option<preview::Metrics> {
        if ui.rect_contains_pointer(ui.max_rect()) {
            self.zoom_from_wheel(ui);
        }
        // La selección se guarda antes del `TextEdit`: un click en la barra la
        // colapsa antes de que podamos leerla.
        if let Some(state) = egui::TextEdit::load_state(ui.ctx(), editor_id())
            && let Some(range) = state.cursor.char_range()
        {
            ui.ctx()
                .data_mut(|data| data.insert_temp(format_selection_key(), range));
        }
        let restore_focus = std::mem::take(&mut self.focus_editor);
        let zoom = self.editor_zoom;
        let editor_text = egui::TextStyle::Name("editor".into());
        let editor_font = egui::FontId::new(
            style::EDITOR_FONT_SIZE * zoom,
            egui::FontFamily::Proportional,
        );

        // Aire para la píldora de formato y los botones de modo.
        ui.add_space(format_bar_height(format_width(ui.available_width())) + FORMAT_MARGIN_Y + 4.0);
        let editor_id = editor_id();
        let menu_key = editor_id.with("seleccion-menu");
        let mut menu_action = None;
        // egui colapsa la selección al presionar el botón secundario: la
        // guardamos antes de que el TextEdit procese el click.
        if ui.input(|input| input.pointer.secondary_pressed())
            && let Some(state) = egui::TextEdit::load_state(ui.ctx(), editor_id)
        {
            let selection = state.cursor.char_range().filter(|range| !range.is_empty());
            ui.ctx()
                .data_mut(|data| data.insert_temp(menu_key, selection));
        }
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("cuerpo")
            .auto_shrink([false, false]);
        if let Some(offset) = scroll_offset {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        // El TextEdit crece con el contenido; el ScrollArea se encarga del resto.
        let output = scroll.show(ui, |ui| {
            ui.style_mut()
                .text_styles
                .insert(editor_text.clone(), editor_font.clone());
            // Mínimo: alto del viewport, para que un click en cualquier
            // parte del área vacía caiga dentro del editor.
            let row_height =
                ui.text_style_height(&editor_text) + ui.spacing().extra_text_line_spacing;
            let rows =
                (((ui.available_height() - 40.0) / row_height.max(1.0)).floor() as usize).max(1);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                self.workspace.edit(id, |note| {
                    let body = ui.add(
                        egui::TextEdit::multiline(&mut note.body)
                            .id(editor_id)
                            .desired_rows(rows)
                            .hint_text("Escribí acá…")
                            .font(editor_text.clone())
                            .frame(egui::Frame::NONE)
                            .margin(egui::Margin::same(0))
                            .text_color(ui.visuals().text_color())
                            .desired_width(ui.available_width()),
                    );
                    if restore_focus {
                        body.request_focus();
                    }
                    // El click secundario colapsa la selección dentro del
                    // TextEdit: la restauramos para que siga resaltada
                    // mientras el menú está abierto.
                    if ui.input(|input| input.pointer.secondary_pressed())
                        && let Some(selection) = ui
                            .ctx()
                            .data(|data| {
                                data.get_temp::<Option<egui::text_selection::CCursorRange>>(
                                    menu_key,
                                )
                            })
                            .flatten()
                        && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), editor_id)
                    {
                        state.cursor.set_char_range(Some(selection));
                        state.store(ui.ctx(), editor_id);
                    }
                    let changed = body.changed();
                    let menu = editor_context_menu(&body, &mut note.body, menu_key);
                    menu_action = menu.action;
                    ui.add_space(32.0);
                    changed || menu.body_changed
                });
            });
        });

        match menu_action {
            Some(EditorAction::Share) => self.share_note(id),
            Some(EditorAction::OpenFolder) => self.open_note_folder(id),
            None => {}
        }

        Some(preview::Metrics {
            offset: output.state.clamped_offset().y,
            content: output.content_size.y,
            viewport: output.inner_rect.height(),
        })
    }

    /// Píldora flotante de formato, arriba a la izquierda del panel de escritura.
    fn formatting_bar(&mut self, ui: &mut egui::Ui, id: NoteId, rect: egui::Rect) {
        let Some(body) = self.workspace.note(id).map(|note| note.body.clone()) else {
            return;
        };
        let selection = self.format_selection(ui.ctx());
        let marks = format::marks(&body, selection);
        let width = format_width(rect.width());
        let area = egui::Rect::from_min_size(
            egui::pos2(rect.left() + FORMAT_MARGIN_X, rect.top() + FORMAT_MARGIN_Y),
            egui::vec2(width, format_bar_height(width)),
        );
        let mut action = None;

        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            egui::Frame::new()
                .fill(ui.visuals().window_fill)
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .corner_radius(style::RADIUS_SURFACE)
                .shadow(ui.visuals().popup_shadow)
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(FORMAT_GAP, FORMAT_GAP);
                    ui.horizontal_wrapped(|ui| {
                        let heading = mode_button(
                            ui,
                            Icon::Heading,
                            FORMAT_BUTTON,
                            "Encabezados (H1–H6)",
                            marks.heading.is_some(),
                        );
                        let menu_id = egui::Id::unique("menu-encabezados");
                        if !egui::Popup::is_id_open(ui.ctx(), menu_id) {
                            fade_in(ui.ctx(), menu_id, false, self.motion_fast());
                        }
                        egui::Popup::menu(&heading).id(menu_id).show(|ui| {
                            let fade = fade_in(ui.ctx(), menu_id, true, self.motion_fast());
                            ui.set_opacity(fade);
                            ui.set_min_width(210.0);
                            for level in Heading::ALL {
                                let size = 15.0 + (6 - level.level()) as f32 * 1.4;
                                let label = format!("{} {}", level.mark(), level.label());
                                if ui.button(egui::RichText::new(label).size(size)).clicked() {
                                    action = Some(FormatAction::Heading(level));
                                    ui.close();
                                }
                            }
                        });

                        let mut inline_button =
                            |ui: &mut egui::Ui,
                             icon: Icon,
                             tooltip: &str,
                             active: bool,
                             next: FormatAction| {
                                if mode_button(ui, icon, FORMAT_BUTTON, tooltip, active).clicked() {
                                    action = Some(next);
                                }
                            };

                        inline_button(
                            ui,
                            Icon::Bold,
                            "Negrita (Ctrl+B)",
                            marks.bold,
                            FormatAction::Bold,
                        );
                        inline_button(
                            ui,
                            Icon::Italic,
                            "Cursiva (Ctrl+I)",
                            marks.italic,
                            FormatAction::Italic,
                        );
                        inline_button(
                            ui,
                            Icon::Strikethrough,
                            "Tachado",
                            marks.strikethrough,
                            FormatAction::Strikethrough,
                        );
                        inline_button(
                            ui,
                            Icon::InlineCode,
                            "Código en línea",
                            marks.inline_code,
                            FormatAction::InlineCode,
                        );
                        inline_button(ui, Icon::Link, "Enlace", false, FormatAction::Link);
                        inline_button(ui, Icon::Image, "Imagen", false, FormatAction::Image);
                        inline_button(ui, Icon::Quote, "Cita", marks.quote, FormatAction::Quote);
                        inline_button(
                            ui,
                            Icon::BulletList,
                            "Lista con viñetas",
                            marks.list == Some(ListKind::Bullet),
                            FormatAction::Bullet,
                        );
                        inline_button(
                            ui,
                            Icon::NumberedList,
                            "Lista numerada",
                            marks.list == Some(ListKind::Numbered),
                            FormatAction::Numbered,
                        );
                        inline_button(
                            ui,
                            Icon::TaskList,
                            "Lista de tareas",
                            marks.list == Some(ListKind::Task),
                            FormatAction::Task,
                        );
                        inline_button(
                            ui,
                            Icon::CodeBlock,
                            "Bloque de código",
                            false,
                            FormatAction::CodeBlock,
                        );
                        inline_button(ui, Icon::Table, "Tabla", false, FormatAction::Table);
                        inline_button(
                            ui,
                            Icon::Rule,
                            "Separador horizontal",
                            false,
                            FormatAction::Rule,
                        );
                    });
                });
        });

        match action {
            Some(action) => self.apply_format_action(ui.ctx(), id, action),
            None => {}
        }
    }

    fn format_selection(&self, ctx: &egui::Context) -> Option<egui::text_selection::CCursorRange> {
        ctx.data(|data| data.get_temp::<egui::text_selection::CCursorRange>(format_selection_key()))
    }

    /// Guarda la selección en el estado del `TextEdit` y en la memoria temporal.
    fn store_editor_selection(
        &self,
        ctx: &egui::Context,
        selection: egui::text_selection::CCursorRange,
    ) {
        if let Some(mut state) = egui::TextEdit::load_state(ctx, editor_id()) {
            state.cursor.set_char_range(Some(selection));
            state.store(ctx, editor_id());
        }
        ctx.data_mut(|data| data.insert_temp(format_selection_key(), selection));
    }

    fn apply_format_action(&mut self, ctx: &egui::Context, id: NoteId, action: FormatAction) {
        if action == FormatAction::Image {
            self.insert_image(ctx, id);
            return;
        }
        let Some(before) = self.workspace.note(id).map(|note| note.body.clone()) else {
            return;
        };
        let selection = self.format_selection(ctx);
        let edit = match action {
            FormatAction::Heading(level) => format::heading(&before, selection, level),
            FormatAction::Bold => format::inline(&before, selection, InlineMark::Bold),
            FormatAction::Italic => format::inline(&before, selection, InlineMark::Italic),
            FormatAction::Strikethrough => {
                format::inline(&before, selection, InlineMark::Strikethrough)
            }
            FormatAction::InlineCode => format::inline_code(&before, selection),
            FormatAction::Quote => format::quote(&before, selection),
            FormatAction::Bullet => format::list(&before, selection, ListKind::Bullet),
            FormatAction::Numbered => format::list(&before, selection, ListKind::Numbered),
            FormatAction::Task => format::list(&before, selection, ListKind::Task),
            FormatAction::CodeBlock => format::code_block(&before, selection),
            FormatAction::Table => format::table(&before, selection),
            FormatAction::Rule => format::horizontal_rule(&before, selection),
            FormatAction::Link => format::link(&before, selection),
            FormatAction::Image => unreachable!(),
        };
        self.apply_edit(ctx, id, before, selection, edit);
    }

    fn apply_edit(
        &mut self,
        ctx: &egui::Context,
        id: NoteId,
        before: String,
        selection_before: Option<egui::text_selection::CCursorRange>,
        edit: format::Edit,
    ) {
        if edit.body != before {
            let after = edit.body.clone();
            self.workspace.edit(id, |note| {
                note.body = after.clone();
                true
            });
            self.format_undo.push(FormatUndo {
                id,
                before,
                after,
                selection_before,
            });
            if self.format_undo.len() > 50 {
                self.format_undo.remove(0);
            }
        }
        if let Some(selection) = edit.selection {
            self.store_editor_selection(ctx, selection);
        }
        self.focus_editor = true;
        ctx.request_repaint();
    }

    /// Deshace la última acción de formato sin tocar el undo nativo de egui.
    fn undo_format(&mut self, ctx: &egui::Context) {
        let Some(entry) = self.format_undo.pop() else {
            return;
        };
        if self.workspace.active() != Some(entry.id) {
            return;
        }
        let restored = self.workspace.edit(entry.id, |note| {
            if note.body == entry.after {
                note.body = entry.before.clone();
                true
            } else {
                false
            }
        });
        if !restored {
            return;
        }
        if let Some(selection) = entry.selection_before {
            self.store_editor_selection(ctx, selection);
        }
        self.focus_editor = true;
        ctx.request_repaint();
    }

    /// Descarta la pila si el cuerpo cambió por otra vía (tecleo, undo nativo).
    fn sync_format_undo(&mut self) {
        let Some(top) = self.format_undo.last() else {
            return;
        };
        let valid = self.workspace.active() == Some(top.id)
            && self
                .workspace
                .note(top.id)
                .is_some_and(|note| note.body == top.after);
        if !valid {
            self.format_undo.clear();
        }
    }

    /// Pide una imagen, la copia a `assets/` y escribe el enlace relativo.
    fn insert_image(&mut self, ctx: &egui::Context, id: NoteId) {
        let Some(source) = rfd::FileDialog::new()
            .add_filter("Imágenes", &["png", "jpg", "jpeg", "gif", "webp"])
            .pick_file()
        else {
            return;
        };
        let Some(dir) = self.workspace.note(id).map(|note| note.dir.clone()) else {
            self.fail(
                "No se pudo agregar la imagen",
                "La nota ya no está abierta.",
            );
            return;
        };
        match copy_image_to_assets(&dir, &source) {
            Ok((relative, alt)) => {
                let Some(before) = self.workspace.note(id).map(|note| note.body.clone()) else {
                    return;
                };
                let selection = self.format_selection(ctx);
                let edit = format::image(&before, selection, &relative, &alt);
                self.apply_edit(ctx, id, before, selection, edit);
            }
            Err(err) => self.fail("No se pudo agregar la imagen", err),
        }
    }

    /// Markdown renderizado. `reading` centra la columna de 700 px.
    fn preview_view(
        &mut self,
        ui: &mut egui::Ui,
        id: NoteId,
        scroll_offset: Option<f32>,
        reading: bool,
    ) -> Option<preview::Metrics> {
        self.preview.ensure(id);
        let rect = ui.available_rect_before_wrap();
        let width = if reading {
            style::READING_WIDTH.min((rect.width() - 48.0).max(200.0))
        } else {
            (rect.width() - 48.0).max(120.0)
        };
        let x = rect.left() + (rect.width() - width) * 0.5;
        let area = egui::Rect::from_min_size(
            egui::pos2(x, rect.top() + 8.0),
            egui::vec2(width, (rect.height() - 8.0).max(1.0)),
        );

        let mut metrics = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area);
            let mut scroll = egui::ScrollArea::vertical().id_salt(("preview", id));
            if let Some(offset) = scroll_offset {
                scroll = scroll.vertical_scroll_offset(offset);
            }
            let out = scroll.auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(26.0);
                let preview = &mut self.preview;
                let workspace = &mut self.workspace;
                workspace.edit(id, |note| {
                    let dir = note.dir.clone();
                    preview.show(ui, &dir, &mut note.body)
                });
            });
            metrics = Some(preview::Metrics {
                offset: out.state.clamped_offset().y,
                content: out.content_size.y,
                viewport: out.inner_rect.height(),
            });
        });
        metrics
    }

    /// Editor y preview lado a lado con divisor arrastrable y scroll sincronizado.
    fn split_view(&mut self, ui: &mut egui::Ui, id: NoteId) {
        let rect = ui.available_rect_before_wrap();
        if rect.width() < style::READING_WIDTH {
            // Fallback visual: la intención sigue siendo Split.
            self.pending_editor_scroll = None;
            self.preview_view(ui, id, None, true);
            return;
        }

        let divider_w = 8.0;
        let usable = (rect.width() - divider_w).max(1.0);
        let left_w = (usable * self.split_fraction).clamp(usable * SPLIT_MIN, usable * SPLIT_MAX);
        let left = egui::Rect::from_min_size(rect.min, egui::vec2(left_w, rect.height()));
        let divider = egui::Rect::from_min_size(
            egui::pos2(left.right(), rect.top()),
            egui::vec2(divider_w, rect.height()),
        );
        let right = egui::Rect::from_min_size(
            egui::pos2(divider.right(), rect.top()),
            egui::vec2(rect.width() - left_w - divider_w, rect.height()),
        );

        let response = ui.interact(
            divider,
            egui::Id::unique("divisor-preview"),
            egui::Sense::drag(),
        );
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if response.dragged() {
            let delta = response.drag_delta().x;
            self.split_fraction = ((left_w + delta) / usable).clamp(SPLIT_MIN, SPLIT_MAX);
            ui.ctx().request_repaint();
        }
        ui.painter().vline(
            divider.center().x,
            rect.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );

        let pointer = ui.ctx().input(|input| input.pointer.hover_pos());
        let editor_offset = self.pending_editor_scroll.take();
        let mut editor_metrics = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            ui.set_clip_rect(left);
            editor_metrics = self.editor_view(ui, id, editor_offset);
        });
        // En dividido la píldora vive solo sobre el panel de escritura.
        self.formatting_bar(ui, id, left);

        let editor_driver = editor_metrics.is_some_and(|metrics| {
            (metrics.offset - self.last_editor_scroll.offset).abs() > 0.5
                && pointer.is_some_and(|pos| left.contains(pos))
        });
        let preview_offset = if editor_driver {
            editor_metrics.map(|metrics| metrics.target(self.last_preview_scroll))
        } else {
            None
        };

        let mut preview_metrics = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            ui.set_clip_rect(right);
            preview_metrics = self.preview_view(ui, id, preview_offset, false);
        });

        let preview_driver = preview_metrics.is_some_and(|metrics| {
            (metrics.offset - self.last_preview_scroll.offset).abs() > 0.5
                && pointer.is_some_and(|pos| right.contains(pos))
        });
        if let Some(metrics) = preview_metrics {
            if preview_driver {
                self.pending_editor_scroll = Some(metrics.target(self.last_editor_scroll));
                ui.ctx().request_repaint();
            }
            self.last_preview_scroll = metrics;
        }
        if let Some(metrics) = editor_metrics {
            self.last_editor_scroll = metrics;
        }
    }

    /// Botones flotantes arriba a la derecha del panel del editor.
    fn mode_buttons(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let size = 28.0;
        let gap = 6.0;
        let margin = 20.0;
        let y = rect.top() + 8.0;
        let preview_x = rect.right() - margin - size;
        let split_x = preview_x - gap - size;
        let percent = (self.editor_zoom * 100.0).round() as i32;
        let mut zoom_delta = 0.0;

        // En preview no hay panel de escritura que agrandar.
        if self.mode != ViewMode::Preview {
            let plus_x = split_x - gap - size;
            let minus_x = plus_x - gap - size;
            let plus_rect =
                egui::Rect::from_min_size(egui::pos2(plus_x, y), egui::vec2(size, size));
            ui.scope_builder(egui::UiBuilder::new().max_rect(plus_rect), |ui| {
                let tooltip = format!("Acercar el texto (Ctrl+rueda) · {percent} %");
                if mode_button(ui, Icon::Plus, size, &tooltip, false).clicked() {
                    zoom_delta += ZOOM_STEP;
                }
            });

            let minus_rect =
                egui::Rect::from_min_size(egui::pos2(minus_x, y), egui::vec2(size, size));
            ui.scope_builder(egui::UiBuilder::new().max_rect(minus_rect), |ui| {
                let tooltip = format!("Alejar el texto (Ctrl+rueda) · {percent} %");
                if mode_button(ui, Icon::Minus, size, &tooltip, false).clicked() {
                    zoom_delta -= ZOOM_STEP;
                }
            });
        }

        let mut clicked = None;
        let split_rect = egui::Rect::from_min_size(egui::pos2(split_x, y), egui::vec2(size, size));
        ui.scope_builder(egui::UiBuilder::new().max_rect(split_rect), |ui| {
            if mode_button(
                ui,
                Icon::Split,
                size,
                "Vista dividida (Ctrl+Shift+D)",
                self.mode == ViewMode::Split,
            )
            .clicked()
            {
                clicked = Some(ViewMode::Split);
            }
        });

        let preview_rect =
            egui::Rect::from_min_size(egui::pos2(preview_x, y), egui::vec2(size, size));
        ui.scope_builder(egui::UiBuilder::new().max_rect(preview_rect), |ui| {
            if mode_button(
                ui,
                Icon::Preview,
                size,
                "Vista previa (Ctrl+Shift+P)",
                self.mode == ViewMode::Preview,
            )
            .clicked()
            {
                clicked = Some(ViewMode::Preview);
            }
        });

        if let Some(mode) = clicked {
            let next = if self.mode == mode {
                ViewMode::Editor
            } else {
                mode
            };
            self.change_mode(next);
        }
        if zoom_delta != 0.0 {
            self.set_editor_zoom(self.editor_zoom + zoom_delta);
        }
    }

    /// Ctrl+rueda sobre el panel de escritura. Se leen los eventos crudos para
    /// avanzar de a un paso, sin depender del suavizado de egui.
    fn zoom_from_wheel(&mut self, ui: &egui::Ui) {
        let lines: f32 = ui.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                        ..
                    } if modifiers.command || modifiers.ctrl => Some(match unit {
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Point => delta.y / 40.0,
                        egui::MouseWheelUnit::Page => delta.y * 10.0,
                    }),
                    _ => None,
                })
                .sum()
        });
        if lines == 0.0 {
            return;
        }
        self.zoom_wheel += lines;
        let steps = self.zoom_wheel.trunc();
        if steps != 0.0 {
            self.zoom_wheel -= steps;
            self.set_editor_zoom(self.editor_zoom + steps * ZOOM_STEP);
            ui.ctx().request_repaint();
        }
    }

    fn set_editor_zoom(&mut self, zoom: f32) {
        let rounded = (zoom / ZOOM_STEP).round() * ZOOM_STEP;
        self.editor_zoom = rounded.clamp(ZOOM_MIN, ZOOM_MAX);
    }

    /// Cambia el modo arrancando el fundido del panel.
    fn change_mode(&mut self, mode: ViewMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        if !self.reduced_motion {
            self.view_fade = Some(std::time::Instant::now());
        }
    }

    /// Opacidad del panel central durante el cambio de vista.
    fn view_opacity(&mut self, ctx: &egui::Context) -> f32 {
        let Some(start) = self.view_fade else {
            return 1.0;
        };
        let t = start.elapsed().as_secs_f32() / style::MOTION_VIEW;
        if t >= 1.0 {
            self.view_fade = None;
            return 1.0;
        }
        ctx.request_repaint();
        ease_out(t)
    }

    fn motion_fast(&self) -> f32 {
        if self.reduced_motion {
            0.0
        } else {
            style::MOTION_FAST
        }
    }

    fn modal_opacity(&self, ctx: &egui::Context) -> f32 {
        if self.reduced_motion {
            return 1.0;
        }
        let Some(start) = self.modal_fade else {
            return 1.0;
        };
        let t = start.elapsed().as_secs_f32() / style::MOTION_FAST;
        if t >= 1.0 {
            return 1.0;
        }
        ctx.request_repaint();
        ease_out(t)
    }

    /// Veladura del tema saliente, por encima del contenido y debajo de modales.
    fn paint_theme_fade(&mut self, ui: &egui::Ui) {
        let Some((color, start)) = self.theme_fade else {
            return;
        };
        let t = start.elapsed().as_secs_f32() / style::MOTION_THEME;
        if t >= 1.0 {
            self.theme_fade = None;
            return;
        }
        ui.painter()
            .rect_filled(ui.max_rect(), 0, color.gamma_multiply(1.0 - ease_out(t)));
        ui.ctx().request_repaint();
    }

    fn delete_modal(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm.clone() else {
            return;
        };
        let mut action = None;
        let opacity = self.modal_opacity(ctx);
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::same(18));

        let response = egui::Modal::new(egui::Id::unique("confirmar-eliminar"))
            .frame(frame)
            .show(ctx, |ui| {
            ui.set_opacity(opacity);
            ui.set_max_width(380.0);
            match &confirm {
                Confirm::Note(id) => {
                    let Some(note) = self.workspace.note(*id) else {
                        action = Some(ConfirmAction::Cancel);
                        return;
                    };
                    let dirty = self.workspace.is_dirty(*id);
                    if modal_title(ui, Icon::Trash, "Mover a la papelera", true) {
                        action = Some(ConfirmAction::Cancel);
                    }
                    if dirty {
                        ui.label(format!(
                            "«{}» tiene cambios sin guardar. Se moverá a la papelera.",
                            note.title
                        ));
                    } else {
                        ui.label(format!("«{}» se moverá a la papelera.", note.title));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if dirty {
                            if accent_button(ui, "Guardar y mover").clicked() {
                                action = Some(ConfirmAction::SaveAndTrashNote);
                            }
                            if ui.button("Descartar y mover").clicked() {
                                action = Some(ConfirmAction::TrashNote);
                            }
                        } else if ui.button("Mover a la papelera").clicked() {
                            action = Some(ConfirmAction::TrashNote);
                        }
                        if ui.button("Cancelar").clicked() {
                            action = Some(ConfirmAction::Cancel);
                        }
                    });
                }
                Confirm::Notebook(name) => {
                    let count = self.workspace.notebook_len(name);
                    let dirty = self
                        .workspace
                        .visible(Order::Alphabetical, "", name)
                        .into_iter()
                        .filter(|&id| self.workspace.is_dirty(id))
                        .count();
                    if modal_title(ui, Icon::Trash, "Eliminar cuaderno", true) {
                        action = Some(ConfirmAction::Cancel);
                    }
                    ui.label(match count {
                        0 => format!(
                            "Se moverá el cuaderno «{name}» a la papelera. No tiene notas."
                        ),
                        1 => format!(
                            "Se moverá el cuaderno «{name}» a la papelera con su única nota. Se elimina esa nota."
                        ),
                        n => format!(
                            "Se moverá el cuaderno «{name}» a la papelera con sus {n} notas. Se eliminan todas sus notas."
                        ),
                    });
                    if dirty > 0 {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!(
                                "Hay {dirty} nota(s) con cambios sin guardar: se pierden."
                            ),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Mover todo a la papelera").clicked() {
                            action = Some(ConfirmAction::TrashNotebook);
                        }
                        if ui.button("Cancelar").clicked() {
                            action = Some(ConfirmAction::Cancel);
                        }
                    });
                }
            }
        });

        if action.is_none() && response.should_close() {
            action = Some(ConfirmAction::Cancel);
        }

        match action {
            Some(ConfirmAction::Cancel) => self.confirm = None,
            Some(ConfirmAction::SaveAndTrashNote) => {
                let Confirm::Note(id) = confirm else {
                    self.confirm = None;
                    return;
                };
                match self.save_note(id) {
                    Ok(()) => {
                        self.error = None;
                        if self.trash_note(id) {
                            self.confirm = None;
                        }
                    }
                    Err(err) => self.fail("No se pudo guardar", err.to_string()),
                }
            }
            Some(ConfirmAction::TrashNote) => {
                let Confirm::Note(id) = confirm else {
                    self.confirm = None;
                    return;
                };
                self.error = None;
                if self.trash_note(id) {
                    self.confirm = None;
                }
            }
            Some(ConfirmAction::TrashNotebook) => {
                let Confirm::Notebook(name) = confirm else {
                    self.confirm = None;
                    return;
                };
                match self.workspace.trash_notebook(&name) {
                    Ok(()) => {
                        self.error = None;
                        self.confirm = None;
                        self.sync_notebook();
                    }
                    Err(err) => self.fail("No se pudo mover el cuaderno", err.to_string()),
                }
            }
            None => {}
        }
    }

    fn notebook_prompt(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.prompt.clone() else {
            return;
        };
        let mut cancel = false;
        let mut submit = false;
        let error = self.prompt_error.clone();
        let creating = matches!(prompt, Prompt::CreateNotebook);

        let opacity = self.modal_opacity(ctx);
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::same(18));
        let (title, icon) = if creating {
            ("Nuevo cuaderno", Icon::Notebook)
        } else {
            ("Renombrar cuaderno", Icon::Pencil)
        };
        let response = egui::Modal::new(egui::Id::unique("cuaderno-nombre"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                ui.set_max_width(380.0);
                if modal_title(ui, icon, title, true) {
                    cancel = true;
                }
                ui.label("Nombre del cuaderno:");
                let text = ui.add(
                    egui::TextEdit::singleline(&mut self.prompt_text)
                        .hint_text("por ejemplo, personal")
                        .desired_width(f32::INFINITY),
                );
                if self.prompt_focus {
                    text.request_focus();
                    if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), text.id)
                    {
                        let end = egui::text::CCursor::new(self.prompt_text.chars().count());
                        state
                            .cursor
                            .set_char_range(Some(egui::text_selection::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                end,
                            )));
                        state.store(ui.ctx(), text.id);
                    }
                    self.prompt_focus = false;
                }
                if let Some(error) = error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if accent_button(ui, if creating { "Crear" } else { "Guardar" }).clicked() {
                        submit = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                });
                submit = submit || ui.input(|input| input.key_pressed(egui::Key::Enter));
            });

        if cancel || (response.should_close() && !submit) {
            self.prompt = None;
            self.prompt_error = None;
            return;
        }
        if !submit {
            return;
        }

        let title = self.prompt_text.trim();
        if title.is_empty() {
            self.prompt_error = Some("El nombre no puede estar vacío.".into());
            return;
        }
        let result = match &prompt {
            Prompt::CreateNotebook => self.workspace.create_notebook(title),
            Prompt::RenameNotebook(current) => self.workspace.rename_notebook(current, title),
        };
        let renamed_from = match &prompt {
            Prompt::RenameNotebook(current) => Some(current.clone()),
            Prompt::CreateNotebook => None,
        };
        match result {
            Ok(name) => {
                if creating {
                    self.notebook = Some(name);
                    self.sidebar = SidebarView::Notes;
                } else if renamed_from.as_deref() == self.notebook.as_deref() {
                    self.notebook = Some(name);
                }
                self.prompt = None;
                self.prompt_error = None;
                self.error = None;
            }
            Err(err) => {
                self.prompt_error = Some(format!("No se pudo guardar el cuaderno: {err}"));
            }
        }
    }

    fn unsaved_modal(&mut self, ctx: &egui::Context) {
        let Some((id, _)) = self.closing.question() else {
            return;
        };
        let Some(note) = self.workspace.note(id) else {
            self.closing.cancel();
            return;
        };

        let title = note.title.clone();
        let mut choice = None;

        let opacity = self.modal_opacity(ctx);
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::same(18));
        let response = egui::Modal::new(egui::Id::unique("cambios-sin-guardar"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                ui.set_max_width(380.0);
                if modal_title(ui, Icon::Warning, "Cambios sin guardar", true) {
                    choice = Some(Choice::Cancel);
                }
                ui.label(format!("«{title}» tiene cambios sin guardar."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if accent_button(ui, "Guardar").clicked() {
                        choice = Some(Choice::Save);
                    }
                    if ui.button("Descartar").clicked() {
                        choice = Some(Choice::Discard);
                    }
                    if ui.button("Cancelar").clicked() {
                        choice = Some(Choice::Cancel);
                    }
                });
            });

        if choice.is_none() && response.should_close() {
            choice = Some(Choice::Cancel);
        }

        match choice {
            Some(Choice::Save) => match self.save_note(id) {
                Ok(()) => {
                    self.error = None;
                    self.advance_resolved();
                }
                Err(err) => {
                    // Queda sucia y el modal sigue abierto para reintentar.
                    self.fail("No se pudo guardar", err.to_string());
                }
            },
            Some(Choice::Discard) => {
                self.workspace.clear_dirty(id);
                self.advance_resolved();
            }
            Some(Choice::Cancel) => self.closing.cancel(),
            None => {}
        }
    }

    fn error_modal(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.error.clone() else {
            return;
        };
        let mut close = false;
        let opacity = self.modal_opacity(ctx);
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::same(18));
        let response = egui::Modal::new(egui::Id::unique("error"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                ui.set_max_width(380.0);
                if modal_title(ui, Icon::Warning, &dialog.heading, true) {
                    close = true;
                }
                ui.label(&dialog.detail);
                ui.add_space(8.0);
                if accent_button(ui, "Cerrar").clicked() {
                    close = true;
                }
            });
        if close || response.should_close() {
            self.error = None;
        }
    }

    /// Modal de actualizaciones: buscar, instalar y reiniciar en un solo lugar.
    /// Mientras hay trabajo de red no se puede cerrar.
    fn update_modal(&mut self, ctx: &egui::Context) {
        if !self.update_modal {
            return;
        }
        let view = self.update.view();
        let busy = matches!(view, UpdateView::Checking | UpdateView::Installing);
        let current = update::CURRENT;
        let mut action = None;
        let mut close = false;

        let opacity = self.modal_opacity(ctx);
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(egui::Margin::same(18));
        let response = egui::Modal::new(egui::Id::unique("actualizaciones"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                ui.set_max_width(380.0);
                if modal_title(ui, Icon::Refresh, "Actualizaciones", !busy) {
                    close = true;
                }
                match &view {
                    UpdateView::Idle => {}
                    UpdateView::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Buscando actualizaciones…");
                        });
                    }
                    UpdateView::UpToDate => {
                        ui.label(format!("Ya tenés la última versión (v{current})."));
                    }
                    UpdateView::Available(tag) => {
                        ui.label(format!(
                            "Hay una versión nueva: {tag}. Tenés la v{current}."
                        ));
                    }
                    UpdateView::Installing => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Instalando actualización…");
                        });
                    }
                    UpdateView::Installed(tag) => {
                        ui.label(format!("Actualizado a {tag}."));
                    }
                    UpdateView::Failed(err) => {
                        ui.colored_label(ui.visuals().error_fg_color, err);
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let primary = match &view {
                        UpdateView::Available(_) => Some(("Actualizar", UpdateAction::Install)),
                        UpdateView::Installed(_) => {
                            Some(("Reiniciar ahora", UpdateAction::Restart))
                        }
                        _ => None,
                    };
                    if let Some((label, choice)) = primary
                        && accent_button(ui, label).clicked()
                    {
                        action = Some(choice);
                    }
                    if matches!(view, UpdateView::Failed(_)) && ui.button("Reintentar").clicked() {
                        action = Some(UpdateAction::Check);
                    }
                    if !busy && ui.button("Cerrar").clicked() {
                        close = true;
                    }
                });
            });

        // Se consulta siempre para consumir Esc; mientras trabaja, no cierra.
        if response.should_close() && !busy {
            close = true;
        }

        if close {
            self.update_modal = false;
            self.update = UpdateState::Idle;
        }
        match action {
            Some(UpdateAction::Check) => self.start_check(ctx),
            Some(UpdateAction::Install) => self.start_install(ctx),
            Some(UpdateAction::Restart) => {
                self.update_modal = false;
                self.request_restart();
            }
            None => {}
        }
    }

    /// Cuerpo de la UI, compartido entre eframe y los tests de `egui_kittest`.
    fn root_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();

        if self.applied_theme != Some(self.theme) {
            let previous = self.applied_theme.is_some();
            let old_canvas = style::canvas_color(ctx.global_style().visuals.dark_mode);
            style::install(&ctx, self.reduced_motion);
            ctx.set_theme(self.theme.preference());
            // El Ui raíz ya se creó con el estilo anterior; este frame también lo usa.
            *ui.style_mut() = (*ctx.global_style()).clone();
            self.applied_theme = Some(self.theme);
            if previous && !self.reduced_motion {
                self.theme_fade = Some((old_canvas, std::time::Instant::now()));
            }
        }
        if let Some(maximized) = ctx.input(|input| input.viewport().maximized) {
            self.maximized = maximized;
        }
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            self.resize_edges(&ctx, ui.max_rect(), pos);
        }

        self.rescan_on_focus(&ctx);
        self.handle_close_request(&ctx);
        self.poll_update(&ctx);

        match self.closing.take() {
            Some(Action::CloseWindow) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Some(Action::Relaunch) => self.relaunch(),
            None => {}
        }

        self.sync_format_undo();
        self.handle_shortcuts(&ctx);
        self.title_bar(ui);
        self.notes_panel(ui);
        self.editor_panel(ui);
        self.paint_hairlines(ui);

        let any_modal = self.confirm.is_some()
            || self.prompt.is_some()
            || self.error.is_some()
            || self.update_modal
            || self.closing.is_asking();
        if any_modal && !self.modal_was_open && !self.reduced_motion {
            self.modal_fade = Some(std::time::Instant::now());
        }
        if !any_modal {
            self.modal_fade = None;
        }
        self.modal_was_open = any_modal;

        self.paint_theme_fade(ui);
        self.delete_modal(&ctx);
        self.notebook_prompt(&ctx);
        self.unsaved_modal(&ctx);
        self.update_modal(&ctx);
        self.error_modal(&ctx);

        // Asegura el frame siguiente, donde se manda el `Close` real.
        if self.closing.is_pending() {
            ctx.request_repaint();
        }
    }

    /// Redimensionado por bordes: sin decoración nativa no hay manijas del compositor.
    fn resize_edges(&self, ctx: &egui::Context, rect: egui::Rect, pos: egui::Pos2) {
        if self.maximized {
            return;
        }
        const T: f32 = 6.0;
        let left = pos.x <= rect.left() + T;
        let right = pos.x >= rect.right() - T;
        let top = pos.y <= rect.top() + T;
        let bottom = pos.y >= rect.bottom() - T;

        use egui::{CursorIcon as Cursor, ResizeDirection as Dir};
        let (dir, cursor) = match (left, right, top, bottom) {
            (true, _, true, _) => (Dir::NorthWest, Cursor::ResizeNwSe),
            (_, true, true, _) => (Dir::NorthEast, Cursor::ResizeNeSw),
            (true, _, _, true) => (Dir::SouthWest, Cursor::ResizeNeSw),
            (_, true, _, true) => (Dir::SouthEast, Cursor::ResizeNwSe),
            (true, _, _, _) => (Dir::West, Cursor::ResizeHorizontal),
            (_, true, _, _) => (Dir::East, Cursor::ResizeHorizontal),
            (_, _, true, _) => (Dir::North, Cursor::ResizeVertical),
            (_, _, _, true) => (Dir::South, Cursor::ResizeVertical),
            _ => return,
        };

        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.root_ui(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let (tabs, active) = self.workspace.session();
        let persisted = Persisted {
            tabs,
            active,
            notebook: self.notebook.clone(),
            theme: self.theme,
            order: self.order,
            view_mode: self.mode,
            split_fraction: self.split_fraction,
            editor_zoom: self.editor_zoom,
        };
        eframe::set_value(storage, STORAGE_KEY, &persisted);
    }
}

/// Fila de título de un modal: ícono, encabezado y «×» opcional.
/// Devuelve si se pidió cerrar.
fn modal_title(ui: &mut egui::Ui, icon: Icon, title: &str, closable: bool) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        paint_icon(ui.painter(), icon, rect, ui.visuals().weak_text_color());
        ui.heading(title);
        if closable {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, 24.0, "Cerrar", false).clicked() {
                    close = true;
                }
            });
        }
    });
    close
}

/// Copia una imagen a `assets/` dentro de la nota y devuelve el enlace
/// relativo y el texto alternativo. Ante colisión suma `-2`, `-3`, …
fn copy_image_to_assets(note_dir: &Path, source: &Path) -> Result<(String, String), String> {
    let original = source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("imagen");
    let clean = store::sanitize_title(original);
    let clean = if clean.is_empty() {
        "imagen".to_owned()
    } else {
        clean
    };
    let path = Path::new(&clean);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("imagen")
        .to_owned();
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_owned);

    let assets = note_dir.join("assets");
    std::fs::create_dir_all(&assets).map_err(|err| err.to_string())?;

    let mut name = clean;
    let mut counter = 2;
    while assets.join(&name).exists() {
        name = match &extension {
            Some(extension) => format!("{stem}-{counter}.{extension}"),
            None => format!("{stem}-{counter}"),
        };
        counter += 1;
    }

    std::fs::copy(source, assets.join(&name)).map_err(|err| err.to_string())?;
    let alt = Path::new(&name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("imagen")
        .to_owned();
    Ok((format!("assets/{name}"), alt))
}

/// Abre una carpeta en el gestor de archivos; `gio` es el respaldo de `xdg-open`.
fn open_folder(path: &Path) -> std::io::Result<()> {
    if matches!(
        std::process::Command::new("xdg-open").arg(path).status(),
        Ok(status) if status.success()
    ) {
        return Ok(());
    }
    match std::process::Command::new("gio")
        .arg("open")
        .arg(path)
        .status()
    {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(std::io::Error::other(format!(
            "gio open terminó con {status}"
        ))),
        Err(err) => Err(err),
    }
}

enum NoteAction {
    Open,
    Rename,
    MoveTo(String),
    Share,
    OpenFolder,
    Delete,
}

enum NotebookAction {
    Rename,
    Delete,
}

/// Opciones de un cuaderno, compartidas por el click derecho y los 3 puntos.
fn notebook_menu(ui: &mut egui::Ui) -> Option<NotebookAction> {
    let mut action = None;
    if ui.button("Renombrar cuaderno…").clicked() {
        action = Some(NotebookAction::Rename);
    }
    if ui.button("Eliminar cuaderno…").clicked() {
        action = Some(NotebookAction::Delete);
    }
    if action.is_some() {
        ui.close();
    }
    action
}

/// Opciones de una nota, compartidas por el click derecho y el botón de 3 puntos.
fn note_menu(ui: &mut egui::Ui, notebook: &str, notebooks: &[String]) -> Option<NoteAction> {
    let mut action = None;
    if ui.button("Abrir").clicked() {
        action = Some(NoteAction::Open);
    }
    if ui.button("Renombrar").clicked() {
        action = Some(NoteAction::Rename);
    }
    if notebooks.len() > 1 {
        ui.menu_button("Mover a cuaderno", |ui| {
            for other in notebooks {
                if other != notebook && ui.button(other).clicked() {
                    action = Some(NoteAction::MoveTo(other.clone()));
                    ui.close();
                }
            }
        });
    }
    if ui.button("Compartir como .zip…").clicked() {
        action = Some(NoteAction::Share);
    }
    if ui.button("Abrir carpeta de la nota").clicked() {
        action = Some(NoteAction::OpenFolder);
    }
    ui.separator();
    if ui.button("Mover a papelera").clicked() {
        action = Some(NoteAction::Delete);
    }
    if action.is_some() {
        ui.close();
    }
    action
}

/// Acción del menú del editor que no vive dentro del texto.
#[derive(Clone, Copy)]
enum EditorAction {
    Share,
    OpenFolder,
}

struct EditorMenu {
    body_changed: bool,
    action: Option<EditorAction>,
}

/// Menú contextual del editor. Devuelve si el cuerpo cambió y si se pidió una acción.
fn editor_context_menu(
    response: &egui::Response,
    body: &mut String,
    menu_key: egui::Id,
) -> EditorMenu {
    use egui::TextBuffer as _;

    let mut changed = false;
    let mut acted = false;
    let mut action = None;

    response.context_menu(|ui| {
        let ctx = ui.ctx().clone();
        let id = response.id;
        let selection = ctx
            .data(|data| data.get_temp::<Option<egui::text_selection::CCursorRange>>(menu_key))
            .flatten();

        let Some(mut state) = egui::TextEdit::load_state(&ctx, id) else {
            return;
        };
        let cursor = state.cursor.char_range().unwrap_or_default();

        if ui
            .add_enabled(selection.is_some(), egui::Button::new("Cortar"))
            .clicked()
            && let Some(selection) = selection
        {
            ctx.copy_text(selection.slice_str(body).to_owned());
            let cursor = body.delete_selected(&selection);
            state
                .cursor
                .set_char_range(Some(egui::text_selection::CCursorRange::one(cursor)));
            changed = true;
            acted = true;
        }

        if ui
            .add_enabled(selection.is_some(), egui::Button::new("Copiar"))
            .clicked()
            && let Some(selection) = selection
        {
            ctx.copy_text(selection.slice_str(body).to_owned());
            state.cursor.set_char_range(Some(selection));
            acted = true;
        }

        if ui.button("Pegar").clicked()
            && let Some(text) = pasted_text()
        {
            let mut cursor = body.delete_selected(&selection.unwrap_or(cursor));
            body.insert_text_at(&mut cursor, &text, usize::MAX);
            state
                .cursor
                .set_char_range(Some(egui::text_selection::CCursorRange::one(cursor)));
            changed = true;
            acted = true;
        }

        if ui.button("Seleccionar todo").clicked() {
            state
                .cursor
                .set_char_range(Some(egui::text_selection::CCursorRange::select_all_str(
                    body,
                )));
            acted = true;
        }

        ui.separator();
        if ui.button("Compartir como .zip…").clicked() {
            action = Some(EditorAction::Share);
        }
        if ui.button("Abrir carpeta de la nota").clicked() {
            action = Some(EditorAction::OpenFolder);
        }

        if acted {
            state.store(&ctx, id);
        }
        if acted || action.is_some() {
            ui.close();
        }
    });

    if acted {
        response.request_focus();
    }
    EditorMenu {
        body_changed: changed,
        action,
    }
}

fn pasted_text() -> Option<String> {
    arboard::Clipboard::new()
        .ok()?
        .get_text()
        .ok()
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use egui::Pos2;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn seed(dir: &std::path::Path, notes: &[(&str, &str)]) {
        seed_in(dir, "general", notes);
    }

    fn seed_in(dir: &std::path::Path, notebook: &str, notes: &[(&str, &str)]) {
        let notebook_dir = dir.join(notebook);
        std::fs::create_dir_all(&notebook_dir).unwrap();
        std::fs::write(notebook_dir.join(".notebook"), "").unwrap();
        for (name, body) in notes {
            let path = notebook_dir.join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("note.md"), body).unwrap();
        }
    }

    fn harness(dir: &std::path::Path) -> Harness<'static, App> {
        harness_sized(dir, 1000.0, 700.0)
    }

    fn harness_sized(dir: &std::path::Path, width: f32, height: f32) -> Harness<'static, App> {
        let app = App::load(dir.to_path_buf());
        let mut harness = Harness::builder()
            .with_size(egui::vec2(width, height))
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut App| app.root_ui(ui), app);
        harness.run();
        harness
    }

    /// Id de la única nota del seed: los tests trabajan de a una.
    fn only_id(app: &App) -> NoteId {
        let ids = app.workspace.visible(Order::Alphabetical, "", "general");
        assert_eq!(ids.len(), 1, "el test espera una sola nota");
        ids[0]
    }

    fn only_note(app: &App) -> &store::Note {
        app.workspace.note(only_id(app)).unwrap()
    }

    /// Títulos visibles en orden alfabético.
    fn titles(app: &App) -> Vec<String> {
        app.workspace
            .visible(Order::Alphabetical, "", "general")
            .into_iter()
            .filter_map(|id| app.workspace.note(id))
            .map(|note| note.title.clone())
            .collect()
    }

    fn click(harness: &mut Harness<'static, App>, pos: Pos2) {
        harness.hover_at(pos);
        harness.drag_at(pos);
        harness.drop_at(pos);
        harness.run();
    }

    fn right_click(harness: &mut Harness<'static, App>, pos: Pos2) {
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::default(),
            });
        }
        harness.run();
    }

    #[test]
    fn abre_tab_al_clickear_la_fila() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();

        assert_eq!(
            h.state().workspace.tabs().len(),
            1,
            "la nota debería abrirse en un tab"
        );
        assert_eq!(titles(h.state()), ["nota-a"]);
    }

    #[test]
    fn cierra_un_tab_inactivo_desde_su_x() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n"), ("nota-b", "dos\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        h.get_by_label("nota-b").click();
        h.run();
        assert_eq!(h.state().workspace.tabs().len(), 2);

        // El label de la tab es el de más arriba; el de la lista está debajo.
        let tab = h
            .get_all_by_label("nota-a")
            .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .unwrap();
        h.hover_at(tab.rect().center());
        h.run();

        let closes = h.get_all_by_label("Cerrar tab").collect::<Vec<_>>();
        assert_eq!(
            closes.len(),
            2,
            "la X del tab inactivo debería verse al pasar el mouse"
        );
        let close = closes
            .iter()
            .min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
            .unwrap()
            .rect()
            .center();
        click(&mut h, close);

        assert_eq!(
            h.state().workspace.tabs().len(),
            1,
            "el tab inactivo debería cerrarse desde su X"
        );
    }

    #[test]
    fn primera_frame_con_nota_restaurada() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);

        // Sin `run()` previo: reproduce una sesión restaurada, donde el primer
        // frame ya dibuja el editor.
        let mut app = App::load(tmp.path().to_path_buf());
        let id = only_id(&app);
        app.workspace.open(id);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 700.0))
            .with_accessibility_check(false)
            .build_ui_state(|ui, app: &mut App| app.root_ui(ui), app);
        h.run();

        assert_eq!(h.state().workspace.tabs().len(), 1);
    }

    #[test]
    fn edita_y_guarda_con_ctrl_s() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        click(&mut h, Pos2::new(600.0, 300.0));
        h.event(egui::Event::Text("dos".to_owned()));
        h.run();

        assert!(
            h.state().workspace.is_dirty(only_id(h.state())),
            "escribir debería marcar la nota sucia"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("general/nota-a/note.md")).unwrap(),
            "uno\n",
            "no debería guardarse antes de Ctrl+S"
        );

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
        h.run();

        assert!(!h.state().workspace.is_dirty(only_id(h.state())));
        assert!(
            h.state().saved_flash.is_some(),
            "guardar debería disparar el destello"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("general/nota-a/note.md")).unwrap(),
            "uno\ndos"
        );
    }

    #[test]
    fn renombra_inline_desde_la_lista() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("sin-titulo", "cuerpo\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Más acciones").click();
        h.run();
        h.get_by_label("Renombrar").click();
        h.run();
        assert_eq!(h.state().workspace.editing(), Some(only_id(h.state())));

        h.event(egui::Event::Text("comprar pan".to_owned()));
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();

        assert!(tmp.path().join("general/comprar pan/note.md").is_file());
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("general/comprar pan/note.md")).unwrap(),
            "cuerpo\n",
            "renombrar no debe reescribir el cuerpo"
        );
        assert!(h.state().workspace.editing().is_none());
        assert_eq!(titles(h.state()), ["comprar pan"]);
    }

    #[test]
    fn ajustes_cambia_el_tema() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Ajustes").click();
        h.run();
        h.get_by_label("Tema").click();
        h.run();
        h.get_by_label("Oscuro").click();
        h.run();

        assert_eq!(h.state().theme, Theme::Dark);
        assert_eq!(
            h.ctx.options(|options| options.theme_preference),
            egui::ThemePreference::Dark
        );
    }

    #[test]
    fn ajustes_cambia_el_orden_de_la_lista() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "")]);
        std::thread::sleep(std::time::Duration::from_millis(20));
        seed(tmp.path(), &[("nota-b", "")]);
        let mut h = harness(tmp.path());

        assert!(
            h.get_by_label("nota-a").rect().top() < h.get_by_label("nota-b").rect().top(),
            "por defecto va alfabético"
        );

        h.get_by_label("Ajustes").click();
        h.run();
        h.get_by_label("Orden").click();
        h.run();
        h.get_by_label("Reciente").click();
        h.run();

        assert_eq!(h.state().order, Order::Recent);
        assert!(
            h.get_by_label("nota-b").rect().top() < h.get_by_label("nota-a").rect().top(),
            "la más reciente va arriba"
        );
    }

    #[test]
    fn ajustes_no_deja_actualizar_desde_un_build_de_desarrollo() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Ajustes").click();
        h.run();

        // Los tests corren desde `target/`: no hay binario instalado que reemplazar.
        assert_eq!(h.state().install_kind, InstallKind::Unsupported);
        h.get_by_label("Buscar actualizaciones").click();
        h.run();
        assert!(
            matches!(h.state().update, UpdateState::Idle),
            "el ítem deshabilitado no debe arrancar el chequeo"
        );
        assert!(!h.state().update_modal, "ni abrir el modal");
    }

    #[test]
    fn el_modal_de_actualizaciones_muestra_el_estado() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "")]);
        let mut h = harness(tmp.path());

        h.state_mut().update_modal = true;
        h.state_mut().update = UpdateState::Available(update::Release {
            tag: "v9.9.9".into(),
            deb_url: "https://example.com/notetake.deb".into(),
        });
        h.run();
        h.get_by_label("Actualizar");

        h.state_mut().update = UpdateState::Installed("v9.9.9".into());
        h.run();
        h.get_by_label("Reiniciar ahora");

        h.state_mut().update = UpdateState::Failed("sin red".into());
        h.run();
        h.get_by_label("Reintentar");

        h.state_mut().update = UpdateState::UpToDate;
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(!h.state().update_modal, "Esc oculta el modal");
        assert!(matches!(h.state().update, UpdateState::Idle));
    }

    #[test]
    fn esc_cancela_el_renombre() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Más acciones").click();
        h.run();
        h.get_by_label("Renombrar").click();
        h.run();
        h.event(egui::Event::Text("otro".to_owned()));
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();

        assert!(tmp.path().join("general/nota-a").is_dir());
        assert!(!tmp.path().join("otro").exists());
        assert_eq!(titles(h.state()), ["nota-a"]);
    }

    #[test]
    fn renombrar_conserva_los_cambios_sin_guardar() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        click(&mut h, Pos2::new(600.0, 300.0));
        h.event(egui::Event::Text("dos".to_owned()));
        h.run();
        assert!(h.state().workspace.is_dirty(only_id(h.state())));

        h.get_by_label("Más acciones").click();
        h.run();
        h.get_by_label("Renombrar").click();
        h.run();
        h.event(egui::Event::Text("nueva".to_owned()));
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();

        assert!(
            h.state().workspace.is_dirty(only_id(h.state())),
            "el renombre no debe limpiar el sucio"
        );
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
        h.run();
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("general/nueva/note.md")).unwrap(),
            "uno\ndos"
        );
    }

    #[test]
    fn nueva_nota_arranca_renombre() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[]);
        let mut h = harness(tmp.path());

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
        h.run();
        assert_eq!(h.state().workspace.editing(), Some(only_id(h.state())));
        assert_eq!(h.state().rename_text, "sin-titulo");

        h.event(egui::Event::Text("mi nota".to_owned()));
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();

        assert!(tmp.path().join("general/mi nota/note.md").is_file());
        assert!(!tmp.path().join("general/sin-titulo").exists());
    }

    #[test]
    fn busqueda_filtra_titulo_y_cuerpo() {
        let tmp = tempfile::tempdir().unwrap();
        seed(
            tmp.path(),
            &[
                ("comprar-cafe", "leche\n"),
                ("ideas", "una nota sobre cafe\n"),
            ],
        );
        let mut h = harness(tmp.path());

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        h.run();
        h.event(egui::Event::Text("cafe".to_owned()));
        h.run();

        assert_eq!(h.state().search, "cafe");
        // Ambos matchean: uno por título, otro por cuerpo.
        let visibles =
            h.state()
                .workspace
                .visible(Order::Alphabetical, &h.state().search, "general");
        assert_eq!(visibles.len(), 2);

        h.key_press(egui::Key::Escape);
        h.run();
        assert!(h.state().search.is_empty());
    }

    #[test]
    fn modal_al_cerrar_tab_sucio_y_descartar() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        click(&mut h, Pos2::new(600.0, 300.0));
        h.event(egui::Event::Text("cambio".to_owned()));
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
        h.run();

        assert!(
            h.query_by_label("Cambios sin guardar").is_some(),
            "el modal debería estar visible"
        );

        h.get_by_label("Descartar").click();
        h.run();

        assert!(
            h.state().workspace.tabs().is_empty(),
            "el tab debería cerrarse"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("general/nota-a/note.md")).unwrap(),
            "uno\n",
            "descartar no debe escribir en disco"
        );
    }

    #[test]
    fn modal_al_cerrar_tab_sucio_y_guardar() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        click(&mut h, Pos2::new(600.0, 300.0));
        h.event(egui::Event::Text("dos".to_owned()));
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
        h.run();

        h.get_by_label("Guardar").click();
        h.run();

        assert!(
            h.state().workspace.tabs().is_empty(),
            "guardar debería cerrar el tab"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("general/nota-a/note.md")).unwrap(),
            "uno\ndos"
        );
    }

    #[test]
    fn modal_cancelar_deja_el_tab_abierto_y_sucio() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        click(&mut h, Pos2::new(600.0, 300.0));
        h.event(egui::Event::Text("cambio".to_owned()));
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
        h.run();

        h.get_by_label("Cancelar").click();
        h.run();

        assert_eq!(h.state().workspace.tabs().len(), 1);
        assert!(h.state().workspace.is_dirty(only_id(h.state())));
    }

    #[test]
    fn modal_de_ventana_recorre_las_notas_sucias() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n"), ("nota-b", "dos\n")]);
        let mut h = harness(tmp.path());

        for nota in ["nota-a", "nota-b"] {
            h.get_by_label(nota).click();
            h.run();
            click(&mut h, Pos2::new(600.0, 300.0));
            h.event(egui::Event::Text("cambio".to_owned()));
            h.run();
        }

        click(&mut h, Pos2::new(983.0, 19.0));
        assert!(
            h.query_by_label("«nota-a» tiene cambios sin guardar.")
                .is_some(),
            "el modal debería empezar por el primer tab sucio"
        );

        h.get_by_label("Descartar").click();
        h.run();
        h.run();
        assert!(
            h.query_by_label("«nota-b» tiene cambios sin guardar.")
                .is_some(),
            "el modal debería seguir con la otra nota sucia"
        );

        h.get_by_label("Descartar").click();
        h.run();
        h.run();
        assert!(h.state().workspace.dirty_tab().is_none());
        assert!(h.query_by_label("Cambios sin guardar").is_none());
    }

    #[test]
    fn estado_vacio_sin_nota_abierta() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        assert!(h.query_by_label("Ninguna nota abierta").is_some());

        h.get_by_label("nota-a").click();
        h.run();

        assert!(h.query_by_label("Ninguna nota abierta").is_none());
    }

    #[test]
    fn estado_vacio_del_buscador() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        h.run();
        h.event(egui::Event::Text("zzz".to_owned()));
        h.run();

        assert!(h.query_by_label("Sin resultados para «zzz».").is_some());
    }

    #[test]
    fn menu_contextual_del_editor_corta_la_seleccion() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\ndos\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        let editor = Pos2::new(600.0, 300.0);
        click(&mut h, editor);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();

        right_click(&mut h, editor);
        let state = egui::TextEdit::load_state(&h.ctx, egui::Id::unique("cuerpo-editor")).unwrap();
        assert_eq!(
            state.cursor.char_range(),
            Some(egui::text_selection::CCursorRange::select_all_str(
                "uno\ndos\n"
            )),
            "el click derecho no debería perder la selección"
        );
        h.get_by_label("Cortar").click();
        h.run();

        assert!(
            only_note(h.state()).body.is_empty(),
            "cortar debería vaciar la selección completa"
        );
        assert!(
            h.state().workspace.is_dirty(only_id(h.state())),
            "cortar debería marcar la nota sucia"
        );
    }

    #[test]
    fn menu_contextual_de_la_lista_abre_la_nota() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click_secondary();
        h.run();
        h.get_by_label("Abrir").click();
        h.run();

        assert_eq!(
            h.state().workspace.tabs().len(),
            1,
            "el menú debería abrir la nota"
        );
    }

    #[test]
    fn menu_de_tres_puntos_despliega_las_acciones() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Más acciones").click();
        h.run();

        for label in ["Abrir", "Renombrar", "Mover a papelera"] {
            assert!(
                h.query_by_label(label).is_some(),
                "el menú debería ofrecer {label}"
            );
        }
    }

    #[test]
    fn elegir_cuaderno_filtra_las_notas() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        seed_in(tmp.path(), "trabajo", &[("nota-b", "dos\n")]);
        let mut h = harness(tmp.path());

        assert!(h.query_by_label("nota-a").is_some());
        assert!(h.query_by_label("nota-b").is_none());

        h.get_by_label("Cuadernos").click();
        h.run();
        h.get_by_label("trabajo").click();
        h.run();

        assert!(h.query_by_label("nota-a").is_none());
        assert!(h.query_by_label("nota-b").is_some());
    }

    #[test]
    fn volver_muestra_cuadernos_y_elegir_vuelve_a_notas() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        seed_in(tmp.path(), "trabajo", &[("nota-b", "dos\n")]);
        let mut h = harness(tmp.path());

        assert_eq!(h.state().sidebar, SidebarView::Notes);
        h.get_by_label("Cuadernos").click();
        h.run();

        assert_eq!(h.state().sidebar, SidebarView::Notebooks);
        assert!(h.query_by_label("nota-a").is_none());
        assert!(h.query_by_label("trabajo").is_some());

        h.get_by_label("trabajo").click();
        h.run();

        assert_eq!(h.state().sidebar, SidebarView::Notes);
        assert!(h.query_by_label("nota-b").is_some());
    }

    #[test]
    fn control_n_desde_cuadernos_vuelve_a_las_notas() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Cuadernos").click();
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
        h.run();

        assert_eq!(h.state().sidebar, SidebarView::Notes);
        assert_eq!(
            h.state()
                .workspace
                .visible(Order::Alphabetical, "", "general")
                .len(),
            2,
            "Ctrl+N debería crear la nota en el cuaderno actual"
        );
    }

    #[test]
    fn lista_de_cuadernos_muestra_contadores() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n"), ("nota-b", "dos\n")]);
        seed_in(tmp.path(), "trabajo", &[("nota-c", "tres\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Cuadernos").click();
        h.run();

        assert!(h.query_by_label("2 notas").is_some());
        assert!(h.query_by_label("1 nota").is_some());
    }

    #[test]
    fn busqueda_filtra_cuadernos() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        seed_in(tmp.path(), "trabajo", &[("nota-b", "dos\n")]);
        seed_in(tmp.path(), "ideas", &[("nota-c", "tres\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Cuadernos").click();
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        h.run();
        h.event(egui::Event::Text("tra".to_owned()));
        h.run();

        assert_eq!(h.state().search, "tra");
        assert!(h.query_by_label("trabajo").is_some());
        assert!(h.query_by_label("general").is_none());
        assert!(h.query_by_label("ideas").is_none());
    }

    #[test]
    fn cambiar_de_cuaderno_no_cierra_la_tab_activa() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        seed_in(tmp.path(), "trabajo", &[("nota-b", "dos\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        h.get_by_label("Cuadernos").click();
        h.run();
        h.get_by_label("trabajo").click();
        h.run();

        let ws = &h.state().workspace;
        assert_eq!(ws.tabs().len(), 1, "la tab abierta sigue viva");
        assert_eq!(
            ws.note(ws.active().unwrap()).unwrap().title,
            "nota-a",
            "la activa sigue siendo la nota del otro cuaderno"
        );
    }

    #[test]
    fn crear_cuaderno_desde_el_estado_vacio() {
        let tmp = tempfile::tempdir().unwrap();
        let mut h = harness(tmp.path());

        assert!(h.query_by_label("Todavía no hay cuadernos.").is_some());
        assert!(h.state().notebook.is_none());
        assert!(!tmp.path().join("general").exists());
        h.get_by_label("Crear cuaderno").click();
        h.run();
        h.event(egui::Event::Text("Personal".to_owned()));
        h.run();
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Crear")
            .click();
        h.run();

        assert!(tmp.path().join("Personal/.notebook").is_file());
        assert_eq!(h.state().notebook.as_deref(), Some("Personal"));

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
        h.run();
        assert_eq!(
            h.state()
                .workspace
                .visible(Order::Alphabetical, "", "Personal")
                .len(),
            1,
            "Ctrl+N debería crear la nota en el cuaderno elegido"
        );
    }

    #[test]
    fn mover_nota_entre_cuadernos_desde_el_menu() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        seed_in(tmp.path(), "trabajo", &[("nota-b", "dos\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click_secondary();
        h.run();
        h.get_by_label("Mover a cuaderno").click();
        h.run();
        h.get_by_label("trabajo").click();
        h.run();

        assert!(
            h.state()
                .workspace
                .visible(Order::Alphabetical, "", "general")
                .is_empty()
        );
        let titulos: Vec<String> = h
            .state()
            .workspace
            .visible(Order::Alphabetical, "", "trabajo")
            .into_iter()
            .filter_map(|id| h.state().workspace.note(id))
            .map(|note| note.title.clone())
            .collect();
        assert_eq!(titulos, ["nota-a", "nota-b"]);
    }

    #[test]
    fn borrar_nota_pide_confirmacion() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click_secondary();
        h.run();
        h.get_by_label("Mover a papelera").click();
        h.run();
        assert!(
            h.query_by_label_contains("se moverá a la papelera")
                .is_some(),
            "el modal debería pedir confirmación"
        );
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Cancelar")
            .click();
        h.run();
        assert!(tmp.path().join("general/nota-a").is_dir());

        h.get_by_label("nota-a").click_secondary();
        h.run();
        h.get_by_label("Mover a papelera").click();
        h.run();
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Mover a la papelera")
            .click();
        h.run();

        assert!(!tmp.path().join("general/nota-a").exists());
        assert!(tmp.path().join("_trash/nota-a").is_dir());
    }

    #[test]
    fn borrar_nota_sucia_permite_guardar_antes() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("nota-a").click();
        h.run();
        click(&mut h, Pos2::new(600.0, 300.0));
        h.event(egui::Event::Text("dos".to_owned()));
        h.run();

        let row = h
            .get_all_by_label_contains("nota-a")
            .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .unwrap();
        row.click_secondary();
        h.run();
        h.get_by_label("Mover a papelera").click();
        h.run();
        assert!(
            h.query_by_label_contains("tiene cambios sin guardar")
                .is_some(),
            "el modal debería avisar del cuerpo sin guardar"
        );
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Guardar y mover")
            .click();
        h.run();

        assert_eq!(
            std::fs::read_to_string(tmp.path().join("_trash/nota-a/note.md")).unwrap(),
            "uno\ndos"
        );
        assert!(h.state().workspace.tabs().is_empty());
    }

    #[test]
    fn borrar_cuaderno_avisa_que_elimina_todas_sus_notas() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n"), ("nota-b", "dos\n")]);
        let mut h = harness(tmp.path());

        h.get_by_label("Cuadernos").click();
        h.run();
        h.get_by_label("Más acciones").click();
        h.run();
        h.get_by_label("Eliminar cuaderno…").click();
        h.run();
        assert!(
            h.query_by_label_contains("Se eliminan todas sus notas")
                .is_some(),
            "el modal debería avisar que se eliminan todas las notas"
        );
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Cancelar")
            .click();
        h.run();
        assert!(tmp.path().join("general/nota-a").is_dir());

        h.get_by_label("Más acciones").click();
        h.run();
        h.get_by_label("Eliminar cuaderno…").click();
        h.run();
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Mover todo a la papelera")
            .click();
        h.run();

        assert!(!tmp.path().join("general").exists());
        assert!(tmp.path().join("_trash/general/nota-a").is_dir());
        assert!(h.state().notebook.is_none());
    }

    #[test]
    fn snapshot_tema_claro() {
        let tmp = tempfile::tempdir().unwrap();
        seed(
            tmp.path(),
            &[
                ("comprar-cafe", "Leche\nPan\n"),
                ("idea-app", "App de notas en Rust con egui.\n"),
                ("reunion-lunes", "Lunes 10:00\nMetricas del sprint\n"),
            ],
        );
        let app = App::load(tmp.path().to_path_buf());
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 700.0))
            .with_pixels_per_point(1.0)
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.root_ui(ui), app);
        h.run();

        h.get_by_label("comprar-cafe").click();
        h.run();
        h.get_by_label("Ajustes").click();
        h.run();
        h.get_by_label("Tema").click();
        h.run();
        h.get_by_label("Claro").click();
        h.run();

        let claro = h.render().expect("render wgpu");
        claro
            .save(std::env::temp_dir().join("kt-light.png"))
            .unwrap();
    }

    #[test]
    fn snapshot_estados_renderizados() {
        let tmp = tempfile::tempdir().unwrap();
        seed(
            tmp.path(),
            &[
                ("comprar-cafe", "Leche\nPan\n"),
                ("idea-app", "App de notas en Rust con egui.\n"),
                ("reunion-lunes", "Lunes 10:00\nMetricas del sprint\n"),
            ],
        );
        let app = App::load(tmp.path().to_path_buf());
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 700.0))
            .with_pixels_per_point(1.0)
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.root_ui(ui), app);
        h.run();

        h.get_by_label("comprar-cafe").click();
        h.run();
        click(&mut h, Pos2::new(600.0, 300.0));
        h.event(egui::Event::Text("texto sucio".to_owned()));
        h.run();
        let limpio = h.render().expect("render wgpu");
        limpio
            .save(std::env::temp_dir().join("kt-dirty.png"))
            .unwrap();

        let primero = h.get_all_by_label("Más acciones").next().unwrap();
        primero.click();
        h.run();
        h.get_by_label("Renombrar").click();
        h.run();
        let editando = h.render().expect("render wgpu");
        editando
            .save(std::env::temp_dir().join("kt-rename.png"))
            .unwrap();
        h.key_press(egui::Key::Escape);
        h.run();

        h.get_by_label("Cuadernos").click();
        h.run();
        let cuadernos = h.render().expect("render wgpu");
        cuadernos
            .save(std::env::temp_dir().join("kt-notebooks.png"))
            .unwrap();
        h.get_by_label("general").click();
        h.run();

        h.get_by_label("Ajustes").click();
        h.run();
        h.get_by_label("Tema").click();
        h.run();
        let menu = h.render().expect("render wgpu");
        menu.save(std::env::temp_dir().join("kt-menu.png")).unwrap();
        h.key_press(egui::Key::Escape);
        h.run();

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
        h.run();
        let modal = h.render().expect("render wgpu");
        modal
            .save(std::env::temp_dir().join("kt-modal.png"))
            .unwrap();
    }

    /// Abre la única nota y enfoca el editor.
    fn open_and_focus(h: &mut Harness<'static, App>) {
        h.get_by_label("nota-a").click();
        h.run();
        click(h, Pos2::new(600.0, 300.0));
    }

    #[test]
    fn barra_de_formato_aparece_solo_en_el_editor() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        assert!(h.query_by_label("Negrita (Ctrl+B)").is_some());

        h.key_press_modifiers(
            egui::Modifiers {
                command: true,
                shift: true,
                ..Default::default()
            },
            egui::Key::P,
        );
        h.run();

        assert!(
            h.query_by_label("Negrita (Ctrl+B)").is_none(),
            "en vista previa no hay barra de formato"
        );
    }

    #[test]
    fn en_vista_dividida_la_barra_queda_sobre_el_editor() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness_sized(tmp.path(), 1200.0, 800.0);
        open_and_focus(&mut h);

        h.get_by_label("Vista dividida (Ctrl+Shift+D)").click();
        h.run();
        assert_eq!(h.state().mode, ViewMode::Split);

        let button = h.get_by_label("Negrita (Ctrl+B)").rect();
        assert!(
            button.right() < 700.0,
            "la barra no debería invadir el preview: {button:?}"
        );
    }

    #[test]
    fn encabezados_despliega_los_seis_niveles() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        h.get_by_label("Encabezados (H1–H6)").click();
        h.run();

        assert!(h.query_by_label("# Encabezado 1").is_some());
        assert!(h.query_by_label("###### Encabezado 6").is_some());
    }

    #[test]
    fn elegir_un_encabezado_modifica_el_texto_seleccionado() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();
        h.get_by_label("Encabezados (H1–H6)").click();
        h.run();
        let option = h.get_by_label("## Encabezado 2").rect().center();
        click(&mut h, option);

        assert_eq!(only_note(h.state()).body, "## uno");
        assert!(
            h.state().workspace.is_dirty(only_id(h.state())),
            "aplicar formato debería marcar la nota sucia"
        );
    }

    #[test]
    fn negrita_de_la_barra_envuelve_la_seleccion() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();
        h.get_by_label("Negrita (Ctrl+B)").click();
        h.run();

        assert_eq!(only_note(h.state()).body, "**uno**");
    }

    #[test]
    fn atajo_ctrl_b_envuelve_la_seleccion() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::B);
        h.run();

        assert_eq!(only_note(h.state()).body, "**uno**");
    }

    #[test]
    fn ctrl_z_deshace_la_ultima_accion_de_formato() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();
        h.get_by_label("Negrita (Ctrl+B)").click();
        h.run();
        assert_eq!(only_note(h.state()).body, "**uno**");

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run();

        assert_eq!(only_note(h.state()).body, "uno");
        assert!(
            h.state().workspace.is_dirty(only_id(h.state())),
            "deshacer no borra los cambios sin guardar"
        );
    }

    #[test]
    fn boton_de_lista_convierte_y_alterna() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();
        h.get_by_label("Lista con viñetas").click();
        h.run();
        assert_eq!(only_note(h.state()).body, "- uno");

        h.get_by_label("Lista de tareas").click();
        h.run();
        assert_eq!(only_note(h.state()).body, "- [ ] uno");
    }

    #[test]
    fn barra_de_formato_tiene_nombres_accesibles() {
        let tmp = tempfile::tempdir().unwrap();
        seed(tmp.path(), &[("nota-a", "uno\n")]);
        let mut h = harness(tmp.path());
        open_and_focus(&mut h);

        for label in [
            "Negrita (Ctrl+B)",
            "Cursiva (Ctrl+I)",
            "Tachado",
            "Código en línea",
            "Enlace",
            "Imagen",
            "Cita",
            "Lista con viñetas",
            "Lista numerada",
            "Lista de tareas",
            "Bloque de código",
            "Tabla",
            "Separador horizontal",
        ] {
            assert!(
                h.query_by_label(label).is_some(),
                "falta el botón «{label}»"
            );
        }
    }
}
