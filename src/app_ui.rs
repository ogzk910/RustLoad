use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{
    Align2, Area, Color32, CornerRadius, CursorIcon, FontId, Id, Key, Modifiers, Order, Pos2, Rect,
    Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use crate::brand;
use crate::changelog::ReleaseNotes;
use crate::chrome::{self, TITLEBAR_H, TitleBarOptions};
use crate::format::{
    format_bytes_lang, format_eta_lang, format_percent, format_speed_parts_lang, plural_loads_lang,
    plural_peers_lang, sanitize_folder_name,
};
use crate::i18n::{Language, pick};
use crate::icons::{self, Icon};
use crate::model::{
    Banner, CheckState, EngineSnapshot, FatalError, HashCheck, LoadState, PendingAddView,
    PendingFileView, SafetyView, TorrentStatus, TorrentView,
};
use crate::rail::{self, RailStyle};
use crate::store::Config;
use crate::theme::{self, FontWeight, Palette, ThemeMode};

pub const SUPPORT_URL: &str = "https://www.donationalerts.com/r/ogzk";

const TOOLBAR_H: f32 = 68.0;
const FOOTER_H: f32 = 44.0;
const ROW_H: f32 = 136.0;
const ROW_RADIUS: u8 = 16;
const ICON_BTN: f32 = 36.0;
const RIGHT_BLOCK: f32 = 208.0;
const SPEED_SAMPLES: usize = 240;
const SAMPLE_INTERVAL_VISIBLE: Duration = Duration::from_millis(250);
const SAMPLE_INTERVAL_BACKGROUND: Duration = Duration::from_millis(1000);

#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    OpenFileDialog,
    OpenTorrentPaths(Vec<PathBuf>),
    PasteMagnet,
    CancelMagnet,
    ChooseFolder,
    Pause(String),
    Resume(String),
    Retry(String),
    OpenFolder(PathBuf),
    CopyText(String),
    ConfirmRemove {
        info_hash: String,
        delete_files: bool,
    },
    ChooseAddFolder,
    ConfirmAdd,
    CancelAdd,
    TogglePendingFile {
        torrent_index: usize,
        file_index: usize,
        selected: bool,
    },
    SetPendingAll(bool),
    CloseModal,
    DismissBanner,
    RetryStartup,
    ChooseFolderForFatal,
    OpenSupport,
    OpenSettings,
    CloseSettings,
    SaveSettings(SettingsDraft),
    ChooseLanguage(Language),
    CheckUpdates,
    StartUpdate,
    OpenReleases,
    DismissWhatsNew,
    PauseAll,
    ResumeAll,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateView {
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        size: u64,
    },
    Downloading {
        version: String,
        received: u64,
        total: u64,
    },
    Installing {
        version: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsDraft {
    pub language: Language,
    pub theme: ThemeMode,
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub auto_check_updates: bool,
    pub download_limit: String,
    pub upload_limit: String,
    pub stop_ratio: String,
    pub pause_on_complete: bool,
    pub queue_limit: String,
    pub listen_port: String,
    pub proxy_url: String,
    pub upnp: bool,
    pub check_after_complete: bool,
    pub error: Option<String>,
}

pub fn format_limit_input(kbps: u32) -> String {
    if kbps == 0 {
        String::new()
    } else {
        kbps.to_string()
    }
}

pub fn format_queue_input(limit: u32) -> String {
    if limit == 0 {
        String::new()
    } else {
        limit.to_string()
    }
}

pub fn format_port_input(port: Option<u16>) -> String {
    port.map(|value| value.to_string()).unwrap_or_default()
}

pub fn format_ratio_input(ratio: f64) -> String {
    let mut text = format!("{ratio:.2}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

impl SettingsDraft {
    pub fn from_config(config: &Config) -> Self {
        Self {
            language: config.language,
            theme: match config.theme {
                crate::store::ThemeChoice::Dark => ThemeMode::Dark,
                crate::store::ThemeChoice::Light => ThemeMode::Light,
            },
            start_with_windows: config.behavior.start_with_windows,
            start_minimized: config.behavior.start_minimized,
            auto_check_updates: config.behavior.auto_check_updates,
            download_limit: format_limit_input(config.speed.download_limit_kbps),
            upload_limit: format_limit_input(config.speed.upload_limit_kbps),
            stop_ratio: config
                .speed
                .stop_seed_ratio
                .map(format_ratio_input)
                .unwrap_or_default(),
            pause_on_complete: config.speed.pause_on_complete,
            queue_limit: format_queue_input(config.speed.max_active_downloads),
            listen_port: format_port_input(config.network.listen_port),
            proxy_url: config.network.proxy_url.clone().unwrap_or_default(),
            upnp: config.network.upnp,
            check_after_complete: config.security.check_after_complete,
            error: None,
        }
    }
}

pub struct UiState {
    pub snapshot: EngineSnapshot,
    pub theme: ThemeMode,
    pub lang: Language,
    pub modal: Option<String>,
    pub settings: Option<SettingsDraft>,
    pub whats_new: Option<ReleaseNotes>,
    pub language_chooser: bool,
    pub update: UpdateView,
    pub local_banner: Option<Banner>,
    pub installed_theme: Option<ThemeMode>,
    pub speed_samples: VecDeque<u64>,
    /// Window minimized, covered or hidden in tray: use coarser sampling and
    /// skip spline subdivision to keep background CPU and GPU work low.
    pub background: bool,
    last_sample_at: Option<Instant>,
}

impl UiState {
    pub fn new(snapshot: EngineSnapshot, theme: ThemeMode) -> Self {
        let lang = snapshot.lang;
        Self {
            snapshot,
            theme,
            lang,
            modal: None,
            settings: None,
            whats_new: None,
            language_chooser: false,
            update: UpdateView::Idle,
            local_banner: None,
            installed_theme: None,
            speed_samples: VecDeque::new(),
            background: false,
            last_sample_at: None,
        }
    }

    pub fn record_speed_sample(&mut self, speed_bps: u64, now: Instant, background: bool) {
        let interval = if background {
            SAMPLE_INTERVAL_BACKGROUND
        } else {
            SAMPLE_INTERVAL_VISIBLE
        };
        if let Some(last) = self.last_sample_at
            && now.saturating_duration_since(last) < interval
        {
            return;
        }
        self.last_sample_at = Some(now);
        if self.speed_samples.len() >= SPEED_SAMPLES {
            self.speed_samples.pop_front();
        }
        self.speed_samples.push_back(speed_bps);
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

fn alpha(color: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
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
    theme::font(FontWeight::Medium, 15.0)
}

fn button_padding(kind: ButtonKind) -> f32 {
    match kind {
        ButtonKind::Primary | ButtonKind::Secondary => 22.0,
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
    text_button_state(ui, rect, label, kind, pal, true)
}

pub(crate) fn text_button_state(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    kind: ButtonKind,
    pal: &Palette,
    allowed: bool,
) -> bool {
    let enabled = ui.is_enabled() && allowed;
    let id = text_button_id(ui, label, rect);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(rect, id, sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let hover_t = if enabled {
        ui.ctx()
            .animate_bool_with_time(id.with("hover"), hovered, 0.12)
    } else {
        0.0
    };
    let press_t = if pressed { 0.06 } else { 0.0 };

    let radius = CornerRadius::same(10);
    let (fill, text_color, border) = if !enabled {
        match kind {
            ButtonKind::Primary => (
                blend(pal.surface, pal.surface_hover, 0.7),
                pal.text_muted,
                Stroke::new(1.0, pal.border),
            ),
            ButtonKind::Danger => (
                pal.surface,
                blend(pal.danger, pal.text_muted, 0.65),
                Stroke::new(1.0, pal.border),
            ),
            _ => (pal.surface, pal.text_muted, Stroke::new(1.0, pal.border)),
        }
    } else {
        match kind {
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
                blend(
                    pal.surface,
                    pal.danger,
                    0.10 * hover_t.max(if pressed { 1.0 } else { 0.0 }),
                ),
                pal.danger,
                Stroke::new(1.0, blend(pal.border, pal.danger, 0.45)),
            ),
        }
    };
    ui.painter()
        .rect(rect, radius, fill, border, StrokeKind::Inside);
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(11),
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
    } else if allowed && ui.is_enabled() {
        response = response.on_hover_cursor(CursorIcon::NotAllowed);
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
    let alpha_t = hover_t.max(if pressed { 0.7 } else { 0.0 });
    if alpha_t > 0.0 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(10),
            Color32::from_rgba_unmultiplied(
                pal.surface_hover.r(),
                pal.surface_hover.g(),
                pal.surface_hover.b(),
                (255.0 * alpha_t) as u8,
            ),
        );
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(11),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }
    let icon_rect = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    icons::paint(
        ui.painter(),
        icon,
        icon_rect,
        if hovered { pal.text } else { color },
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
    response.on_hover_text(label);
    activated
}

fn folder_button(
    ui: &mut Ui,
    rect: Rect,
    short: &str,
    full_path: &str,
    pal: &Palette,
    lang: Language,
) -> bool {
    let enabled = ui.is_enabled();
    let label = match lang {
        Language::Russian => format!("Сохранять в: {short}"),
        Language::English => format!("Save to: {short}"),
    };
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
    let fill = blend(pal.surface, pal.surface_hover, hover_t);
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        fill,
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(11),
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
    response.on_hover_text(format!(
        "{full_path}\n{}",
        pick(lang, "Изменить папку загрузки", "Change download folder")
    ));
    activated
}

fn support_button_width(ui: &Ui, lang: Language) -> f32 {
    let text_w = ui
        .painter()
        .layout_no_wrap(
            pick(lang, "Поддержать автора", "Support the author").to_owned(),
            theme::font(FontWeight::Regular, 13.0),
            Color32::WHITE,
        )
        .size()
        .x;
    (text_w + 30.0 + 12.0).ceil()
}

fn support_button(ui: &mut Ui, rect: Rect, pal: &Palette, lang: Language) -> bool {
    let enabled = ui.is_enabled();
    let label = pick(lang, "Поддержать автора", "Support the author");
    let id = ui
        .scope_id()
        .with(("support-btn", rect.left().to_bits(), rect.top().to_bits()));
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
    let alpha_t = hover_t.max(if pressed { 0.7 } else { 0.0 });
    if alpha_t > 0.0 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(
                pal.surface_hover.r(),
                pal.surface_hover.g(),
                pal.surface_hover.b(),
                (255.0 * alpha_t) as u8,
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
        Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), vec2(14.0, 14.0));
    icons::paint(ui.painter(), Icon::Heart, icon_rect, pal.accent);
    ui.painter().text(
        pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(FontWeight::Regular, 13.0),
        if hovered {
            pal.text
        } else {
            pal.text_secondary
        },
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
    response.on_hover_text(pick(
        lang,
        "Открыть страницу поддержки автора",
        "Open the author support page",
    ));
    activated
}

fn update_button_width(ui: &Ui, label: &str) -> f32 {
    let text_w = ui
        .painter()
        .layout_no_wrap(
            label.to_owned(),
            theme::font(FontWeight::Medium, 14.0),
            Color32::WHITE,
        )
        .size()
        .x;
    (text_w + 16.0 + 14.0 + 8.0 + 14.0).ceil()
}

/// Toolbar update button. On hover the icon slides down and the surface picks
/// up the accent tint, so the action invites a click without any looping motion.
fn update_button(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    actionable: bool,
    tooltip: &str,
    pal: &Palette,
) -> bool {
    let enabled = ui.is_enabled() && actionable;
    let id = ui
        .scope_id()
        .with(("update-btn", rect.left().to_bits(), rect.top().to_bits()));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(rect, id, sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let hover_t = if enabled {
        ui.ctx()
            .animate_bool_with_time(id.with("hover"), hovered, 0.18)
    } else {
        0.0
    };
    let active = if pressed { 0.6 } else { 0.0 };
    let fill = if enabled {
        blend(pal.surface, pal.accent, 0.16 * hover_t.max(active))
    } else {
        blend(pal.surface, pal.surface_hover, 0.7)
    };
    let border = if enabled {
        blend(pal.border, pal.accent, 0.45 + 0.55 * hover_t)
    } else {
        pal.border
    };
    let text_color = if enabled { pal.text } else { pal.text_muted };
    let icon_color = if enabled {
        blend(pal.accent, pal.accent, 0.0)
    } else {
        pal.text_muted
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(11),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }
    let icon_center = pos2(rect.left() + 22.0, rect.center().y + 2.0 * hover_t);
    icons::paint(
        ui.painter(),
        Icon::Download,
        Rect::from_center_size(icon_center, vec2(14.0, 14.0)),
        icon_color,
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(FontWeight::Medium, 14.0),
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
    if !tooltip.is_empty() {
        let _ = response.on_hover_text(tooltip);
    }
    activated
}

fn compact_button_id(ui: &Ui, rect: Rect, label: &str) -> Id {
    ui.scope_id().with((
        "compact-btn",
        label,
        rect.left().to_bits(),
        rect.top().to_bits(),
    ))
}

fn compact_button(ui: &mut Ui, rect: Rect, label: &str, pal: &Palette) -> bool {
    let enabled = ui.is_enabled();
    let id = compact_button_id(ui, rect, label);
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
    let fill = blend(
        pal.surface,
        pal.surface_hover,
        hover_t.max(if pressed { 1.0 } else { 0.0 }),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );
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
        theme::font(FontWeight::Medium, 13.0),
        if hovered {
            pal.text
        } else {
            pal.text_secondary
        },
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

fn compact_button_width(ui: &Ui, label: &str) -> f32 {
    let text_w = ui
        .painter()
        .layout_no_wrap(
            label.to_owned(),
            theme::font(FontWeight::Medium, 13.0),
            Color32::WHITE,
        )
        .size()
        .x;
    (text_w + 24.0).max(48.0).ceil()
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
    chrome::handle_resize_edges(&ctx, area, true);

    let pending = state.snapshot.pending_add.clone();
    let pending_magnet = state.snapshot.pending_magnet.clone();
    if pending.is_some() {
        state.settings = None;
    }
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
    let blocking = state.language_chooser
        || pending.is_some()
        || pending_magnet.is_some()
        || state.settings.is_some()
        || state.whats_new.is_some()
        || modal_row.is_some();

    if blocking {
        let mut ignored = Vec::new();
        ui.add_enabled_ui(false, |ui| {
            draw_shell(ui, state, &pal, area, &mut ignored);
        });
    } else {
        draw_shell(ui, state, &pal, area, &mut actions);
    }

    if state.language_chooser {
        draw_language_chooser(&ctx, &pal, area, &mut actions);
    } else if let Some(label) = pending_magnet {
        draw_pending_magnet_modal(&ctx, state.lang, &pal, area, &label, &mut actions);
    } else if let Some(pending) = pending {
        draw_add_modal(&ctx, state.lang, &pal, area, &pending, &mut actions);
    } else if let Some(settings) = state.settings.as_mut() {
        let lang = state.lang;
        let update = state.update.clone();
        draw_settings_modal(&ctx, lang, settings, &update, &pal, area, &mut actions);
    } else if let Some(notes) = state.whats_new.clone() {
        draw_whats_new_modal(&ctx, state.lang, &pal, area, &notes, &mut actions);
    } else if let Some(row) = modal_row {
        draw_modal(&ctx, state, &pal, area, &row, &mut actions);
    } else {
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
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::V)) {
                actions.push(UiAction::PasteMagnet);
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
    let lang = state.lang;

    chrome::draw_title_bar(
        ui,
        area,
        pal,
        TitleBarOptions {
            pad,
            window_controls: true,
            theme_toggle: None,
            mode: state.theme,
            lang,
        },
    );

    let toolbar_top = area.top() + TITLEBAR_H;
    let toolbar_bottom = toolbar_top + TOOLBAR_H;
    let header_center_y = toolbar_top + TOOLBAR_H / 2.0;
    let normal = state.snapshot.fatal.is_none() && state.snapshot.load == LoadState::Ready;
    let settings_label = pick(lang, "Настройки", "Settings");

    if normal {
        let open_label = pick(lang, "Открыть .torrent", "Open .torrent");
        let open_w = button_width(ui, open_label, ButtonKind::Primary);
        let open_rect = Rect::from_min_size(
            pos2(right - open_w, header_center_y - 22.0),
            vec2(open_w, 44.0),
        );
        let paste_label = pick(lang, "Вставить magnet", "Paste magnet");
        let paste_w = button_width(ui, paste_label, ButtonKind::Secondary);
        let paste_rect = Rect::from_min_size(
            pos2(open_rect.left() - 10.0 - paste_w, header_center_y - 22.0),
            vec2(paste_w, 44.0),
        );
        let mut right_cursor = paste_rect.left() - 10.0;

        let update_spec: Option<(String, bool, String)> = match &state.update {
            UpdateView::Available { version, .. } => Some((
                pick(lang, "Обновить", "Update").to_owned(),
                true,
                match lang {
                    Language::Russian => format!("Доступна версия {version}"),
                    Language::English => format!("Version {version} is available"),
                },
            )),
            UpdateView::Downloading {
                version,
                received,
                total,
            } => {
                let label = if *total > 0 {
                    let pct = ((*received as u128 * 100) / *total as u128).min(100);
                    match lang {
                        Language::Russian => format!("Загрузка {pct}%"),
                        Language::English => format!("Downloading {pct}%"),
                    }
                } else {
                    pick(lang, "Загрузка…", "Downloading…").to_owned()
                };
                let tip = match lang {
                    Language::Russian => format!("Скачиваем версию {version}"),
                    Language::English => format!("Downloading version {version}"),
                };
                Some((label, false, tip))
            }
            UpdateView::Installing { version } => {
                let tip = match lang {
                    Language::Russian => format!("Перезапуск в версию {version}"),
                    Language::English => format!("Restarting into version {version}"),
                };
                Some((
                    pick(lang, "Перезапуск…", "Restarting…").to_owned(),
                    false,
                    tip,
                ))
            }
            _ => None,
        };
        if let Some((label, actionable, tooltip)) = update_spec {
            let w = update_button_width(ui, &label);
            let rect = Rect::from_min_size(
                pos2(right_cursor - w, header_center_y - 22.0),
                vec2(w, 44.0),
            );
            if update_button(ui, rect, &label, actionable, &tooltip, pal) {
                actions.push(UiAction::StartUpdate);
            }
            right_cursor = rect.left() - 10.0;
        }

        // Left group: destination folder and settings.
        let left_avail = right_cursor - left;
        let folder_w = (left_avail - 50.0).min(340.0);
        let mut settings_left = left;
        if folder_w >= 140.0 {
            let folder_rect =
                Rect::from_min_size(pos2(left, header_center_y - 22.0), vec2(folder_w, 44.0));
            let full = state.snapshot.download_dir.display().to_string();
            let short = short_path(&state.snapshot.download_dir);
            if folder_button(ui, folder_rect, &short, &full, pal, lang) {
                actions.push(UiAction::ChooseFolder);
            }
            settings_left = folder_rect.right() + 10.0;
        }
        let settings_rect = Rect::from_min_size(
            pos2(settings_left, header_center_y - 20.0),
            vec2(40.0, 40.0),
        );
        if icon_button(
            ui,
            settings_rect,
            Icon::Settings,
            settings_label,
            pal.text_secondary,
            pal,
        ) {
            actions.push(UiAction::OpenSettings);
        }
        if text_button(ui, paste_rect, paste_label, ButtonKind::Secondary, pal) {
            actions.push(UiAction::PasteMagnet);
        }
        if text_button(ui, open_rect, open_label, ButtonKind::Primary, pal) {
            actions.push(UiAction::OpenFileDialog);
        }
    } else {
        let settings_rect =
            Rect::from_min_size(pos2(right - 40.0, header_center_y - 20.0), vec2(40.0, 40.0));
        if icon_button(
            ui,
            settings_rect,
            Icon::Settings,
            settings_label,
            pal.text_secondary,
            pal,
        ) {
            actions.push(UiAction::OpenSettings);
        }
    }

    ui.painter().line_segment(
        [pos2(left, toolbar_bottom), pos2(right, toolbar_bottom)],
        Stroke::new(1.0, pal.border),
    );

    let banner = active_banner(state.local_banner.as_ref(), state.snapshot.banner.as_ref());
    let highlight = banner.as_ref().and_then(|b| b.highlight_hash.clone());

    let mut content_top = toolbar_bottom + 20.0;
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
            pal.accent
        };
        let icon_rect = Rect::from_center_size(
            pos2(banner_rect.left() + 24.0, banner_rect.center().y),
            vec2(16.0, 16.0),
        );
        icons::paint(ui.painter(), Icon::Alert, icon_rect, icon_color);

        let close_rect = Rect::from_center_size(
            pos2(banner_rect.right() - 26.0, banner_rect.center().y),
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
            pick(lang, "Закрыть сообщение", "Dismiss message"),
            pal.text_secondary,
            pal,
        ) {
            actions.push(UiAction::DismissBanner);
        }
        content_top = banner_rect.bottom() + 16.0;
    }

    let footer_top = area.bottom() - FOOTER_H;
    let content_bottom = footer_top - 12.0;
    let content_rect = Rect::from_min_max(pos2(left, content_top), pos2(right, content_bottom));

    ui.painter().line_segment(
        [pos2(left, footer_top), pos2(right, footer_top)],
        Stroke::new(1.0, pal.border),
    );
    let support_w = support_button_width(ui, lang);
    let support_rect = Rect::from_min_size(
        pos2(right - support_w, footer_top + (FOOTER_H - 32.0) / 2.0),
        vec2(support_w, 32.0),
    );
    if support_button(ui, support_rect, pal, lang) {
        actions.push(UiAction::OpenSupport);
    }
    let tuning_rect = Rect::from_min_max(
        pos2(left, footer_top + 4.0),
        pos2(support_rect.left() - 16.0, area.bottom() - 4.0),
    );
    text_node(
        ui,
        tuning_rect,
        &state.snapshot.tuning_line,
        theme::font(FontWeight::Mono, 12.0),
        pal.text_muted,
        Align2::LEFT_CENTER,
        Some(tuning_rect.width()),
        None,
    );

    if let Some(fatal) = state.snapshot.fatal.clone() {
        draw_fatal(ui, content_rect, lang, &fatal, pal, actions);
    } else if state.snapshot.load == LoadState::Restoring {
        text_node(
            ui,
            content_rect,
            pick(lang, "Восстанавливаем загрузки", "Restoring downloads"),
            theme::font(FontWeight::Regular, 16.0),
            pal.text_secondary,
            Align2::CENTER_CENTER,
            None,
            None,
        );
    } else if state.snapshot.torrents.is_empty() {
        draw_empty(ui, content_rect, pal, lang, actions);
    } else {
        draw_list(
            ui,
            content_rect,
            &state.snapshot,
            &state.speed_samples,
            !state.background,
            highlight.as_deref(),
            pal,
            lang,
            actions,
            &mut state.modal,
        );
    }
}

fn draw_fatal(
    ui: &mut Ui,
    content: Rect,
    lang: Language,
    fatal: &FatalError,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let max_w = content.width().min(540.0);
    let title_font = theme::font(FontWeight::SemiBold, 24.0);
    let msg_font = theme::font(FontWeight::Regular, 14.0);
    let msg_h = wrapped_height(ui, &fatal.message, msg_font.clone(), max_w);
    let btn_h = 44.0;
    let retry_label = pick(lang, "Повторить", "Retry");
    let change_label = pick(lang, "Изменить папку", "Change folder");
    let retry_w = button_width(ui, retry_label, ButtonKind::Primary);
    let change_w = if fatal.can_change_folder {
        button_width(ui, change_label, ButtonKind::Secondary)
    } else {
        0.0
    };
    let gap = if fatal.can_change_folder { 12.0 } else { 0.0 };
    let total_btn_w = change_w + gap + retry_w;
    let block_h = 48.0 + 16.0 + 32.0 + 10.0 + msg_h + 24.0 + btn_h;
    let top = content.center().y - block_h / 2.0;
    let cx = content.center().x;

    let icon_center = pos2(cx, top + 24.0);
    ui.painter()
        .circle_filled(icon_center, 24.0, alpha(pal.danger, 28));
    icons::paint(
        ui.painter(),
        Icon::Alert,
        Rect::from_center_size(icon_center, vec2(20.0, 20.0)),
        pal.danger,
    );

    let title_top = top + 48.0 + 16.0;
    let title_rect = Rect::from_center_size(pos2(cx, title_top + 16.0), vec2(max_w, 32.0));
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
    let msg_top = title_top + 32.0 + 10.0;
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
        if text_button(ui, change_rect, change_label, ButtonKind::Secondary, pal) {
            actions.push(UiAction::ChooseFolderForFatal);
        }
    }
    let retry_rect =
        Rect::from_min_size(pos2(start_x + change_w + gap, btn_y), vec2(retry_w, btn_h));
    if text_button(ui, retry_rect, retry_label, ButtonKind::Primary, pal) {
        actions.push(UiAction::RetryStartup);
    }
}

fn draw_empty(
    ui: &mut Ui,
    content: Rect,
    pal: &Palette,
    lang: Language,
    actions: &mut Vec<UiAction>,
) {
    let total_h = 56.0 + 20.0 + 34.0 + 10.0 + 22.0 + 24.0 + 44.0 + 28.0 + 4.0;
    let top = content.center().y - total_h / 2.0;
    let cx = content.center().x;

    let mark_rect = Rect::from_center_size(pos2(cx, top + 28.0), vec2(56.0, 56.0));
    brand::paint_mark(ui.painter(), mark_rect, pal);

    let title_top = top + 56.0 + 20.0;
    let title_rect =
        Rect::from_center_size(pos2(cx, title_top + 17.0), vec2(content.width(), 34.0));
    text_node(
        ui,
        title_rect,
        pick(lang, "Перетащите .torrent сюда", "Drop a .torrent here"),
        theme::font(FontWeight::SemiBold, 26.0),
        pal.text,
        Align2::CENTER_CENTER,
        Some(content.width()),
        None,
    );
    let sub_top = title_top + 34.0 + 10.0;
    let sub_rect = Rect::from_center_size(pos2(cx, sub_top + 11.0), vec2(content.width(), 22.0));
    text_node(
        ui,
        sub_rect,
        pick(
            lang,
            "Спросим, куда сохранить файлы, и начнём загрузку",
            "We will ask where to save the files, then start the download",
        ),
        theme::font(FontWeight::Regular, 14.0),
        pal.text_secondary,
        Align2::CENTER_CENTER,
        Some(content.width()),
        None,
    );
    let open_label = pick(lang, "Выбрать файл", "Choose file");
    let paste_label = pick(lang, "Вставить magnet", "Paste magnet");
    let open_w = button_width(ui, open_label, ButtonKind::Primary);
    let paste_w = button_width(ui, paste_label, ButtonKind::Secondary);
    let gap = 10.0;
    let btn_top = sub_top + 22.0 + 24.0;
    let start_x = cx - (open_w + gap + paste_w) / 2.0;
    let open_rect = Rect::from_min_size(pos2(start_x, btn_top), vec2(open_w, 44.0));
    let paste_rect =
        Rect::from_min_size(pos2(start_x + open_w + gap, btn_top), vec2(paste_w, 44.0));
    if text_button(ui, open_rect, open_label, ButtonKind::Primary, pal) {
        actions.push(UiAction::OpenFileDialog);
    }
    if text_button(ui, paste_rect, paste_label, ButtonKind::Secondary, pal) {
        actions.push(UiAction::PasteMagnet);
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

/// Monotone cubic (PCHIP) interpolation of equally spaced normalized values.
/// Keeps the curve smooth without overshooting speed spikes or going below zero.
fn smooth_curve(values: &[f32], out_count: usize) -> Vec<f32> {
    let n = values.len();
    if n < 2 || out_count < 2 {
        return values.to_vec();
    }
    let mut slopes = Vec::with_capacity(n - 1);
    for pair in values.windows(2) {
        slopes.push(pair[1] - pair[0]);
    }
    let mut tangents = vec![0.0_f32; n];
    tangents[0] = slopes[0];
    tangents[n - 1] = slopes[n - 2];
    for i in 1..n - 1 {
        let a = slopes[i - 1];
        let b = slopes[i];
        if a * b <= 0.0 {
            tangents[i] = 0.0;
        } else {
            let mut tangent = 0.5 * (a + b);
            let limit = 3.0 * a.abs().min(b.abs());
            if tangent.abs() > limit {
                tangent = limit.copysign(tangent);
            }
            tangents[i] = tangent;
        }
    }
    let last = (n - 1) as f32;
    let mut out = Vec::with_capacity(out_count);
    for i in 0..out_count {
        let position = last * i as f32 / (out_count - 1) as f32;
        let segment = (position.floor() as usize).min(n - 2);
        let t = position - segment as f32;
        let t2 = t * t;
        let t3 = t2 * t;
        let p0 = values[segment];
        let p1 = values[segment + 1];
        let m0 = tangents[segment];
        let m1 = tangents[segment + 1];
        let value = (2.0 * t3 - 3.0 * t2 + 1.0) * p0
            + (t3 - 2.0 * t2 + t) * m0
            + (-2.0 * t3 + 3.0 * t2) * p1
            + (t3 - t2) * m1;
        out.push(value.clamp(0.0, 1.0));
    }
    out
}

fn draw_sparkline(
    painter: &egui::Painter,
    rect: Rect,
    samples: &VecDeque<u64>,
    pal: &Palette,
    smooth: bool,
) {
    if rect.width() <= 2.0 || rect.height() <= 2.0 {
        return;
    }
    let bottom = rect.bottom();
    painter.line_segment(
        [pos2(rect.left(), bottom), pos2(rect.right(), bottom)],
        Stroke::new(1.0, pal.rail_track),
    );
    if samples.is_empty() {
        painter.circle_filled(pos2(rect.right() - 2.0, bottom), 2.5, pal.accent);
        return;
    }
    let max = samples.iter().copied().max().unwrap_or(0).max(1) as f64;
    let normalized: Vec<f32> = samples
        .iter()
        .map(|&value| ((value as f64) / max).clamp(0.0, 1.0) as f32)
        .collect();
    let height = rect.height() - 4.0;
    let points: Vec<Pos2> = if normalized.len() == 1 {
        vec![pos2(rect.right(), bottom - normalized[0] * height)]
    } else if smooth {
        // Sample the curve once per logical pixel: resolution is independent of
        // how many samples were collected, so cost stays tiny at 4 Hz.
        let out_count = (rect.width().ceil() as usize).clamp(2, 320);
        let curve = smooth_curve(&normalized, out_count);
        curve
            .iter()
            .enumerate()
            .map(|(i, &ratio)| {
                let x = rect.left() + rect.width() * i as f32 / (out_count - 1) as f32;
                pos2(x, bottom - ratio * height)
            })
            .collect()
    } else {
        let count = normalized.len();
        normalized
            .iter()
            .enumerate()
            .map(|(i, &ratio)| {
                let x = rect.left() + rect.width() * i as f32 / (count - 1) as f32;
                pos2(x, bottom - ratio * height)
            })
            .collect()
    };

    if points.len() >= 2 {
        // One triangle strip for the fill is much cheaper than a polygon shape
        // per sample interval.
        let fill = alpha(pal.accent, 30);
        let mut mesh = egui::Mesh::default();
        for point in &points {
            mesh.colored_vertex(pos2(point.x, bottom), fill);
            mesh.colored_vertex(*point, fill);
        }
        for i in 0..points.len() - 1 {
            let base = (i * 2) as u32;
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base + 1, base + 3, base + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
        painter.add(egui::Shape::line(
            points.clone(),
            Stroke::new(1.8, pal.accent),
        ));
    }
    if let Some(last) = points.last() {
        painter.circle_filled(*last, 3.0, pal.accent);
        painter.circle_filled(*last, 1.3, pal.bg);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_speed_console(
    ui: &mut Ui,
    rect: Rect,
    snapshot: &EngineSnapshot,
    history: &VecDeque<u64>,
    smooth_chart: bool,
    lang: Language,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    ui.painter().rect(
        rect,
        CornerRadius::same(ROW_RADIUS),
        pal.surface,
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );
    let inner = Rect::from_min_max(
        pos2(rect.left() + 24.0, rect.top()),
        pos2(rect.right() - 24.0, rect.bottom()),
    );
    let count = snapshot.torrents.len();
    let count_text = format!("{count} {}", plural_loads_lang(count, lang));
    let count_font = theme::font(FontWeight::Mono, 13.0);
    let count_w = ui
        .painter()
        .layout_no_wrap(count_text.clone(), count_font.clone(), pal.text_muted)
        .size()
        .x;
    let top_text = Rect::from_min_max(
        pos2(inner.left(), rect.top() + 14.0),
        pos2(inner.left() + 200.0, rect.top() + 36.0),
    );
    text_node(
        ui,
        top_text,
        &count_text,
        count_font,
        pal.text_muted,
        Align2::LEFT_CENTER,
        Some(top_text.width()),
        None,
    );

    let any_active = snapshot.torrents.iter().any(|view| view.status.is_active());
    let any_paused = snapshot
        .torrents
        .iter()
        .any(|view| view.status == TorrentStatus::Paused);
    if count > 1
        && (any_active || any_paused)
        && let Some(label) = if any_active {
            Some(pick(lang, "Пауза всех", "Pause all"))
        } else {
            Some(pick(lang, "Продолжить всех", "Resume all"))
        }
    {
        let width = compact_button_width(ui, label);
        let btn_rect = Rect::from_min_size(
            pos2(inner.left() + count_w + 16.0, rect.top() + 11.0),
            vec2(width, 28.0),
        );
        if compact_button(ui, btn_rect, label, pal) {
            actions.push(if any_active {
                UiAction::PauseAll
            } else {
                UiAction::ResumeAll
            });
        }
    }

    let total_speed = snapshot.total_speed_bps();
    let (number, unit) = format_speed_parts_lang(total_speed, lang);
    let total_text = match lang {
        Language::Russian => format!("всего {number} {unit}"),
        Language::English => format!("total {number} {unit}"),
    };
    let right_top = Rect::from_min_max(
        pos2(inner.center().x, rect.top() + 14.0),
        pos2(inner.right(), rect.top() + 36.0),
    );
    text_node(
        ui,
        right_top,
        &total_text,
        theme::font(FontWeight::Mono, 13.0),
        pal.text_muted,
        Align2::RIGHT_CENTER,
        Some(right_top.width()),
        None,
    );

    let number_font = theme::font(FontWeight::MonoMedium, 38.0);
    let unit_font = theme::font(FontWeight::Mono, 14.0);
    let number_w = ui
        .painter()
        .layout_no_wrap(number.clone(), number_font.clone(), pal.accent)
        .size()
        .x;
    let baseline_y = rect.top() + 62.0;
    painter_text_node(
        ui,
        Rect::from_min_max(
            pos2(inner.left(), baseline_y - 24.0),
            pos2(inner.left() + number_w + 2.0, baseline_y + 24.0),
        ),
        &number,
        number_font,
        pal.accent,
        Align2::LEFT_CENTER,
    );
    let unit_rect = Rect::from_min_max(
        pos2(inner.left() + number_w + 8.0, baseline_y - 12.0),
        pos2(inner.right(), baseline_y + 12.0),
    );
    text_node(
        ui,
        unit_rect,
        unit,
        unit_font,
        pal.text_secondary,
        Align2::LEFT_CENTER,
        Some(unit_rect.width()),
        None,
    );

    let chart_w = (rect.width() * 0.34).clamp(170.0, 300.0);
    let chart_rect = Rect::from_min_max(
        pos2(inner.right() - chart_w, rect.top() + 44.0),
        pos2(inner.right(), rect.top() + 86.0),
    );
    draw_sparkline(ui.painter(), chart_rect, history, pal, smooth_chart);
}

/// Keeps scrollbars visible when needed but styled from the neutral palette
/// instead of the bright default widget text color.
fn style_scrollbar(ui: &mut Ui, pal: &Palette) {
    let visuals = ui.visuals_mut();
    visuals.extreme_bg_color = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_fill = blend(pal.rail_track, pal.text_muted, 0.55);
    visuals.widgets.hovered.bg_fill = pal.text_muted;
    visuals.widgets.active.bg_fill = pal.text_secondary;
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.foreground_color = false;
    scroll.floating = false;
    scroll.bar_width = 6.0;
    scroll.bar_inner_margin = 4.0;
    scroll.bar_outer_margin = 0.0;
}

fn painter_text_node(
    ui: &mut Ui,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align2,
) {
    ui.painter()
        .text(text_pos(rect, align), align, text, font, color);
    let id = ui.scope_id().with((
        "painter-text",
        text,
        rect.left().to_bits(),
        rect.top().to_bits(),
    ));
    let response = ui.interact(rect, id, Sense::hover());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, enabled, text));
}

#[allow(clippy::too_many_arguments)]
fn draw_list(
    ui: &mut Ui,
    content: Rect,
    snapshot: &EngineSnapshot,
    history: &VecDeque<u64>,
    smooth_chart: bool,
    highlight: Option<&str>,
    pal: &Palette,
    lang: Language,
    actions: &mut Vec<UiAction>,
    modal: &mut Option<String>,
) {
    let console_h = 104.0;
    let console_rect = Rect::from_min_max(
        pos2(content.left(), content.top()),
        pos2(content.right(), content.top() + console_h),
    );
    draw_speed_console(
        ui,
        console_rect,
        snapshot,
        history,
        smooth_chart,
        lang,
        pal,
        actions,
    );

    let scroll_rect = Rect::from_min_max(
        pos2(content.left(), console_rect.bottom() + 12.0),
        content.max,
    );
    ui.scope_builder(UiBuilder::new().max_rect(scroll_rect), |ui| {
        style_scrollbar(ui, pal);
        egui::ScrollArea::vertical()
            .id_salt("torrent-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let width = ui.available_width();
                for view in &snapshot.torrents {
                    let (row_rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
                    let is_highlight = highlight == Some(view.info_hash.as_str());
                    draw_row(ui, row_rect, view, is_highlight, pal, lang, actions, modal);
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
    CopyText(String),
}

fn active_banner(local: Option<&Banner>, snapshot: Option<&Banner>) -> Option<Banner> {
    if let Some(remote) = snapshot
        && remote.is_error
    {
        return Some(remote.clone());
    }
    local.cloned().or_else(|| snapshot.cloned())
}

fn safety_parts(safety: &SafetyView, lang: Language) -> (Vec<String>, bool) {
    let mut parts = Vec::new();
    let mut danger = false;
    if let Some(scan) = &safety.scan {
        let text = match scan {
            CheckState::Running => pick(lang, "Defender: проверяем…", "Defender: scanning…"),
            CheckState::Clean => pick(lang, "Defender: чисто", "Defender: clean"),
            CheckState::Threats => {
                danger = true;
                pick(lang, "Defender: угроза", "Defender: threat")
            }
            CheckState::Unavailable => pick(lang, "Defender: недоступен", "Defender: unavailable"),
            CheckState::Failed => pick(lang, "Defender: ошибка", "Defender: failed"),
        };
        parts.push(text.to_owned());
    }
    if let Some(hashes) = &safety.hashes {
        let text = match hashes {
            HashCheck::Running => pick(lang, "SHA-256: считаем…", "SHA-256: computing…").to_owned(),
            HashCheck::Ready(digests) => match digests.as_slice() {
                [] => pick(lang, "SHA-256: нет файлов", "SHA-256: no files").to_owned(),
                [one] => format!("SHA-256: {}…", &one.sha256[..one.sha256.len().min(12)]),
                many => match lang {
                    Language::Russian => format!("SHA-256: файлов {}", many.len()),
                    Language::English => format!("SHA-256: {} files", many.len()),
                },
            },
            HashCheck::Failed => pick(lang, "SHA-256: ошибка", "SHA-256: failed").to_owned(),
        };
        parts.push(text);
    }
    (parts, danger)
}

fn hash_copy_text(safety: &SafetyView) -> Option<String> {
    let Some(HashCheck::Ready(digests)) = &safety.hashes else {
        return None;
    };
    if digests.is_empty() {
        return None;
    }
    Some(
        digests
            .iter()
            .map(|digest| format!("{}  {}", digest.sha256, digest.name))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn of_total(progress: u64, total: u64, lang: Language) -> String {
    let done = format_bytes_lang(progress, lang);
    let total = format_bytes_lang(total, lang);
    match lang {
        Language::Russian => format!("{done} из {total}"),
        Language::English => format!("{done} of {total}"),
    }
}

fn row_meta(view: &TorrentView, pal: &Palette, lang: Language) -> (String, Color32) {
    match &view.status {
        TorrentStatus::Error(message) => (message.clone(), pal.danger),
        TorrentStatus::Connecting => {
            if view.total_bytes > 0 {
                (format_bytes_lang(view.total_bytes, lang), pal.text_muted)
            } else {
                (String::new(), pal.text_muted)
            }
        }
        TorrentStatus::SearchingPeers => {
            let base = of_total(view.progress_bytes, view.total_bytes, lang);
            let peers = if view.peers == 0 {
                pick(lang, "пиров пока нет", "no peers yet").to_owned()
            } else {
                format!("{} {}", view.peers, plural_peers_lang(view.peers, lang))
            };
            (format!("{base} · {peers}"), pal.text_muted)
        }
        TorrentStatus::Downloading => {
            let mut meta = of_total(view.progress_bytes, view.total_bytes, lang);
            if view.peers > 0 {
                meta.push_str(&format!(
                    " · {} {}",
                    view.peers,
                    plural_peers_lang(view.peers, lang)
                ));
            }
            if let Some(eta) = view.eta_secs {
                meta.push_str(&format!(
                    " · {} {}",
                    pick(lang, "осталось", "left"),
                    format_eta_lang(eta, lang)
                ));
            }
            (meta, pal.text_muted)
        }
        TorrentStatus::Seeding => {
            let ratio_raw = format_ratio_input(view.ratio());
            let ratio = match lang {
                Language::Russian => ratio_raw.replace('.', ","),
                Language::English => ratio_raw,
            };
            let uploaded = format_bytes_lang(view.uploaded_bytes, lang);
            let mut meta = match lang {
                Language::Russian => format!("Раздаётся · рейтинг {ratio} · отдано {uploaded}"),
                Language::English => format!("Seeding · ratio {ratio} · uploaded {uploaded}"),
            };
            let (parts, danger) = safety_parts(&view.safety, lang);
            for part in parts {
                meta.push_str(" · ");
                meta.push_str(&part);
            }
            let color = if danger {
                pal.danger
            } else {
                pal.text_secondary
            };
            (meta, color)
        }
        TorrentStatus::Queued => (
            pick(lang, "Ждёт своей очереди", "Waiting for a free slot").to_owned(),
            pal.text_muted,
        ),
        TorrentStatus::Paused => {
            let mut meta = of_total(view.progress_bytes, view.total_bytes, lang);
            let (parts, danger) = safety_parts(&view.safety, lang);
            for part in parts {
                meta.push_str(" · ");
                meta.push_str(&part);
            }
            let color = if danger { pal.danger } else { pal.text_muted };
            (meta, color)
        }
        TorrentStatus::Completed => {
            let mut meta = format_bytes_lang(view.total_bytes, lang);
            let (parts, danger) = safety_parts(&view.safety, lang);
            for part in parts {
                meta.push_str(" · ");
                meta.push_str(&part);
            }
            let color = if danger { pal.danger } else { pal.text_muted };
            (meta, color)
        }
    }
}

fn row_status_visual(view: &TorrentView, pal: &Palette) -> (Icon, Color32, Color32) {
    match &view.status {
        TorrentStatus::Downloading => (Icon::Download, pal.accent, alpha(pal.accent, 30)),
        TorrentStatus::SearchingPeers => (
            Icon::Download,
            pal.text_secondary,
            alpha(pal.text_secondary, 20),
        ),
        TorrentStatus::Connecting => (Icon::Download, pal.text_muted, alpha(pal.text_muted, 18)),
        TorrentStatus::Seeding => (Icon::Upload, pal.success, alpha(pal.success, 28)),
        TorrentStatus::Queued => (Icon::Download, pal.text_muted, alpha(pal.text_muted, 18)),
        TorrentStatus::Paused => (
            Icon::Pause,
            pal.text_secondary,
            alpha(pal.text_secondary, 20),
        ),
        TorrentStatus::Completed => (Icon::Check, pal.success, alpha(pal.success, 28)),
        TorrentStatus::Error(_) => (Icon::Alert, pal.danger, alpha(pal.danger, 30)),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    ui: &mut Ui,
    row_rect: Rect,
    view: &TorrentView,
    highlight: bool,
    pal: &Palette,
    lang: Language,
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
        CornerRadius::same(ROW_RADIUS),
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
    let top_rect = Rect::from_min_max(inner.left_top(), pos2(inner.right(), inner.top() + 36.0));
    let second_rect = Rect::from_min_max(
        pos2(inner.left(), rail_rect.top() - 12.0 - 36.0),
        pos2(inner.right(), rail_rect.top() - 12.0),
    );

    let (tile_icon, tile_color, tile_bg) = row_status_visual(view, pal);
    let tile_rect = Rect::from_min_size(
        pos2(inner.left(), top_rect.top() + 18.0 - 20.0),
        vec2(40.0, 40.0),
    );
    ui.painter()
        .rect_filled(tile_rect, CornerRadius::same(12), tile_bg);
    icons::paint(
        ui.painter(),
        tile_icon,
        Rect::from_center_size(tile_rect.center(), vec2(18.0, 18.0)),
        tile_color,
    );
    let name_left = tile_rect.right() + 14.0;

    let right_w = RIGHT_BLOCK.min((inner.width() * 0.55).max(0.0));
    let right_rect = Rect::from_min_max(
        pos2(inner.right() - right_w, top_rect.top()),
        pos2(inner.right(), top_rect.bottom()),
    );
    let name_rect = Rect::from_min_max(
        pos2(name_left, top_rect.top()),
        pos2(right_rect.left() - 16.0, top_rect.bottom()),
    );
    text_node(
        ui,
        name_rect,
        &view.name,
        theme::font(FontWeight::Medium, 17.0),
        pal.text,
        Align2::LEFT_CENTER,
        Some(name_rect.width()),
        Some(&view.name),
    );

    match &view.status {
        TorrentStatus::Downloading | TorrentStatus::Seeding => {
            let (speed_bps, speed_color) = match view.status {
                TorrentStatus::Seeding => (view.upload_speed_bps, pal.success),
                _ => (view.speed_bps, pal.accent),
            };
            let (number, unit) = format_speed_parts_lang(speed_bps, lang);
            let unit_font = theme::font(FontWeight::Mono, 13.0);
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
                theme::font(FontWeight::MonoMedium, 30.0),
                speed_color,
                Align2::RIGHT_CENTER,
                None,
                None,
            );
        }
        TorrentStatus::Completed => {
            let label = pick(lang, "Готово", "Completed");
            let font = theme::font(FontWeight::Medium, 18.0);
            let text_w = ui
                .painter()
                .layout_no_wrap(label.to_owned(), font.clone(), pal.success)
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
                label,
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
            pick(lang, "Пауза", "Paused"),
            theme::font(FontWeight::Medium, 18.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
        TorrentStatus::Error(_) => text_node(
            ui,
            right_rect,
            pick(lang, "Ошибка", "Error"),
            theme::font(FontWeight::Medium, 18.0),
            pal.danger,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
        TorrentStatus::Connecting => text_node(
            ui,
            right_rect,
            pick(lang, "Подключаемся", "Connecting"),
            theme::font(FontWeight::Medium, 16.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
        TorrentStatus::SearchingPeers => text_node(
            ui,
            right_rect,
            pick(lang, "Ищем пиров", "Finding peers"),
            theme::font(FontWeight::Medium, 16.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
        TorrentStatus::Queued => text_node(
            ui,
            right_rect,
            pick(lang, "В очереди", "Queued"),
            theme::font(FontWeight::Medium, 16.0),
            pal.text_secondary,
            Align2::RIGHT_CENTER,
            None,
            None,
        ),
    }

    let hash = view.info_hash.clone();
    let label_pause = pick(lang, "Пауза", "Pause");
    let label_resume = pick(lang, "Продолжить", "Resume");
    let label_retry = pick(lang, "Повторить", "Retry");
    let label_folder = pick(lang, "Открыть папку", "Open folder");
    let label_remove = pick(lang, "Убрать загрузку", "Remove download");
    let mut buttons: Vec<(Icon, &'static str, RowAction)> = Vec::new();
    match &view.status {
        TorrentStatus::Downloading
        | TorrentStatus::Seeding
        | TorrentStatus::Queued
        | TorrentStatus::SearchingPeers
        | TorrentStatus::Connecting => {
            buttons.push((Icon::Pause, label_pause, RowAction::Pause(hash.clone())));
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    label_folder,
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((Icon::Close, label_remove, RowAction::Remove(hash.clone())));
        }
        TorrentStatus::Paused => {
            buttons.push((Icon::Play, label_resume, RowAction::Resume(hash.clone())));
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    label_folder,
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((Icon::Close, label_remove, RowAction::Remove(hash.clone())));
        }
        TorrentStatus::Completed => {
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    label_folder,
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((Icon::Close, label_remove, RowAction::Remove(hash.clone())));
        }
        TorrentStatus::Error(_) => {
            buttons.push((Icon::Retry, label_retry, RowAction::Retry(hash.clone())));
            if view.folder_exists {
                buttons.push((
                    Icon::Folder,
                    label_folder,
                    RowAction::OpenFolder(view.output_folder.clone()),
                ));
            }
            buttons.push((Icon::Close, label_remove, RowAction::Remove(hash.clone())));
        }
    }
    if matches!(
        view.status,
        TorrentStatus::Completed | TorrentStatus::Seeding | TorrentStatus::Paused
    ) && let Some(text) = hash_copy_text(&view.safety)
    {
        let label = pick(lang, "Скопировать SHA-256", "Copy SHA-256");
        let index = buttons.len().saturating_sub(1);
        buttons.insert(index, (Icon::Copy, label, RowAction::CopyText(text)));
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
                RowAction::CopyText(text) => actions.push(UiAction::CopyText(text.clone())),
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
        pos2(name_left, second_rect.top()),
        pos2(meta_right, second_rect.bottom()),
    );
    let (meta, meta_color) = row_meta(view, pal, lang);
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
        TorrentStatus::Completed | TorrentStatus::Seeding => (pal.success, None, 1.0),
        TorrentStatus::Queued => (pal.rail_track, None, view.fraction()),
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

fn destination_field_id(ui: &Ui, rect: Rect) -> Id {
    ui.scope_id().with((
        "destination-field",
        rect.left().to_bits(),
        rect.top().to_bits(),
    ))
}

fn destination_field(
    ui: &mut Ui,
    rect: Rect,
    short: &str,
    full_path: &str,
    pal: &Palette,
    lang: Language,
) -> bool {
    let enabled = ui.is_enabled();
    let label = pick(
        lang,
        "Изменить папку назначения",
        "Change destination folder",
    );
    let id = destination_field_id(ui, rect);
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
    let fill = blend(
        pal.surface,
        pal.surface_hover,
        hover_t.max(if pressed { 1.0 } else { 0.0 }),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        fill,
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(11),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }

    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(16.0, 16.0));
    icons::paint(ui.painter(), Icon::Folder, icon_rect, pal.text_secondary);

    let action_font = theme::font(FontWeight::Regular, 13.0);
    let action = pick(lang, "Изменить", "Change");
    let action_w = ui
        .painter()
        .layout_no_wrap(action.to_owned(), action_font.clone(), pal.text_secondary)
        .size()
        .x;
    let action_rect = Rect::from_min_max(
        pos2(rect.right() - 14.0 - action_w, rect.top()),
        pos2(rect.right() - 14.0, rect.bottom()),
    );
    ui.painter().text(
        action_rect.center(),
        Align2::CENTER_CENTER,
        action,
        action_font,
        if hovered {
            pal.text
        } else {
            pal.text_secondary
        },
    );

    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 36.0, rect.top()),
        pos2(action_rect.left() - 12.0, rect.bottom()),
    );
    let path_font = theme::font(FontWeight::Regular, 14.0);
    let display = elide(ui, short, &path_font, pal.text, text_rect.width());
    ui.painter().text(
        pos2(text_rect.left(), text_rect.center().y),
        Align2::LEFT_CENTER,
        display,
        path_font,
        pal.text,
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
    response.on_hover_text(format!(
        "{full_path}\n{}",
        pick(lang, "Выбрать другую папку", "Choose another folder")
    ));
    activated
}

enum AddModalResult {
    Cancel,
    ChooseFolder,
    Confirm,
    ToggleFile {
        torrent_index: usize,
        file_index: usize,
        selected: bool,
    },
    SetAll(bool),
}

fn pending_file_row(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    file: &PendingFileView,
    pal: &Palette,
    lang: Language,
) -> bool {
    let enabled = ui.is_enabled();
    let mut response = ui.interact(rect, id, Sense::click());
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    if hovered || pressed {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(8),
            if pressed {
                pal.rail_track
            } else {
                pal.surface_hover
            },
        );
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            CornerRadius::same(8),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Inside,
        );
    }
    let box_rect =
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 18.0));
    if file.selected {
        ui.painter()
            .rect_filled(box_rect, CornerRadius::same(5), pal.accent);
        icons::paint(
            ui.painter(),
            Icon::Check,
            Rect::from_center_size(box_rect.center(), vec2(12.0, 12.0)),
            pal.bg,
        );
    } else {
        ui.painter().rect(
            box_rect,
            CornerRadius::same(5),
            Color32::TRANSPARENT,
            Stroke::new(
                1.5,
                if hovered {
                    pal.text_secondary
                } else {
                    blend(pal.rail_track, pal.text_muted, 0.65)
                },
            ),
            StrokeKind::Inside,
        );
    }
    let size_text = format_bytes_lang(file.length, lang);
    let size_font = theme::font(FontWeight::Mono, 12.0);
    let size_w = ui
        .painter()
        .layout_no_wrap(size_text.clone(), size_font.clone(), pal.text_muted)
        .size()
        .x;
    let size_rect = Rect::from_min_max(
        pos2(rect.right() - 12.0 - size_w, rect.top()),
        pos2(rect.right() - 12.0, rect.bottom()),
    );
    ui.painter().text(
        size_rect.center(),
        Align2::CENTER_CENTER,
        &size_text,
        size_font,
        pal.text_muted,
    );
    let name_rect = Rect::from_min_max(
        pos2(rect.left() + 38.0, rect.top()),
        pos2(size_rect.left() - 12.0, rect.bottom()),
    );
    let name_font = theme::font(FontWeight::Regular, 13.0);
    let name_color = if file.selected {
        pal.text
    } else {
        pal.text_muted
    };
    let display = elide(ui, &file.name, &name_font, name_color, name_rect.width());
    ui.painter().text(
        pos2(name_rect.left(), name_rect.center().y),
        Align2::LEFT_CENTER,
        display,
        name_font,
        name_color,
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
    let accessible = file.name.clone();
    response.widget_info(|| {
        WidgetInfo::selected(Role::CheckBox, enabled, file.selected, accessible.clone())
    });
    response.on_hover_text(format!("{}\n{}", file.name, size_text));
    activated
}

#[allow(clippy::too_many_arguments)]
fn draw_add_modal(
    ctx: &egui::Context,
    lang: Language,
    pal: &Palette,
    area: Rect,
    pending: &PendingAddView,
    actions: &mut Vec<UiAction>,
) {
    let count = pending.names.len();
    let card_w = 640.0_f32.min(area.width() - 48.0);
    let error_extra = if pending.error.is_some() { 28.0 } else { 0.0 };
    let wanted_h = 344.0 + 36.0 * pending.files.len() as f32 + error_extra;
    let card_h = wanted_h
        .clamp(360.0, 560.0)
        .min((area.height() - 24.0).max(300.0));
    let card_pos = pos2(
        (area.center().x - card_w / 2.0).round(),
        (area.center().y - card_h / 2.0).round(),
    );
    let card_rect = Rect::from_min_size(card_pos, vec2(card_w, card_h));
    let mut result: Option<AddModalResult> = None;
    let mut backdrop_clicked = false;

    Area::new(Id::unique("rustload-add-modal"))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let (screen_rect, backdrop) = ui.allocate_exact_size(area.size(), Sense::click());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(150));
            ui.painter().rect(
                card_rect,
                CornerRadius::same(18),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let inner = card_rect.shrink2(vec2(28.0, 28.0));

            let title_rect =
                Rect::from_min_max(inner.left_top(), pos2(inner.right(), inner.top() + 28.0));
            text_node(
                ui,
                title_rect,
                pick(lang, "Куда сохранить?", "Where to save?"),
                theme::font(FontWeight::SemiBold, 20.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );

            let first = pending.names.first().map(String::as_str).unwrap_or(pick(
                lang,
                "Торрент",
                "Torrent",
            ));
            let selected_size = format_bytes_lang(pending.total_bytes, lang);
            let meta = if count <= 1 {
                format!("{first} · {selected_size}")
            } else {
                match lang {
                    Language::Russian => format!("{first} и ещё {} · {selected_size}", count - 1),
                    Language::English => {
                        format!("{first} and {} more · {selected_size}", count - 1)
                    }
                }
            };
            let meta_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 36.0),
                pos2(inner.right(), inner.top() + 56.0),
            );
            text_node(
                ui,
                meta_rect,
                &meta,
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(meta_rect.width()),
                Some(&meta),
            );

            let label_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 76.0),
                pos2(inner.right(), inner.top() + 96.0),
            );
            text_node(
                ui,
                label_rect,
                pick(lang, "Папка назначения", "Destination folder"),
                theme::font(FontWeight::Regular, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(label_rect.width()),
                None,
            );

            let field_top = inner.top() + 100.0;
            let field_rect = Rect::from_min_max(
                pos2(inner.left(), field_top),
                pos2(inner.right(), field_top + 44.0),
            );
            let full = pending.folder.display().to_string();
            let short = short_path(&pending.folder);
            if destination_field(ui, field_rect, &short, &full, pal, lang) {
                result = Some(AddModalResult::ChooseFolder);
            }

            let preview_top = field_rect.bottom() + 8.0;
            let preview_bottom = preview_top + 20.0;
            if count <= 1 {
                let prefix = pick(lang, "Файлы попадут в", "Files will go to");
                let prefix_font = theme::font(FontWeight::Regular, 13.0);
                let prefix_w = ui
                    .painter()
                    .layout_no_wrap(prefix.to_owned(), prefix_font.clone(), pal.text_muted)
                    .size()
                    .x;
                let prefix_rect = Rect::from_min_max(
                    pos2(inner.left(), preview_top),
                    pos2(inner.left() + prefix_w, preview_bottom),
                );
                text_node(
                    ui,
                    prefix_rect,
                    prefix,
                    prefix_font,
                    pal.text_muted,
                    Align2::LEFT_CENTER,
                    None,
                    None,
                );
                let target = pending
                    .folder
                    .join(sanitize_folder_name(first))
                    .display()
                    .to_string();
                let path_rect = Rect::from_min_max(
                    pos2(prefix_rect.right() + 8.0, preview_top),
                    pos2(inner.right(), preview_bottom),
                );
                text_node(
                    ui,
                    path_rect,
                    &target,
                    theme::font(FontWeight::Mono, 13.0),
                    pal.text_secondary,
                    Align2::LEFT_CENTER,
                    Some(path_rect.width()),
                    Some(&target),
                );
            } else {
                let preview_rect = Rect::from_min_max(
                    pos2(inner.left(), preview_top),
                    pos2(inner.right(), preview_bottom),
                );
                text_node(
                    ui,
                    preview_rect,
                    pick(
                        lang,
                        "Каждый торрент получит отдельную папку внутри выбранной",
                        "Each torrent gets its own folder inside the selected one",
                    ),
                    theme::font(FontWeight::Regular, 13.0),
                    pal.text_muted,
                    Align2::LEFT_CENTER,
                    Some(preview_rect.width()),
                    None,
                );
            }

            let selected_count = pending.files.iter().filter(|f| f.selected).count();
            let all_selected = selected_count == pending.files.len() && !pending.files.is_empty();
            let files_header_top = preview_bottom + 12.0;
            let files_label = match lang {
                Language::Russian => {
                    format!("Файлы, {} из {}", selected_count, pending.files.len())
                }
                Language::English => {
                    format!("Files, {} of {}", selected_count, pending.files.len())
                }
            };
            let files_label_rect = Rect::from_min_max(
                pos2(inner.left(), files_header_top),
                pos2(inner.right() - 140.0, files_header_top + 28.0),
            );
            text_node(
                ui,
                files_label_rect,
                &files_label,
                theme::font(FontWeight::Regular, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(files_label_rect.width()),
                None,
            );
            let toggle_label = if all_selected {
                pick(lang, "Снять все", "Select none")
            } else {
                pick(lang, "Выбрать все", "Select all")
            };
            let toggle_w = compact_button_width(ui, toggle_label);
            let toggle_rect = Rect::from_min_size(
                pos2(inner.right() - toggle_w, files_header_top),
                vec2(toggle_w, 28.0),
            );
            let toggle_id = compact_button_id(ui, toggle_rect, toggle_label);
            if compact_button(ui, toggle_rect, toggle_label, pal) {
                result = Some(AddModalResult::SetAll(!all_selected));
            }

            let btn_y = inner.bottom() - 44.0;
            let list_top = files_header_top + 36.0;
            let error_rect = pending.error.as_ref().map(|error| {
                let top = btn_y - 28.0;
                let rect =
                    Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), top + 20.0));
                text_node(
                    ui,
                    rect,
                    error,
                    theme::font(FontWeight::Regular, 13.0),
                    pal.danger,
                    Align2::LEFT_CENTER,
                    Some(rect.width()),
                    None,
                );
                rect
            });
            let list_bottom = if error_rect.is_some() {
                btn_y - 36.0
            } else {
                btn_y - 16.0
            };
            let list_rect = Rect::from_min_max(
                pos2(inner.left(), list_top),
                pos2(inner.right(), list_bottom.max(list_top + 34.0)),
            );
            let mut focus_ids: Vec<Id> = vec![toggle_id];
            ui.scope_builder(UiBuilder::new().max_rect(list_rect), |ui| {
                style_scrollbar(ui, pal);
                egui::ScrollArea::vertical()
                    .id_salt("pending-files")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let width = ui.available_width();
                        for file in &pending.files {
                            let (row_rect, _) =
                                ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
                            let row_id = ui.make_persistent_id((
                                "pending-file",
                                file.torrent_index,
                                file.file_index,
                            ));
                            focus_ids.push(row_id);
                            if pending_file_row(ui, row_rect, row_id, file, pal, lang) {
                                result = Some(AddModalResult::ToggleFile {
                                    torrent_index: file.torrent_index,
                                    file_index: file.file_index,
                                    selected: !file.selected,
                                });
                            }
                        }
                    });
            });

            let load_label = pick(lang, "Скачать", "Download");
            let cancel_label = pick(lang, "Отмена", "Cancel");
            let w_load = button_width(ui, load_label, ButtonKind::Primary);
            let w_cancel = button_width(ui, cancel_label, ButtonKind::Quiet);
            let load_rect =
                Rect::from_min_size(pos2(inner.right() - w_load, btn_y), vec2(w_load, 44.0));
            let cancel_rect = Rect::from_min_size(pos2(inner.left(), btn_y), vec2(w_cancel, 44.0));

            let cancel_id = text_button_id(ui, cancel_label, cancel_rect);
            let load_id = text_button_id(ui, load_label, load_rect);
            let field_id = destination_field_id(ui, field_rect);
            let any_focus = ui.ctx().memory(|mem| {
                mem.has_focus(cancel_id)
                    || mem.has_focus(load_id)
                    || mem.has_focus(field_id)
                    || focus_ids.iter().any(|id| mem.has_focus(*id))
            });
            if !any_focus {
                let initial = if selected_count > 0 {
                    load_id
                } else {
                    cancel_id
                };
                ui.ctx().memory_mut(|mem| mem.request_focus(initial));
            }

            if text_button(ui, cancel_rect, cancel_label, ButtonKind::Quiet, pal) {
                result = Some(AddModalResult::Cancel);
            }
            if text_button_state(
                ui,
                load_rect,
                load_label,
                ButtonKind::Primary,
                pal,
                selected_count > 0,
            ) {
                result = Some(AddModalResult::Confirm);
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
        result = Some(AddModalResult::Cancel);
    }
    if result.is_none() && backdrop_clicked {
        result = Some(AddModalResult::Cancel);
    }

    match result {
        Some(AddModalResult::Cancel) => actions.push(UiAction::CancelAdd),
        Some(AddModalResult::ChooseFolder) => actions.push(UiAction::ChooseAddFolder),
        Some(AddModalResult::Confirm) => actions.push(UiAction::ConfirmAdd),
        Some(AddModalResult::ToggleFile {
            torrent_index,
            file_index,
            selected,
        }) => actions.push(UiAction::TogglePendingFile {
            torrent_index,
            file_index,
            selected,
        }),
        Some(AddModalResult::SetAll(selected)) => actions.push(UiAction::SetPendingAll(selected)),
        None => {}
    }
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
    let card_size = vec2(520.0, 236.0);
    let card_pos = pos2(
        (area.center().x - card_size.x / 2.0).round(),
        (area.center().y - card_size.y / 2.0).round(),
    );
    let card_rect = Rect::from_min_size(card_pos, card_size);
    let lang = state.lang;
    let title = pick(lang, "Убрать загрузку?", "Remove download?");
    let body = pick(
        lang,
        "«Оставить файлы» уберёт строку и сохранит папку. «Удалить файлы» сотрёт папку торрента целиком.",
        "Keep files removes the row and keeps the folder. Delete files erases the torrent folder.",
    );
    let cancel_label = pick(lang, "Отмена", "Cancel");
    let delete_label = pick(lang, "Удалить файлы", "Delete files");
    let keep_label = pick(lang, "Оставить файлы", "Keep files");
    let mut result: Option<ModalResult> = None;
    let mut backdrop_clicked = false;

    Area::new(Id::unique("rustload-modal"))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let (screen_rect, backdrop) = ui.allocate_exact_size(area.size(), Sense::click());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(150));
            ui.painter().rect(
                card_rect,
                CornerRadius::same(18),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let inner = card_rect.shrink2(vec2(28.0, 28.0));

            let title_rect =
                Rect::from_min_max(inner.left_top(), pos2(inner.right(), inner.top() + 28.0));
            text_node(
                ui,
                title_rect,
                title,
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

            let btn_y = inner.bottom() - 44.0;
            let w_keep = button_width(ui, keep_label, ButtonKind::Primary);
            let w_del = button_width(ui, delete_label, ButtonKind::Danger);
            let w_cancel = button_width(ui, cancel_label, ButtonKind::Quiet);
            let keep_rect =
                Rect::from_min_size(pos2(inner.right() - w_keep, btn_y), vec2(w_keep, 44.0));
            let delete_rect = Rect::from_min_size(
                pos2(keep_rect.left() - 8.0 - w_del, btn_y),
                vec2(w_del, 44.0),
            );
            let cancel_rect = Rect::from_min_size(pos2(inner.left(), btn_y), vec2(w_cancel, 44.0));

            let cancel_id = text_button_id(ui, cancel_label, cancel_rect);
            let delete_id = text_button_id(ui, delete_label, delete_rect);
            let keep_id = text_button_id(ui, keep_label, keep_rect);
            let any_focus = ui.ctx().memory(|mem| {
                mem.has_focus(cancel_id) || mem.has_focus(delete_id) || mem.has_focus(keep_id)
            });
            if !any_focus {
                ui.ctx().memory_mut(|mem| mem.request_focus(keep_id));
            }

            if text_button(ui, cancel_rect, cancel_label, ButtonKind::Quiet, pal) {
                result = Some(ModalResult::Cancel);
            }
            if text_button(ui, delete_rect, delete_label, ButtonKind::Danger, pal) {
                result = Some(ModalResult::Delete);
            }
            if text_button(ui, keep_rect, keep_label, ButtonKind::Primary, pal) {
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

fn language_option(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    title: &str,
    hint: &str,
    selected: bool,
    pal: &Palette,
) -> bool {
    let enabled = ui.is_enabled();
    let mut response = ui.interact(rect, id, Sense::click());
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), hovered, 0.12);
    let fill = blend(
        pal.surface,
        pal.surface_hover,
        hover_t.max(if pressed { 1.0 } else { 0.0 }),
    );
    let border = if selected {
        pal.accent
    } else {
        blend(pal.border, pal.text_secondary, 0.35 * hover_t)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        fill,
        Stroke::new(if selected { 1.5 } else { 1.0 }, border),
        StrokeKind::Inside,
    );
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(13),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }
    let inner = rect.shrink2(vec2(20.0, 0.0));
    ui.painter().text(
        pos2(inner.left(), rect.center().y - 9.0),
        Align2::LEFT_CENTER,
        title,
        theme::font(FontWeight::Medium, 17.0),
        pal.text,
    );
    ui.painter().text(
        pos2(inner.left(), rect.center().y + 12.0),
        Align2::LEFT_CENTER,
        hint,
        theme::font(FontWeight::Regular, 13.0),
        pal.text_muted,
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
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, title));
    activated
}

fn draw_pending_magnet_modal(
    ctx: &egui::Context,
    lang: Language,
    pal: &Palette,
    area: Rect,
    label: &str,
    actions: &mut Vec<UiAction>,
) {
    let card_size = vec2(520.0, 232.0);
    let card_pos = pos2(
        (area.center().x - card_size.x / 2.0).round(),
        (area.center().y - card_size.y / 2.0).round(),
    );
    let card_rect = Rect::from_min_size(card_pos, card_size);
    let title = pick(
        lang,
        "Получаем данные magnet-ссылки",
        "Fetching magnet metadata",
    );
    let hint = pick(
        lang,
        "Ищем пиров, чтобы получить название и список файлов. Обычно это занимает несколько секунд.",
        "Looking for peers to fetch the title and file list. This usually takes a few seconds.",
    );
    let cancel_label = pick(lang, "Отмена", "Cancel");
    let mut cancelled = false;

    Area::new(Id::unique("rustload-magnet-modal"))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let (screen_rect, _backdrop) = ui.allocate_exact_size(area.size(), Sense::hover());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(150));
            ui.painter().rect(
                card_rect,
                CornerRadius::same(18),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let inner = card_rect.shrink2(vec2(28.0, 28.0));
            let title_rect =
                Rect::from_min_max(inner.left_top(), pos2(inner.right(), inner.top() + 28.0));
            text_node(
                ui,
                title_rect,
                title,
                theme::font(FontWeight::SemiBold, 20.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let label_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 36.0),
                pos2(inner.right(), inner.top() + 56.0),
            );
            text_node(
                ui,
                label_rect,
                label,
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(label_rect.width()),
                Some(label),
            );
            wrapped_node(
                ui,
                pos2(inner.left(), inner.top() + 68.0),
                inner.width(),
                hint,
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                false,
            );
            let btn_w = button_width(ui, cancel_label, ButtonKind::Secondary);
            let btn_rect = Rect::from_min_size(
                pos2(inner.right() - btn_w, inner.bottom() - 44.0),
                vec2(btn_w, 44.0),
            );
            let id = text_button_id(ui, cancel_label, btn_rect);
            if !ui.ctx().memory(|mem| mem.has_focus(id)) {
                ui.ctx().memory_mut(|mem| mem.request_focus(id));
            }
            if text_button(ui, btn_rect, cancel_label, ButtonKind::Secondary, pal) {
                cancelled = true;
            }
        });

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        cancelled = true;
    }
    if cancelled {
        actions.push(UiAction::CancelMagnet);
    }
}

fn draw_language_chooser(
    ctx: &egui::Context,
    pal: &Palette,
    area: Rect,
    actions: &mut Vec<UiAction>,
) {
    let card_size = vec2(480.0_f32.min(area.width() - 48.0), 300.0);
    let card_rect = Rect::from_min_size(
        pos2(
            (area.center().x - card_size.x / 2.0).round(),
            (area.center().y - card_size.y / 2.0).round(),
        ),
        card_size,
    );
    let mut chosen: Option<Language> = None;
    Area::new(Id::unique("rustload-language-modal"))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let (screen_rect, _) = ui.allocate_exact_size(area.size(), Sense::hover());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(170));
            ui.painter().rect(
                card_rect,
                CornerRadius::same(18),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let inner = card_rect.shrink2(vec2(28.0, 28.0));
            let mark_rect = Rect::from_center_size(
                pos2(inner.left() + 16.0, inner.top() + 16.0),
                vec2(32.0, 32.0),
            );
            brand::paint_mark(ui.painter(), mark_rect, pal);
            let title_rect = Rect::from_min_max(
                pos2(inner.left() + 48.0, inner.top()),
                pos2(inner.right(), inner.top() + 32.0),
            );
            text_node(
                ui,
                title_rect,
                "Choose language · Выберите язык",
                theme::font(FontWeight::SemiBold, 20.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let sub_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 44.0),
                pos2(inner.right(), inner.top() + 84.0),
            );
            wrapped_node(
                ui,
                sub_rect.min,
                sub_rect.width(),
                "The interface and notifications will use this language. Язык можно изменить позже в настройках.",
                theme::font(FontWeight::Regular, 13.0),
                pal.text_secondary,
                false,
            );

            let btn_w = (inner.width() - 12.0) / 2.0;
            let btn_top = inner.top() + 110.0;
            let en_rect = Rect::from_min_size(pos2(inner.left(), btn_top), vec2(btn_w, 78.0));
            let ru_rect = Rect::from_min_size(
                pos2(en_rect.right() + 12.0, btn_top),
                vec2(btn_w, 78.0),
            );
            let en_id = ui.make_persistent_id("choose-lang-en");
            let ru_id = ui.make_persistent_id("choose-lang-ru");
            if language_option(
                ui,
                en_rect,
                en_id,
                "English",
                "Continue in English",
                false,
                pal,
            ) {
                chosen = Some(Language::English);
            }
            if language_option(
                ui,
                ru_rect,
                ru_id,
                "Русский",
                "Продолжить на русском",
                false,
                pal,
            ) {
                chosen = Some(Language::Russian);
            }
            let any_focus = ui
                .ctx()
                .memory(|mem| mem.has_focus(en_id) || mem.has_focus(ru_id));
            if !any_focus {
                let system = crate::i18n::system_language();
                let id = if system == Language::Russian {
                    ru_id
                } else {
                    en_id
                };
                ui.ctx().memory_mut(|mem| mem.request_focus(id));
            }
            let hint_rect = Rect::from_min_max(
                pos2(inner.left(), inner.bottom() - 24.0),
                pos2(inner.right(), inner.bottom()),
            );
            text_node(
                ui,
                hint_rect,
                "You can change this later in Settings. Язык можно изменить в настройках.",
                theme::font(FontWeight::Regular, 12.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(hint_rect.width()),
                None,
            );
        });
    if chosen.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
        chosen = Some(crate::i18n::system_language());
    }
    if let Some(lang) = chosen {
        actions.push(UiAction::ChooseLanguage(lang));
    }
}

fn draw_whats_new_modal(
    ctx: &egui::Context,
    lang: Language,
    pal: &Palette,
    area: Rect,
    notes: &ReleaseNotes,
    actions: &mut Vec<UiAction>,
) {
    let card_w = 640.0_f32.min(area.width() - 48.0);
    let card_h = (area.height() - 24.0).clamp(320.0, 560.0);
    let card_rect = Rect::from_min_size(
        pos2(
            (area.center().x - card_w / 2.0).round(),
            (area.center().y - card_h / 2.0).round(),
        ),
        vec2(card_w, card_h),
    );
    let title = match lang {
        Language::Russian => format!("Что нового в RustLoad {}", notes.version),
        Language::English => format!("What's new in RustLoad {}", notes.version),
    };
    let close_label = pick(lang, "Понятно", "Got it");
    let mut closed = false;
    let mut backdrop_clicked = false;
    Area::new(Id::unique("rustload-whats-new"))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let (screen_rect, backdrop) = ui.allocate_exact_size(area.size(), Sense::click());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(150));
            ui.painter().rect(
                card_rect,
                CornerRadius::same(18),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let inner = card_rect.shrink2(vec2(28.0, 28.0));
            let title_rect =
                Rect::from_min_max(inner.left_top(), pos2(inner.right(), inner.top() + 30.0));
            text_node(
                ui,
                title_rect,
                &title,
                theme::font(FontWeight::SemiBold, 22.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                Some(&title),
            );
            let meta = match (&notes.date, lang) {
                (Some(date), Language::Russian) => format!("Версия {} · {date}", notes.version),
                (Some(date), Language::English) => format!("Version {} · {date}", notes.version),
                (None, Language::Russian) => format!("Версия {}", notes.version),
                (None, Language::English) => format!("Version {}", notes.version),
            };
            let meta_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 38.0),
                pos2(inner.right(), inner.top() + 58.0),
            );
            text_node(
                ui,
                meta_rect,
                &meta,
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(meta_rect.width()),
                None,
            );

            let btn_y = inner.bottom() - 44.0;
            let scroll_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 72.0),
                pos2(inner.right(), btn_y - 16.0),
            );
            ui.scope_builder(UiBuilder::new().max_rect(scroll_rect), |ui| {
                style_scrollbar(ui, pal);
                egui::ScrollArea::vertical()
                    .id_salt("whats-new-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let width = scroll_rect.width();
                        let heading_font = theme::font(FontWeight::Medium, 15.0);
                        let item_font = theme::font(FontWeight::Regular, 14.0);
                        for (section_idx, section) in notes.sections.iter().enumerate() {
                            if section_idx > 0 {
                                ui.add_space(14.0);
                            }
                            if !section.title.is_empty() {
                                let (heading_rect, _) =
                                    ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
                                text_node(
                                    ui,
                                    heading_rect,
                                    &section.title,
                                    heading_font.clone(),
                                    pal.text,
                                    Align2::LEFT_CENTER,
                                    Some(width),
                                    None,
                                );
                                ui.add_space(4.0);
                            }
                            for item in &section.items {
                                let text_width = width - 22.0;
                                let height =
                                    wrapped_height(ui, item, item_font.clone(), text_width);
                                let (item_rect, _) = ui.allocate_exact_size(
                                    vec2(width, height + 10.0),
                                    Sense::hover(),
                                );
                                ui.painter().circle_filled(
                                    pos2(item_rect.left() + 5.0, item_rect.top() + 10.0),
                                    2.2,
                                    pal.accent,
                                );
                                wrapped_node(
                                    ui,
                                    pos2(item_rect.left() + 22.0, item_rect.top()),
                                    text_width,
                                    item,
                                    item_font.clone(),
                                    pal.text_secondary,
                                    false,
                                );
                            }
                        }
                        ui.add_space(4.0);
                    });
            });

            let w_close = button_width(ui, close_label, ButtonKind::Primary);
            let close_rect =
                Rect::from_min_size(pos2(inner.right() - w_close, btn_y), vec2(w_close, 44.0));
            let close_id = text_button_id(ui, close_label, close_rect);
            if !ui.ctx().memory(|mem| mem.has_focus(close_id)) {
                ui.ctx().memory_mut(|mem| mem.request_focus(close_id));
            }
            if text_button(ui, close_rect, close_label, ButtonKind::Primary, pal) {
                closed = true;
            }
            if backdrop.clicked() {
                let pos = ui.input(|i| i.pointer.interact_pos());
                if pos.is_some_and(|p| !card_rect.contains(p)) {
                    backdrop_clicked = true;
                }
            }
        });
    if !closed && ctx.input(|i| i.key_pressed(Key::Escape)) {
        closed = true;
    }
    if !closed && backdrop_clicked {
        closed = true;
    }
    if closed {
        actions.push(UiAction::DismissWhatsNew);
    }
}

fn segmented_option_id(ui: &Ui, rect: Rect, label: &str) -> Id {
    ui.scope_id().with((
        "segmented",
        label,
        rect.left().to_bits(),
        rect.top().to_bits(),
    ))
}

fn segmented_option(ui: &mut Ui, rect: Rect, label: &str, selected: bool, pal: &Palette) -> bool {
    let enabled = ui.is_enabled();
    let id = segmented_option_id(ui, rect, label);
    let mut response = ui.interact(rect, id, Sense::click());
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), hovered, 0.12);
    let fill = if selected {
        pal.surface_hover
    } else {
        blend(
            pal.bg,
            pal.surface_hover,
            0.5 * hover_t.max(if pressed { 1.0 } else { 0.0 }),
        )
    };
    let border = if selected {
        pal.text_secondary
    } else if hovered {
        blend(pal.border, pal.text_muted, 0.7)
    } else {
        blend(pal.border, pal.text_muted, 0.45)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(if selected { 1.5 } else { 1.0 }, border),
        StrokeKind::Inside,
    );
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
        theme::font(FontWeight::Medium, 13.0),
        if selected {
            pal.text
        } else {
            pal.text_secondary
        },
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
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
    activated
}

fn settings_checkbox_id(ui: &Ui, rect: Rect, key: &str) -> Id {
    ui.scope_id().with((
        "settings-check",
        key,
        rect.left().to_bits(),
        rect.top().to_bits(),
    ))
}

fn settings_checkbox(
    ui: &mut Ui,
    rect: Rect,
    key: &str,
    title: &str,
    hint: &str,
    selected: bool,
    pal: &Palette,
) -> bool {
    let enabled = ui.is_enabled();
    let id = settings_checkbox_id(ui, rect, key);
    let mut response = ui.interact(rect, id, Sense::click());
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let hover_rect = Rect::from_min_max(
        pos2(rect.left() - 10.0, rect.top() + 3.0),
        pos2(rect.right() + 10.0, rect.bottom() - 3.0),
    );
    if hovered || pressed {
        ui.painter().rect_filled(
            hover_rect,
            CornerRadius::same(10),
            if pressed {
                pal.surface_hover
            } else {
                blend(pal.surface, pal.surface_hover, 0.6)
            },
        );
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            hover_rect,
            CornerRadius::same(10),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Inside,
        );
    }
    let box_rect =
        Rect::from_center_size(pos2(rect.right() - 10.0, rect.center().y), vec2(20.0, 20.0));
    if selected {
        ui.painter()
            .rect_filled(box_rect, CornerRadius::same(6), pal.accent);
        icons::paint(
            ui.painter(),
            Icon::Check,
            Rect::from_center_size(box_rect.center(), vec2(13.0, 13.0)),
            pal.bg,
        );
    } else {
        ui.painter().rect(
            box_rect,
            CornerRadius::same(6),
            Color32::TRANSPARENT,
            Stroke::new(
                1.5,
                if hovered {
                    pal.text_secondary
                } else {
                    blend(pal.rail_track, pal.text_muted, 0.65)
                },
            ),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        pos2(rect.left(), rect.top() + 20.0),
        Align2::LEFT_CENTER,
        title,
        theme::font(FontWeight::Medium, 14.0),
        pal.text,
    );
    ui.painter().text(
        pos2(rect.left(), rect.top() + 40.0),
        Align2::LEFT_CENTER,
        hint,
        theme::font(FontWeight::Regular, 12.0),
        pal.text_muted,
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
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, selected, title));
    activated
}

fn settings_input_id(ui: &Ui, key: &str) -> Id {
    ui.make_persistent_id(("settings-input", key))
}

#[allow(clippy::too_many_arguments)]
fn settings_input(
    ui: &mut Ui,
    rect: Rect,
    key: &str,
    value: &mut String,
    placeholder: &str,
    accessible_label: &str,
    pal: &Palette,
) -> Id {
    let id = settings_input_id(ui, key);
    let focused = ui.memory(|mem| mem.has_focus(id));
    let hovered = ui.rect_contains_pointer(rect);
    let border = if focused {
        pal.accent
    } else if hovered {
        blend(pal.border, pal.text_secondary, 0.4)
    } else {
        pal.border
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        pal.bg,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let text_rect = rect.shrink2(vec2(12.0, 6.0));
    let text_rect = Rect::from_center_size(text_rect.center(), vec2(text_rect.width(), 24.0));
    let response = ui.put(
        text_rect,
        egui::TextEdit::singleline(value)
            .id(id)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::same(0))
            .font(theme::font(FontWeight::Mono, 14.0))
            .text_color(pal.text)
            .hint_text(placeholder.to_owned())
            .desired_width(text_rect.width()),
    );
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, enabled, accessible_label));
    id
}

fn settings_section_title(ui: &mut Ui, width: f32, title: &str, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left(), rect.center().y + 2.0),
        Align2::LEFT_CENTER,
        title,
        theme::font(FontWeight::Medium, 13.0),
        pal.text_secondary,
    );
}

fn draw_settings_modal(
    ctx: &egui::Context,
    lang: Language,
    draft: &mut SettingsDraft,
    update: &UpdateView,
    pal: &Palette,
    area: Rect,
    actions: &mut Vec<UiAction>,
) {
    let card_w = 720.0_f32.min(area.width() - 48.0);
    let card_h = (area.height() - 24.0).clamp(360.0, 880.0);
    let card_rect = Rect::from_min_size(
        pos2(
            (area.center().x - card_w / 2.0).round(),
            (area.center().y - card_h / 2.0).round(),
        ),
        vec2(card_w, card_h),
    );
    let title = pick(lang, "Настройки", "Settings");
    let cancel_label = pick(lang, "Отмена", "Cancel");
    let save_label = pick(lang, "Сохранить", "Save");
    let mut result: Option<SettingsAction> = None;
    let mut backdrop_clicked = false;

    Area::new(Id::unique("rustload-settings"))
        .order(Order::Foreground)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let (screen_rect, backdrop) = ui.allocate_exact_size(area.size(), Sense::click());
            ui.painter()
                .rect_filled(screen_rect, 0.0, Color32::from_black_alpha(150));
            ui.painter().rect(
                card_rect,
                CornerRadius::same(18),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let inner = card_rect.shrink2(vec2(28.0, 28.0));
            let title_rect =
                Rect::from_min_max(inner.left_top(), pos2(inner.right(), inner.top() + 28.0));
            text_node(
                ui,
                title_rect,
                title,
                theme::font(FontWeight::SemiBold, 20.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );

            let btn_y = inner.bottom() - 44.0;
            let error_rect = draft.error.as_ref().map(|error| {
                let r = Rect::from_min_max(
                    pos2(inner.left(), btn_y - 28.0),
                    pos2(inner.right(), btn_y - 8.0),
                );
                text_node(
                    ui,
                    r,
                    error,
                    theme::font(FontWeight::Regular, 13.0),
                    pal.danger,
                    Align2::LEFT_CENTER,
                    Some(r.width()),
                    Some(error),
                );
                r
            });
            let scroll_bottom = if error_rect.is_some() {
                btn_y - 36.0
            } else {
                btn_y - 16.0
            };
            let scroll_rect = Rect::from_min_max(
                pos2(inner.left(), inner.top() + 44.0),
                pos2(inner.right(), scroll_bottom),
            );
            let mut focus_ids: Vec<Id> = Vec::new();

            ui.scope_builder(UiBuilder::new().max_rect(scroll_rect), |ui| {
                style_scrollbar(ui, pal);
                egui::ScrollArea::vertical()
                    .id_salt("settings-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let width = ui.available_width();
                        let row_h = 60.0;
                        let seg_w = 104.0;
                        let seg_h = 36.0;
                        let seg_gap = 6.0;
                        let seg_total = seg_w * 2.0 + seg_gap;
                        let field_w = 168.0;
                        let field_h = 36.0;
                        let divider = |ui: &mut Ui, rect: Rect| {
                            ui.painter().line_segment(
                                [
                                    pos2(rect.left(), rect.bottom()),
                                    pos2(rect.right(), rect.bottom()),
                                ],
                                Stroke::new(1.0, pal.border),
                            );
                        };
                        let setting_text = |ui: &mut Ui, rect: Rect, title: &str, hint: &str| {
                            ui.painter().text(
                                pos2(rect.left(), rect.top() + 20.0),
                                Align2::LEFT_CENTER,
                                title,
                                theme::font(FontWeight::Medium, 14.0),
                                pal.text,
                            );
                            ui.painter().text(
                                pos2(rect.left(), rect.top() + 40.0),
                                Align2::LEFT_CENTER,
                                hint,
                                theme::font(FontWeight::Regular, 12.0),
                                pal.text_muted,
                            );
                        };

                        settings_section_title(ui, width, pick(lang, "Основное", "General"), pal);

                        // Language.
                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(lang, "Язык", "Language"),
                            pick(
                                lang,
                                "Язык интерфейса и уведомлений",
                                "Language of the interface and notifications",
                            ),
                        );
                        let ru_rect = Rect::from_min_size(
                            pos2(row.right() - seg_total, row.center().y - seg_h / 2.0),
                            vec2(seg_w, seg_h),
                        );
                        let en_rect = Rect::from_min_size(
                            pos2(ru_rect.right() + seg_gap, ru_rect.top()),
                            vec2(seg_w, seg_h),
                        );
                        focus_ids.push(segmented_option_id(ui, ru_rect, "Русский"));
                        focus_ids.push(segmented_option_id(ui, en_rect, "English"));
                        if segmented_option(
                            ui,
                            ru_rect,
                            "Русский",
                            draft.language == Language::Russian,
                            pal,
                        ) {
                            draft.language = Language::Russian;
                        }
                        if segmented_option(
                            ui,
                            en_rect,
                            "English",
                            draft.language == Language::English,
                            pal,
                        ) {
                            draft.language = Language::English;
                        }
                        divider(ui, row);

                        // Theme.
                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(lang, "Тема", "Theme"),
                            pick(
                                lang,
                                "Тёмное или светлое оформление приложения",
                                "Dark or light appearance of the app",
                            ),
                        );
                        let dark_label = pick(lang, "Тёмная", "Dark");
                        let light_label = pick(lang, "Светлая", "Light");
                        let dark_rect = Rect::from_min_size(
                            pos2(row.right() - seg_total, row.center().y - seg_h / 2.0),
                            vec2(seg_w, seg_h),
                        );
                        let light_rect = Rect::from_min_size(
                            pos2(dark_rect.right() + seg_gap, dark_rect.top()),
                            vec2(seg_w, seg_h),
                        );
                        focus_ids.push(segmented_option_id(ui, dark_rect, dark_label));
                        focus_ids.push(segmented_option_id(ui, light_rect, light_label));
                        if segmented_option(
                            ui,
                            dark_rect,
                            dark_label,
                            draft.theme == ThemeMode::Dark,
                            pal,
                        ) {
                            draft.theme = ThemeMode::Dark;
                        }
                        if segmented_option(
                            ui,
                            light_rect,
                            light_label,
                            draft.theme == ThemeMode::Light,
                            pal,
                        ) {
                            draft.theme = ThemeMode::Light;
                        }
                        divider(ui, row);

                        // Start at login.
                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        let title = pick(lang, "Запускать при входе в систему", "Start at login");
                        let hint = pick(
                            lang,
                            "Открывать RustLoad автоматически после входа в систему",
                            "Open RustLoad automatically after you sign in",
                        );
                        focus_ids.push(settings_checkbox_id(ui, row, "autostart"));
                        if settings_checkbox(
                            ui,
                            row,
                            "autostart",
                            title,
                            hint,
                            draft.start_with_windows,
                            pal,
                        ) {
                            draft.start_with_windows = !draft.start_with_windows;
                        }
                        divider(ui, row);

                        // Start minimized to tray. The tray is Windows-only.
                        if cfg!(windows) {
                            let (row, _) =
                                ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                            let title = pick(
                                lang,
                                "Запускать свёрнутым в трей",
                                "Start minimized to tray",
                            );
                            let hint = pick(
                                lang,
                                "Окно откроется только по нажатию на значок в трее",
                                "The window opens only when you click the tray icon",
                            );
                            focus_ids.push(settings_checkbox_id(ui, row, "minimized"));
                            if settings_checkbox(
                                ui,
                                row,
                                "minimized",
                                title,
                                hint,
                                draft.start_minimized,
                                pal,
                            ) {
                                draft.start_minimized = !draft.start_minimized;
                            }
                            divider(ui, row);
                        }

                        ui.add_space(16.0);
                        settings_section_title(
                            ui,
                            width,
                            pick(lang, "Скорость и раздача", "Speed and seeding"),
                            pal,
                        );

                        let limit_hint = pick(
                            lang,
                            "КБ/с. Пусто или 0: без ограничения",
                            "KB/s. Empty or 0: unlimited",
                        );
                        let placeholder = pick(lang, "Без ограничения", "Unlimited");

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(lang, "Ограничение скачивания", "Download limit"),
                            limit_hint,
                        );
                        let f_rect = Rect::from_min_size(
                            pos2(row.right() - field_w, row.center().y - field_h / 2.0),
                            vec2(field_w, field_h),
                        );
                        focus_ids.push(settings_input_id(ui, "download_limit"));
                        let download_label = pick(lang, "Ограничение скачивания", "Download limit");
                        settings_input(
                            ui,
                            f_rect,
                            "download_limit",
                            &mut draft.download_limit,
                            placeholder,
                            download_label,
                            pal,
                        );
                        divider(ui, row);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(lang, "Ограничение отдачи", "Upload limit"),
                            limit_hint,
                        );
                        let f_rect = Rect::from_min_size(
                            pos2(row.right() - field_w, row.center().y - field_h / 2.0),
                            vec2(field_w, field_h),
                        );
                        focus_ids.push(settings_input_id(ui, "upload_limit"));
                        let upload_label = pick(lang, "Ограничение отдачи", "Upload limit");
                        settings_input(
                            ui,
                            f_rect,
                            "upload_limit",
                            &mut draft.upload_limit,
                            placeholder,
                            upload_label,
                            pal,
                        );
                        divider(ui, row);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(
                                lang,
                                "Одновременно скачивать",
                                "Concurrent downloads",
                            ),
                            pick(
                                lang,
                                "Сколько торрентов скачивать одновременно. 0 или пусто: без ограничения",
                                "How many torrents download at once. 0 or empty: unlimited",
                            ),
                        );
                        let f_rect = Rect::from_min_size(
                            pos2(row.right() - field_w, row.center().y - field_h / 2.0),
                            vec2(field_w, field_h),
                        );
                        focus_ids.push(settings_input_id(ui, "queue_limit"));
                        let queue_label =
                            pick(lang, "Одновременно скачивать", "Concurrent downloads");
                        let queue_placeholder = pick(lang, "Без ограничения", "Unlimited");
                        settings_input(
                            ui,
                            f_rect,
                            "queue_limit",
                            &mut draft.queue_limit,
                            queue_placeholder,
                            queue_label,
                            pal,
                        );
                        divider(ui, row);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(
                                lang,
                                "Остановить отдачу после ratio",
                                "Stop seeding after ratio",
                            ),
                            pick(
                                lang,
                                "Например 1,5. Пусто или 0: не останавливать",
                                "For example 1.5. Empty or 0: never stop",
                            ),
                        );
                        let f_rect = Rect::from_min_size(
                            pos2(row.right() - field_w, row.center().y - field_h / 2.0),
                            vec2(field_w, field_h),
                        );
                        let ratio_placeholder = pick(lang, "Никогда", "Never");
                        focus_ids.push(settings_input_id(ui, "stop_ratio"));
                        let ratio_label = pick(
                            lang,
                            "Остановить отдачу после ratio",
                            "Stop seeding after ratio",
                        );
                        settings_input(
                            ui,
                            f_rect,
                            "stop_ratio",
                            &mut draft.stop_ratio,
                            ratio_placeholder,
                            ratio_label,
                            pal,
                        );
                        divider(ui, row);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        let title = pick(
                            lang,
                            "Ставить на паузу после завершения",
                            "Pause after completion",
                        );
                        let hint = pick(
                            lang,
                            "Останавливать раздачу сразу после завершения загрузки",
                            "Stop seeding right after the download finishes",
                        );
                        focus_ids.push(settings_checkbox_id(ui, row, "pause_on_complete"));
                        if settings_checkbox(
                            ui,
                            row,
                            "pause_on_complete",
                            title,
                            hint,
                            draft.pause_on_complete,
                            pal,
                        ) {
                            draft.pause_on_complete = !draft.pause_on_complete;
                        }
                        divider(ui, row);

                        ui.add_space(16.0);
                        settings_section_title(ui, width, pick(lang, "Сеть", "Network"), pal);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(lang, "Порт прослушивания", "Listening port"),
                            pick(
                                lang,
                                "Пусто: 42413 или свободный порт. Применится после перезапуска",
                                "Empty: 42413 or a free port. Applies after restart",
                            ),
                        );
                        let f_rect = Rect::from_min_size(
                            pos2(row.right() - field_w, row.center().y - field_h / 2.0),
                            vec2(field_w, field_h),
                        );
                        focus_ids.push(settings_input_id(ui, "listen_port"));
                        let port_label = pick(lang, "Порт прослушивания", "Listening port");
                        let port_placeholder = pick(lang, "Авто", "Auto");
                        settings_input(
                            ui,
                            f_rect,
                            "listen_port",
                            &mut draft.listen_port,
                            port_placeholder,
                            port_label,
                            pal,
                        );
                        divider(ui, row);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        setting_text(
                            ui,
                            row,
                            pick(lang, "SOCKS5-прокси", "SOCKS5 proxy"),
                            pick(
                                lang,
                                "socks5://[логин:пароль@]хост:порт. Применится после перезапуска",
                                "socks5://[user:password@]host:port. Applies after restart",
                            ),
                        );
                        let proxy_w = 300.0_f32.min((width - 250.0).max(field_w));
                        let f_rect = Rect::from_min_size(
                            pos2(row.right() - proxy_w, row.center().y - field_h / 2.0),
                            vec2(proxy_w, field_h),
                        );
                        focus_ids.push(settings_input_id(ui, "proxy_url"));
                        let proxy_label = pick(lang, "SOCKS5-прокси", "SOCKS5 proxy");
                        let proxy_placeholder = pick(lang, "Не используется", "Not used");
                        settings_input(
                            ui,
                            f_rect,
                            "proxy_url",
                            &mut draft.proxy_url,
                            proxy_placeholder,
                            proxy_label,
                            pal,
                        );
                        divider(ui, row);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        let title = pick(lang, "Пробрасывать порт через UPnP", "Forward port with UPnP");
                        let hint = pick(
                            lang,
                            "Открывать порт на роутере автоматически. Применится после перезапуска",
                            "Open the port on your router automatically. Applies after restart",
                        );
                        focus_ids.push(settings_checkbox_id(ui, row, "upnp"));
                        if settings_checkbox(ui, row, "upnp", title, hint, draft.upnp, pal) {
                            draft.upnp = !draft.upnp;
                        }
                        divider(ui, row);

                        ui.add_space(16.0);
                        settings_section_title(ui, width, pick(lang, "Безопасность", "Security"), pal);

                        let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                        let title = pick(
                            lang,
                            "Проверять файлы после завершения",
                            "Check files after completion",
                        );
                        let hint = pick(
                            lang,
                            "Считать SHA-256 скачанных файлов и проверять их Microsoft Defender в Windows",
                            "Compute SHA-256 of downloaded files and scan them with Microsoft Defender on Windows",
                        );
                        focus_ids.push(settings_checkbox_id(ui, row, "check_after_complete"));
                        if settings_checkbox(
                            ui,
                            row,
                            "check_after_complete",
                            title,
                            hint,
                            draft.check_after_complete,
                            pal,
                        ) {
                            draft.check_after_complete = !draft.check_after_complete;
                        }
                        divider(ui, row);

                        ui.add_space(16.0);
                        settings_section_title(ui, width, pick(lang, "Обновления", "Updates"), pal);

                        if cfg!(windows) {
                            let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                            let title = pick(
                                lang,
                                "Проверять обновления при запуске",
                                "Check for updates at startup",
                            );
                            let hint = pick(
                                lang,
                                "Обращается к GitHub при запуске. Ручная проверка остаётся доступной",
                                "Contacts GitHub at startup. Manual checks stay available",
                            );
                            focus_ids.push(settings_checkbox_id(ui, row, "auto_check_updates"));
                            if settings_checkbox(
                                ui,
                                row,
                                "auto_check_updates",
                                title,
                                hint,
                                draft.auto_check_updates,
                                pal,
                            ) {
                                draft.auto_check_updates = !draft.auto_check_updates;
                            }
                            divider(ui, row);

                            let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                            let (status, status_color) = update_status_text(update, lang, pal);
                            let btn_label = update_button_label(update, lang);
                            let busy = matches!(
                                update,
                                UpdateView::Checking
                                    | UpdateView::Downloading { .. }
                                    | UpdateView::Installing { .. }
                            );
                            let actionable = matches!(update, UpdateView::Available { .. });
                            let btn_w = if actionable {
                                update_button_width(ui, &btn_label)
                            } else {
                                button_width(ui, &btn_label, ButtonKind::Secondary)
                            };
                            let btn_rect = Rect::from_min_size(
                                pos2(row.right() - btn_w, row.center().y - 18.0),
                                vec2(btn_w, 36.0),
                            );
                            let text_right = btn_rect.left() - 16.0;
                            ui.painter().text(
                                pos2(row.left(), row.top() + 20.0),
                                Align2::LEFT_CENTER,
                                format!("RustLoad {}", env!("CARGO_PKG_VERSION")),
                                theme::font(FontWeight::Medium, 14.0),
                                pal.text,
                            );
                            let status_rect = Rect::from_min_max(
                                pos2(row.left(), row.top() + 30.0),
                                pos2(text_right, row.top() + 50.0),
                            );
                            text_node(
                                ui,
                                status_rect,
                                &status,
                                theme::font(FontWeight::Regular, 12.0),
                                status_color,
                                Align2::LEFT_CENTER,
                                Some(status_rect.width()),
                                if status.is_empty() {
                                    None
                                } else {
                                    Some(&status)
                                },
                            );
                            if actionable {
                                let tip = match update {
                                    UpdateView::Available { version, .. } => format!(
                                        "{} {version}",
                                        pick(lang, "Доступна версия", "Version available")
                                    ),
                                    _ => String::new(),
                                };
                                if update_button(ui, btn_rect, &btn_label, true, &tip, pal) {
                                    result = Some(SettingsAction::StartUpdate);
                                }
                            } else {
                                let id = text_button_id(ui, &btn_label, btn_rect);
                                focus_ids.push(id);
                                if text_button_state(
                                    ui,
                                    btn_rect,
                                    &btn_label,
                                    ButtonKind::Secondary,
                                    pal,
                                    !busy,
                                ) {
                                    result = Some(SettingsAction::CheckUpdates);
                                }
                            }
                            divider(ui, row);
                        } else {
                            let (row, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                            let status = pick(
                                lang,
                                "Автоматические обновления доступны в сборке для Windows. Новые версии для macOS и Linux публикуются на GitHub",
                                "Automatic updates are available in the Windows build. New macOS and Linux versions are published on GitHub",
                            );
                            let btn_label = pick(lang, "Открыть релизы", "Open releases");
                            let btn_w = button_width(ui, btn_label, ButtonKind::Secondary);
                            let btn_rect = Rect::from_min_size(
                                pos2(row.right() - btn_w, row.center().y - 18.0),
                                vec2(btn_w, 36.0),
                            );
                            let text_right = btn_rect.left() - 16.0;
                            ui.painter().text(
                                pos2(row.left(), row.top() + 20.0),
                                Align2::LEFT_CENTER,
                                format!("RustLoad {}", env!("CARGO_PKG_VERSION")),
                                theme::font(FontWeight::Medium, 14.0),
                                pal.text,
                            );
                            let status_rect = Rect::from_min_max(
                                pos2(row.left(), row.top() + 30.0),
                                pos2(text_right, row.top() + 50.0),
                            );
                            text_node(
                                ui,
                                status_rect,
                                status,
                                theme::font(FontWeight::Regular, 12.0),
                                pal.text_secondary,
                                Align2::LEFT_CENTER,
                                Some(status_rect.width()),
                                Some(status),
                            );
                            if text_button(ui, btn_rect, btn_label, ButtonKind::Secondary, pal) {
                                result = Some(SettingsAction::OpenReleases);
                            }
                            divider(ui, row);
                        }
                    });
            });

            let w_save = button_width(ui, save_label, ButtonKind::Primary);
            let w_cancel = button_width(ui, cancel_label, ButtonKind::Quiet);
            let save_rect =
                Rect::from_min_size(pos2(inner.right() - w_save, btn_y), vec2(w_save, 44.0));
            let cancel_rect = Rect::from_min_size(pos2(inner.left(), btn_y), vec2(w_cancel, 44.0));
            let save_id = text_button_id(ui, save_label, save_rect);
            let cancel_id = text_button_id(ui, cancel_label, cancel_rect);
            focus_ids.push(save_id);
            focus_ids.push(cancel_id);
            let any_focus = ui
                .ctx()
                .memory(|mem| focus_ids.iter().any(|id| mem.has_focus(*id)));
            if !any_focus {
                ui.ctx().memory_mut(|mem| mem.request_focus(save_id));
            }
            if text_button(ui, cancel_rect, cancel_label, ButtonKind::Quiet, pal) {
                result = Some(SettingsAction::Close);
            }
            if text_button(ui, save_rect, save_label, ButtonKind::Primary, pal) {
                result = Some(SettingsAction::Save(draft.clone()));
            }
            if backdrop.clicked() {
                let pos = ui.input(|i| i.pointer.interact_pos());
                if pos.is_some_and(|p| !card_rect.contains(p)) {
                    backdrop_clicked = true;
                }
            }
        });

    if result.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
        result = Some(SettingsAction::Close);
    }
    if result.is_none() && backdrop_clicked {
        result = Some(SettingsAction::Close);
    }
    match result {
        Some(SettingsAction::Close) => actions.push(UiAction::CloseSettings),
        Some(SettingsAction::Save(draft)) => actions.push(UiAction::SaveSettings(draft)),
        Some(SettingsAction::CheckUpdates) => actions.push(UiAction::CheckUpdates),
        Some(SettingsAction::StartUpdate) => actions.push(UiAction::StartUpdate),
        Some(SettingsAction::OpenReleases) => actions.push(UiAction::OpenReleases),
        None => {}
    }
}

enum SettingsAction {
    Close,
    Save(SettingsDraft),
    CheckUpdates,
    StartUpdate,
    OpenReleases,
}

fn update_button_label(update: &UpdateView, lang: Language) -> String {
    match update {
        UpdateView::Available { .. } => pick(lang, "Обновить", "Update").to_owned(),
        UpdateView::Checking => pick(lang, "Проверяем…", "Checking…").to_owned(),
        UpdateView::Downloading {
            received, total, ..
        } => {
            if *total > 0 {
                let pct = ((*received as u128 * 100) / *total as u128).min(100);
                match lang {
                    Language::Russian => format!("Загрузка {pct}%"),
                    Language::English => format!("Downloading {pct}%"),
                }
            } else {
                pick(lang, "Загрузка…", "Downloading…").to_owned()
            }
        }
        UpdateView::Installing { .. } => pick(lang, "Перезапуск…", "Restarting…").to_owned(),
        _ => pick(lang, "Проверить обновления", "Check for updates").to_owned(),
    }
}

fn update_status_text(update: &UpdateView, lang: Language, pal: &Palette) -> (String, Color32) {
    match update {
        UpdateView::Idle => (
            pick(
                lang,
                "Нажмите «Проверить обновления», чтобы проверить новую версию",
                "Click Check for updates to look for a new version",
            )
            .to_owned(),
            pal.text_muted,
        ),
        UpdateView::Checking => (
            pick(lang, "Проверяем обновления…", "Checking for updates…").to_owned(),
            pal.text_secondary,
        ),
        UpdateView::UpToDate => (
            pick(
                lang,
                "Установлена последняя версия",
                "You are on the latest version",
            )
            .to_owned(),
            pal.text_secondary,
        ),
        UpdateView::Available { version, .. } => (
            match lang {
                Language::Russian => format!("Доступна версия {version}"),
                Language::English => format!("Version {version} is available"),
            },
            pal.text_secondary,
        ),
        UpdateView::Downloading {
            version,
            received,
            total,
        } => {
            let text = if *total > 0 {
                let pct = ((*received as u128 * 100) / *total as u128).min(100);
                match lang {
                    Language::Russian => format!("Скачиваем обновление {version}… {pct}%"),
                    Language::English => format!("Downloading update {version}… {pct}%"),
                }
            } else {
                match lang {
                    Language::Russian => format!("Скачиваем обновление {version}…"),
                    Language::English => format!("Downloading update {version}…"),
                }
            };
            (text, pal.text_secondary)
        }
        UpdateView::Installing { version } => (
            match lang {
                Language::Russian => format!("Устанавливаем версию {version} и перезапускаем"),
                Language::English => format!("Installing version {version} and restarting"),
            },
            pal.text_secondary,
        ),
        UpdateView::Failed { message } => (message.clone(), pal.danger),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Banner, EngineSnapshot, FatalError, LoadState, TorrentStatus, TorrentView};
    use crate::store::{BehaviorSettings, SpeedSettings, ThemeChoice};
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
            .with_context_setup(theme::install_fonts)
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

        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::PasteMagnet));
    }

    #[cfg(windows)]
    #[test]
    fn minimum_window_size_keeps_actions_available() {
        let mut h = harness(
            UiState::new(base_snapshot(sample_rows()), ThemeMode::Dark),
            (760.0, 520.0),
        );
        h.run();
        h.get_by_label("Открыть .torrent");
        h.get_by_label("Вставить magnet").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::PasteMagnet));
        h.get_by_label("Настройки");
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
            pending_add: None,
            pending_magnet: None,
            banner: None,
            fatal: None,
            download_dir: PathBuf::from(r"C:\Users\Maxim\Downloads\RustLoad"),
            tuning_line: "Авторежим · 8 потоков · до 128 пиров".to_owned(),
            wake_seq: 0,
            lang: Language::Russian,
        }
    }

    #[allow(clippy::too_many_arguments)]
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
            upload_speed_bps: 0,
            uploaded_bytes: 0,
            peers,
            eta_secs: eta,
            status,
            output_folder: PathBuf::from(format!(r"C:\Users\Maxim\Downloads\RustLoad\{name}")),
            folder_exists: true,
            safety: Default::default(),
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

    fn seeding_row() -> TorrentView {
        let total = 690 * 1024 * 1024u64;
        let mut row = view(
            "seed",
            "debian-13.1.0-amd64-netinst.iso",
            TorrentStatus::Seeding,
            total,
            total,
            0,
            12,
            None,
        );
        row.upload_speed_bps = (2.4 * 1024.0 * 1024.0) as u64;
        row.uploaded_bytes = (total as f64 * 1.25) as u64;
        row
    }

    fn queued_row() -> TorrentView {
        view(
            "queue",
            "slackware-15.0-install-dvd.iso",
            TorrentStatus::Queued,
            150 * 1024 * 1024,
            620 * 1024 * 1024,
            0,
            0,
            None,
        )
    }

    #[cfg(windows)]
    fn sample_speed_history() -> VecDeque<u64> {
        let mib = 1024.0 * 1024.0;
        (0..160)
            .map(|i| {
                let t = i as f64;
                let speed = 21.5
                    + 4.2 * (t * 0.19).sin()
                    + 2.1 * (t * 0.07 + 1.0).sin()
                    + 0.6 * ((i % 13) as f64 / 13.0);
                (speed.max(0.5) * mib) as u64
            })
            .collect()
    }

    #[test]
    fn speed_sampling_adapts_to_background() {
        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        let start = Instant::now();
        state.record_speed_sample(100, start, false);
        state.record_speed_sample(200, start + Duration::from_millis(200), false);
        assert_eq!(state.speed_samples.len(), 1);
        state.record_speed_sample(200, start + Duration::from_millis(250), false);
        assert_eq!(state.speed_samples.len(), 2);

        state.background = true;
        state.record_speed_sample(300, start + Duration::from_millis(500), true);
        assert_eq!(state.speed_samples.len(), 2);
        state.record_speed_sample(300, start + Duration::from_millis(1250), true);
        assert_eq!(state.speed_samples.len(), 3);
    }

    #[test]
    fn smooth_curve_is_bounded_and_hits_endpoints() {
        let values = [0.0_f32, 0.9, 0.2, 0.75, 0.5, 1.0];
        let curve = smooth_curve(&values, 300);
        assert_eq!(curve.len(), 300);
        assert!((curve[0] - 0.0).abs() < 1e-4);
        assert!((curve[299] - 1.0).abs() < 1e-4);
        assert!(
            curve
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
        );
    }

    fn sample_rows() -> Vec<TorrentView> {
        let gb = 1024 * 1024 * 1024u64;
        vec![
            downloading_row(),
            seeding_row(),
            queued_row(),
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

        assert_eq!(h.query_all_by_label("Вставить magnet").count(), 2);
        h.query_all_by_label("Вставить magnet")
            .last()
            .unwrap()
            .click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::PasteMagnet));
    }

    #[test]
    fn pending_magnet_modal_cancels_by_button_and_escape() {
        let mut snapshot = base_snapshot(Vec::new());
        snapshot.pending_magnet = Some("Debian ISO".to_owned());
        let mut h = harness(UiState::new(snapshot, ThemeMode::Dark), (1000.0, 680.0));
        h.run();
        h.get_by_label("Получаем данные magnet-ссылки");
        h.get_by_label("Debian ISO");
        h.get_by_label("Отмена").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CancelMagnet));

        h.key_press(egui::Key::Escape);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CancelMagnet));
    }

    #[cfg(windows)]
    #[test]
    fn rows_show_all_states_and_actions() {
        let mut h = harness(
            UiState::new(base_snapshot(sample_rows()), ThemeMode::Dark),
            (1000.0, 1500.0),
        );
        h.run();
        assert_eq!(h.query_all_by_label("24,8").count(), 2);
        assert_eq!(h.query_all_by_label("МБ/с").count(), 3);
        assert_eq!(h.query_all_by_label("2,4").count(), 1);
        let seed_meta = format!(
            "Раздаётся · рейтинг 1,25 · отдано {}",
            format_bytes_lang(seeding_row().uploaded_bytes, Language::Russian)
        );
        h.get_by_label(&seed_meta);
        h.get_by_label("В очереди");
        h.get_by_label("Ждёт своей очереди");
        h.get_by_label("42%");
        h.get_by_label("Ищем пиров");
        assert!(h.query_all_by_label("Пауза").count() >= 2);
        h.get_by_label("Поддержать автора").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenSupport));
        assert_eq!(SUPPORT_URL, "https://www.donationalerts.com/r/ogzk");
        h.get_by_label("Готово");
        h.get_by_label("Ошибка");
        h.get_by_label("Диск переполнен");
        h.get_by_label("Подключаемся");
        h.get_by_label("8 загрузок");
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

    fn test_config() -> Config {
        Config {
            download_dir: PathBuf::from(r"C:\Users\Maxim\Downloads\RustLoad"),
            theme: ThemeChoice::Dark,
            language: Language::Russian,
            speed: SpeedSettings::default(),
            behavior: BehaviorSettings::default(),
            network: crate::store::NetworkSettings::default(),
            security: crate::store::SecuritySettings::default(),
            window: None,
            whats_new_seen: None,
        }
    }

    #[test]
    fn settings_button_opens_modal_and_saves_draft() {
        let mut h = harness(
            UiState::new(base_snapshot(vec![downloading_row()]), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        h.get_by_label("Настройки").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::OpenSettings));

        let mut draft = SettingsDraft::from_config(&test_config());
        draft.download_limit = "2048".to_owned();
        draft.upload_limit = "512".to_owned();
        draft.stop_ratio = "1.5".to_owned();
        draft.pause_on_complete = true;
        draft.queue_limit = "3".to_owned();
        draft.listen_port = "51413".to_owned();
        draft.proxy_url = "socks5://127.0.0.1:1080".to_owned();
        draft.upnp = false;
        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        state.settings = Some(draft);
        state.update = UpdateView::UpToDate;
        let mut h = harness(state, (1000.0, 1360.0));
        h.run();
        h.get_by_role_and_label(Role::Label, "Настройки");
        h.get_by_label("Русский");
        h.get_by_label("Тёмная");
        h.get_by_label("Светлая");
        h.get_by_label("Запускать при входе в систему");
        if cfg!(windows) {
            h.get_by_label("Запускать свёрнутым в трей");
        }
        h.get_by_label("Ставить на паузу после завершения");
        h.get_by_role_and_label(Role::TextInput, "Ограничение скачивания");
        h.get_by_role_and_label(Role::TextInput, "Ограничение отдачи");
        h.get_by_role_and_label(Role::TextInput, "Остановить отдачу после ratio");
        h.get_by_role_and_label(Role::TextInput, "Одновременно скачивать");
        h.get_by_role_and_label(Role::TextInput, "Порт прослушивания");
        h.get_by_role_and_label(Role::TextInput, "SOCKS5-прокси");
        h.get_by_label("Пробрасывать порт через UPnP");

        h.get_by_label("Проверять файлы после завершения")
            .scroll_to_me();
        h.run();
        assert!(!h.state().ui.settings.as_ref().unwrap().check_after_complete);
        h.get_by_label("Проверять файлы после завершения").click();
        h.run();
        assert!(h.state().ui.settings.as_ref().unwrap().check_after_complete);

        h.get_by_label("English").scroll_to_me();
        h.run();
        h.get_by_label("English").click();
        h.run();
        assert_eq!(
            h.state().ui.settings.as_ref().unwrap().language,
            Language::English
        );
        h.get_by_label("Светлая").scroll_to_me();
        h.run();
        h.get_by_label("Светлая").click();
        h.run();
        assert_eq!(
            h.state().ui.settings.as_ref().unwrap().theme,
            ThemeMode::Light
        );
        h.get_by_label("Запускать при входе в систему")
            .scroll_to_me();
        h.run();
        h.get_by_label("Запускать при входе в систему").click();
        h.run();
        assert!(h.state().ui.settings.as_ref().unwrap().start_with_windows);

        if cfg!(windows) {
            h.get_by_label("Проверить обновления").scroll_to_me();
            h.run();
            h.get_by_label("Проверить обновления").click();
            h.run();
            assert!(take_actions(&mut h).contains(&UiAction::CheckUpdates));
        } else {
            h.get_by_label("Открыть релизы").scroll_to_me();
            h.run();
            h.get_by_label("Открыть релизы").click();
            h.run();
            assert!(take_actions(&mut h).contains(&UiAction::OpenReleases));
        }

        h.get_by_label("Сохранить").click();
        h.run();
        let actions = take_actions(&mut h);
        let saved = actions
            .iter()
            .find_map(|action| match action {
                UiAction::SaveSettings(draft) => Some(draft.clone()),
                _ => None,
            })
            .expect("SaveSettings action");
        assert_eq!(saved.language, Language::English);
        assert_eq!(saved.theme, ThemeMode::Light);
        assert!(saved.start_with_windows);
        assert_eq!(saved.download_limit, "2048");
        assert_eq!(saved.stop_ratio, "1.5");
        assert!(saved.pause_on_complete);
        assert_eq!(saved.queue_limit, "3");
        assert_eq!(saved.listen_port, "51413");
        assert_eq!(saved.proxy_url, "socks5://127.0.0.1:1080");
        assert!(!saved.upnp);
        assert!(saved.check_after_complete);

        h.get_by_label("Отмена").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CloseSettings));
    }

    #[cfg(windows)]
    #[test]
    fn settings_update_check_and_error_state() {
        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        let mut draft = SettingsDraft::from_config(&test_config());
        draft.error = Some("Проверьте числа".to_owned());
        state.settings = Some(draft);
        state.update = UpdateView::Failed {
            message: "Не удалось проверить обновления".to_owned(),
        };
        let mut h = harness(state, (1000.0, 1320.0));
        h.run();
        h.get_by_label("Проверьте числа");
        h.get_by_label("Не удалось проверить обновления");
        h.get_by_label("Проверить обновления").scroll_to_me();
        h.run();
        h.get_by_label("Проверить обновления").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CheckUpdates));
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CloseSettings));

        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        state.settings = Some(SettingsDraft::from_config(&test_config()));
        state.update = UpdateView::Available {
            version: "0.2.0".to_owned(),
            size: 1234,
        };
        let mut h = harness(state, (1000.0, 1320.0));
        h.run();
        h.query_all_by_label("Обновить")
            .last()
            .unwrap()
            .scroll_to_me();
        h.run();
        h.query_all_by_label("Обновить").last().unwrap().click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::StartUpdate));
    }

    #[test]
    fn update_button_appears_only_when_update_available() {
        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        state.update = UpdateView::Available {
            version: "0.2.0".to_owned(),
            size: 100,
        };
        let mut h = harness(state, (1000.0, 680.0));
        h.run();
        h.get_by_label("Обновить").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::StartUpdate));

        let mut downloading = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        downloading.update = UpdateView::Downloading {
            version: "0.2.0".to_owned(),
            received: 50,
            total: 100,
        };
        let mut h = harness(downloading, (1000.0, 680.0));
        h.run();
        let button = h.get_by_label("Загрузка 50%");
        button.click();
        h.run();
        assert!(take_actions(&mut h).is_empty());
    }

    #[test]
    fn pause_all_button_visibility_and_actions() {
        let mut h = harness(
            UiState::new(base_snapshot(sample_rows()), ThemeMode::Dark),
            (1000.0, 1080.0),
        );
        h.run();
        h.get_by_label("Пауза всех").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::PauseAll));

        let paused_rows = vec![
            view("a", "first.iso", TorrentStatus::Paused, 10, 100, 0, 0, None),
            view(
                "b",
                "second.iso",
                TorrentStatus::Paused,
                20,
                200,
                0,
                0,
                None,
            ),
        ];
        let mut h = harness(
            UiState::new(base_snapshot(paused_rows), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        h.get_by_label("Продолжить всех").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ResumeAll));

        let single_paused = vec![view(
            "a",
            "only.iso",
            TorrentStatus::Paused,
            10,
            100,
            0,
            0,
            None,
        )];
        let mut h = harness(
            UiState::new(base_snapshot(single_paused), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        assert!(h.query_by_label("Продолжить всех").is_none());
        assert!(h.query_by_label("Пауза всех").is_none());
    }

    #[test]
    fn language_chooser_picks_language() {
        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        state.language_chooser = true;
        let mut h = harness(state, (1000.0, 680.0));
        h.run();
        h.get_by_label("Choose language · Выберите язык");
        h.get_by_label("English").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ChooseLanguage(Language::English)));

        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        state.language_chooser = true;
        let mut h = harness(state, (1000.0, 680.0));
        h.run();
        h.get_by_label("Русский").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ChooseLanguage(Language::Russian)));
    }

    #[test]
    fn whats_new_modal_shows_notes_and_closes() {
        let notes = ReleaseNotes {
            version: "0.2.0".to_owned(),
            date: Some("2026-12-21".to_owned()),
            sections: vec![crate::changelog::NotesSection {
                title: "Добавлено".to_owned(),
                items: vec![
                    "Кнопка обновления".to_owned(),
                    "Выбор файлов в торренте".to_owned(),
                ],
            }],
        };
        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        state.whats_new = Some(notes);
        let mut h = harness(state, (1000.0, 680.0));
        h.run();
        h.get_by_label("Что нового в RustLoad 0.2.0");
        h.get_by_label("Версия 0.2.0 · 2026-12-21");
        h.get_by_label("Добавлено");
        h.get_by_label("Кнопка обновления");
        h.get_by_label("Понятно").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::DismissWhatsNew));

        let mut state = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
        state.whats_new = Some(ReleaseNotes {
            version: "0.2.0".to_owned(),
            date: None,
            sections: vec![crate::changelog::NotesSection {
                title: "Added".to_owned(),
                items: vec!["One".to_owned()],
            }],
        });
        let mut h = harness(state, (1000.0, 680.0));
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::DismissWhatsNew));
    }

    #[cfg(windows)]
    #[test]
    fn english_interface_labels() {
        let mut snapshot = base_snapshot(vec![downloading_row()]);
        snapshot.lang = Language::English;
        snapshot.tuning_line = "Auto mode · 8 threads · up to 128 peers".to_owned();
        let mut h = harness(UiState::new(snapshot, ThemeMode::Light), (1000.0, 680.0));
        h.run();
        h.get_by_label("Open .torrent");
        h.get_by_label("Paste magnet");
        h.get_by_label("Settings");
        h.get_by_label("Save to: Downloads\\RustLoad");
        assert_eq!(h.query_all_by_label("24.8").count(), 2);
        assert_eq!(h.query_all_by_label("MB/s").count(), 2);
        h.get_by_label("Support the author");
        h.get_by_label("1 download");

        let mut extra = base_snapshot(vec![seeding_row(), queued_row()]);
        extra.lang = Language::English;
        extra.tuning_line = "Auto mode · 8 threads · up to 128 peers".to_owned();
        let mut h = harness(UiState::new(extra, ThemeMode::Dark), (1000.0, 700.0));
        h.run();
        let seed_meta = format!(
            "Seeding · ratio 1.25 · uploaded {}",
            format_bytes_lang(seeding_row().uploaded_bytes, Language::English)
        );
        h.get_by_label(&seed_meta);
        h.get_by_label("Queued");
        h.get_by_label("Waiting for a free slot");
    }

    #[cfg(windows)]
    fn pending_single() -> PendingAddView {
        let mib = 1024 * 1024;
        let name = "debian-13.1.0-amd64-netinst.iso".to_owned();
        let files = vec![
            PendingFileView {
                torrent_index: 0,
                file_index: 0,
                name: name.clone(),
                length: 640 * mib,
                selected: true,
            },
            PendingFileView {
                torrent_index: 0,
                file_index: 1,
                name: "README.txt".to_owned(),
                length: mib,
                selected: true,
            },
            PendingFileView {
                torrent_index: 0,
                file_index: 2,
                name: "tools/verify.sh".to_owned(),
                length: 49 * mib,
                selected: true,
            },
        ];
        PendingAddView {
            names: vec![name],
            total_bytes: 690 * mib,
            all_total_bytes: 690 * mib,
            folder: PathBuf::from(r"C:\Users\Maxim\Downloads\RustLoad"),
            error: None,
            files,
        }
    }

    #[cfg(windows)]
    #[test]
    fn add_prompt_flow_and_escape() {
        let mut snapshot = base_snapshot(Vec::new());
        snapshot.pending_add = Some(pending_single());
        let mut h = harness(UiState::new(snapshot, ThemeMode::Dark), (1000.0, 680.0));
        h.run();
        h.get_by_label("Куда сохранить?");
        h.get_by_label("debian-13.1.0-amd64-netinst.iso · 690 МБ");
        h.get_by_label("Папка назначения");
        h.get_by_label("Файлы попадут в");
        h.get_by_label(r"C:\Users\Maxim\Downloads\RustLoad\debian-13.1.0-amd64-netinst.iso");

        h.get_by_label("Открыть .torrent").click();
        h.run();
        let actions = take_actions(&mut h);
        assert!(!actions.contains(&UiAction::OpenFileDialog), "{actions:?}");

        h.get_by_label("README.txt").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::TogglePendingFile {
            torrent_index: 0,
            file_index: 1,
            selected: false,
        }));

        h.get_by_label("Снять все").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::SetPendingAll(false)));

        h.get_by_label("Изменить папку назначения").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ChooseAddFolder));

        h.get_by_label("Отмена").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CancelAdd));

        h.get_by_label("Скачать").click();
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::ConfirmAdd));

        h.key_press(egui::Key::Escape);
        h.run();
        assert!(take_actions(&mut h).contains(&UiAction::CancelAdd));

        let mut multi = base_snapshot(Vec::new());
        multi.pending_add = Some(PendingAddView {
            names: vec!["Первый".to_owned(), "Второй".to_owned()],
            total_bytes: 2 * 1024 * 1024 * 1024,
            all_total_bytes: 2 * 1024 * 1024 * 1024,
            folder: PathBuf::from(r"D:\Downloads"),
            error: Some("Папка недоступна для записи: нет доступа".to_owned()),
            files: vec![
                PendingFileView {
                    torrent_index: 0,
                    file_index: 0,
                    name: "Первый/файл.bin".to_owned(),
                    length: 1024 * 1024 * 1024,
                    selected: true,
                },
                PendingFileView {
                    torrent_index: 1,
                    file_index: 0,
                    name: "Второй/файл.bin".to_owned(),
                    length: 1024 * 1024 * 1024,
                    selected: true,
                },
            ],
        });
        let mut h = harness(UiState::new(multi, ThemeMode::Light), (1000.0, 680.0));
        h.run();
        h.get_by_label("Первый и ещё 1 · 2,0 ГБ");
        h.get_by_label("Каждый торрент получит отдельную папку внутри выбранной");
        h.get_by_label("Папка недоступна для записи: нет доступа");
    }

    #[test]
    fn completed_row_shows_safety_and_copies_hash() {
        use crate::model::{CheckState, FileDigest, HashCheck, SafetyView};
        let mut row = view(
            "done",
            "linux.iso",
            TorrentStatus::Completed,
            1024,
            1024,
            0,
            0,
            None,
        );
        let hash = "ab".repeat(32);
        row.safety = SafetyView {
            scan: Some(CheckState::Clean),
            hashes: Some(HashCheck::Ready(vec![FileDigest {
                name: "linux.iso".to_owned(),
                sha256: hash.clone(),
            }])),
        };
        let mut h = harness(
            UiState::new(base_snapshot(vec![row]), ThemeMode::Dark),
            (1000.0, 680.0),
        );
        h.run();
        let expected_meta = format!("1,0 КБ · Defender: чисто · SHA-256: {}…", &hash[..12]);
        h.get_by_label(&expected_meta);
        h.get_by_label("Скопировать SHA-256").click();
        h.run();
        let actions = take_actions(&mut h);
        assert!(
            actions.contains(&UiAction::CopyText(format!("{hash}  linux.iso"))),
            "{actions:?}"
        );
    }

    #[test]
    fn active_banner_prefers_threat_error_over_local_info() {
        let local = Banner::info("Скопировано в буфер обмена");
        let threat = Banner::error("Microsoft Defender нашёл угрозу");
        assert_eq!(
            active_banner(Some(&local), Some(&threat)),
            Some(threat.clone())
        );
        assert_eq!(active_banner(Some(&local), None), Some(local.clone()));
        assert_eq!(
            active_banner(None, Some(&Banner::info("Обычное сообщение"))),
            Some(Banner::info("Обычное сообщение"))
        );
    }

    #[test]
    fn safety_parts_and_hash_copy_text() {
        use crate::model::{CheckState, FileDigest, HashCheck, SafetyView};
        let threats = SafetyView {
            scan: Some(CheckState::Threats),
            hashes: None,
        };
        let (parts, danger) = safety_parts(&threats, Language::Russian);
        assert!(danger);
        assert!(parts.iter().any(|part| part.contains("угроза")));
        let running = SafetyView {
            scan: Some(CheckState::Running),
            hashes: Some(HashCheck::Running),
        };
        let (parts, danger) = safety_parts(&running, Language::Russian);
        assert!(!danger);
        assert!(parts.iter().any(|part| part.contains("проверяем")));
        let digests = vec![
            FileDigest {
                name: "a.bin".to_owned(),
                sha256: "11".repeat(32),
            },
            FileDigest {
                name: "b.bin".to_owned(),
                sha256: "22".repeat(32),
            },
        ];
        let safety = SafetyView {
            scan: Some(CheckState::Unavailable),
            hashes: Some(HashCheck::Ready(digests)),
        };
        assert_eq!(
            hash_copy_text(&safety).unwrap(),
            format!("{}  a.bin\n{}  b.bin", "11".repeat(32), "22".repeat(32))
        );
        let (parts, _) = safety_parts(&safety, Language::English);
        assert!(parts.iter().any(|part| part.contains("SHA-256: 2")));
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

    #[cfg(windows)]
    #[test]
    fn snapshots() {
        crate::test_support::suppress_test_crash_dumps();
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
        let mut dark_state = UiState::new(base_snapshot(list_rows.clone()), ThemeMode::Dark);
        dark_state.speed_samples = sample_speed_history();
        let mut h = harness(dark_state, (1000.0, 680.0));
        h.run();
        h.snapshot("app-list-dark");
        results.extend_harness(&mut h);

        let mut light_state = UiState::new(base_snapshot(list_rows), ThemeMode::Light);
        light_state.speed_samples = sample_speed_history();
        let mut h = harness(light_state, (1000.0, 680.0));
        h.run();
        h.snapshot("app-list-light");
        results.extend_harness(&mut h);

        let mut state = UiState::new(base_snapshot(vec![downloading_row()]), ThemeMode::Dark);
        state.modal = Some("a".to_owned());
        let mut h = harness(state, (1000.0, 680.0));
        h.run();
        h.snapshot("app-modal-dark");
        results.extend_harness(&mut h);

        let mut add_dark = base_snapshot(Vec::new());
        add_dark.pending_add = Some(pending_single());
        let mut h = harness(UiState::new(add_dark, ThemeMode::Dark), (1000.0, 680.0));
        h.run();
        h.snapshot("app-add-dark");
        results.extend_harness(&mut h);

        let mut add_light = base_snapshot(Vec::new());
        add_light.pending_add = Some(pending_single());
        let mut h = harness(UiState::new(add_light, ThemeMode::Light), (1000.0, 680.0));
        h.run();
        h.snapshot("app-add-light");
        results.extend_harness(&mut h);

        let mut settings_draft = SettingsDraft::from_config(&test_config());
        settings_draft.pause_on_complete = true;
        settings_draft.stop_ratio = "1.5".to_owned();
        let mut settings_dark =
            UiState::new(base_snapshot(vec![downloading_row()]), ThemeMode::Dark);
        settings_dark.settings = Some(settings_draft.clone());
        settings_dark.update = UpdateView::Available {
            version: "0.2.0".to_owned(),
            size: 21_000_000,
        };
        let mut h = harness(settings_dark, (1000.0, 900.0));
        h.run();
        h.snapshot("app-settings-dark");
        results.extend_harness(&mut h);

        let mut settings_light = UiState::new(base_snapshot(Vec::new()), ThemeMode::Light);
        settings_light.settings = Some(settings_draft);
        settings_light.update = UpdateView::UpToDate;
        let mut h = harness(settings_light, (1000.0, 900.0));
        h.run();
        h.snapshot("app-settings-light");
        results.extend_harness(&mut h);

        if let Some(notes) =
            crate::changelog::release_notes(env!("CARGO_PKG_VERSION"), Language::Russian)
        {
            let mut whats_dark = UiState::new(base_snapshot(Vec::new()), ThemeMode::Dark);
            whats_dark.whats_new = Some(notes.clone());
            let mut h = harness(whats_dark, (1000.0, 680.0));
            h.run();
            h.snapshot("app-whats-new-dark");
            results.extend_harness(&mut h);

            let mut whats_light = UiState::new(base_snapshot(Vec::new()), ThemeMode::Light);
            whats_light.whats_new = Some(notes);
            let mut h = harness(whats_light, (1000.0, 680.0));
            h.run();
            h.snapshot("app-whats-new-light");
            results.extend_harness(&mut h);
        }
        results.unwrap();
    }
}
