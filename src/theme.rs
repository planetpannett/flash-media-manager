//! Colours and fonts.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke};

/// Name, colour, and a darker version for text on a light background.
pub const ACCENTS: [(&str, u32, u32); 5] = [
    ("Gold", 0xe5a00d, 0x805300),
    ("Blue", 0x5aa9ff, 0x1459b3),
    ("Green", 0x3ecf8e, 0x0b6b45),
    ("Purple", 0xac92ff, 0x6036c8),
    ("Pink", 0xff86a5, 0xb3204d),
];

pub const INK: Color32 = Color32::from_rgb(22, 17, 10);
pub const DANGER: Color32 = Color32::from_rgb(200, 55, 45);

pub fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

#[derive(Clone, Copy, PartialEq)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color32,
    pub side: Color32,
    pub field: Color32,
    pub seg: Color32,
    pub panel: Color32,
    pub line: Color32,
    pub row: Color32,
    pub text: Color32,
    pub soft: Color32,
    pub dim: Color32,
    pub on: Color32,
    pub red: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
}

pub fn palette(dark: bool, accent: usize) -> Pal {
    let a = ACCENTS.get(accent).unwrap_or(&ACCENTS[0]);
    let c = if dark {
        [0x080d18, 0x0b1220, 0x0d1525, 0x111a2c, 0x131d31, 0x33415f, 0x141e31, 0xe8edf8, 0xc3cde1, 0xa9b6d0, 0x24324f, 0xffb0a8]
    } else {
        [0xf6f8fc, 0xe9eef7, 0xffffff, 0xe3e9f4, 0xffffff, 0xb5c0d4, 0xdfe5f0, 0x131b2c, 0x36435c, 0x4b5872, 0xffffff, 0xa8261d]
    }
    .map(hex);
    Pal {
        dark,
        bg: c[0],
        side: c[1],
        field: c[2],
        seg: c[3],
        panel: c[4],
        line: c[5],
        row: c[6],
        text: c[7],
        soft: c[8],
        dim: c[9],
        on: c[10],
        red: c[11],
        accent: hex(a.1),
        accent_text: if dark { hex(a.1) } else { hex(a.2) },
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let dir = std::path::Path::new(&dir).join("Fonts");
    let mut names = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // Extra fonts so Japanese, Chinese and Korean titles show properly.
    for (n, file) in [("yu", "YuGothM.ttc"), ("msyh", "msyh.ttc"), ("malgun", "malgun.ttf")] {
        if let Ok(b) = std::fs::read(dir.join(file)) {
            f.font_data.insert(n.into(), egui::FontData::from_owned(b));
            names.push(n.into());
        }
    }
    let mut heavy = names.clone();
    for (n, file, list) in [("segoe", "segoeui.ttf", &mut names), ("segoe-bold", "seguisb.ttf", &mut heavy)] {
        if let Ok(b) = std::fs::read(dir.join(file)) {
            f.font_data.insert(n.into(), egui::FontData::from_owned(b));
            list.insert(0, n.into());
        }
    }
    f.families.insert(FontFamily::Proportional, names);
    f.families.insert(FontFamily::Name("bold".into()), heavy);
    ctx.set_fonts(f);
}

pub fn apply(ctx: &egui::Context, p: &Pal) {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.field;
    v.override_text_color = None;
    v.selection.bg_fill = p.accent.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.5_f32, p.accent_text);
    v.hyperlink_color = p.accent_text;
    v.window_rounding = Rounding::same(14.0);
    v.menu_rounding = Rounding::same(8.0);
    v.window_stroke = Stroke::new(1.0_f32, p.line);
    v.widgets.noninteractive.fg_stroke.color = p.text;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
    for (w, fill) in [
        (&mut v.widgets.inactive, p.field),
        (&mut v.widgets.hovered, p.seg),
        (&mut v.widgets.active, p.seg),
        (&mut v.widgets.open, p.seg),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0_f32, p.line);
        w.fg_stroke = Stroke::new(1.5_f32, p.text);
        w.rounding = Rounding::same(8.0);
        w.expansion = 0.0;
    }
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        use egui::TextStyle as T;
        s.interaction.selectable_labels = false;
        s.text_styles = [
            (T::Small, FontId::proportional(12.0)),
            (T::Body, FontId::proportional(14.0)),
            (T::Button, FontId::proportional(14.0)),
            (T::Heading, bold(28.0)),
            (T::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(16.0, 8.0);
        s.spacing.interact_size.y = 38.0;
        s.spacing.icon_width = 18.0;
        s.spacing.scroll = egui::style::ScrollStyle::solid();
    });
}
