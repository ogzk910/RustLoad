use std::path::PathBuf;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Key, Rect, Role, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};

use crate::app_ui::{
    ButtonKind, blend, button_width, text_button, text_node, wrapped_height, wrapped_node,
};
use crate::chrome::{self, TITLEBAR_H, TitleBarOptions};
use crate::i18n::{Language, pick};
use crate::icons::{self, Icon};
use crate::install::InstallStep;
use crate::rail::{self, RailStyle};
use crate::theme::{self, FontWeight, Palette, ThemeMode};

const PAD: f32 = 40.0;

#[derive(Clone, Debug, PartialEq)]
pub enum SetupStage {
    Choose,
    Installing { fraction: f32, step: InstallStep },
    Done,
    Failed(String),
    Installed,
    Uninstalling,
    Uninstalled,
    UninstallFailed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupState {
    pub lang: Language,
    pub stage: SetupStage,
    pub install_dir: PathBuf,
    pub installed_version: Option<String>,
    pub associate: bool,
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub launch: bool,
    pub auto_check_updates: bool,
    pub theme: ThemeMode,
    pub installed_theme: Option<ThemeMode>,
    pub association_notice: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupAction {
    PickFolder,
    StartInstall,
    StartUninstall,
    ToggleTheme,
    Close,
}

fn step_label(step: InstallStep, lang: Language) -> &'static str {
    match step {
        InstallStep::Files => pick(lang, "Копируем файлы", "Copying files"),
        InstallStep::Shortcut => pick(lang, "Создаём ярлык", "Creating shortcuts"),
        InstallStep::Association => pick(lang, "Настраиваем ссылки", "Registering link handlers"),
        InstallStep::UninstallEntry => pick(lang, "Завершаем", "Finishing"),
    }
}

fn checkbox_row(ui: &mut Ui, rect: Rect, checked: &mut bool, label: &str, pal: &Palette) {
    let enabled = ui.is_enabled();
    let id = ui.scope_id().with((
        "checkbox",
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
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), hovered, 0.12);

    let box_rect =
        Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(18.0, 18.0));
    let (fill, border_color) = if *checked {
        (pal.accent_fill, pal.accent_fill)
    } else {
        (
            Color32::TRANSPARENT,
            blend(pal.border, pal.text_secondary, 0.55 + 0.45 * hover_t),
        )
    };
    ui.painter().rect(
        box_rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.5, border_color),
        StrokeKind::Inside,
    );
    if *checked {
        let check_rect = Rect::from_center_size(box_rect.center(), vec2(12.0, 12.0));
        icons::paint(ui.painter(), Icon::Check, check_rect, pal.primary_fg);
    }
    if enabled && response.has_focus() {
        ui.painter().rect_stroke(
            box_rect.expand(2.0),
            CornerRadius::same(6),
            Stroke::new(2.0, pal.accent),
            StrokeKind::Outside,
        );
    }
    ui.painter().text(
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::font(FontWeight::Regular, 14.0),
        pal.text,
    );

    let activated = enabled
        && (response.clicked()
            || (response.has_focus()
                && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space))));
    if activated {
        *checked = !*checked;
        response.request_focus();
    }
    if enabled {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    let checked_now = *checked;
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, checked_now, label));
}

pub fn draw_setup(ui: &mut Ui, state: &mut SetupState) -> Vec<SetupAction> {
    let mut actions = Vec::new();
    let ctx = ui.ctx().clone();
    if state.installed_theme != Some(state.theme) {
        theme::apply(&ctx, state.theme);
        state.installed_theme = Some(state.theme);
    }
    let pal = theme::palette(state.theme);
    let lang = state.lang;
    let area = ui.max_rect();
    ui.painter().rect_filled(area, 0.0, pal.bg);
    let close_label = pick(lang, "Закрыть", "Close");
    let retry_label = pick(lang, "Повторить", "Retry");
    let install_label = pick(lang, "Установить", "Install");
    let edit_label = pick(lang, "Изменить", "Change");
    let remove_label = pick(lang, "Удалить RustLoad", "Uninstall RustLoad");

    let chrome_events = chrome::draw_title_bar(
        ui,
        area,
        &pal,
        TitleBarOptions {
            pad: PAD,
            window_controls: false,
            theme_toggle: Some(state.theme),
            mode: state.theme,
            lang,
        },
    );
    if chrome_events.theme_clicked {
        actions.push(SetupAction::ToggleTheme);
    }

    let left = area.left() + PAD;
    let right = area.right() - PAD;
    let header_bottom = area.top() + TITLEBAR_H;
    let button_y = area.bottom() - 96.0;

    match &state.stage {
        SetupStage::Choose => {
            let checkboxes_h = 5.0 * 32.0 + 4.0 * 4.0;
            let note_h = 34.0;
            let block_h =
                38.0 + 8.0 + 22.0 + 28.0 + 16.0 + 10.0 + 44.0 + 20.0 + checkboxes_h + 10.0 + note_h;
            let top = header_bottom + ((button_y - header_bottom - block_h) / 2.0).max(16.0);
            let title_rect = Rect::from_min_max(pos2(left, top), pos2(right, top + 38.0));
            text_node(
                ui,
                title_rect,
                pick(lang, "Установка", "Installation"),
                theme::font(FontWeight::SemiBold, 28.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let sub_top = top + 38.0 + 8.0;
            let sub_rect = Rect::from_min_max(pos2(left, sub_top), pos2(right, sub_top + 22.0));
            text_node(
                ui,
                sub_rect,
                pick(
                    lang,
                    "Открывает .torrent и magnet-ссылки и сразу начинает загрузку",
                    "Opens .torrent and magnet links and starts downloading right away",
                ),
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                Align2::LEFT_CENTER,
                Some(sub_rect.width()),
                None,
            );

            let label_top = sub_top + 22.0 + 28.0;
            let label_rect =
                Rect::from_min_max(pos2(left, label_top), pos2(right, label_top + 16.0));
            text_node(
                ui,
                label_rect,
                pick(lang, "Папка установки", "Installation folder"),
                theme::font(FontWeight::Mono, 12.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                None,
                None,
            );

            let field_top = label_top + 16.0 + 10.0;
            let edit_w = button_width(ui, edit_label, ButtonKind::Secondary);
            let edit_rect =
                Rect::from_min_size(pos2(right - edit_w, field_top), vec2(edit_w, 44.0));
            let field_rect = Rect::from_min_max(
                pos2(left, field_top),
                pos2(edit_rect.left() - 12.0, field_top + 44.0),
            );
            ui.painter().rect(
                field_rect,
                CornerRadius::same(10),
                pal.surface,
                Stroke::new(1.0, pal.border),
                StrokeKind::Inside,
            );
            let path_text = state.install_dir.display().to_string();
            let path_rect = field_rect.shrink2(vec2(16.0, 0.0));
            text_node(
                ui,
                path_rect,
                &path_text,
                theme::font(FontWeight::Mono, 14.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(path_rect.width()),
                Some(&path_text),
            );
            if text_button(ui, edit_rect, edit_label, ButtonKind::Secondary, &pal) {
                actions.push(SetupAction::PickFolder);
            }

            let mut checkbox_top = field_top + 44.0 + 20.0;
            let checkbox_w = right - left;
            let options: [(&mut bool, &str); 5] = [
                (
                    &mut state.associate,
                    pick(
                        lang,
                        "Открывать .torrent и magnet в RustLoad",
                        "Open .torrent and magnet links in RustLoad",
                    ),
                ),
                (
                    &mut state.desktop_shortcut,
                    pick(
                        lang,
                        "Создать ярлык на Рабочем столе",
                        "Create a desktop shortcut",
                    ),
                ),
                (
                    &mut state.start_menu_shortcut,
                    pick(
                        lang,
                        "Добавить ярлык в меню «Пуск»",
                        "Add a Start menu shortcut",
                    ),
                ),
                (
                    &mut state.launch,
                    pick(
                        lang,
                        "Открыть RustLoad сразу после установки",
                        "Launch RustLoad after installation",
                    ),
                ),
                (
                    &mut state.auto_check_updates,
                    pick(
                        lang,
                        "Проверять обновления на GitHub при запуске",
                        "Check for updates on GitHub at startup",
                    ),
                ),
            ];
            for (checked, label) in options {
                let checkbox_rect =
                    Rect::from_min_size(pos2(left, checkbox_top), vec2(checkbox_w, 32.0));
                checkbox_row(ui, checkbox_rect, checked, label, &pal);
                checkbox_top += 36.0;
            }

            let note_rect = Rect::from_min_max(
                pos2(left, checkbox_top + 10.0),
                pos2(right, checkbox_top + 10.0 + note_h),
            );
            wrapped_node(
                ui,
                note_rect.min,
                note_rect.width(),
                pick(
                    lang,
                    "Без телеметрии. Проверка обновлений обращается к GitHub и отключается этой галочкой. Политика конфиденциальности: PRIVACY.md.",
                    "No telemetry. Update checks contact GitHub and can be disabled above. Privacy policy: PRIVACY.md.",
                ),
                theme::font(FontWeight::Regular, 12.0),
                pal.text_muted,
                false,
            );

            let close_w = button_width(ui, close_label, ButtonKind::Quiet);
            let close_rect = Rect::from_min_size(pos2(left, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, close_label, ButtonKind::Quiet, &pal) {
                actions.push(SetupAction::Close);
            }
            let install_w = button_width(ui, install_label, ButtonKind::Primary);
            let install_rect =
                Rect::from_min_size(pos2(right - install_w, button_y), vec2(install_w, 44.0));
            if text_button(ui, install_rect, install_label, ButtonKind::Primary, &pal) {
                actions.push(SetupAction::StartInstall);
            }

            let hint_rect = Rect::from_min_max(
                pos2(left, area.bottom() - 44.0),
                pos2(right, area.bottom() - 20.0),
            );
            text_node(
                ui,
                hint_rect,
                pick(
                    lang,
                    "Без прав администратора · Установка только для текущего пользователя",
                    "No administrator rights · Installs for the current user only",
                ),
                theme::font(FontWeight::Mono, 12.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(hint_rect.width()),
                None,
            );
        }
        SetupStage::Installing { fraction, step } => {
            let fraction = fraction.clamp(0.0, 1.0);
            let top = header_bottom + 84.0;
            let title_rect = Rect::from_min_max(pos2(left, top), pos2(right, top + 38.0));
            text_node(
                ui,
                title_rect,
                pick(lang, "Установка RustLoad", "Installing RustLoad"),
                theme::font(FontWeight::SemiBold, 28.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let step_top = top + 38.0 + 10.0;
            let step_rect = Rect::from_min_max(pos2(left, step_top), pos2(right, step_top + 22.0));
            text_node(
                ui,
                step_rect,
                step_label(*step, lang),
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                Align2::LEFT_CENTER,
                Some(step_rect.width()),
                None,
            );
            let percent_text = format!("{}%", (fraction * 100.0).round() as u32);
            let percent_top = step_top + 22.0 + 24.0;
            let percent_rect =
                Rect::from_min_max(pos2(left, percent_top), pos2(right, percent_top + 60.0));
            text_node(
                ui,
                percent_rect,
                &percent_text,
                theme::font(FontWeight::MonoMedium, 48.0),
                pal.accent,
                Align2::LEFT_CENTER,
                None,
                None,
            );
            let rail_rect = Rect::from_min_size(
                pos2(left, percent_top + 60.0 + 36.0),
                vec2(right - left, 4.0),
            );
            rail::paint(
                ui.painter(),
                rail_rect,
                fraction,
                RailStyle {
                    track: pal.rail_track,
                    fill: pal.accent_fill,
                    readhead: Some(pal.accent_fill),
                    tick: pal.bg,
                },
            );
        }
        SetupStage::Done => {
            let top = header_bottom + 44.0;
            let icon_center = pos2(left + 20.0, top + 18.0);
            ui.painter()
                .circle_filled(icon_center, 20.0, blend(pal.surface, pal.success, 0.16));
            ui.painter()
                .circle_stroke(icon_center, 20.0, Stroke::new(1.5, pal.success));
            let check_rect = Rect::from_center_size(icon_center, vec2(20.0, 20.0));
            icons::paint(ui.painter(), Icon::Check, check_rect, pal.success);

            let title_rect = Rect::from_min_max(pos2(left + 52.0, top), pos2(right, top + 36.0));
            text_node(
                ui,
                title_rect,
                pick(lang, "RustLoad установлен", "RustLoad is installed"),
                theme::font(FontWeight::SemiBold, 24.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let path_text = state.install_dir.display().to_string();
            let path_rect = Rect::from_min_max(pos2(left, top + 54.0), pos2(right, top + 76.0));
            text_node(
                ui,
                path_rect,
                &path_text,
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(path_rect.width()),
                Some(&path_text),
            );

            if let Some(notice) = &state.association_notice {
                wrapped_node(
                    ui,
                    pos2(left, top + 100.0),
                    right - left,
                    notice,
                    theme::font(FontWeight::Regular, 13.0),
                    pal.text_secondary,
                    false,
                );
            }

            let close_w = button_width(ui, close_label, ButtonKind::Primary);
            let close_rect =
                Rect::from_min_size(pos2(right - close_w, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, close_label, ButtonKind::Primary, &pal) {
                actions.push(SetupAction::Close);
            }
        }
        SetupStage::Failed(message) => {
            let top = header_bottom + 44.0;
            let icon_center = pos2(left + 10.0, top + 18.0);
            ui.painter()
                .circle_filled(icon_center, 18.0, blend(pal.surface, pal.danger, 0.16));
            icons::paint(
                ui.painter(),
                Icon::Alert,
                Rect::from_center_size(icon_center, vec2(18.0, 18.0)),
                pal.danger,
            );
            let title_rect = Rect::from_min_max(pos2(left + 40.0, top), pos2(right, top + 36.0));
            text_node(
                ui,
                title_rect,
                pick(lang, "Установка не завершена", "Installation not completed"),
                theme::font(FontWeight::SemiBold, 24.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let msg_font = theme::font(FontWeight::Regular, 14.0);
            let max_width = right - left;
            let msg_h = wrapped_height(ui, message, msg_font.clone(), max_width);
            wrapped_node(
                ui,
                pos2(left, top + 60.0),
                max_width,
                message,
                msg_font,
                pal.text_secondary,
                false,
            );
            let _ = msg_h;

            let close_w = button_width(ui, close_label, ButtonKind::Quiet);
            let close_rect = Rect::from_min_size(pos2(left, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, close_label, ButtonKind::Quiet, &pal) {
                actions.push(SetupAction::Close);
            }
            let retry_w = button_width(ui, retry_label, ButtonKind::Primary);
            let retry_rect =
                Rect::from_min_size(pos2(right - retry_w, button_y), vec2(retry_w, 44.0));
            if text_button(ui, retry_rect, retry_label, ButtonKind::Primary, &pal) {
                actions.push(SetupAction::StartInstall);
            }
        }
        SetupStage::Installed => {
            let top = header_bottom + 44.0;
            let mark_rect = Rect::from_min_size(pos2(left, top), vec2(40.0, 40.0));
            crate::brand::paint_mark(ui.painter(), mark_rect, &pal);
            let title_rect = Rect::from_min_max(pos2(left + 56.0, top), pos2(right, top + 40.0));
            text_node(
                ui,
                title_rect,
                pick(
                    lang,
                    "RustLoad уже установлен",
                    "RustLoad is already installed",
                ),
                theme::font(FontWeight::SemiBold, 24.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let path_text = state.install_dir.display().to_string();
            let mut info_y = top + 58.0;
            let path_rect = Rect::from_min_max(pos2(left, info_y), pos2(right, info_y + 22.0));
            text_node(
                ui,
                path_rect,
                &path_text,
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(path_rect.width()),
                Some(&path_text),
            );
            if let Some(version) = &state.installed_version {
                info_y += 24.0;
                let version_text = match lang {
                    Language::Russian => format!("Версия {version}"),
                    Language::English => format!("Version {version}"),
                };
                let version_rect =
                    Rect::from_min_max(pos2(left, info_y), pos2(right, info_y + 22.0));
                text_node(
                    ui,
                    version_rect,
                    &version_text,
                    theme::font(FontWeight::Mono, 13.0),
                    pal.text_muted,
                    Align2::LEFT_CENTER,
                    Some(version_rect.width()),
                    None,
                );
            }
            let body = pick(
                lang,
                "Удалить приложение, ярлыки и ассоциацию .torrent и magnet? Загрузки и данные в папке RustLoad останутся на месте.",
                "Remove the app, shortcuts, .torrent and magnet associations? Downloads and data in the RustLoad folder will stay.",
            );
            wrapped_node(
                ui,
                pos2(left, info_y + 40.0),
                right - left,
                body,
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                false,
            );

            let close_w = button_width(ui, close_label, ButtonKind::Quiet);
            let close_rect = Rect::from_min_size(pos2(left, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, close_label, ButtonKind::Quiet, &pal) {
                actions.push(SetupAction::Close);
            }
            let remove_w = button_width(ui, remove_label, ButtonKind::Danger);
            let remove_rect =
                Rect::from_min_size(pos2(right - remove_w, button_y), vec2(remove_w, 44.0));
            if text_button(ui, remove_rect, remove_label, ButtonKind::Danger, &pal) {
                actions.push(SetupAction::StartUninstall);
            }
        }
        SetupStage::Uninstalling => {
            let top = header_bottom + 84.0;
            let title_rect = Rect::from_min_max(pos2(left, top), pos2(right, top + 38.0));
            text_node(
                ui,
                title_rect,
                pick(lang, "Удаление RustLoad", "Uninstalling RustLoad"),
                theme::font(FontWeight::SemiBold, 28.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let text_top = top + 38.0 + 10.0;
            let text_rect = Rect::from_min_max(pos2(left, text_top), pos2(right, text_top + 24.0));
            text_node(
                ui,
                text_rect,
                pick(
                    lang,
                    "Убираем файлы, ярлыки и запись об установке",
                    "Removing files, shortcuts and the uninstall entry",
                ),
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                Align2::LEFT_CENTER,
                Some(text_rect.width()),
                None,
            );
        }
        SetupStage::Uninstalled => {
            let top = header_bottom + 44.0;
            let icon_center = pos2(left + 20.0, top + 18.0);
            ui.painter()
                .circle_filled(icon_center, 20.0, blend(pal.surface, pal.success, 0.16));
            ui.painter()
                .circle_stroke(icon_center, 20.0, Stroke::new(1.5, pal.success));
            let check_rect = Rect::from_center_size(icon_center, vec2(20.0, 20.0));
            icons::paint(ui.painter(), Icon::Check, check_rect, pal.success);
            let title_rect = Rect::from_min_max(pos2(left + 52.0, top), pos2(right, top + 36.0));
            text_node(
                ui,
                title_rect,
                pick(lang, "RustLoad удалён", "RustLoad removed"),
                theme::font(FontWeight::SemiBold, 24.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            wrapped_node(
                ui,
                pos2(left, top + 60.0),
                right - left,
                pick(
                    lang,
                    "Файлы программы, ярлыки и ассоциация .torrent и magnet удалены. Загрузки и данные сохранены.",
                    "App files, shortcuts and .torrent and magnet associations were removed. Downloads and data were kept.",
                ),
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                false,
            );
            let close_w = button_width(ui, close_label, ButtonKind::Primary);
            let close_rect =
                Rect::from_min_size(pos2(right - close_w, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, close_label, ButtonKind::Primary, &pal) {
                actions.push(SetupAction::Close);
            }
        }
        SetupStage::UninstallFailed(message) => {
            let top = header_bottom + 44.0;
            let icon_center = pos2(left + 10.0, top + 18.0);
            ui.painter()
                .circle_filled(icon_center, 18.0, blend(pal.surface, pal.danger, 0.16));
            icons::paint(
                ui.painter(),
                Icon::Alert,
                Rect::from_center_size(icon_center, vec2(18.0, 18.0)),
                pal.danger,
            );
            let title_rect = Rect::from_min_max(pos2(left + 40.0, top), pos2(right, top + 36.0));
            text_node(
                ui,
                title_rect,
                pick(
                    lang,
                    "Удаление не завершено",
                    "Uninstallation not completed",
                ),
                theme::font(FontWeight::SemiBold, 24.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            wrapped_node(
                ui,
                pos2(left, top + 60.0),
                right - left,
                message,
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                false,
            );
            let close_w = button_width(ui, close_label, ButtonKind::Quiet);
            let close_rect = Rect::from_min_size(pos2(left, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, close_label, ButtonKind::Quiet, &pal) {
                actions.push(SetupAction::Close);
            }
            let retry_w = button_width(ui, retry_label, ButtonKind::Primary);
            let retry_rect =
                Rect::from_min_size(pos2(right - retry_w, button_y), vec2(retry_w, 44.0));
            if text_button(ui, retry_rect, retry_label, ButtonKind::Primary, &pal) {
                actions.push(SetupAction::StartUninstall);
            }
        }
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::InstallStep;
    use crate::theme::{self, ThemeMode};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::path::PathBuf;

    struct TestState {
        setup: SetupState,
        actions: Vec<SetupAction>,
    }

    fn choose_state() -> SetupState {
        SetupState {
            lang: Language::Russian,
            stage: SetupStage::Choose,
            install_dir: PathBuf::from(r"C:\Users\Maxim\AppData\Local\Programs\RustLoad"),
            installed_version: None,
            associate: true,
            desktop_shortcut: true,
            start_menu_shortcut: true,
            launch: true,
            auto_check_updates: true,
            theme: ThemeMode::Dark,
            installed_theme: None,
            association_notice: None,
        }
    }

    fn harness(state: SetupState) -> Harness<'static, TestState> {
        Harness::<TestState>::builder()
            .with_size(egui::vec2(720.0, 580.0))
            .with_context_setup(theme::install_fonts)
            .build_ui_state(
                |ui, st: &mut TestState| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            let mut actions = draw_setup(ui, &mut st.setup);
                            st.actions.append(&mut actions);
                        });
                },
                TestState {
                    setup: state,
                    actions: Vec::new(),
                },
            )
    }

    fn take_actions(harness: &mut Harness<TestState>) -> Vec<SetupAction> {
        std::mem::take(&mut harness.state_mut().actions)
    }

    #[test]
    fn choose_screen_and_actions() {
        let mut h = harness(choose_state());
        h.run();
        h.get_by_label("RustLoad");
        h.get_by_label("Установка");
        h.get_by_label("Открывает .torrent и magnet-ссылки и сразу начинает загрузку");
        h.get_by_label("Папка установки");
        h.get_by_label(r"C:\Users\Maxim\AppData\Local\Programs\RustLoad");
        h.get_by_label("Открывать .torrent и magnet в RustLoad");
        h.get_by_label("Создать ярлык на Рабочем столе");
        h.get_by_label("Добавить ярлык в меню «Пуск»");
        h.get_by_label("Открыть RustLoad сразу после установки");
        h.get_by_label("Проверять обновления на GitHub при запуске");
        h.get_by_label("Без телеметрии. Проверка обновлений обращается к GitHub и отключается этой галочкой. Политика конфиденциальности: PRIVACY.md.");
        h.get_by_label("Без прав администратора · Установка только для текущего пользователя");

        h.get_by_label("Изменить").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::PickFolder]);

        h.get_by_label("Сменить тему").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::ToggleTheme]);

        h.get_by_label("Установить").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::StartInstall]);

        for (label, check) in [
            ("Открывать .torrent и magnet в RustLoad", 0),
            ("Создать ярлык на Рабочем столе", 1),
            ("Добавить ярлык в меню «Пуск»", 2),
            ("Открыть RustLoad сразу после установки", 3),
            ("Проверять обновления на GitHub при запуске", 4),
        ] {
            h.get_by_label(label).click();
            h.run();
            let s = &h.state().setup;
            let flags = [
                s.associate,
                s.desktop_shortcut,
                s.start_menu_shortcut,
                s.launch,
                s.auto_check_updates,
            ];
            assert!(!flags[check], "{label}");
            for (i, flag) in flags.iter().enumerate() {
                if i != check {
                    assert!(*flag, "changing {label} touched another option");
                }
            }
            h.get_by_label(label).click();
            h.run();
            let s = &h.state().setup;
            let flags = [
                s.associate,
                s.desktop_shortcut,
                s.start_menu_shortcut,
                s.launch,
                s.auto_check_updates,
            ];
            assert!(flags[check], "{label}");
        }

        h.get_by_label("Закрыть").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::Close]);
    }

    #[test]
    fn keyboard_toggles_checkbox_and_activates_button() {
        let mut h = harness(choose_state());
        h.run();
        h.get_by_label("Открывать .torrent и magnet в RustLoad")
            .focus();
        h.run();
        h.key_press(egui::Key::Space);
        h.run();
        assert!(!h.state().setup.associate);

        h.get_by_label("Установить").focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::StartInstall]);
    }

    #[test]
    fn installing_screen_shows_step_and_percent() {
        let steps = [
            (InstallStep::Files, "Копируем файлы"),
            (InstallStep::Shortcut, "Создаём ярлык"),
            (InstallStep::Association, "Настраиваем ссылки"),
            (InstallStep::UninstallEntry, "Завершаем"),
        ];
        for (step, label) in steps {
            let mut state = choose_state();
            state.stage = SetupStage::Installing {
                fraction: 0.42,
                step,
            };
            let mut h = harness(state);
            h.run();
            h.get_by_label("Установка RustLoad");
            h.get_by_label(label);
            h.get_by_label("42%");
            assert!(h.query_by_label("Установить").is_none());
            assert!(h.query_by_label("Изменить").is_none());
            assert!(h.query_by_label("Закрыть").is_none());
        }
    }

    #[test]
    fn done_screen_shows_path_and_closes() {
        let mut state = choose_state();
        state.stage = SetupStage::Done;
        let mut h = harness(state);
        h.run();
        h.get_by_label("RustLoad установлен");
        h.get_by_label(r"C:\Users\Maxim\AppData\Local\Programs\RustLoad");
        assert!(h.query_by_label("Запустить RustLoad").is_none());

        h.get_by_label("Закрыть").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::Close]);
    }

    #[test]
    fn installed_screen_offers_uninstall() {
        let mut state = choose_state();
        state.stage = SetupStage::Installed;
        state.installed_version = Some("0.1.0".to_owned());
        let mut h = harness(state);
        h.run();
        h.get_by_label("RustLoad уже установлен");
        h.get_by_label("Версия 0.1.0");
        h.get_by_label(r"C:\Users\Maxim\AppData\Local\Programs\RustLoad");
        assert!(h.query_by_label("Установить").is_none());
        assert!(h.query_by_label("Создать ярлык на Рабочем столе").is_none());

        h.get_by_label("Удалить RustLoad").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::StartUninstall]);

        h.get_by_label("Закрыть").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::Close]);
    }

    #[test]
    fn uninstalling_uninstalled_and_failure_screens() {
        let mut state = choose_state();
        state.stage = SetupStage::Uninstalling;
        let mut h = harness(state);
        h.run();
        h.get_by_label("Удаление RustLoad");
        h.get_by_label("Убираем файлы, ярлыки и запись об установке");
        assert!(h.query_by_label("Закрыть").is_none());

        let mut state = choose_state();
        state.stage = SetupStage::Uninstalled;
        let mut h = harness(state);
        h.run();
        h.get_by_label("RustLoad удалён");
        h.get_by_label("Закрыть").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::Close]);

        let mut state = choose_state();
        state.stage = SetupStage::UninstallFailed("Файл занят".to_owned());
        let mut h = harness(state);
        h.run();
        h.get_by_label("Удаление не завершено");
        h.get_by_label("Файл занят");
        h.get_by_label("Повторить").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::StartUninstall]);
    }

    #[test]
    fn done_screen_shows_association_notice() {
        let mut state = choose_state();
        state.stage = SetupStage::Done;
        state.association_notice = Some("Windows сохраняет другой обработчик .torrent".to_owned());
        let mut h = harness(state);
        h.run();
        h.get_by_label("RustLoad установлен");
        h.get_by_label("Windows сохраняет другой обработчик .torrent");
    }

    #[test]
    fn failed_screen_retry() {
        let mut state = choose_state();
        state.stage = SetupStage::Failed("Нет доступа к папке".to_owned());
        let mut h = harness(state);
        h.run();
        h.get_by_label("Установка не завершена");
        h.get_by_label("Нет доступа к папке");
        h.get_by_label("Закрыть");
        h.get_by_label("Повторить").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::StartInstall]);
    }

    #[test]
    fn english_setup_screens_use_english_text() {
        let mut state = choose_state();
        state.lang = Language::English;
        let mut h = harness(state);
        h.run();
        h.get_by_label("Installation");
        h.get_by_label("Open .torrent and magnet links in RustLoad");
        h.get_by_label("Installation folder");
        h.get_by_label("Change");
        h.get_by_label("Create a desktop shortcut");
        h.get_by_label("Add a Start menu shortcut");
        h.get_by_label("Launch RustLoad after installation");
        h.get_by_label("Check for updates on GitHub at startup");
        h.get_by_label("No telemetry. Update checks contact GitHub and can be disabled above. Privacy policy: PRIVACY.md.");
        h.get_by_label("No administrator rights · Installs for the current user only");
        assert!(h.query_by_label("Установка").is_none());
        assert!(h.query_by_label("Установить").is_none());

        for (step, label) in [
            (InstallStep::Files, "Copying files"),
            (InstallStep::Shortcut, "Creating shortcuts"),
            (InstallStep::Association, "Registering link handlers"),
            (InstallStep::UninstallEntry, "Finishing"),
        ] {
            let mut state = choose_state();
            state.lang = Language::English;
            state.stage = SetupStage::Installing {
                fraction: 0.5,
                step,
            };
            let mut h = harness(state);
            h.run();
            h.get_by_label("Installing RustLoad");
            h.get_by_label(label);
        }

        let mut state = choose_state();
        state.lang = Language::English;
        state.stage = SetupStage::Installed;
        state.installed_version = Some("0.1.0".to_owned());
        let mut h = harness(state);
        h.run();
        h.get_by_label("RustLoad is already installed");
        h.get_by_label("Version 0.1.0");
        h.get_by_label("Uninstall RustLoad");

        let mut state = choose_state();
        state.lang = Language::English;
        state.stage = SetupStage::Uninstalled;
        let mut h = harness(state);
        h.run();
        h.get_by_label("RustLoad removed");
        h.get_by_label("Close");
    }

    #[test]
    fn snapshots() {
        crate::test_support::suppress_test_crash_dumps();
        let _gpu = crate::SNAPSHOT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut results = egui_kittest::SnapshotResults::new();

        let mut h = harness(choose_state());
        h.run();
        h.snapshot("setup-choose-dark");
        results.extend_harness(&mut h);

        let mut light = choose_state();
        light.theme = ThemeMode::Light;
        let mut h = harness(light);
        h.run();
        h.snapshot("setup-choose-light");
        results.extend_harness(&mut h);

        let mut done = choose_state();
        done.stage = SetupStage::Done;
        let mut h = harness(done);
        h.run();
        h.snapshot("setup-done-dark");
        results.extend_harness(&mut h);

        let mut installed = choose_state();
        installed.stage = SetupStage::Installed;
        installed.installed_version = Some("0.1.0".to_owned());
        let mut h = harness(installed);
        h.run();
        h.snapshot("setup-installed-dark");
        results.extend_harness(&mut h);

        results.unwrap();
    }
}
