//! Custom borderless window chrome: the pixel-art title bar, edge resize
//! handles, marquee status ticker, and CRT scanline overlay that together
//! replace the native OS window frame.

use egui::viewport::{ResizeDirection, ViewportCommand};
use egui::{
    Color32, Context, CursorIcon, Id, Mesh, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    epaint::Vertex, pos2, vec2,
};

use super::theme::{self, palette};

pub const TITLE_BAR_H: f32 = 40.0;
pub const TICKER_H: f32 = 24.0;
const RESIZE_BORDER: f32 = 6.0;
const RESIZE_CORNER: f32 = 12.0;
/// Smallest window a drag-resize can reach, in points. Keep in sync with the
/// `min_inner_size` the windows are created with.
const MIN_INNER: egui::Vec2 = egui::Vec2::new(520.0, 420.0);

/// Paints a vertical linear-gradient rect from a list of `(t, color)` stops
/// (`t` in `0.0..=1.0`), approximating CSS `linear-gradient(...)`.
pub fn gradient_v(ui: &Ui, rect: Rect, stops: &[(f32, Color32)]) {
    let mut mesh = Mesh::default();
    for pair in stops.windows(2) {
        let (t0, c0) = pair[0];
        let (t1, c1) = pair[1];
        let y0 = rect.top() + rect.height() * t0;
        let y1 = rect.top() + rect.height() * t1;
        let base = mesh.vertices.len() as u32;
        mesh.vertices.push(Vertex::untextured(pos2(rect.left(), y0), c0));
        mesh.vertices.push(Vertex::untextured(pos2(rect.right(), y0), c0));
        mesh.vertices.push(Vertex::untextured(pos2(rect.right(), y1), c1));
        mesh.vertices.push(Vertex::untextured(pos2(rect.left(), y1), c1));
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    ui.painter().add(mesh);
}

/// A sparse dot-matrix over `rect`, echoing the mockup's `radial-gradient`
/// dot backgrounds (desktop wallpaper, sidebar, footer bands).
pub fn dot_field(ui: &Ui, rect: Rect, dot_color: Color32, step: f32) {
    let mut y = rect.top() + step * 0.5;
    while y < rect.bottom() {
        let mut x = rect.left() + step * 0.5;
        while x < rect.right() {
            ui.painter().circle_filled(pos2(x, y), 0.9, dot_color);
            x += step;
        }
        y += step;
    }
}

/// Subtle scanline overlay, echoing the mockup's CRT effect.
pub fn crt_overlay(ui: &Ui, rect: Rect) {
    let color = palette::shadow(22);
    let mut y = rect.top();
    while y < rect.bottom() {
        ui.painter()
            .line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, color));
        y += 3.0;
    }
}

/// Invisible drag strips along the edges/corners of `window_rect` that
/// begin a real native resize via [`ViewportCommand::BeginResize`].
pub fn resize_handles(ctx: &Context, ui: &mut Ui, window_rect: Rect) {
    let r = window_rect;
    let edges: [(Rect, ResizeDirection, CursorIcon); 8] = [
        (
            Rect::from_min_max(pos2(r.left() + RESIZE_CORNER, r.top()), pos2(r.right() - RESIZE_CORNER, r.top() + RESIZE_BORDER)),
            ResizeDirection::North,
            CursorIcon::ResizeNorth,
        ),
        (
            Rect::from_min_max(
                pos2(r.left() + RESIZE_CORNER, r.bottom() - RESIZE_BORDER),
                pos2(r.right() - RESIZE_CORNER, r.bottom()),
            ),
            ResizeDirection::South,
            CursorIcon::ResizeSouth,
        ),
        (
            Rect::from_min_max(pos2(r.left(), r.top() + RESIZE_CORNER), pos2(r.left() + RESIZE_BORDER, r.bottom() - RESIZE_CORNER)),
            ResizeDirection::West,
            CursorIcon::ResizeWest,
        ),
        (
            Rect::from_min_max(
                pos2(r.right() - RESIZE_BORDER, r.top() + RESIZE_CORNER),
                pos2(r.right(), r.bottom() - RESIZE_CORNER),
            ),
            ResizeDirection::East,
            CursorIcon::ResizeEast,
        ),
        (
            Rect::from_min_size(r.left_top(), vec2(RESIZE_CORNER, RESIZE_CORNER)),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNorthWest,
        ),
        (
            Rect::from_min_size(pos2(r.right() - RESIZE_CORNER, r.top()), vec2(RESIZE_CORNER, RESIZE_CORNER)),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNorthEast,
        ),
        (
            Rect::from_min_size(pos2(r.left(), r.bottom() - RESIZE_CORNER), vec2(RESIZE_CORNER, RESIZE_CORNER)),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeSouthWest,
        ),
        (
            Rect::from_min_size(pos2(r.right() - RESIZE_CORNER, r.bottom() - RESIZE_CORNER), vec2(RESIZE_CORNER, RESIZE_CORNER)),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeSouthEast,
        ),
    ];

    for (i, (edge_rect, direction, cursor)) in edges.into_iter().enumerate() {
        let id = Id::new("kotoba-resize").with(i);
        let response = ui.interact(edge_rect, id, Sense::drag());
        if response.hovered() || response.dragged() {
            ctx.set_cursor_icon(cursor);
        }
        if cfg!(target_os = "macos") {
            // winit's `drag_resize_window` is NotSupported on macOS, so the
            // native path below would silently do nothing there.
            manual_resize(ctx, &response, direction, id);
        } else if response.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

/// Drives a resize by hand from pointer motion. Everything is computed in
/// screen space: the window moves under the cursor when dragging its left or
/// top edge, so window-local coordinates would feed back into themselves.
fn manual_resize(ctx: &Context, response: &Response, direction: ResizeDirection, id: Id) {
    // Stored as an Option because egui's temp storage wants Default.
    type DragStart = Option<(Rect, Pos2)>;
    if response.drag_stopped() {
        ctx.data_mut(|d| d.insert_temp::<DragStart>(id, None));
        return;
    }
    let Some(inner) = ctx.input(|i| i.viewport().inner_rect) else {
        return;
    };
    let Some(local_pointer) = response.interact_pointer_pos() else {
        return;
    };
    let screen_pointer = inner.min + local_pointer.to_vec2();

    if response.drag_started() {
        ctx.data_mut(|d| d.insert_temp::<DragStart>(id, Some((inner, screen_pointer))));
        return;
    }
    if !response.dragged() {
        return;
    }
    let Some((start_rect, start_pointer)) =
        ctx.data(|d| d.get_temp::<DragStart>(id)).flatten()
    else {
        return;
    };
    let delta = screen_pointer - start_pointer;

    let mut target = start_rect;
    let moves_east = matches!(
        direction,
        ResizeDirection::East | ResizeDirection::NorthEast | ResizeDirection::SouthEast
    );
    let moves_west = matches!(
        direction,
        ResizeDirection::West | ResizeDirection::NorthWest | ResizeDirection::SouthWest
    );
    let moves_south = matches!(
        direction,
        ResizeDirection::South | ResizeDirection::SouthEast | ResizeDirection::SouthWest
    );
    let moves_north = matches!(
        direction,
        ResizeDirection::North | ResizeDirection::NorthEast | ResizeDirection::NorthWest
    );
    if moves_east {
        target.max.x = (start_rect.max.x + delta.x).max(start_rect.min.x + MIN_INNER.x);
    }
    if moves_west {
        target.min.x = (start_rect.min.x + delta.x).min(start_rect.max.x - MIN_INNER.x);
    }
    if moves_south {
        target.max.y = (start_rect.max.y + delta.y).max(start_rect.min.y + MIN_INNER.y);
    }
    if moves_north {
        target.min.y = (start_rect.min.y + delta.y).min(start_rect.max.y - MIN_INNER.y);
    }

    if target.size() != inner.size() {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(target.size()));
    }
    // Borderless windows have no frame, so outer position == inner position.
    if (moves_west || moves_north) && target.min != inner.min {
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(target.min));
    }
}

/// The pixel-art title bar: star badge, title, and real
/// minimize/maximize/close controls. Dragging the bar (outside the
/// buttons) moves the window; double-clicking toggles maximize.
pub fn title_bar(ctx: &Context, ui: &mut Ui, rect: Rect, title: &str) {
    gradient_v(ui, rect, &[(0.0, palette::TEAL_SKY), (0.55, palette::TEAL), (1.0, palette::TEAL_DEEP)]);
    ui.painter().line_segment(
        [pos2(rect.left(), rect.bottom() - 1.5), pos2(rect.right(), rect.bottom() - 1.5)],
        Stroke::new(3.0, palette::INK),
    );

    let drag_response = ui.interact(rect, Id::new("kotoba-title-bar"), Sense::click_and_drag());
    if drag_response.double_clicked() {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag_response.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }

    let icon_rect = Rect::from_min_size(pos2(rect.left() + 9.0, rect.center().y - 12.0), vec2(24.0, 24.0));
    ui.painter()
        .rect(icon_rect, 0, palette::PINK, Stroke::new(2.0, palette::INK), StrokeKind::Inside);
    ui.painter()
        .text(icon_rect.center(), egui::Align2::CENTER_CENTER, "★", theme::pixel(13.0), palette::CREAM);

    ui.painter().text(
        pos2(icon_rect.right() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        theme::pixel(18.0),
        palette::INK,
    );

    let button_size = vec2(26.0, 22.0);
    let gap = 5.0;
    let mut x = rect.right() - 9.0 - button_size.x;
    let close_rect = Rect::from_min_size(pos2(x, rect.center().y - button_size.y / 2.0), button_size);
    x -= button_size.x + gap;
    let maximize_rect = Rect::from_min_size(pos2(x, rect.center().y - button_size.y / 2.0), button_size);
    x -= button_size.x + gap;
    let minimize_rect = Rect::from_min_size(pos2(x, rect.center().y - button_size.y / 2.0), button_size);

    if window_control(ctx, ui, minimize_rect, "_", palette::YELLOW) {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if window_control(ctx, ui, maximize_rect, if maximized { "❐" } else { "□" }, palette::TEAL_LIGHT) {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if window_control(ctx, ui, close_rect, "×", palette::PINK) {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

fn window_control(ctx: &Context, ui: &mut Ui, rect: Rect, glyph: &str, bg: Color32) -> bool {
    let id = Id::new("kotoba-winctl").with(glyph).with(rect.left() as i32);
    let response = ui.interact(rect, id, Sense::click());
    let fill = if response.hovered() { lighten(bg) } else { bg };
    let text_color = if bg == palette::PINK { palette::CREAM } else { palette::INK };
    ui.painter()
        .rect(rect, 0, fill, Stroke::new(2.0, palette::INK), StrokeKind::Inside);
    ui.painter().text(
        rect.center() - vec2(0.0, 1.0),
        egui::Align2::CENTER_CENTER,
        glyph,
        theme::pixel(13.0),
        text_color,
    );
    if response.hovered() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    response.clicked()
}

fn lighten(c: Color32) -> Color32 {
    let f = |v: u8| -> u8 { (v as u16 + (255 - v as u16) / 3).min(255) as u8 };
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

/// A looping marquee ticker on an ink band, matching the mockup's status
/// strip. `time` should be `ctx.input(|i| i.time)`.
pub fn ticker(ui: &Ui, rect: Rect, text: &str, time: f64) {
    ui.painter().rect_filled(rect, 0, palette::INK);
    ui.painter().line_segment(
        [pos2(rect.left(), rect.bottom() - 1.5), pos2(rect.right(), rect.bottom() - 1.5)],
        Stroke::new(3.0, palette::INK),
    );

    let font = theme::pixel(14.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), palette::TEAL_LIGHT);
    let gap = 48.0;
    let period = galley.size().x + gap;
    if period <= 0.0 {
        return;
    }
    let speed = 42.0_f32;
    let offset = (time as f32 * speed).rem_euclid(period);

    let clipped = ui.painter().with_clip_rect(rect);
    let y = rect.center().y - galley.size().y / 2.0;
    let mut x = rect.left() - offset;
    while x < rect.right() {
        clipped.galley(pos2(x, y), galley.clone(), palette::TEAL_LIGHT);
        x += period;
    }
}

