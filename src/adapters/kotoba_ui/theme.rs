//! Y2K desktop-pixel visual theme for the settings window: palette, fonts,
//! and the hard-offset "shadow box" chrome used everywhere in place of
//! egui's default flat widgets.

use std::sync::Arc;

use egui::epaint::RectShape;
use egui::{
    Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect, Response, Shape,
    Stroke, StrokeKind, TextStyle, Ui, Vec2, pos2, vec2,
};

/// Colors lifted 1:1 from the kotoba Y2K mockup's hex values.
pub mod palette {
    use egui::Color32;

    pub const INK: Color32 = Color32::from_rgb(0x1B, 0x10, 0x30);
    pub const CREAM: Color32 = Color32::from_rgb(0xFF, 0xF7, 0xFB);
    pub const WHITE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);

    pub const TEAL: Color32 = Color32::from_rgb(0x39, 0xC5, 0xBB);
    pub const TEAL_LIGHT: Color32 = Color32::from_rgb(0xA8, 0xF0, 0xEC);
    pub const TEAL_BRIGHT: Color32 = Color32::from_rgb(0x7E, 0xE6, 0xE0);
    pub const TEAL_PALE: Color32 = Color32::from_rgb(0xEA, 0xFB, 0xFA);
    pub const TEAL_SKY: Color32 = Color32::from_rgb(0xBF, 0xF6, 0xF2);
    pub const TEAL_DEEP: Color32 = Color32::from_rgb(0x22, 0xA8, 0xA2);
    pub const TEAL_DARK: Color32 = Color32::from_rgb(0x1F, 0x8F, 0x8A);

    pub const PINK: Color32 = Color32::from_rgb(0xFF, 0x6F, 0xB5);
    pub const PINK_HOT: Color32 = Color32::from_rgb(0xFF, 0x3E, 0x9D);
    pub const PINK_DEEP: Color32 = Color32::from_rgb(0xE2, 0x4A, 0x97);
    pub const PINK_LIGHT: Color32 = Color32::from_rgb(0xFF, 0xB3, 0xDA);
    pub const PINK_PALE: Color32 = Color32::from_rgb(0xFF, 0xD9, 0xEE);
    pub const PINK_BLUSH: Color32 = Color32::from_rgb(0xFF, 0xE9, 0xF5);
    pub const PINK_MIST: Color32 = Color32::from_rgb(0xFF, 0xF0, 0xF8);
    pub const PINK_MIST_HOVER: Color32 = Color32::from_rgb(0xFF, 0xE1, 0xF1);

    pub const GREEN: Color32 = Color32::from_rgb(0x7D, 0xF9, 0xA0);
    pub const GREEN_HOVER: Color32 = Color32::from_rgb(0x5C, 0xE8, 0x86);

    pub const YELLOW: Color32 = Color32::from_rgb(0xFF, 0xE0, 0x66);

    pub const LAVENDER: Color32 = Color32::from_rgb(0xED, 0xE3, 0xF5);
    pub const LAVENDER_HOVER: Color32 = Color32::from_rgb(0xDC, 0xCC, 0xEC);
    pub const LAVENDER_LINE: Color32 = Color32::from_rgb(0xE0, 0xCE, 0xEC);

    pub const TEXT_LABEL: Color32 = Color32::from_rgb(0x5B, 0x3D, 0x6E);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x8A, 0x6B, 0x9C);
    pub const TEXT_SOFT: Color32 = Color32::from_rgb(0x7A, 0x5A, 0x8C);
    pub const TEXT_BODY: Color32 = Color32::from_rgb(0x33, 0x24, 0x4A);

    pub const RED_LINK: Color32 = Color32::from_rgb(0xD6, 0x00, 0x6E);

    pub fn shadow(alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(0x1B, 0x10, 0x30, alpha)
    }

    pub fn dot_pink(alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(0xFF, 0x6F, 0xB5, alpha)
    }
}

const DOTGOTHIC16: &[u8] = include_bytes!("../../../assets/fonts/DotGothic16-Regular.ttf");
const ZEN_MARU_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/ZenMaruGothic-Regular.ttf");
const ZEN_MARU_BOLD: &[u8] = include_bytes!("../../../assets/fonts/ZenMaruGothic-Bold.ttf");

pub fn pixel_family() -> FontFamily {
    FontFamily::Name(Arc::from("pixel"))
}

pub fn rounded_family() -> FontFamily {
    FontFamily::Name(Arc::from("rounded"))
}

pub fn rounded_bold_family() -> FontFamily {
    FontFamily::Name(Arc::from("rounded-bold"))
}

pub fn pixel(size: f32) -> FontId {
    FontId::new(size, pixel_family())
}

pub fn rounded(size: f32) -> FontId {
    FontId::new(size, rounded_family())
}

pub fn rounded_bold(size: f32) -> FontId {
    FontId::new(size, rounded_bold_family())
}

/// Registers the pixel/rounded font families and repoints egui's default
/// text styles at the pixel font, so built-in widgets (buttons, combo
/// boxes, checkboxes) read as DotGothic16 without per-widget overrides.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "dotgothic16".to_owned(),
        Arc::new(FontData::from_static(DOTGOTHIC16)),
    );
    fonts.font_data.insert(
        "zenmaru".to_owned(),
        Arc::new(FontData::from_static(ZEN_MARU_REGULAR)),
    );
    fonts.font_data.insert(
        "zenmaru-bold".to_owned(),
        Arc::new(FontData::from_static(ZEN_MARU_BOLD)),
    );

    // Neither DotGothic16 nor Zen Maru Gothic cover every symbol the UI
    // uses (▶, ❤, 🔒, …), so every named family falls back to egui's
    // built-in proportional/emoji fonts for whatever glyph is missing —
    // without this, a missing glyph renders as a bare "?" tofu box.
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let mut pixel_chain = vec!["dotgothic16".to_owned()];
    pixel_chain.extend(fallback.iter().cloned());
    fonts.families.insert(pixel_family(), pixel_chain);

    let mut rounded_chain = vec!["zenmaru".to_owned()];
    rounded_chain.extend(fallback.iter().cloned());
    fonts.families.insert(rounded_family(), rounded_chain);

    let mut rounded_bold_chain = vec!["zenmaru-bold".to_owned()];
    rounded_bold_chain.extend(fallback.iter().cloned());
    fonts.families.insert(rounded_bold_family(), rounded_bold_chain);

    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "dotgothic16".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "dotgothic16".to_owned());

    ctx.set_fonts(fonts);

    ctx.global_style_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, pixel(11.0)),
            (TextStyle::Body, pixel(15.0)),
            (TextStyle::Button, pixel(15.0)),
            (TextStyle::Heading, pixel(22.0)),
            (TextStyle::Monospace, pixel(14.0)),
        ]
        .into();

        let visuals = &mut style.visuals;
        visuals.window_fill = palette::CREAM;
        visuals.panel_fill = palette::CREAM;
        // Inputs draw on `extreme_bg_color`; pin it so the system light/dark
        // preference can't flip it under the fixed ink-on-cream palette.
        visuals.extreme_bg_color = palette::INK;
        visuals.override_text_color = Some(palette::INK);
        visuals.selection.bg_fill = palette::PINK;
        visuals.selection.stroke = Stroke::new(1.0, palette::INK);
        visuals.hyperlink_color = palette::RED_LINK;

        for widgets in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widgets.corner_radius = 0.into();
            widgets.bg_stroke = Stroke::new(2.0, palette::INK);
            widgets.fg_stroke = Stroke::new(1.0, palette::INK);
        }
        visuals.widgets.noninteractive.bg_fill = palette::CREAM;
        visuals.widgets.noninteractive.weak_bg_fill = palette::CREAM;
        visuals.widgets.inactive.bg_fill = palette::WHITE;
        visuals.widgets.inactive.weak_bg_fill = palette::WHITE;
        visuals.widgets.hovered.bg_fill = palette::TEAL_LIGHT;
        visuals.widgets.hovered.weak_bg_fill = palette::TEAL_LIGHT;
        visuals.widgets.active.bg_fill = palette::PINK_PALE;
        visuals.widgets.active.weak_bg_fill = palette::PINK_PALE;
        visuals.widgets.open.bg_fill = palette::TEAL_LIGHT;
        visuals.widgets.open.weak_bg_fill = palette::TEAL_LIGHT;

        style.spacing.item_spacing = vec2(9.0, 9.0);
        style.spacing.button_padding = vec2(10.0, 6.0);
    });
}

/// Paints a hard-edged offset "shadow" behind `rect`, replicating CSS
/// `box-shadow: Npx Npx 0 color` (no blur, no spread).
pub fn paint_shadow(ui: &Ui, rect: Rect, offset: Vec2, color: Color32) {
    ui.painter()
        .rect_filled(rect.translate(offset), 0, color);
}

/// Paints an ink-bordered, filled rect. Callers that also want a shadow
/// should call [`paint_shadow`] first so it lands behind this fill.
pub fn paint_panel(ui: &Ui, rect: Rect, fill: Color32, border: f32) {
    ui.painter().rect(
        rect,
        0,
        fill,
        Stroke::new(border, palette::INK),
        StrokeKind::Inside,
    );
}

/// A bordered, drop-shadowed card. Reserves shadow space in the layout via
/// `outer_margin` and back-fills the shadow/background shapes behind the
/// content once its final size is known (egui's reserve-then-`set` idiom).
pub fn card<R>(
    ui: &mut Ui,
    fill: Color32,
    border: f32,
    shadow: Vec2,
    shadow_color: Color32,
    inner_margin: Margin,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> (Response, R) {
    let shadow_idx = ui.painter().add(Shape::Noop);
    let bg_idx = ui.painter().add(Shape::Noop);

    let outer_margin = Margin {
        left: 0,
        top: 0,
        right: shadow.x as i8,
        bottom: shadow.y as i8,
    };

    let frame = egui::Frame::new()
        .fill(Color32::TRANSPARENT)
        .inner_margin(inner_margin)
        .outer_margin(outer_margin);
    let inner = frame.show(ui, add_contents);

    let rect = inner.response.rect;
    if shadow != Vec2::ZERO {
        ui.painter()
            .set(shadow_idx, Shape::rect_filled(rect.translate(shadow), 0, shadow_color));
    }
    ui.painter().set(
        bg_idx,
        RectShape::new(rect, 0, fill, Stroke::new(border, palette::INK), StrokeKind::Inside),
    );

    (inner.response, inner.inner)
}

/// A small header strip (used atop nav/mascot/status cards): ink fill,
/// colored text, e.g. "☆ NAVIGATION ☆".
pub fn strip_header(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, size: f32) {
    egui::Frame::new()
        .fill(bg)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(pixel(size)).color(fg));
        });
}

/// A clickable pixel button: ink border, flat fill, offset shadow, hover
/// swap. Returns the click response.
pub fn button(ui: &mut Ui, text: &str, fill: Color32, hover: Color32, text_color: Color32) -> Response {
    button_sized(ui, text, 15.0, fill, hover, text_color, vec2(3.0, 3.0))
}

pub fn button_sized(
    ui: &mut Ui,
    text: &str,
    font_size: f32,
    fill: Color32,
    hover: Color32,
    text_color: Color32,
    shadow: Vec2,
) -> Response {
    let shadow_idx = ui.painter().add(Shape::Noop);
    let bg_idx = ui.painter().add(Shape::Noop);

    let galley = ui.painter().layout_no_wrap(text.to_owned(), pixel(font_size), text_color);
    let padding = vec2(12.0, 8.0);
    let size = galley.size() + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(size + vec2(shadow.x, shadow.y), egui::Sense::click());
    let btn_rect = Rect::from_min_size(rect.min, size);

    let bg = if response.hovered() { hover } else { fill };
    if shadow != Vec2::ZERO {
        ui.painter()
            .set(shadow_idx, Shape::rect_filled(btn_rect.translate(shadow), 0, palette::shadow(255)));
    }
    ui.painter().set(
        bg_idx,
        RectShape::new(btn_rect, 0, bg, Stroke::new(2.0, palette::INK), StrokeKind::Inside),
    );
    ui.painter()
        .galley(btn_rect.center() - galley.size() / 2.0, galley, text_color);

    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// A green "OK!" / yellow "!" validity badge, mirroring the mockup's inline
/// field validators.
pub fn ok_badge(ui: &mut Ui, ok: bool) {
    let (bg, text) = if ok {
        (palette::GREEN, "OK!")
    } else {
        (palette::YELLOW, "!")
    };
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(2.0, palette::INK))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(pixel(12.0)).color(palette::INK));
        });
}

/// A checkbox-shaped toggle row: ink-bordered mark box + label, matching
/// the mockup's "✔ tell the AI which game is focused" rows. Returns true
/// if clicked this frame.
pub fn toggle_row(ui: &mut Ui, checked: bool, label: &str) -> bool {
    let id = ui.id().with(("toggle-row", label));
    let probe = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 46.0));
    let fill = if ui.rect_contains_pointer(probe) {
        palette::PINK_MIST_HOVER
    } else {
        palette::PINK_MIST
    };

    let (response, ()) = card(
        ui,
        fill,
        2.0,
        vec2(4.0, 4.0),
        palette::shadow(255),
        Margin::symmetric(12, 10),
        |ui| {
            ui.horizontal(|ui| {
                let mark_size = vec2(26.0, 26.0);
                let (mark_rect, _) = ui.allocate_exact_size(mark_size, egui::Sense::hover());
                ui.painter().rect(
                    mark_rect,
                    0,
                    palette::WHITE,
                    Stroke::new(2.0, palette::INK),
                    StrokeKind::Inside,
                );
                if checked {
                    ui.painter().text(
                        mark_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "✔",
                        pixel(17.0),
                        palette::PINK_HOT,
                    );
                }
                ui.label(egui::RichText::new(label).font(pixel(16.0)).color(palette::INK));
            });
        },
    );

    let interact = ui.interact(response.rect, id, egui::Sense::click());
    if interact.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    interact.clicked()
}

/// Paints a horizontal dotted rule, e.g. under a section heading.
pub fn dotted_hline(ui: &Ui, y: f32, x0: f32, x1: f32, color: Color32, dot: f32, gap: f32) {
    let painter = ui.painter();
    let mut x = x0;
    while x < x1 {
        painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(dot, dot)), 0, color);
        x += dot + gap;
    }
}

/// Paints a dashed rect border, e.g. the mascot drop-zone frame.
pub fn dashed_rect(ui: &Ui, rect: Rect, color: Color32, width: f32, dash: f32, gap: f32) {
    let painter = ui.painter();
    let mut x = rect.left();
    while x < rect.right() {
        let x1 = (x + dash).min(rect.right());
        painter.line_segment([pos2(x, rect.top()), pos2(x1, rect.top())], Stroke::new(width, color));
        painter.line_segment(
            [pos2(x, rect.bottom()), pos2(x1, rect.bottom())],
            Stroke::new(width, color),
        );
        x += dash + gap;
    }
    let mut y = rect.top();
    while y < rect.bottom() {
        let y1 = (y + dash).min(rect.bottom());
        painter.line_segment([pos2(rect.left(), y), pos2(rect.left(), y1)], Stroke::new(width, color));
        painter.line_segment(
            [pos2(rect.right(), y), pos2(rect.right(), y1)],
            Stroke::new(width, color),
        );
        y += dash + gap;
    }
}

/// A section header: "▼ Title" in the pixel font plus a small rounded
/// Japanese caption, underlined with a dotted rule.
pub fn section_title(ui: &mut Ui, title: &str, caption: &str) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("▼ {title}"))
                .font(pixel(26.0))
                .color(palette::INK),
        );
        ui.label(
            egui::RichText::new(caption)
                .font(rounded(13.0))
                .color(palette::TEXT_MUTED),
        );
    });
    let rect = ui.min_rect();
    let y = ui.cursor().top() + 4.0;
    let x1 = ui.max_rect().right();
    dotted_hline(ui, y, rect.left(), x1, palette::INK, 2.5, 4.0);
    ui.add_space(11.0);
}

/// A right-aligned field label sized to line up in the mockup's
/// `150px 1fr` label/control grid.
pub fn field_label(ui: &mut Ui, text: &str) {
    ui.allocate_ui_with_layout(vec2(150.0, 0.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.label(egui::RichText::new(text).font(pixel(15.0)).color(palette::TEXT_LABEL));
    });
}
