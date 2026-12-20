use std::path::{Component, Path, PathBuf};

use egui::{
    Align2, Area, Color32, CornerRadius, CursorIcon, FontId, Id, Key, Modifiers, Order, Pos2, Rect,
    Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use crate::format::{
    format_bytes, format_eta, format_percent, format_speed, format_speed_parts, plural_loads,
    plural_peers,
};
use crate::icons::{self, Icon};
use crate::model::{Banner, EngineSnapshot, FatalError, LoadState, TorrentStatus, TorrentView};
use crate::rail::{self, RailStyle};
use crate::theme::{self, FontWeight, Palette, ThemeMode};

const HEADER_H: f32 = 72.0;
const FOOTER_H: f32 = 40.0;
const ROW_H: f32 = 136.0;
const ROW_RADIUS: f32 = 14.0;
const ICON_BTN: f32 = 40.0;
const RIGHT_BLOCK: f32 = 208.0;

#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    OpenFileDialog,
    OpenTorrentPaths(Vec<PathBuf>),
    ChooseFolder,
    Pause(String),
    Resume(String),
    Retry(String),
    OpenFolder(PathBuf),
    ConfirmRemove {
        info_hash: String,
        delete_files: bool,
    },
    CloseModal,
    DismissBanner,
    ToggleTheme,
    RetryStartup,
    ChooseFolderForFatal,
}

pub struct UiState {
    pub snapshot: EngineSnapshot,
    pub theme: ThemeMode,
    pub modal: Option<String>,
    pub local_banner: Option<Banner>,
    pub installed_theme: Option<ThemeMode>,
}

impl UiState {
    pub fn new(snapshot: EngineSnapshot, theme: ThemeMode) -> Self {
        Self {
            snapshot,
            theme,
            modal: None,
            local_banner: None,
            installed_theme: None,
        }
    }
}

pub(crate) fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

fn short_path(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            Component::Prefix(prefix) => Some(
                prefix
                    .as_os_str()
                    .to_string_lossy()
                    .trim_end_matches('\\')
                    .to_owned(),
            ),
            _ => None,
        })
        .collect();
    if parts.len() <= 2 {
        path.display().to_string()
    } else {
        parts[parts.len() - 2..].join("\\")
    }
}

fn elide(ui: &Ui, text: &str, font: &FontId, color: Color32, max_width: f32) -> String {
    let full = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        let width = ui
            .painter()
            .layout_no_wrap(candidate, font.clone(), color)
            .size()
            .x;
        if width <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut out: String = chars[..low].iter().collect();
    out.push('…');
    out
}

fn text_pos(rect: Rect, align: Align2) -> Pos2 {
    if align == Align2::LEFT_CENTER {
        pos2(rect.left(), rect.center().y)
    } else if align == Align2::RIGHT_CENTER {
        pos2(rect.right(), rect.center().y)
    } else if align == Align2::CENTER_TOP {
        pos2(rect.center().x, rect.top())
    } else {
        rect.center()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn text_node(
    ui: &mut Ui,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align2,
    max_width: Option<f32>,
    tooltip: Option<&str>,
) {
    if text.is_empty() || rect.width() <= 0.0 {
        return;
    }
    let display = match max_width {
        Some(width) => elide(ui, text, &font, color, width),
        None => text.to_owned(),
    };
    let pos = text_pos(rect, align);
    ui.painter().text(pos, align, &display, font, color);

    let id = ui.scope_id().with((
        "text-node",
        text,
        rect.left().to_bits(),
        rect.top().to_bits(),
    ));
    let response = ui.interact(rect, id, Sense::hover());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, enabled, text));
    if let Some(tip) = tooltip {
        response.on_hover_text(tip);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn wrapped_node(
    ui: &mut Ui,
    pos: Pos2,
    max_width: f32,
    text: &str,
    font: FontId,
    color: Color32,
    center: bool,
) -> Rect {
    let galley = ui.painter().layout(text.to_owned(), font, color, max_width);
    let size = galley.size();
    let pos = if center {
        pos2(pos.x - size.x / 2.0, pos.y)
    } else {
        pos
    };
    ui.painter().galley(pos, galley, color);
    let rect = Rect::from_min_size(pos, size);
    let id = ui
        .scope_id()
        .with(("wrapped-node", text, pos.x.to_bits(), pos.y.to_bits()));
    let response = ui.interact(rect, id, Sense::hover());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, enabled, text));
    rect
}

pub(crate) fn wrapped_height(ui: &Ui, text: &str, font: FontId, max_width: f32) -> f32 {
    ui.painter()
        .layout(text.to_owned(), font, Color32::WHITE, max_width)
        .size()
        .y
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    Primary,
    Secondary,
    Quiet,
    Danger,
}

fn button_font() -> FontId {
    theme::font(FontWeight::Medium, 16.0)
}

fn button_padding(kind: ButtonKind) -> f32 {
    match kind {
        ButtonKind::Primary | ButtonKind::Secondary => 24.0,
        ButtonKind::Danger => 16.0,
        ButtonKind::Quiet => 12.0,
    }
}

pub(crate) fn button_width(ui: &Ui, label: &str, kind: ButtonKind) -> f32 {
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), button_font(), Color32::WHITE)
        .size()
        .x;
    (width + button_padding(kind) * 2.0).max(40.0).ceil()
}

fn text_button_id(ui: &Ui, label: &str, rect: Rect) -> Id {
    ui.scope_id().with((
        "text-btn",
        label,
        rect.left().to_bits(),
        rect.top().to_bits(),
    ))
}

pub(crate) fn text_button(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    kind: ButtonKind,
    pal: &Palette,
) -> bool {
    let enabled = ui.is_enabled();
    let id = text_button_id(ui, label, rect);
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
        .animate_bool_with_time(id.with("hover"), hovered, 0.12);
    let press_t = if pressed { 0.06 } else { 0.0 };

    let (fill, text_color, border) = match kind {
        ButtonKind::Primary => (
            blend(pal.primary_bg, pal.primary_fg, 0.08 * hover_t + press_t),
            pal.primary_fg,
            Stroke::NONE,
        ),
        ButtonKind::Secondary => (
            blend(
                pal.surface,
                pal.surface_hover,
                hover_t.max(if pressed { 1.0 } else { 0.0 }),
            ),
            pal.text,
            Stroke::new(1.0, pal.border),
        ),
        ButtonKind::Quiet => (
            Color32::from_rgba_unmultiplied(
                pal.surface_hover.r(),
                pal.surface_hover.g(),
                pal.surface_hover.b(),
                (255.0 * hover_t.max(if pressed { 0.7 } else { 0.0 })) as u8,
            ),
            pal.text_secondary,
            Stroke::NONE,
        ),
        ButtonKind::Danger => (
            Color32::from_rgba_unmultiplied(
                pal.surface_hover.r(),
                pal.surface_hover.g(),
                pal.surface_hover.b(),
                (255.0 * hover_t.max(if pressed { 0.8 } else { 0.0 })) as u8,
            ),
            pal.danger,
            Stroke::new(1.0, pal.border),
        ),
    };
    if kind == ButtonKind::Quiet {
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    } else if kind == ButtonKind::Danger {
        ui.painter().rect(
            rect,
            CornerRadius::same(8),
            pal.surface,
            Stroke::new(1.0, pal.border),
            StrokeKind::Inside,
        );
        if fill.a() > 0 {
            ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
        }
    } else {
        ui.painter().rect(
            rect,
            CornerRadius::same(8),
            fill,
            border,
            StrokeKind::Inside,
        );
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(9),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        button_font(),
        text_color,
    );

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
    activated
}

pub(crate) fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    label: &str,
    color: Color32,
    pal: &Palette,
) -> bool {
    let enabled = ui.is_enabled();
    let id = ui.scope_id().with((
        "icon-btn",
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
        .animate_bool_with_time(id.with("hover"), hovered, 0.12);
    let alpha = (255.0 * hover_t.max(if pressed { 0.7 } else { 0.0 })) as u8;
    if alpha > 0 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(
                pal.surface_hover.r(),
                pal.surface_hover.g(),
                pal.surface_hover.b(),
                alpha,
            ),
        );
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(9),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }
    let icon_rect = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    icons::paint(ui.painter(), icon, icon_rect, color);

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

fn folder_button(ui: &mut Ui, rect: Rect, short: &str, full_path: &str, pal: &Palette) -> bool {
    let enabled = ui.is_enabled();
    let label = format!("Сохранять в: {short}");
    let id = ui
        .scope_id()
        .with(("folder-btn", rect.left().to_bits(), rect.top().to_bits()));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(rect, id, sense);
    let hovered = enabled && response.hovered();
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), hovered, 0.12);
    let alpha = (255.0 * hover_t) as u8;
    if alpha > 0 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(
                pal.surface_hover.r(),
                pal.surface_hover.g(),
                pal.surface_hover.b(),
                alpha,
            ),
        );
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(9),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }
    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(16.0, 16.0));
    icons::paint(ui.painter(), Icon::Folder, icon_rect, pal.text_secondary);
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 36.0, rect.top()),
        pos2(rect.right() - 12.0, rect.bottom()),
    );
    let display = elide(
        ui,
        &label,
        &theme::font(FontWeight::Regular, 14.0),
        pal.text_secondary,
        text_rect.width(),
    );
    ui.painter().text(
        pos2(text_rect.left(), text_rect.center().y),
        Align2::LEFT_CENTER,
        display,
        theme::font(FontWeight::Regular, 14.0),
        pal.text_secondary,
    );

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
    let accessible_label = label.clone();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, accessible_label.clone()));
    response.on_hover_text(format!("{full_path}\nИзменить папку загрузки"));
    activated
}

pub fn draw_app(ui: &mut Ui, state: &mut UiState) -> Vec<UiAction> {
    let mut actions = Vec::new();
    let ctx = ui.ctx().clone();
    if state.installed_theme != Some(state.theme) {
        theme::apply(&ctx, state.theme);
        state.installed_theme = Some(state.theme);
    }
    let pal = theme::palette(state.theme);
    let area = ui.max_rect();
    ui.painter().rect_filled(area, 0.0, pal.bg);

    if let Some(hash) = state.modal.clone()
        && !state.snapshot.torrents.iter().any(|t| t.info_hash == hash)
    {
        state.modal = None;
    }
    let modal_row = state.modal.as_ref().and_then(|hash| {
        state
            .snapshot
            .torrents
            .iter()
            .find(|t| &t.info_hash == hash)
            .cloned()
    });

    if let Some(row) = modal_row {
        let mut ignored = Vec::new();
        ui.add_enabled_ui(false, |ui| {
            draw_shell(ui, state, &pal, area, &mut ignored);
        });
        draw_modal(&ctx, state, &pal, area, &row, &mut actions);
    } else {
        draw_shell(ui, state, &pal, area, &mut actions);
        let ready = state.snapshot.load == LoadState::Ready && state.snapshot.fatal.is_none();
        if ready {
            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|file| file.path().to_path_buf())
                    .collect()
            });
            if !dropped.is_empty() {
                actions.push(UiAction::OpenTorrentPaths(dropped));
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                actions.push(UiAction::OpenFileDialog);
            }
        }
        if ctx.input(|i| i.key_pressed(Key::Escape))
            && (state.local_banner.is_some() || state.snapshot.banner.is_some())
        {
            actions.push(UiAction::DismissBanner);
        }
    }
    actions
}

fn draw_shell(
    ui: &mut Ui,
    state: &mut UiState,
    pal: &Palette,
    area: Rect,
    actions: &mut Vec<UiAction>,
) {
    let pad = if area.width() < 840.0 { 24.0 } else { 32.0 };
    let left = area.left() + pad;
    let right = area.right() - pad;
    let header_center_y = area.top() + HEADER_H / 2.0;
    let header_bottom = area.top() + HEADER_H;

    let brand_rect = Rect::from_min_max(
        pos2(left, area.top() + 16.0),
        pos2(left + 140.0, area.top() + 56.0),
    );
    text_node(
        ui,
        brand_rect,
        "RustLoad",
        theme::font(FontWeight::SemiBold, 18.0),
        pal.text,
        Align2::LEFT_CENTER,
        None,
        None,
    );

    let normal = state.snapshot.fatal.is_none() && state.snapshot.load == LoadState::Ready;

    let theme_icon = match state.theme {
        ThemeMode::Dark => Icon::Moon,
        ThemeMode::Light => Icon::Sun,
    };

    let theme_rect = if normal {
        let open_label = "Открыть .torrent";
        let open_w = button_width(ui, open_label, ButtonKind::Primary);
        let open_rect = Rect::from_min_size(
            pos2(right - open_w, header_center_y - 22.0),
            vec2(open_w, 44.0),
        );
        let theme_right = open_rect.left() - 12.0;
        let theme_rect = Rect::from_min_size(
            pos2(theme_right - ICON_BTN, header_center_y - 20.0),
            vec2(ICON_BTN, ICON_BTN),
        );
        let folder_right = theme_rect.left() - 8.0;
        let avail = folder_right - (left + 160.0);
        let folder_w = avail.min(320.0);
        if folder_w >= 120.0 {
            let folder_rect = Rect::from_min_size(
                pos2(folder_right - folder_w, header_center_y - 20.0),
                vec2(folder_w, 40.0),
            );
            let full = state.snapshot.download_dir.display().to_string();
            let short = short_path(&state.snapshot.download_dir);
            if folder_button(ui, folder_rect, &short, &full, pal) {
                actions.push(UiAction::ChooseFolder);
            }
        }
        if icon_button(
            ui,
            theme_rect,
            theme_icon,
            "Сменить тему",
            pal.text_secondary,
            pal,
        ) {
            actions.push(UiAction::ToggleTheme);
        }
        if text_button(ui, open_rect, open_label, ButtonKind::Primary, pal) {
            actions.push(UiAction::OpenFileDialog);
        }
        theme_rect
    } else {
        let theme_rect = Rect::from_min_size(
            pos2(right - ICON_BTN, header_center_y - 20.0),
            vec2(ICON_BTN, ICON_BTN),
        );
        if icon_button(
            ui,
            theme_rect,
            theme_icon,
            "Сменить тему",
            pal.text_secondary,
            pal,
        ) {
            actions.push(UiAction::ToggleTheme);
        }
        theme_rect
    };
    let _ = theme_rect;

    ui.painter().line_segment(
        [pos2(left, header_bottom), pos2(right, header_bottom)],
        Stroke::new(1.0, pal.border),
    );

    let banner = state
        .local_banner
        .clone()
        .or_else(|| state.snapshot.banner.clone());
    let highlight = banner.as_ref().and_then(|b| b.highlight_hash.clone());

    let mut content_top = header_bottom + 16.0;
    if let Some(banner) = &banner {
        let banner_rect =
            Rect::from_min_max(pos2(left, content_top), pos2(right, content_top + 48.0));
        ui.painter().rect(
            banner_rect,
            CornerRadius::same(12),
            pal.surface,
            Stroke::new(1.0, pal.border),
            StrokeKind::Inside,
        );
        let icon_color = if banner.is_error {
            pal.danger
        } else {
            pal.text_secondary
        };
        let icon_rect = Rect::from_center_size(
            pos2(banner_rect.left() + 24.0, banner_rect.center().y),
            vec2(16.0, 16.0),
        );
        icons::paint(ui.painter(), Icon::Alert, icon_rect, icon_color);

        let close_rect = Rect::from_min_size(
            pos2(
                banner_rect.right() - 8.0 - ICON_BTN,
                banner_rect.center().y - 20.0,
            ),
            vec2(ICON_BTN, ICON_BTN),
        );
        let text_rect = Rect::from_min_max(
            pos2(banner_rect.left() + 48.0, banner_rect.top()),
            pos2(close_rect.left() - 8.0, banner_rect.bottom()),
        );
        text_node(
            ui,
            text_rect,
            &banner.text,
            theme::font(FontWeight::Regular, 14.0),
            pal.text,
            Align2::LEFT_CENTER,
            Some(text_rect.width()),
            Some(&banner.text),
        );
        if icon_button(
            ui,
            close_rect,
            Icon::Close,
            "Закрыть сообщение",
            pal.text_secondary,
            pal,
        ) {
            actions.push(UiAction::DismissBanner);
        }
        content_top = banner_rect.bottom() + 16.0;
    }

    let footer_top = area.bottom() - FOOTER_H;
    let content_bottom = footer_top - 8.0;
    let content_rect = Rect::from_min_max(pos2(left, content_top), pos2(right, content_bottom));

    let tuning_rect = Rect::from_min_max(
        pos2(left, footer_top + 4.0),
        pos2(right, area.bottom() - 4.0),
    );
    text_node(
        ui,
        tuning_rect,
        &state.snapshot.tuning_line,
        theme::font(FontWeight::Mono, 13.0),
        pal.text_muted,
        Align2::LEFT_CENTER,
        Some(tuning_rect.width()),
        None,
    );

    if let Some(fatal) = state.snapshot.fatal.clone() {
        draw_fatal(ui, content_rect, &fatal, pal, actions);
    } else if state.snapshot.load == LoadState::Restoring {
        text_node(
            ui,
            content_rect,
            "Восстанавливаем загрузки",
            theme::font(FontWeight::Regular, 16.0),
            pal.text_secondary,
            Align2::CENTER_CENTER,
            None,
            None,
        );
    } else if state.snapshot.torrents.is_empty() {
        draw_empty(ui, content_rect, pal, actions);
    } else {
        draw_list(
            ui,
            content_rect,
            &state.snapshot,
            highlight.as_deref(),
            pal,
            actions,
            &mut state.modal,
        );
    }
}

fn draw_fatal(
    ui: &mut Ui,
    content: Rect,
    fatal: &FatalError,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let max_w = content.width().min(520.0);
    let title_font = theme::font(FontWeight::SemiBold, 24.0);
    let msg_font = theme::font(FontWeight::Regular, 14.0);
    let msg_h = wrapped_height(ui, &fatal.message, msg_font.clone(), max_w);
    let btn_h = 44.0;
    let retry_w = button_width(ui, "Повторить", ButtonKind::Primary);
    let change_w = if fatal.can_change_folder {
        button_width(ui, "Изменить папку", ButtonKind::Secondary)
    } else {
        0.0
    };
    let gap = if fatal.can_change_folder { 12.0 } else { 0.0 };
    let total_btn_w = change_w + gap + retry_w;
    let block_h = 32.0 + 12.0 + msg_h + 24.0 + btn_h;
    let top = content.center().y - block_h / 2.0;
    let cx = content.center().x;

    let title_rect = Rect::from_center_size(pos2(cx, top + 16.0), vec2(max_w, 32.0));
    text_node(
        ui,
        title_rect,
        &fatal.title,
        title_font,
        pal.text,
        Align2::CENTER_CENTER,
        Some(max_w),
        None,
    );
    let msg_top = top + 32.0 + 12.0;
    wrapped_node(
        ui,
        pos2(cx, msg_top),
        max_w,
        &fatal.message,
        msg_font,
        pal.text_secondary,
        true,
    );
    let btn_y = msg_top + msg_h + 24.0;
    let start_x = cx - total_btn_w / 2.0;
    if fatal.can_change_folder {
        let change_rect = Rect::from_min_size(pos2(start_x, btn_y), vec2(change_w, btn_h));
        if text_button(
            ui,
            change_rect,
            "Изменить папку",
            ButtonKind::Secondary,
            pal,
        ) {
            actions.push(UiAction::ChooseFolderForFatal);
        }
    }
    let retry_rect =
        Rect::from_min_size(pos2(start_x + change_w + gap, btn_y), vec2(retry_w, btn_h));
    if text_button(ui, retry_rect, "Повторить", ButtonKind::Primary, pal) {
        actions.push(UiAction::RetryStartup);
    }
}

fn draw_empty(ui: &mut Ui, content: Rect, pal: &Palette, actions: &mut Vec<UiAction>) {
    let total_h = 32.0 + 12.0 + 20.0 + 24.0 + 44.0 + 28.0 + 4.0;
    let top = content.center().y - total_h / 2.0;
    let cx = content.center().x;

    let title_rect = Rect::from_center_size(pos2(cx, top + 16.0), vec2(content.width(), 32.0));
    text_node(
        ui,
        title_rect,
        "Перетащите .torrent сюда",
        theme::font(FontWeight::Medium, 24.0),
        pal.text,
        Align2::CENTER_CENTER,
        Some(content.width()),
        None,
    );
    let sub_rect = Rect::from_center_size(
        pos2(cx, top + 32.0 + 12.0 + 10.0),
        vec2(content.width(), 20.0),
    );
    text_node(
        ui,
        sub_rect,
        "Загрузка начнётся сразу, папка уже выбрана",
        theme::font(FontWeight::Regular, 14.0),
        pal.text_secondary,
        Align2::CENTER_CENTER,
        Some(content.width()),
        None,
    );
    let btn_w = button_width(ui, "Выбрать файл", ButtonKind::Secondary);
    let btn_top = top + 32.0 + 12.0 + 20.0 + 24.0;
    let btn_rect = Rect::from_min_size(pos2(cx - btn_w / 2.0, btn_top), vec2(btn_w, 44.0));
    if text_button(ui, btn_rect, "Выбрать файл", ButtonKind::Secondary, pal) {
        actions.push(UiAction::OpenFileDialog);
    }

    let dragging = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    let rail_w = content.width().min(420.0);
    let rail_rect = Rect::from_min_size(
        pos2(cx - rail_w / 2.0, btn_top + 44.0 + 28.0),
        vec2(rail_w, 4.0),
    );
    let style = if dragging {
        RailStyle {
            track: pal.rail_track,
            fill: pal.accent_fill,
            readhead: Some(pal.accent_fill),
            tick: pal.bg,
        }
    } else {
        RailStyle {
            track: pal.rail_track,
            fill: pal.text_muted,
            readhead: None,
            tick: pal.bg,
        }
    };
    rail::paint(
        ui.painter(),
        rail_rect,
        if dragging { 1.0 } else { 0.5 },
        style,
    );
}

fn draw_list(
    ui: &mut Ui,
    content: Rect,
    snapshot: &EngineSnapshot,
    highlight: Option<&str>,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
    modal: &mut Option<String>,
) {
    let summary_h = 24.0;
    let count = snapshot.torrents.len();
    let count_text = format!("{count} {}", plural_loads(count));
    let summary_left = Rect::from_min_max(
        pos2(content.left(), content.top()),
        pos2(content.center().x, content.top() + summary_h),
    );
    text_node(
        ui,
        summary_left,
        &count_text,
        theme::font(FontWeight::Mono, 13.0),
        pal.text_muted,
        Align2::LEFT_CENTER,
        None,
        None,
    );
    let speed = snapshot.total_speed_bps();
    if speed > 0 {
        let speed_text = format!("всего {}", format_speed(speed));
        let summary_right = Rect::from_min_max(
            pos2(content.center().x, content.top()),
            pos2(content.right(), content.top() + summary_h),
        );
        text_node(
            ui,
            summary_right,
            &speed_text,
            theme::font(FontWeight::Mono, 13.0),
            pal.text_muted,
            Align2::RIGHT_CENTER,
            None,
            None,
        );
    }

    let scroll_rect = Rect::from_min_max(
        pos2(content.left(), content.top() + summary_h + 12.0),
        content.max,
    );
    let rows = snapshot.torrents.clone();
    ui.scope_builder(UiBuilder::new().max_rect(scroll_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("torrent-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let width = ui.available_width();
                for view in &rows {
                    let (row_rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
                    let is_highlight = highlight == Some(view.info_hash.as_str());
                    draw_row(ui, row_rect, view, is_highlight, pal, actions, modal);
                }
                ui.add_space(4.0);
            });
    });
}

#[derive(Clone)]
enum RowAction {
    Pause(String),
    Resume(String),
    Retry(String),
    OpenFolder(PathBuf),
    Remove(String),
}

fn row_meta(view: &TorrentView, pal: &Palette) -> (String, Color32) {
    match &view.status {
        TorrentStatus::Error(message) => (message.clone(), pal.danger),
        TorrentStatus::Connecting => {
            if view.total_bytes > 0 {
                (format_bytes(view.total_bytes), pal.text_muted)
            } else {
                (String::new(), pal.text_muted)
            }
        }
        TorrentStatus::SearchingPeers => {
            let base = format!(
                "{} из {}",
                format_bytes(view.progress_bytes),
                format_bytes(view.total_bytes)
            );
            let peers = if view.peers == 0 {
                "пиров пока нет".to_owned()
            } else {
                format!("{} {}", view.peers, plural_peers(view.peers))
            };
            (format!("{base} · {peers}"), pal.text_muted)
        }
        TorrentStatus::Downloading => {
            let mut meta = format!(
                "{} из {}",
                format_bytes(view.progress_bytes),
                format_bytes(view.total_bytes)
            );
            if view.peers > 0 {
                meta.push_str(&format!(" · {} {}", view.peers, plural_peers(view.peers)));
            }
            if let Some(eta) = view.eta_secs {
                meta.push_str(&format!(" · осталось {}", format_eta(eta)));
            }
            (meta, pal.text_muted)
        }
        TorrentStatus::Paused => (
            format!(
                "{} из {}",
                format_bytes(view.progress_bytes),
                format_bytes(view.total_bytes)
            ),
            pal.text_muted,
        ),
        TorrentStatus::Completed => (format_bytes(view.total_bytes), pal.text_muted),
    }
}

fn draw_row(
    ui: &mut Ui,
    row_rect: Rect,
    view: &TorrentView,
    highlight: bool,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
    modal: &mut Option<String>,
) {
    let hovered = ui.is_enabled() && ui.rect_contains_pointer(row_rect);
    let bg = if hovered {
        pal.surface_hover
    } else {
        pal.surface
    };
    let border = if highlight { pal.accent } else { pal.border };
    ui.painter().rect(
        row_rect,
        CornerRadius::same(ROW_RADIUS as u8),
        bg,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let inner = Rect::from_min_max(
        pos2(row_rect.left() + 24.0, row_rect.top() + 20.0),
        pos2(row_rect.right() - 24.0, row_rect.bottom() - 20.0),
    );
    let rail_rect = Rect::from_min_max(
        pos2(inner.left(), inner.bottom() - 4.0),
        pos2(inner.right(), inner.bottom()),
    );
    let second_rect = Rect::from_min_max(
        pos2(inner.left(), rail_rect.top() - 12.0 - 40.0),
        pos2(inner.right(), rail_rect.top() - 12.0),
    );
    let top_rect = Rect::from_min_max(inner.left_top(), pos2(inner.right(), inner.top() + 34.0));

    let right_w = RIGHT_BLOCK.min((inner.width() * 0.55).max(0.0));
    let right_rect = Rect::from_min_max(
        pos2(inner.right() - right_w, top_rect.top()),
        pos2(inner.right(), top_rect.bottom()),
    );
    let name_rect = Rect::from_min_max(
        pos2(inner.left(), top_rect.top()),
        pos2(right_rect.left() - 16.0, top_rect.bottom()),
    );
    text_node(
        ui,
        name_rect,
        &view.name,
        theme::font(FontWeight::Medium, 18.0),
        pal.text,
        Align2::LEFT_CENTER,
        Some(name_rect.width()),
        Some(&view.name),
    );

    match &view.status {
        TorrentStatus::Downloading => {
            let (number, unit) = format_speed_parts(view.speed_bps);
            let unit_font = theme::font(FontWeight::Mono, 14.0);
            let unit_w = ui
                .painter()
                .layout_no_wrap(unit.to_owned(), unit_font.clone(), pal.text_secondary)
                .size()
                .x;
            text_node(
                ui,
                right_rect,
                unit,
                unit_font,
                pal.text_secondary,
                Align2::RIGHT_CENTER,
                None,
                None,
            );
            let number_rect = Rect::from_min_max(
                right_rect.min,
                pos2(right_rect.right() - unit_w - 6.0, right_rect.bottom()),
            );
            text_node(
                ui,
                number_rect,
                &number,
                theme::font(FontWeight::MonoMedium, 28.0),
                pal.accent,
                Align2::RIGHT_CENTER,
                None,
                None,
            );
        }
        TorrentStatus::Completed => {
            let font = theme::font(FontWeight::Medium, 18.0);
            let text_w = ui
                .painter()
                .layout_no_wrap("Готово".to_owned(), font.clone(), pal.success)
                .size()
                .x;
            let text_rect = Rect::from_min_max(
                pos2(right_rect.right() - text_w, right_rect.top()),
                right_rect.max,
            );
            let icon_rect = Rect::from_center_size(
                pos2(text_rect.left() - 8.0 - 8.0, right_rect.center().y),
                vec2(16.0, 16.0),
            );
            icons::paint(ui.painter(), Icon::Check, icon_rect, pal.success);
            text_node(
                ui,
                text_rect,
                "Готово",
                font,
                pal.success,
                Align2::RIGHT_CENTER,
                None,
                None,
            );
        }
        TorrentStatus::Paused => text_node(
            ui,
            right_rect,
            "Пауза",
            theme::font(FontWeight::Medium, 18.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
        TorrentStatus::Error(_) => text_node(
            ui,
            right_rect,
            "Ошибка",
            theme::font(FontWeight::Medium, 18.0),
            pal.danger,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
        TorrentStatus::Connecting => text_node(
            ui,
            right_rect,
            "Подключаемся",
            theme::font(FontWeight::Medium, 16.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
        TorrentStatus::SearchingPeers => text_node(
            ui,
            right_rect,
            "Ищем пиров",
            theme::font(FontWeight::Medium, 16.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
    }

    let hash = view.info_hash.clone();
    let mut buttons: Vec<(Icon, &'static str, RowAction)> = Vec::new();
    match &view.status {
        TorrentStatus::Downloading | TorrentStatus::SearchingPeers | TorrentStatus::Connecting => {
            buttons.push((Icon::Pause, "Пауза", RowAction::Pause(hash.clone())));
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    "Открыть папку",
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((
                Icon::Close,
                "Убрать загрузку",
                RowAction::Remove(hash.clone()),
            ));
        }
        TorrentStatus::Paused => {
            buttons.push((Icon::Play, "Продолжить", RowAction::Resume(hash.clone())));
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    "Открыть папку",
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((
                Icon::Close,
                "Убрать загрузку",
                RowAction::Remove(hash.clone()),
            ));
        }
        TorrentStatus::Completed => {
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    "Открыть папку",
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((
                Icon::Close,
                "Убрать загрузку",
                RowAction::Remove(hash.clone()),
            ));
        }
        TorrentStatus::Error(_) => {
            buttons.push((Icon::Retry, "Повторить", RowAction::Retry(hash.clone())));
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    "Открыть папку",
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((
                Icon::Close,
                "Убрать загрузку",
                RowAction::Remove(hash.clone()),
            ));
        }
    }

    let actions_w = buttons.len() as f32 * ICON_BTN;
    let actions_left = inner.right() - actions_w;
    let actions_y = second_rect.center().y - ICON_BTN / 2.0;
    for (i, (icon, label, row_action)) in buttons.iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(actions_left + i as f32 * ICON_BTN, actions_y),
            vec2(ICON_BTN, ICON_BTN),
        );
        if icon_button(ui, rect, *icon, label, pal.text_secondary, pal) {
            match row_action {
                RowAction::Pause(h) => actions.push(UiAction::Pause(h.clone())),
                RowAction::Resume(h) => actions.push(UiAction::Resume(h.clone())),
                RowAction::Retry(h) => actions.push(UiAction::Retry(h.clone())),
                RowAction::OpenFolder(path) => actions.push(UiAction::OpenFolder(path.clone())),
                RowAction::Remove(h) => *modal = Some(h.clone()),
            }
        }
    }

    let show_percent = !matches!(
        view.status,
        TorrentStatus::Error(_) | TorrentStatus::Connecting
    );
    let mut meta_right = actions_left - 16.0;
    if show_percent {
        let pct_rect = Rect::from_min_max(
            pos2(actions_left - 12.0 - 48.0, second_rect.top()),
            pos2(actions_left - 12.0, second_rect.bottom()),
        );
        text_node(
            ui,
            pct_rect,
            &format_percent(view.progress_bytes, view.total_bytes),
            theme::font(FontWeight::Mono, 13.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        );
        meta_right = pct_rect.left() - 16.0;
    }
    let meta_rect = Rect::from_min_max(
        pos2(second_rect.left(), second_rect.top()),
        pos2(meta_right, second_rect.bottom()),
    );
    let (meta, meta_color) = row_meta(view, pal);
    if !meta.is_empty() && meta_rect.width() > 0.0 {
        text_node(
            ui,
            meta_rect,
            &meta,
            theme::font(FontWeight::Mono, 13.0),
            meta_color,
            Align2::LEFT_CENTER,
            Some(meta_rect.width()),
            Some(&meta),
        );
    }

    let (fill, readhead, fraction) = match &view.status {
        TorrentStatus::Downloading | TorrentStatus::SearchingPeers => {
            (pal.accent_fill, Some(pal.accent_fill), view.fraction())
        }
        TorrentStatus::Completed => (pal.success, None, 1.0),
        TorrentStatus::Paused => (pal.text_muted, Some(pal.text_muted), view.fraction()),
        TorrentStatus::Connecting | TorrentStatus::Error(_) => (pal.rail_track, None, 0.0),
    };
    rail::paint(
        ui.painter(),
        rail_rect,
        fraction,
        RailStyle {
            track: pal.rail_track,
            fill,
            readhead,
            tick: bg,
        },
    );
}

enum ModalResult {
    Cancel,
    Keep,
    Delete,
}

fn draw_modal(
    ctx: &egui::Context,
    state: &mut UiState,
    pal: &Palette,
    area: Rect,
    row: &TorrentView,
    actions: &mut Vec<UiAction>,
) {
    let card_size = vec2(480.0, 224.0);
    let card_pos = pos2(
        (area.center().x - card_size.x / 2.0).round(),
        (area.center().y - card_size.y / 2.0).round(),
    );
    let card_rect = Rect::from_min_size(card_pos, card_size);
    let mut result: Option<ModalResult> = None;
    let mut backdrop_clicked = false;

    Area::new(Id::unique("rustload-modal"))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let (screen_rect, backdrop) =
                ui.allocate_exact_size(area.size(), Sense::click());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(140));
            ui.painter().rect(
                card_rect,
                CornerRadius::same(16),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let inner = card_rect.shrink2(vec2(24.0, 24.0));

            let title_rect = Rect::from_min_max(
                inner.left_top(),
                pos2(inner.right(), inner.top() + 28.0),
            );
            text_node(
                ui,
                title_rect,
                "Убрать загрузку?",
                theme::font(FontWeight::SemiBold, 20.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let name_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 36.0),
                pos2(inner.right(), inner.top() + 56.0),
            );
            text_node(
                ui,
                name_rect,
                &row.name,
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(name_rect.width()),
                Some(&row.name),
            );
            let body = "«Оставить файлы» уберёт строку и сохранит папку. «Удалить файлы» сотрёт папку торрента целиком.";
            let body_top = inner.top() + 68.0;
            wrapped_node(
                ui,
                pos2(inner.left(), body_top),
                inner.width(),
                body,
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                false,
            );

            let btn_y = inner.bottom() - 40.0;
            let w_keep = button_width(ui, "Оставить файлы", ButtonKind::Primary);
            let w_del = button_width(ui, "Удалить файлы", ButtonKind::Danger);
            let w_cancel = button_width(ui, "Отмена", ButtonKind::Quiet);
            let keep_rect = Rect::from_min_size(
                pos2(inner.right() - w_keep, btn_y),
                vec2(w_keep, 40.0),
            );
            let delete_rect = Rect::from_min_size(
                pos2(keep_rect.left() - 8.0 - w_del, btn_y),
                vec2(w_del, 40.0),
            );
            let cancel_rect = Rect::from_min_size(
                pos2(inner.left(), btn_y),
                vec2(w_cancel, 40.0),
            );

            let cancel_id = text_button_id(ui, "Отмена", cancel_rect);
            let delete_id = text_button_id(ui, "Удалить файлы", delete_rect);
            let keep_id = text_button_id(ui, "Оставить файлы", keep_rect);
            let any_focus = ui.ctx().memory(|mem| {
                mem.has_focus(cancel_id) || mem.has_focus(delete_id) || mem.has_focus(keep_id)
            });
            if !any_focus {
                ui.ctx().memory_mut(|mem| mem.request_focus(keep_id));
            }

            if text_button(ui, cancel_rect, "Отмена", ButtonKind::Quiet, pal) {
                result = Some(ModalResult::Cancel);
            }
            if text_button(ui, delete_rect, "Удалить файлы", ButtonKind::Danger, pal) {
                result = Some(ModalResult::Delete);
            }
            if text_button(ui, keep_rect, "Оставить файлы", ButtonKind::Primary, pal) {
                result = Some(ModalResult::Keep);
            }

            if backdrop.clicked() {
                let pos = ui.input(|i| i.pointer.interact_pos());
                let inside_card = pos.is_some_and(|p| card_rect.contains(p));
                if !inside_card {
                    backdrop_clicked = true;
                }
            }
        });

    if result.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
        result = Some(ModalResult::Cancel);
    }
    if result.is_none() && backdrop_clicked {
        result = Some(ModalResult::Cancel);
    }

    match result {
        Some(ModalResult::Cancel) => {
            state.modal = None;
            actions.push(UiAction::CloseModal);
        }
        Some(ModalResult::Keep) => {
            state.modal = None;
            actions.push(UiAction::ConfirmRemove {
                info_hash: row.info_hash.clone(),
                delete_files: false,
            });
        }
        Some(ModalResult::Delete) => {
            state.modal = None;
            actions.push(UiAction::ConfirmRemove {
                info_hash: row.info_hash.clone(),
                delete_files: true,
            });
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Banner, EngineSnapshot, FatalError, LoadState, TorrentStatus, TorrentView};
    use crate::theme::{self, ThemeMode};
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::path::PathBuf;

    struct TestState {
        ui: UiState,
        actions: Vec<UiAction>,
    }

    fn harness(state: UiState, size: (f32, f32)) -> Harness<'static, TestState> {
        Harness::<TestState>::builder()
            .with_size(egui::vec2(size.0, size.1))
            .with_context_setup(|ctx| theme::install_fonts(ctx))
            .build_ui_state(
                |ui, st: &mut TestState| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            let mut actions = draw_app(ui, &mut st.ui);
                            st.actions.append(&mut actions);
                        });
                },
                TestState {
                    ui: state,
                    actions: Vec::new(),
                },
            )
    }

    fn take_actions(harness: &mut Harness<TestState>) -> Vec<UiAction> {
        std::mem::take(&mut harness.state_mut().actions)
    }

    #[derive(Debug)]
    struct TestDroppedFile(PathBuf);

    impl egui::DroppedFile for TestDroppedFile {
        fn path(&self) -> &std::path::Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn keyboard_and_drop_actions() {
        let mut h = harness(
            UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();

        h.get_by_label("Открыть .torrent").focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenFileDialog));

        h.get_by_label("Открыть .torrent").focus();
        h.run();
        h.key_press(egui::Key::Space);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenFileDialog));

        let path = PathBuf::from(r"C:\Downloads\dropped.torrent");
        h.input_mut()
            .dropped_files
            .push(std::sync::Arc::new(TestDroppedFile(path.clone())));
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenTorrentPaths(vec![path])));
    }

    #[test]
    fn minimum_window_size_keeps_actions_available() {
        let mut h = harness(
            UiState::new(base_snapshot(sample_rows()), ThemeMode::Dark),
            (760.0, 520.0),
        );
        h.run();
        h.get_by_label("Открыть .torrent");
        h.get_by_label("Сменить тему");
        h.get_by_label("Сохранять в: Downloads\\RustLoad");
        h.query_all_by_label("Убрать загрузку").next().unwrap();
        h.query_all_by_label("Убрать загрузку")
            .next()
            .unwrap()
            .click();
        h.run();
        h.get_by_label("Убрать загрузку?");
    }

    fn base_snapshot(torrents: Vec<TorrentView>) -> EngineSnapshot {
        EngineSnapshot {
            load: LoadState::Ready,
            torrents,
            banner: None,
            fatal: None,
            download_dir: PathBuf::from(r"C:\Users\Maxim\Downloads\RustLoad"),
            tuning_line: "Авторежим · 8 потоков · до 128 пиров".to_owned(),
            wake_seq: 0,
        }
    }

    fn view(
        hash: &str,
        name: &str,
        status: TorrentStatus,
        progress: u64,
        total: u64,
        speed: u64,
        peers: usize,
        eta: Option<u64>,
    ) -> TorrentView {
        TorrentView {
            info_hash: hash.to_owned(),
            name: name.to_owned(),
            total_bytes: total,
            progress_bytes: progress,
            speed_bps: speed,
            peers,
            eta_secs: eta,
            status,
            output_folder: PathBuf::from(format!(r"C:\Users\Maxim\Downloads\RustLoad\{name}")),
            folder_exists: true,
        }
    }

    fn downloading_row() -> TorrentView {
        let total = 690 * 1024 * 1024u64;
        let progress = (total as f64 * 0.42).round() as u64;
        view(
            "a",
            "debian-13.1.0-amd64-netinst.iso",
            TorrentStatus::Downloading,
            progress,
            total,
            (24.8 * 1024.0 * 1024.0) as u64,
            38,
            Some(16),
        )
    }

    fn sample_rows() -> Vec<TorrentView> {
        let gb = 1024 * 1024 * 1024u64;
        vec![
            downloading_row(),
            view(
                "b",
                "ubuntu-24.04.3-live-server-amd64.iso",
                TorrentStatus::SearchingPeers,
                0,
                (2.6 * gb as f64) as u64,
                0,
                0,
                None,
            ),
            view(
                "c",
                "archlinux-2026.12.01-x86_64.iso",
                TorrentStatus::Paused,
                gb / 2,
                gb,
                0,
                0,
                None,
            ),
            view(
                "d",
                "linuxmint-22.3-cinnamon-64bit.iso",
                TorrentStatus::Completed,
                gb,
                gb,
                0,
                0,
                None,
            ),
            view(
                "e",
                "fedora-43-workstation-live-x86_64-43-1.6.iso",
                TorrentStatus::Error("Диск переполнен".to_owned()),
                gb / 3,
                2 * gb,
                0,
                0,
                None,
            ),
            view(
                "f",
                "tails-amd64-7.4.iso",
                TorrentStatus::Connecting,
                0,
                (1.4 * gb as f64) as u64,
                0,
                0,
                None,
            ),
        ]
    }

    #[test]
    fn empty_state_and_tuning_footer() {
        let mut h = harness(
            UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        h.get_by_label("Перетащите .torrent сюда");
        h.get_by_label("Выбрать файл");
        h.get_by_label("Авторежим · 8 потоков · до 128 пиров");
        h.get_by_role_and_label(Role::Button, "Открыть .torrent");

        h.get_by_label("Открыть .torrent").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenFileDialog));

        h.get_by_label("Выбрать файл").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenFileDialog));

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::O);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenFileDialog));
    }

    #[test]
    fn rows_show_all_states_and_actions() {
        let mut h = harness(
            UiState::new(base_snapshot(sample_rows()), ThemeMode::Dark),
            (1000.0, 1080.0),
        );
        h.run();
        h.get_by_label("24,8");
        h.get_by_label("МБ/с");
        h.get_by_label("42%");
        h.get_by_label("Ищем пиров");
        assert!(h.query_all_by_label("Пауза").count() >= 2);
        h.get_by_label("Готово");
        h.get_by_label("Ошибка");
        h.get_by_label("Диск переполнен");
        h.get_by_label("Подключаемся");
        h.get_by_label("6 загрузок");
        h.get_by_label("всего 24,8 МБ/с");

        h.query_all_by_label("Пауза").next().unwrap().click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::Pause("a".to_owned())));

        h.get_by_label("Продолжить").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::Resume("c".to_owned())));

        h.get_by_label("Повторить").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::Retry("e".to_owned())));

        h.query_all_by_label("Открыть папку")
            .next()
            .unwrap()
            .click();
        h.run();
        let actions = take_actions(&mut h);
        assert!(
            actions.iter().any(|a| matches!(a, UiAction::OpenFolder(p) if p.ends_with("debian-13.1.0-amd64-netinst.iso"))),
            "{actions:?}"
        );

        h.get_by_label("Сменить тему").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ToggleTheme));

        h.query_all_by_label("Убрать загрузку")
            .next()
            .unwrap()
            .click();
        h.run();
        assert_eq!(h.state().ui.modal.as_deref(), Some("a"));
    }

    #[test]
    fn remove_modal_flow_and_escape() {
        let mut h = harness(
            UiState::new(base_snapshot(vec![downloading_row()]), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();

        h.get_by_label("Убрать загрузку").click();
        h.run();
        assert_eq!(h.state().ui.modal.as_deref(), Some("a"));
        h.get_by_label("Убрать загрузку?");
        h.get_by_label("Оставить файлы");
        h.get_by_label("Удалить файлы");
        h.get_by_label("Отмена");

        // Background is disabled while the modal is open.
        h.get_by_label("Открыть .torrent").click();
        h.run();
        let actions = take_actions(&mut h);
        assert!(!actions.contains(&UiAction::OpenFileDialog), "{actions:?}");
        if h.state().ui.modal.is_none() {
            h.get_by_label("Убрать загрузку").click();
            h.run();
        }

        h.get_by_label("Оставить файлы").click();
        h.run();
        let actions = take_actions(&mut h);
        assert!(actions.contains(&UiAction::ConfirmRemove {
            info_hash: "a".to_owned(),
            delete_files: false
        }));
        assert_eq!(h.state().ui.modal, None);

        h.get_by_label("Убрать загрузку").click();
        h.run();
        h.get_by_label("Удалить файлы").click();
        h.run();
        let actions = take_actions(&mut h);
        assert!(actions.contains(&UiAction::ConfirmRemove {
            info_hash: "a".to_owned(),
            delete_files: true
        }));
        assert_eq!(h.state().ui.modal, None);

        h.get_by_label("Убрать загрузку").click();
        h.run();
        h.get_by_label("Отмена").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CloseModal));
        assert_eq!(h.state().ui.modal, None);

        h.get_by_label("Убрать загрузку").click();
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CloseModal));
        assert_eq!(h.state().ui.modal, None);
    }

    #[test]
    fn banner_fatal_restoring_and_theme() {
        let mut snapshot = base_snapshot(vec![downloading_row()]);
        snapshot.banner = Some(Banner::error("Не удалось открыть файл"));
        let mut h = harness(
            UiState::new(snapshot.clone(), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        h.get_by_label("Не удалось открыть файл");
        h.get_by_label("Закрыть сообщение").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::DismissBanner));

        h.get_by_label("Сменить тему").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ToggleTheme));

        let mut fatal = base_snapshot(vec![downloading_row()]);
        fatal.fatal = Some(FatalError {
            title: "Папка загрузок недоступна".to_owned(),
            message: "Нет доступа на запись".to_owned(),
            can_change_folder: true,
        });
        let mut h = harness(UiState::new(fatal, ThemeMode::Dark), (1000.0, 680.0));
        h.run();
        h.get_by_label("Папка загрузок недоступна");
        h.get_by_label("Нет доступа на запись");
        assert!(
            h.query_by_label("debian-13.1.0-amd64-netinst.iso")
                .is_none()
        );
        h.get_by_label("Повторить").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::RetryStartup));
        h.get_by_label("Изменить папку").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ChooseFolderForFatal));

        let mut no_folder = base_snapshot(Vec::new());
        no_folder.fatal = Some(FatalError {
            title: "Не удалось запустить загрузчик".to_owned(),
            message: "Ошибка запуска".to_owned(),
            can_change_folder: false,
        });
        let mut h = harness(UiState::new(no_folder, ThemeMode::Light), (1000.0, 680.0));
        h.run();
        h.get_by_label("Не удалось запустить загрузчик");
        assert!(h.query_by_label("Изменить папку").is_none());

        let mut restoring = base_snapshot(Vec::new());
        restoring.load = LoadState::Restoring;
        let mut h = harness(UiState::new(restoring, ThemeMode::Dark), (1000.0, 680.0));
        h.run();
        h.get_by_label("Восстанавливаем загрузки");
        assert!(h.query_by_label("Перетащите .torrent сюда").is_none());

        let mut local = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        local.local_banner = Some(Banner::error("Папка недоступна для записи"));
        let mut h = harness(local, (1000.0, 680.0));
        h.run();
        h.get_by_label("Папка недоступна для записи");
        h.get_by_label("Закрыть сообщение").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::DismissBanner));
    }

    #[test]
    fn snapshots() {
        let _gpu = crate::SNAPSHOT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut results = egui_kittest::SnapshotResults::new();
        let mut h = harness(
            UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        h.snapshot("app-empty-dark");
        results.extend_harness(&mut h);

        let list_rows = vec![
            downloading_row(),
            view(
                "c",
                "archlinux-2026.12.01-x86_64.iso",
                TorrentStatus::Paused,
                512 * 1024 * 1024,
                1024 * 1024 * 1024,
                0,
                0,
                None,
            ),
            view(
                "d",
                "linuxmint-22.3-cinnamon-64bit.iso",
                TorrentStatus::Completed,
                1024 * 1024 * 1024,
                1024 * 1024 * 1024,
                0,
                0,
                None,
            ),
        ];
        let mut h = harness(
            UiState::new(base_snapshot(list_rows.clone()), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        h.snapshot("app-list-dark");
        results.extend_harness(&mut h);

        let mut h = harness(
            UiState::new(base_snapshot(list_rows), ThemeMode::Light),
            (1000.0, 680.0),
        );
        h.run();
        h.snapshot("app-list-light");
        results.extend_harness(&mut h);

        let mut state = UiState::new(base_snapshot(vec![downloading_row()]), ThemeMode::Dark);
        state.modal = Some("a".to_owned());
        let mut h = harness(state, (1000.0, 680.0));
        h.run();
        h.snapshot("app-modal-dark");
        results.extend_harness(&mut h);
        results.unwrap();
    }
}
