use egui::{
    Color32, CornerRadius, CursorIcon, Key, Pos2, Rect, ResizeDirection, Role, Sense, Stroke,
    StrokeKind, Ui, ViewportCommand, WidgetInfo, pos2, vec2,
};

use crate::brand;
use crate::i18n::{Language, pick};
use crate::icons::{self, Icon};
use crate::theme::{Palette, ThemeMode};

pub const TITLEBAR_H: f32 = 44.0;
const CAPTION_W: f32 = 46.0;
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

#[derive(Clone, Copy, Debug)]
pub struct TitleBarOptions {
    pub pad: f32,
    pub window_controls: bool,
    pub theme_toggle: Option<ThemeMode>,
    pub mode: ThemeMode,
    pub lang: Language,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TitleBarEvents {
    pub theme_clicked: bool,
}

fn caption_button(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    label: &str,
    pal: &Palette,
    close: bool,
    enabled: bool,
) -> bool {
    let id = ui.scope_id().with((
        "caption-btn",
        label,
        rect.left().to_bits(),
        rect.top().to_bits(),
    ));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(rect, id, sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), hovered, 0.1);
    let active_t = hover_t.max(if pressed { 0.8 } else { 0.0 });

    if active_t > 0.0 {
        let fill = if close {
            Color32::from_rgba_unmultiplied(
                CLOSE_HOVER.r(),
                CLOSE_HOVER.g(),
                CLOSE_HOVER.b(),
                (255.0 * active_t) as u8,
            )
        } else {
            Color32::from_rgba_unmultiplied(
                pal.surface_hover.r(),
                pal.surface_hover.g(),
                pal.surface_hover.b(),
                (255.0 * active_t) as u8,
            )
        };
        ui.painter().rect_filled(rect, CornerRadius::same(0), fill);
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(4),
            Stroke::new(1.5, pal.accent),
            StrokeKind::Inside,
        );
    }
    let icon_color = if close && hovered {
        Color32::WHITE
    } else if hovered {
        pal.text
    } else {
        pal.text_secondary
    };
    let icon_size = if matches!(icon, Icon::Minimize | Icon::Maximize | Icon::Restore) {
        12.0
    } else {
        14.0
    };
    let icon_rect = Rect::from_center_size(rect.center(), vec2(icon_size, icon_size));
    icons::paint(ui.painter(), icon, icon_rect, icon_color);

    let activated = enabled
        && (response.clicked()
            || (response.has_focus()
                && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space))));
    if activated {
        response.request_focus();
    }
    if enabled {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    response.on_hover_text(label);
    activated
}

fn toggle_maximize(ctx: &egui::Context) {
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
}

/// Draws the shared frameless title bar with the RustLoad mark.
pub fn draw_title_bar(
    ui: &mut Ui,
    area: Rect,
    pal: &Palette,
    opts: TitleBarOptions,
) -> TitleBarEvents {
    let mut events = TitleBarEvents::default();
    let enabled = ui.is_enabled();
    let ctx = ui.ctx().clone();
    let bar = Rect::from_min_max(area.min, pos2(area.right(), area.top() + TITLEBAR_H));

    ui.painter().line_segment(
        [
            pos2(area.left(), bar.bottom()),
            pos2(area.right(), bar.bottom()),
        ],
        Stroke::new(1.0, pal.border),
    );

    let mut controls_left = area.right();
    if opts.window_controls {
        let close_rect = Rect::from_min_size(
            pos2(area.right() - CAPTION_W, bar.top()),
            vec2(CAPTION_W, TITLEBAR_H),
        );
        controls_left = close_rect.left();
        if caption_button(
            ui,
            close_rect,
            Icon::Close,
            pick(opts.lang, "Закрыть окно", "Close window"),
            pal,
            true,
            enabled,
        ) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let max_rect = Rect::from_min_size(
            pos2(controls_left - CAPTION_W, bar.top()),
            vec2(CAPTION_W, TITLEBAR_H),
        );
        controls_left = max_rect.left();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let (max_icon, max_label) = if maximized {
            (
                Icon::Restore,
                pick(opts.lang, "Восстановить окно", "Restore window"),
            )
        } else {
            (
                Icon::Maximize,
                pick(opts.lang, "Развернуть окно", "Maximize window"),
            )
        };
        if caption_button(ui, max_rect, max_icon, max_label, pal, false, enabled) {
            toggle_maximize(&ctx);
        }
        let min_rect = Rect::from_min_size(
            pos2(controls_left - CAPTION_W, bar.top()),
            vec2(CAPTION_W, TITLEBAR_H),
        );
        controls_left = min_rect.left();
        if caption_button(
            ui,
            min_rect,
            Icon::Minimize,
            pick(opts.lang, "Свернуть окно", "Minimize window"),
            pal,
            false,
            enabled,
        ) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    } else if let Some(theme) = opts.theme_toggle {
        let theme_rect = Rect::from_min_size(
            pos2(area.right() - CAPTION_W, bar.top()),
            vec2(CAPTION_W, TITLEBAR_H),
        );
        if caption_button(
            ui,
            theme_rect,
            Icon::Close,
            pick(opts.lang, "Закрыть окно", "Close window"),
            pal,
            true,
            enabled,
        ) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let toggle_rect = Rect::from_center_size(
            pos2(theme_rect.left() - 20.0 - 8.0, bar.center().y),
            vec2(36.0, 36.0),
        );
        controls_left = toggle_rect.left() - 8.0;
        let icon = match theme {
            ThemeMode::Dark => Icon::Moon,
            ThemeMode::Light => Icon::Sun,
        };
        if caption_button(
            ui,
            toggle_rect,
            icon,
            pick(opts.lang, "Сменить тему", "Change theme"),
            pal,
            false,
            enabled,
        ) {
            events.theme_clicked = true;
        }
    }

    let lockup_h = 30.0;
    brand::paint_lockup(
        &ctx,
        ui.painter(),
        pos2(
            area.left() + opts.pad,
            (bar.center().y - lockup_h / 2.0).round(),
        ),
        lockup_h,
        opts.mode,
    );

    let drag_rect = Rect::from_min_max(
        pos2(area.left(), bar.top()),
        pos2(controls_left, bar.bottom()),
    );
    let drag_id = ui.make_persistent_id("rustload-titlebar-drag");
    let sense = if opts.window_controls || enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let drag = ui.interact(drag_rect, drag_id, sense);
    let drag = if enabled {
        drag.on_hover_cursor(CursorIcon::Default)
    } else {
        drag
    };
    if enabled {
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if opts.window_controls && drag.double_clicked() {
            toggle_maximize(&ctx);
        }
    }
    drag.widget_info(|| WidgetInfo::labeled(Role::Label, enabled, "RustLoad"));

    events
}

fn inside_edge(pos: Pos2, area: Rect, edge: f32) -> (bool, bool, bool, bool) {
    if !area.contains(pos) {
        return (false, false, false, false);
    }
    (
        pos.x <= area.left() + edge,
        pos.x >= area.right() - edge,
        pos.y <= area.top() + edge,
        pos.y >= area.bottom() - edge,
    )
}

/// Lets a frameless resizable window resize from all edges and corners.
pub fn handle_resize_edges(ctx: &egui::Context, area: Rect, enabled: bool) {
    if !enabled {
        return;
    }
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if maximized {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
        return;
    };
    let (left, right, top, bottom) = inside_edge(pos, area, 6.0);
    let direction = match (left, right, top, bottom) {
        (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };
    if let Some((dir, cursor)) = direction {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_hit_testing_finds_corners_only_inside_window() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 680.0));
        assert_eq!(
            inside_edge(pos2(2.0, 2.0), area, 6.0),
            (true, false, true, false)
        );
        assert_eq!(
            inside_edge(pos2(999.0, 679.0), area, 6.0),
            (false, true, false, true)
        );
        assert_eq!(
            inside_edge(pos2(500.0, 300.0), area, 6.0),
            (false, false, false, false)
        );
        assert_eq!(
            inside_edge(pos2(-1.0, 10.0), area, 6.0),
            (false, false, false, false)
        );
    }
}
