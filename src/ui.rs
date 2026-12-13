//! Widgets dibujados a mano: íconos, botones y formato de texto.

use eframe::egui;

use crate::style;

/// Botón con el color de acento: la acción principal de un modal.
pub(crate) fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        let fg = egui::Color32::from_rgb(0xf7, 0xfb, 0xfb);
        widgets.inactive.weak_bg_fill = style::ACCENT;
        widgets.hovered.weak_bg_fill = style::ACCENT.gamma_multiply(1.15);
        widgets.active.weak_bg_fill = style::ACCENT.gamma_multiply(0.9);
        for widget in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            widget.fg_stroke = egui::Stroke::new(1.0, fg);
            widget.bg_stroke = egui::Stroke::NONE;
        }
        ui.button(text)
    })
    .inner
}

/// Texto con el punto de «sin guardar» al final, truncable como un solo bloque.
pub(crate) fn title_job(
    text: &str,
    color: egui::Color32,
    size: f32,
    dot: Option<egui::Color32>,
) -> egui::text::LayoutJob {
    let format = egui::TextFormat {
        font_id: egui::FontId::proportional(size),
        color,
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, format.clone());
    if let Some(dot) = dot {
        job.append(
            "  •",
            0.0,
            egui::TextFormat {
                color: dot,
                ..format
            },
        );
    }
    job
}

/// Igual que `snippet`, pero limpia las marcas básicas de markdown.
pub(crate) fn snippet_markdown(body: &str) -> String {
    let lines: Vec<String> = body
        .lines()
        .take(4)
        .map(clean_markdown_line)
        .filter(|line| !line.is_empty())
        .collect();
    snippet(&lines.join("\n"))
}

/// Quita encabezados, citas, viñetas y marcas inline de una línea.
fn clean_markdown_line(line: &str) -> String {
    let mut text = line.trim_start();
    while let Some(rest) = text.strip_prefix('#') {
        text = rest.trim_start();
    }
    while let Some(rest) = text.strip_prefix('>') {
        text = rest.trim_start();
    }
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = text.strip_prefix(marker) {
            text = rest;
            break;
        }
    }
    if let Some((number, rest)) = text.split_once(". ")
        && !number.is_empty()
        && number.chars().all(|ch| ch.is_ascii_digit())
    {
        text = rest;
    }

    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let image = bytes[i] == b'!' && bytes.get(i + 1) == Some(&b'[');
        if (image || bytes[i] == b'[')
            && let Some(close) = text[i..].find("](")
            && let Some(end) = text[i + close..].find(')')
        {
            let start = i + if image { 2 } else { 1 };
            out.push_str(&text[start..i + close]);
            i += close + end + 1;
            continue;
        }
        let ch = text[i..].chars().next().expect("índice en char boundary");
        if !matches!(ch, '*' | '_' | '`' | '~') {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out.trim().to_owned()
}

/// Primeras dos líneas del cuerpo, con espacios colapsados, recortadas para la fila.
pub(crate) fn snippet(body: &str) -> String {
    let text = body
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    if text.chars().count() > 90 {
        let mut short: String = text.chars().take(90).collect();
        short.push('…');
        short
    } else {
        text
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Menu,
    Plus,
    More,
    Close,
    Back,
    Trash,
    Minimize,
    Maximize,
    Restore,
    Split,
    Preview,
    Minus,
    Heading,
    Bold,
    Italic,
    Strikethrough,
    InlineCode,
    CodeBlock,
    BulletList,
    NumberedList,
    TaskList,
    Quote,
    Link,
    Image,
    Table,
    Rule,
    Search,
    Notebook,
    Folder,
    Note,
    Pencil,
    Warning,
    Refresh,
}

/// Interpola un color en sRGB, útil para fundidos de hover.
pub(crate) fn mix(from: egui::Color32, to: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    egui::Color32::from_rgba_unmultiplied(
        channel(from.r(), to.r()),
        channel(from.g(), to.g()),
        channel(from.b(), to.b()),
        channel(from.a(), to.a()),
    )
}

/// Progreso 0..1 de un hover/presión, suavizado por frame.
///
/// Arranca en el estado actual para no animar el primer frame, y usa
/// `style.animation_time` (cero con movimiento reducido).
pub(crate) fn hover_amount(ui: &egui::Ui, id: egui::Id, target: f32) -> f32 {
    let target = target.clamp(0.0, 1.0);
    let key = id.with("anim-hover");
    let duration = ui.style().animation_time;
    let current = ui
        .ctx()
        .data(|data| data.get_temp::<f32>(key))
        .unwrap_or(target);
    if duration <= 0.0 {
        ui.ctx().data_mut(|data| data.insert_temp(key, target));
        return target;
    }
    let dt = ui.ctx().input(|input| input.stable_dt).min(0.1);
    let step = dt / duration;
    let next = if current < target {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    };
    ui.ctx().data_mut(|data| data.insert_temp(key, next));
    if (next - target).abs() > 0.001 {
        ui.ctx().request_repaint();
    }
    next
}

/// Ícono decorativo centrado, para estados vacíos.
pub(crate) fn empty_icon(ui: &mut egui::Ui, icon: Icon, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    paint_icon(
        ui.painter(),
        icon,
        rect,
        ui.visuals().weak_text_color().gamma_multiply(0.65),
    );
}

/// Botón cuadrado con ícono dibujado (la fuente por defecto no tiene estos glifos).
pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    tooltip: &str,
    danger: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let target = if response.hovered() || response.is_pointer_button_down_on() {
        1.0
    } else {
        0.0
    };
    let t = hover_amount(ui, response.id, target);
    let base = ui.visuals().weak_text_color();
    let color = if danger && t > 0.5 {
        egui::Color32::WHITE
    } else if t > 0.0 {
        mix(ui.visuals().strong_text_color(), base, 1.0 - t)
    } else {
        base
    };
    if t > 0.001 {
        let fill = if danger {
            egui::Color32::from_rgb(190, 60, 55)
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        ui.painter()
            .rect_filled(rect, style::RADIUS_CONTROL, fill.gamma_multiply(t));
    }
    paint_icon(ui.painter(), icon, rect, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    response.on_hover_text(tooltip)
}

/// Botón de modo: el activo se pinta con el acento teal.
pub(crate) fn mode_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    tooltip: &str,
    active: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let target = if response.hovered() || response.is_pointer_button_down_on() {
        1.0
    } else {
        0.0
    };
    let hover = hover_amount(ui, response.id.with("hover"), target);
    let active_t = hover_amount(
        ui,
        response.id.with("activo"),
        if active { 1.0 } else { 0.0 },
    );
    let weak = ui.visuals().weak_text_color();
    let strong = ui.visuals().strong_text_color();
    let accent = style::accent(ui.visuals());
    let color = mix(mix(weak, strong, hover), accent, active_t);
    if hover > 0.001 {
        let fill = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter()
            .rect_filled(rect, style::RADIUS_CONTROL, fill.gamma_multiply(hover));
    }
    if active_t > 0.001 {
        let fill = style::active_fill(ui.visuals());
        ui.painter()
            .rect_filled(rect, style::RADIUS_CONTROL, fill.gamma_multiply(active_t));
    }
    paint_icon(ui.painter(), icon, rect, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    response.on_hover_text(tooltip)
}

/// Botón de ancho completo con ícono a la izquierda y texto alineado.
/// `label` es el nombre accesible cuando el texto visible no describe la acción.
pub(crate) fn nav_button(ui: &mut egui::Ui, icon: Icon, text: &str, label: &str) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
    let target = if response.hovered() { 1.0 } else { 0.0 };
    let t = hover_amount(ui, response.id, target);
    if t > 0.001 {
        ui.painter().rect_filled(
            rect,
            style::RADIUS_CONTROL,
            ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(t),
        );
    }
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 14.0, rect.center().y),
        egui::vec2(20.0, 20.0),
    );
    paint_icon(
        ui.painter(),
        icon,
        icon_rect,
        mix(ui.visuals().weak_text_color(), ui.visuals().text_color(), t),
    );
    ui.painter().text(
        egui::pos2(rect.left() + 28.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::TextStyle::Button.resolve(ui.style()),
        ui.visuals().text_color(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.on_hover_text(label)
}

/// Letra suelta centrada, para los íconos de B, H y S.
fn text_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    color: egui::Color32,
    text: &str,
) {
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(size * 0.62),
        color,
    );
}

pub(crate) fn paint_icon(
    painter: &egui::Painter,
    icon: Icon,
    rect: egui::Rect,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.5, color);
    let center = rect.center();
    let s = rect.width();

    match icon {
        Icon::Menu => {
            for i in -1..=1 {
                let y = center.y + i as f32 * s * 0.16;
                painter.line_segment(
                    [
                        egui::pos2(center.x - s * 0.22, y),
                        egui::pos2(center.x + s * 0.22, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::Close => {
            let r = s * 0.22;
            painter.line_segment(
                [center + egui::vec2(-r, -r), center + egui::vec2(r, r)],
                stroke,
            );
            painter.line_segment(
                [center + egui::vec2(r, -r), center + egui::vec2(-r, r)],
                stroke,
            );
        }
        Icon::Back => {
            let r = s * 0.18;
            painter.line_segment(
                [center + egui::vec2(r, -r), center + egui::vec2(-r, 0.0)],
                stroke,
            );
            painter.line_segment(
                [center + egui::vec2(-r, 0.0), center + egui::vec2(r, r)],
                stroke,
            );
        }
        Icon::Trash => {
            let r = s * 0.18;
            painter.line_segment(
                [
                    center + egui::vec2(-r * 1.3, -s * 0.16),
                    center + egui::vec2(r * 1.3, -s * 0.16),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-r * 0.45, -s * 0.22),
                    center + egui::vec2(r * 0.45, -s * 0.22),
                ],
                stroke,
            );
            let body = egui::Rect::from_min_max(
                egui::pos2(center.x - r, center.y - s * 0.09),
                egui::pos2(center.x + r, center.y + s * 0.22),
            );
            painter.rect_stroke(body, 1, stroke, egui::StrokeKind::Inside);
            for x in [-0.5, 0.5] {
                painter.line_segment(
                    [
                        egui::pos2(center.x + x * r, center.y - s * 0.02),
                        egui::pos2(center.x + x * r, center.y + s * 0.16),
                    ],
                    stroke,
                );
            }
        }
        Icon::Minimize => {
            painter.line_segment(
                [
                    center + egui::vec2(-s * 0.22, s * 0.06),
                    center + egui::vec2(s * 0.22, s * 0.06),
                ],
                stroke,
            );
        }
        Icon::Maximize => {
            painter.rect_stroke(
                egui::Rect::from_center_size(center, egui::vec2(s * 0.42, s * 0.42)),
                1,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Restore => {
            let size = egui::vec2(s * 0.34, s * 0.34);
            painter.rect_stroke(
                egui::Rect::from_center_size(center + egui::vec2(s * 0.09, s * 0.09), size),
                1,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                egui::Rect::from_center_size(center - egui::vec2(s * 0.09, s * 0.09), size),
                1,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Plus => {
            painter.line_segment(
                [
                    center + egui::vec2(-s * 0.18, 0.0),
                    center + egui::vec2(s * 0.18, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(0.0, -s * 0.18),
                    center + egui::vec2(0.0, s * 0.18),
                ],
                stroke,
            );
        }
        Icon::Minus => {
            painter.line_segment(
                [
                    center + egui::vec2(-s * 0.18, 0.0),
                    center + egui::vec2(s * 0.18, 0.0),
                ],
                stroke,
            );
        }
        Icon::More => {
            for i in -1..=1 {
                painter.circle_filled(
                    center + egui::vec2(0.0, i as f32 * s * 0.19),
                    s * 0.075,
                    color,
                );
            }
        }
        Icon::Split => {
            let rect = egui::Rect::from_center_size(center, egui::vec2(s * 0.42, s * 0.34));
            painter.rect_stroke(rect, 1, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    egui::pos2(center.x, rect.top()),
                    egui::pos2(center.x, rect.bottom()),
                ],
                stroke,
            );
        }
        Icon::Heading => {
            text_icon(painter, center, s, color, "H");
        }
        Icon::Bold => {
            text_icon(painter, center, s, color, "B");
        }
        Icon::Italic => {
            // Una «I» inclinada: dos remates y el trazo diagonal.
            let top = center.y - s * 0.2;
            let bottom = center.y + s * 0.2;
            let shift = s * 0.09;
            painter.line_segment(
                [
                    egui::pos2(center.x - s * 0.15 + shift, top),
                    egui::pos2(center.x + s * 0.16 + shift, top),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x - s * 0.16 - shift, bottom),
                    egui::pos2(center.x + s * 0.15 - shift, bottom),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x + s * 0.11 + shift, top),
                    egui::pos2(center.x - s * 0.11 - shift, bottom),
                ],
                stroke,
            );
        }
        Icon::Strikethrough => {
            text_icon(painter, center, s, color, "S");
            painter.line_segment(
                [
                    center + egui::vec2(-s * 0.22, 0.0),
                    center + egui::vec2(s * 0.22, 0.0),
                ],
                stroke,
            );
        }
        Icon::InlineCode => {
            let r = s * 0.12;
            painter.line_segment(
                [
                    center + egui::vec2(-r, -s * 0.15),
                    center + egui::vec2(-r * 2.0, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-r * 2.0, 0.0),
                    center + egui::vec2(-r, s * 0.15),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(r, -s * 0.15),
                    center + egui::vec2(r * 2.0, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(r * 2.0, 0.0),
                    center + egui::vec2(r, s * 0.15),
                ],
                stroke,
            );
        }
        Icon::CodeBlock => {
            let body = egui::Rect::from_center_size(center, egui::vec2(s * 0.44, s * 0.36));
            painter.rect_stroke(body, 2, stroke, egui::StrokeKind::Inside);
            let r = s * 0.07;
            painter.line_segment(
                [
                    center + egui::vec2(-r, -s * 0.08),
                    center + egui::vec2(-r * 1.8, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-r * 1.8, 0.0),
                    center + egui::vec2(-r, s * 0.08),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(r, -s * 0.08),
                    center + egui::vec2(r * 1.8, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(r * 1.8, 0.0),
                    center + egui::vec2(r, s * 0.08),
                ],
                stroke,
            );
        }
        Icon::BulletList => {
            for i in -1..=1 {
                let y = center.y + i as f32 * s * 0.17;
                painter.circle_filled(egui::pos2(center.x - s * 0.18, y), s * 0.045, color);
                painter.line_segment(
                    [
                        egui::pos2(center.x - s * 0.07, y),
                        egui::pos2(center.x + s * 0.22, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::NumberedList => {
            for i in -1..=1 {
                let y = center.y + i as f32 * s * 0.17;
                // El «1.» dibujado como trazo corto vertical y punto.
                painter.line_segment(
                    [
                        egui::pos2(center.x - s * 0.19, y - s * 0.05),
                        egui::pos2(center.x - s * 0.19, y + s * 0.05),
                    ],
                    stroke,
                );
                painter.circle_filled(
                    egui::pos2(center.x - s * 0.12, y + s * 0.05),
                    s * 0.02,
                    color,
                );
                painter.line_segment(
                    [
                        egui::pos2(center.x - s * 0.05, y),
                        egui::pos2(center.x + s * 0.22, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::TaskList => {
            let box_rect = egui::Rect::from_center_size(
                egui::pos2(center.x - s * 0.16, center.y - s * 0.17),
                egui::vec2(s * 0.17, s * 0.17),
            );
            painter.rect_stroke(box_rect, 1, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    egui::pos2(box_rect.left() + s * 0.03, box_rect.center().y),
                    egui::pos2(box_rect.center().x, box_rect.bottom() - s * 0.03),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(box_rect.center().x, box_rect.bottom() - s * 0.03),
                    egui::pos2(box_rect.right() - s * 0.02, box_rect.top() + s * 0.03),
                ],
                stroke,
            );
            for i in [0, 1] {
                let y = center.y + i as f32 * s * 0.17;
                painter.line_segment(
                    [
                        egui::pos2(center.x + s * 0.02, y),
                        egui::pos2(center.x + s * 0.22, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::Quote => {
            for x in [-0.2, -0.1] {
                painter.line_segment(
                    [
                        center + egui::vec2(s * x, -s * 0.16),
                        center + egui::vec2(s * x, s * 0.16),
                    ],
                    stroke,
                );
            }
            for i in [-1, 0, 1] {
                let y = center.y + i as f32 * s * 0.13;
                painter.line_segment(
                    [
                        egui::pos2(center.x - s * 0.01, y),
                        egui::pos2(center.x + s * 0.22, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::Link => {
            let left = egui::Rect::from_center_size(
                center + egui::vec2(-s * 0.09, 0.0),
                egui::vec2(s * 0.24, s * 0.16),
            );
            let right = egui::Rect::from_center_size(
                center + egui::vec2(s * 0.09, 0.0),
                egui::vec2(s * 0.24, s * 0.16),
            );
            painter.rect_stroke(left, 4, stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(right, 4, stroke, egui::StrokeKind::Inside);
        }
        Icon::Image => {
            let body = egui::Rect::from_center_size(center, egui::vec2(s * 0.46, s * 0.36));
            painter.rect_stroke(body, 2, stroke, egui::StrokeKind::Inside);
            painter.circle_filled(
                egui::pos2(body.right() - s * 0.1, body.top() + s * 0.09),
                s * 0.035,
                color,
            );
            painter.add(egui::Shape::line(
                vec![
                    egui::pos2(body.left() + s * 0.04, body.bottom() - s * 0.04),
                    egui::pos2(body.center().x, body.center().y),
                    egui::pos2(body.right() - s * 0.05, body.bottom() - s * 0.04),
                ],
                stroke,
            ));
        }
        Icon::Table => {
            let body = egui::Rect::from_center_size(center, egui::vec2(s * 0.46, s * 0.36));
            painter.rect_stroke(body, 1, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    egui::pos2(body.left(), body.top() + body.height() * 0.33),
                    egui::pos2(body.right(), body.top() + body.height() * 0.33),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(body.left(), body.top() + body.height() * 0.66),
                    egui::pos2(body.right(), body.top() + body.height() * 0.66),
                ],
                stroke,
            );
            for x in [0.33, 0.66] {
                painter.line_segment(
                    [
                        egui::pos2(body.left() + body.width() * x, body.top()),
                        egui::pos2(body.left() + body.width() * x, body.bottom()),
                    ],
                    stroke,
                );
            }
        }
        Icon::Rule => {
            painter.line_segment(
                [
                    center + egui::vec2(-s * 0.22, 0.0),
                    center + egui::vec2(s * 0.22, 0.0),
                ],
                stroke,
            );
            for dx in [-0.12, 0.0, 0.12] {
                painter.circle_filled(center + egui::vec2(s * dx, -s * 0.14), s * 0.028, color);
            }
        }
        Icon::Search => {
            let lens = center + egui::vec2(-s * 0.04, -s * 0.04);
            painter.circle_stroke(lens, s * 0.15, stroke);
            painter.line_segment(
                [
                    lens + egui::vec2(s * 0.11, s * 0.11),
                    center + egui::vec2(s * 0.2, s * 0.2),
                ],
                stroke,
            );
        }
        Icon::Notebook => {
            let body = egui::Rect::from_center_size(center, egui::vec2(s * 0.36, s * 0.42));
            painter.rect_stroke(body, 2, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    egui::pos2(body.left() + s * 0.08, body.top()),
                    egui::pos2(body.left() + s * 0.08, body.bottom()),
                ],
                stroke,
            );
            for dy in [0.04, 0.12] {
                painter.line_segment(
                    [
                        egui::pos2(body.left() + s * 0.14, center.y + s * dy),
                        egui::pos2(body.right() - s * 0.06, center.y + s * dy),
                    ],
                    stroke,
                );
            }
        }
        Icon::Folder => {
            let left = center.x - s * 0.21;
            let right = center.x + s * 0.21;
            let top = center.y - s * 0.16;
            let bottom = center.y + s * 0.17;
            let folder = vec![
                egui::pos2(left, top + s * 0.06),
                egui::pos2(left + s * 0.12, top + s * 0.06),
                egui::pos2(left + s * 0.16, top + s * 0.13),
                egui::pos2(right, top + s * 0.13),
                egui::pos2(right, bottom),
                egui::pos2(left, bottom),
            ];
            painter.add(egui::Shape::closed_line(folder, stroke));
        }
        Icon::Note => {
            let body = egui::Rect::from_center_size(center, egui::vec2(s * 0.34, s * 0.42));
            painter.rect_stroke(body, 2, stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    egui::pos2(body.right() - s * 0.1, body.top()),
                    egui::pos2(body.right() - s * 0.1, body.top() + s * 0.1),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(body.right() - s * 0.1, body.top() + s * 0.1),
                    egui::pos2(body.right(), body.top() + s * 0.1),
                ],
                stroke,
            );
            for dy in [0.06, 0.14] {
                painter.line_segment(
                    [
                        egui::pos2(body.left() + s * 0.06, center.y + s * dy),
                        egui::pos2(body.right() - s * 0.06, center.y + s * dy),
                    ],
                    stroke,
                );
            }
        }
        Icon::Pencil => {
            let body = vec![
                center + egui::vec2(-s * 0.18, s * 0.1),
                center + egui::vec2(s * 0.02, -s * 0.1),
                center + egui::vec2(s * 0.1, -s * 0.02),
                center + egui::vec2(-s * 0.1, s * 0.18),
            ];
            painter.add(egui::Shape::closed_line(body, stroke));
            let tip = vec![
                center + egui::vec2(-s * 0.18, s * 0.1),
                center + egui::vec2(-s * 0.1, s * 0.18),
                center + egui::vec2(-s * 0.23, s * 0.21),
            ];
            painter.add(egui::Shape::closed_line(tip, stroke));
        }
        Icon::Warning => {
            let triangle = vec![
                center + egui::vec2(0.0, -s * 0.2),
                center + egui::vec2(s * 0.2, s * 0.18),
                center + egui::vec2(-s * 0.2, s * 0.18),
            ];
            painter.add(egui::Shape::closed_line(triangle, stroke));
            painter.line_segment(
                [
                    center + egui::vec2(0.0, -s * 0.08),
                    center + egui::vec2(0.0, s * 0.03),
                ],
                stroke,
            );
            painter.circle_filled(center + egui::vec2(0.0, s * 0.11), s * 0.03, color);
        }
        Icon::Refresh => {
            let radius = s * 0.17;
            let mut points = Vec::with_capacity(12);
            for i in 0..=10 {
                let t = i as f32 / 10.0;
                let angle = -0.6 * std::f32::consts::PI + t * 1.55 * std::f32::consts::PI;
                points.push(center + egui::vec2(radius * angle.cos(), radius * angle.sin()));
            }
            painter.add(egui::Shape::line(points, stroke));
            let tip = center + egui::vec2(-radius * 0.55, -radius * 0.75);
            painter.line_segment([tip, tip + egui::vec2(s * 0.09, 0.0)], stroke);
            painter.line_segment([tip, tip + egui::vec2(0.0, s * 0.09)], stroke);
        }
        Icon::Preview => {
            let half_w = s * 0.24;
            let half_h = s * 0.15;
            let mut points = Vec::with_capacity(26);
            for i in 0..=12 {
                let t = i as f32 / 12.0;
                points.push(egui::pos2(
                    center.x - half_w + 2.0 * half_w * t,
                    center.y - half_h * (std::f32::consts::PI * t).sin(),
                ));
            }
            for i in 0..=12 {
                let t = i as f32 / 12.0;
                points.push(egui::pos2(
                    center.x + half_w - 2.0 * half_w * t,
                    center.y + half_h * (std::f32::consts::PI * t).sin(),
                ));
            }
            painter.add(egui::Shape::closed_line(points, stroke));
            painter.circle_stroke(center, s * 0.075, stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_junta_dos_lineas_y_colapsa_espacios() {
        assert_eq!(snippet("uno\n  dos   tres\ncuatro"), "uno dos tres");
    }

    #[test]
    fn snippet_vacio_no_falla() {
        assert_eq!(snippet(""), "");
    }

    #[test]
    fn snippet_recorta_a_90_con_puntos_suspensivos() {
        let largo = "a".repeat(200);
        let corto = snippet(&largo);
        assert_eq!(corto.chars().count(), 91);
        assert!(corto.ends_with('…'));
    }

    #[test]
    fn title_job_agrega_el_punto_solo_si_hay_color() {
        let color = egui::Color32::WHITE;
        assert_eq!(title_job("hola", color, 12.0, None).text, "hola");
        assert_eq!(title_job("hola", color, 12.0, Some(color)).text, "hola  •");
    }
}
