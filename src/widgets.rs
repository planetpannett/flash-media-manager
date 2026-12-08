//! Buttons, switches and the window frame.

use crate::theme::{bold, Pal, DANGER, INK};
use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, FontId, Rect, Response, RichText, Sense, Stroke, Ui};

pub fn primary(ui: &mut Ui, p: &Pal, label: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(label).font(bold(14.0)).color(INK)).fill(p.accent).stroke(Stroke::NONE).min_size(vec2(0.0, 40.0)))
}

pub fn plain(ui: &mut Ui, p: &Pal, label: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(label).color(p.text)).fill(Color32::TRANSPARENT).min_size(vec2(0.0, 38.0)))
}

/// A button outlined in the accent colour.
pub fn outline(ui: &mut Ui, p: &Pal, label: &str) -> Response {
    let b = egui::Button::new(RichText::new(label).font(bold(14.0)).color(p.accent_text)).fill(Color32::TRANSPARENT);
    ui.add(b.stroke(Stroke::new(1.0_f32, p.accent_text)).min_size(vec2(0.0, 38.0)))
}

pub fn danger(ui: &mut Ui, label: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(label).font(bold(14.0)).color(Color32::WHITE)).fill(DANGER).stroke(Stroke::NONE).min_size(vec2(0.0, 40.0)))
}

/// A greyed-out button.
pub fn off(ui: &mut Ui, p: &Pal, label: &str) {
    let b = egui::Button::new(RichText::new(label).font(bold(14.0)).color(p.dim)).fill(p.seg).min_size(vec2(0.0, 40.0));
    ui.add_enabled(false, b);
}

/// Choices with a boxed number under each. Returns true when it changes.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, p: &Pal, value: &mut T, options: &[(T, &str)], counts: Option<[usize; 3]>) -> bool {
    let mut changed = false;
    let h = if counts.is_some() { 56.0 } else { 34.0 };
    egui::Frame::none().fill(p.seg).rounding(10.0).inner_margin(egui::Margin::same(4.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (n, (v, label)) in options.iter().enumerate() {
                let on = value == v;
                let c = if on { p.text } else { p.soft };
                let g = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(14.0), c);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 32.0, h), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, *label));
                let pt = ui.painter();
                if on {
                    pt.rect_filled(r, 7.0, p.on);
                }
                if resp.has_focus() {
                    pt.rect_stroke(r, 7.0, Stroke::new(1.5_f32, p.accent_text));
                }
                let y = if counts.is_some() { r.top() + 6.0 } else { r.center().y - g.size().y / 2.0 };
                pt.galley(pos2(r.center().x - g.size().x / 2.0, y), g, c);
                if let Some(k) = counts {
                    let (c, line) = if on { (p.accent_text, p.accent_text) } else { (p.soft, p.line) };
                    let g = pt.layout_no_wrap(k.get(n).copied().unwrap_or(0).to_string(), FontId::proportional(13.0), c);
                    let b = Rect::from_center_size(pos2(r.center().x, r.bottom() - 16.0), vec2((g.size().x + 14.0).max(24.0), 21.0));
                    pt.rect_stroke(b, 5.0, Stroke::new(1.0_f32, line));
                    pt.galley(b.center() - g.size() / 2.0, g, c);
                }
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// A row of choices where one is picked. Returns true when it changes.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, p: &Pal, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    egui::Frame::none().fill(p.seg).rounding(10.0).inner_margin(egui::Margin::same(4.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (v, label) in options {
                let on = value == v;
                let b = egui::Button::new(RichText::new(*label).color(if on { p.text } else { p.soft }))
                    .fill(if on { p.on } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .rounding(7.0)
                    .min_size(vec2(0.0, 34.0));
                if ui.add(b).clicked() && !on {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// An on/off switch with its label. Returns true when it changes.
pub fn switch(ui: &mut Ui, p: &Pal, on: &mut bool, label: &str) -> bool {
    let font = FontId::proportional(14.0);
    let text = ui.painter().layout(label.to_string(), font, p.text, (ui.available_width() - 54.0).max(60.0));
    let (r, resp) = ui.allocate_exact_size(vec2(54.0 + text.size().x, text.size().y.max(30.0)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, label));
    if resp.clicked() {
        *on = !*on;
    }
    let track = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(40.0, 22.0));
    let pt = ui.painter();
    if *on {
        pt.rect_filled(track, 11.0, p.accent);
        pt.circle_filled(pos2(track.right() - 11.0, track.center().y), 7.0, INK);
    } else {
        pt.rect_stroke(track.shrink(0.5), 11.0, Stroke::new(1.5_f32, p.dim));
        pt.circle_filled(pos2(track.left() + 11.0, track.center().y), 6.0, p.dim);
    }
    if resp.has_focus() {
        pt.rect_stroke(track.expand(3.0), 14.0, Stroke::new(1.5_f32, p.accent_text));
    }
    pt.galley(pos2(r.left() + 54.0, r.center().y - text.size().y / 2.0), text, p.text);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Text in a box, cut short with "…" if it doesn't fit.
pub fn cell(ui: &Ui, r: Rect, text: &str, font: FontId, colour: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width().max(1.0));
    let g = ui.painter().layout_job(job);
    let w = g.size().x;
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, colour);
    w
}

/// Drag to move the window, double-click to maximise.
pub fn drag_area(ui: &mut Ui, r: Rect, id: &str) {
    let d = ui.interact(r, egui::Id::new(id), Sense::click_and_drag());
    let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    if d.double_clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
    } else if d.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

/// Minimise, maximise and close, at the top right.
pub fn window_buttons(ui: &mut Ui, p: &Pal, full: Rect) {
    use egui::ViewportCommand as Cmd;
    let maximised = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    let w = 46.0;
    drag_area(ui, Rect::from_min_max(full.min, pos2(full.right() - 3.0 * w, full.bottom())), "drag_top");
    for n in 0..3 {
        let x = full.right() - w * (3 - n) as f32;
        let r = Rect::from_min_size(pos2(x, full.top()), vec2(w, full.height()));
        let name = ["Minimise", if maximised { "Restore" } else { "Maximise" }, "Close"][n];
        let resp = ui.interact(r, egui::Id::new(("window_button", n)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        let mut c = p.soft;
        if resp.hovered() {
            ui.painter().rect_filled(r, 0.0, if n == 2 { Color32::from_rgb(196, 43, 28) } else { p.seg });
            c = if n == 2 { Color32::WHITE } else { p.text };
        }
        let (s, m, k) = (Stroke::new(1.2_f32, c), r.center(), 5.0);
        let pt = ui.painter();
        match n {
            0 => drop(pt.line_segment([m + vec2(-k, 0.0), m + vec2(k, 0.0)], s)),
            1 => drop(pt.rect_stroke(Rect::from_center_size(m, vec2(2.0 * k, if maximised { 1.5 * k } else { 2.0 * k })), 0.0, s)),
            _ => {
                pt.line_segment([m + vec2(-k, -k), m + vec2(k, k)], s);
                pt.line_segment([m + vec2(k, -k), m + vec2(-k, k)], s);
            }
        }
        if resp.clicked() {
            ui.ctx().send_viewport_cmd(match n {
                0 => Cmd::Minimized(true),
                1 => Cmd::Maximized(!maximised),
                _ => Cmd::Close,
            });
        }
    }
}

/// Resize from the window's edges, as it has no Windows frame.
pub fn window_edges(ctx: &egui::Context, p: &Pal) {
    use egui::viewport::ResizeDirection as D;
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let r = ctx.screen_rect();
    ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("window_border")))
        .rect_stroke(r.shrink(0.5), 0.0, Stroke::new(1.0_f32, p.line));
    let Some(pt) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let m = 5.0;
    let side = (pt.x < r.left() + m, pt.x > r.right() - m, pt.y < r.top() + m, pt.y > r.bottom() - m);
    let (d, icon) = match side {
        (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeNeSw),
        (true, ..) => (D::West, CursorIcon::ResizeHorizontal),
        (_, true, ..) => (D::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (D::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (D::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(icon);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
    }
}
