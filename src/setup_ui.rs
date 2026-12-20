use std::path::PathBuf;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Key, Rect, Role, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};

use crate::app_ui::{
    ButtonKind, blend, button_width, icon_button, text_button, text_node, wrapped_height,
    wrapped_node,
};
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupState {
    pub stage: SetupStage,
    pub install_dir: PathBuf,
    pub associate: bool,
    pub launch: bool,
    pub theme: ThemeMode,
    pub installed_theme: Option<ThemeMode>,
    pub association_notice: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupAction {
    PickFolder,
    StartInstall,
    ToggleTheme,
    Close,
    CloseAndLaunch,
}

fn step_label(step: InstallStep) -> &'static str {
    match step {
        InstallStep::Files => "Копируем файлы",
        InstallStep::Shortcut => "Создаём ярлык",
        InstallStep::Association => "Настраиваем .torrent",
        InstallStep::UninstallEntry => "Завершаем",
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
    let area = ui.max_rect();
    ui.painter().rect_filled(area, 0.0, pal.bg);

    let left = area.left() + PAD;
    let right = area.right() - PAD;
    let center_y = area.top() + 40.0;

    let brand_rect = Rect::from_min_size(pos2(left, center_y - 16.0), vec2(220.0, 32.0));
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
    let theme_rect = Rect::from_min_size(pos2(right - 40.0, center_y - 20.0), vec2(40.0, 40.0));
    let theme_icon = match state.theme {
        ThemeMode::Dark => Icon::Moon,
        ThemeMode::Light => Icon::Sun,
    };
    if icon_button(
        ui,
        theme_rect,
        theme_icon,
        "Сменить тему",
        pal.text_secondary,
        &pal,
    ) {
        actions.push(SetupAction::ToggleTheme);
    }
    ui.painter().line_segment(
        [pos2(left, 80.0), pos2(right, 80.0)],
        Stroke::new(1.0, pal.border),
    );

    let button_y = area.bottom() - 96.0;

    match &state.stage {
        SetupStage::Choose => {
            let title_rect = Rect::from_min_max(pos2(left, 100.0), pos2(right, 140.0));
            text_node(
                ui,
                title_rect,
                "Установка",
                theme::font(FontWeight::Medium, 28.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let sub_rect = Rect::from_min_max(pos2(left, 144.0), pos2(right, 166.0));
            text_node(
                ui,
                sub_rect,
                "Открывает .torrent и сразу начинает загрузку",
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                Align2::LEFT_CENTER,
                Some(sub_rect.width()),
                None,
            );

            let label_rect = Rect::from_min_max(pos2(left, 204.0), pos2(right, 224.0));
            text_node(
                ui,
                label_rect,
                "Папка установки",
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                None,
                None,
            );

            let edit_w = button_width(ui, "Изменить", ButtonKind::Secondary);
            let edit_rect = Rect::from_min_size(pos2(right - edit_w, 230.0), vec2(edit_w, 40.0));
            let field_rect =
                Rect::from_min_max(pos2(left, 228.0), pos2(edit_rect.left() - 12.0, 272.0));
            ui.painter().rect(
                field_rect,
                CornerRadius::same(8),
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
            if text_button(ui, edit_rect, "Изменить", ButtonKind::Secondary, &pal) {
                actions.push(SetupAction::PickFolder);
            }

            let checkbox_rect = Rect::from_min_size(pos2(left, 292.0), vec2(right - left, 40.0));
            checkbox_row(
                ui,
                checkbox_rect,
                &mut state.associate,
                "Открывать .torrent в RustLoad",
                &pal,
            );

            let close_w = button_width(ui, "Закрыть", ButtonKind::Quiet);
            let close_rect = Rect::from_min_size(pos2(left, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, "Закрыть", ButtonKind::Quiet, &pal) {
                actions.push(SetupAction::Close);
            }
            let install_w = button_width(ui, "Установить", ButtonKind::Primary);
            let install_rect =
                Rect::from_min_size(pos2(right - install_w, button_y), vec2(install_w, 44.0));
            if text_button(ui, install_rect, "Установить", ButtonKind::Primary, &pal) {
                actions.push(SetupAction::StartInstall);
            }

            let hint_rect = Rect::from_min_max(
                pos2(left, area.bottom() - 44.0),
                pos2(right, area.bottom() - 20.0),
            );
            text_node(
                ui,
                hint_rect,
                "Без прав администратора · Установка только для текущего пользователя",
                theme::font(FontWeight::Mono, 13.0),
                pal.text_muted,
                Align2::LEFT_CENTER,
                Some(hint_rect.width()),
                None,
            );
        }
        SetupStage::Installing { fraction, step } => {
            let fraction = fraction.clamp(0.0, 1.0);
            let title_rect = Rect::from_min_max(pos2(left, 104.0), pos2(right, 142.0));
            text_node(
                ui,
                title_rect,
                "Установка RustLoad",
                theme::font(FontWeight::Medium, 28.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let step_rect = Rect::from_min_max(pos2(left, 154.0), pos2(right, 176.0));
            text_node(
                ui,
                step_rect,
                step_label(*step),
                theme::font(FontWeight::Regular, 14.0),
                pal.text_secondary,
                Align2::LEFT_CENTER,
                Some(step_rect.width()),
                None,
            );
            let percent_text = format!("{}%", (fraction * 100.0).round() as u32);
            let percent_rect = Rect::from_min_max(pos2(left, 200.0), pos2(right, 240.0));
            text_node(
                ui,
                percent_rect,
                &percent_text,
                theme::font(FontWeight::MonoMedium, 28.0),
                pal.accent,
                Align2::LEFT_CENTER,
                None,
                None,
            );
            let rail_rect = Rect::from_min_size(pos2(left, 304.0), vec2(right - left, 4.0));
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
            let icon_center = pos2(left + 20.0, 140.0);
            ui.painter()
                .circle_stroke(icon_center, 20.0, Stroke::new(1.5, pal.success));
            let check_rect = Rect::from_center_size(icon_center, vec2(20.0, 20.0));
            icons::paint(ui.painter(), Icon::Check, check_rect, pal.success);

            let title_rect = Rect::from_min_max(pos2(left + 52.0, 122.0), pos2(right, 158.0));
            text_node(
                ui,
                title_rect,
                "RustLoad установлен",
                theme::font(FontWeight::SemiBold, 24.0),
                pal.text,
                Align2::LEFT_CENTER,
                Some(title_rect.width()),
                None,
            );
            let path_text = state.install_dir.display().to_string();
            let path_rect = Rect::from_min_max(pos2(left, 176.0), pos2(right, 198.0));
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
            let checkbox_rect = Rect::from_min_size(pos2(left, 220.0), vec2(right - left, 40.0));
            checkbox_row(
                ui,
                checkbox_rect,
                &mut state.launch,
                "Запустить RustLoad",
                &pal,
            );

            if let Some(notice) = &state.association_notice {
                wrapped_node(
                    ui,
                    pos2(left, 270.0),
                    right - left,
                    notice,
                    theme::font(FontWeight::Regular, 13.0),
                    pal.text_secondary,
                    false,
                );
            }

            let close_w = button_width(ui, "Закрыть", ButtonKind::Primary);
            let close_rect =
                Rect::from_min_size(pos2(right - close_w, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, "Закрыть", ButtonKind::Primary, &pal) {
                actions.push(if state.launch {
                    SetupAction::CloseAndLaunch
                } else {
                    SetupAction::Close
                });
            }
        }
        SetupStage::Failed(message) => {
            let icon_rect = Rect::from_center_size(pos2(left + 10.0, 140.0), vec2(20.0, 20.0));
            icons::paint(ui.painter(), Icon::Alert, icon_rect, pal.danger);
            let title_rect = Rect::from_min_max(pos2(left + 36.0, 122.0), pos2(right, 158.0));
            text_node(
                ui,
                title_rect,
                "Установка не завершена",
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
                pos2(left, 180.0),
                max_width,
                message,
                msg_font,
                pal.text_secondary,
                false,
            );
            let _ = msg_h;

            let close_w = button_width(ui, "Закрыть", ButtonKind::Quiet);
            let close_rect = Rect::from_min_size(pos2(left, button_y), vec2(close_w, 44.0));
            if text_button(ui, close_rect, "Закрыть", ButtonKind::Quiet, &pal) {
                actions.push(SetupAction::Close);
            }
            let retry_w = button_width(ui, "Повторить", ButtonKind::Primary);
            let retry_rect =
                Rect::from_min_size(pos2(right - retry_w, button_y), vec2(retry_w, 44.0));
            if text_button(ui, retry_rect, "Повторить", ButtonKind::Primary, &pal) {
                actions.push(SetupAction::StartInstall);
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
            stage: SetupStage::Choose,
            install_dir: PathBuf::from(r"C:\Users\Maxim\AppData\Local\Programs\RustLoad"),
            associate: true,
            launch: true,
            theme: ThemeMode::Dark,
            installed_theme: None,
            association_notice: None,
        }
    }

    fn harness(state: SetupState) -> Harness<'static, TestState> {
        Harness::<TestState>::builder()
            .with_size(egui::vec2(720.0, 520.0))
            .with_context_setup(|ctx| theme::install_fonts(ctx))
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
        h.get_by_label("Открывает .torrent и сразу начинает загрузку");
        h.get_by_label("Папка установки");
        h.get_by_label(r"C:\Users\Maxim\AppData\Local\Programs\RustLoad");
        h.get_by_label("Открывать .torrent в RustLoad");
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

        h.get_by_label("Открывать .torrent в RustLoad").click();
        h.run();
        assert!(!h.state().setup.associate);
        h.get_by_label("Открывать .torrent в RustLoad").click();
        h.run();
        assert!(h.state().setup.associate);

        h.get_by_label("Закрыть").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::Close]);
    }

    #[test]
    fn keyboard_toggles_checkbox_and_activates_button() {
        let mut h = harness(choose_state());
        h.run();
        h.get_by_label("Открывать .torrent в RustLoad").focus();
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
            (InstallStep::Association, "Настраиваем .torrent"),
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
    fn done_screen_launch_and_close() {
        let mut state = choose_state();
        state.stage = SetupStage::Done;
        let mut h = harness(state);
        h.run();
        h.get_by_label("RustLoad установлен");
        h.get_by_label(r"C:\Users\Maxim\AppData\Local\Programs\RustLoad");
        h.get_by_label("Запустить RustLoad");

        h.get_by_label("Закрыть").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::CloseAndLaunch]);

        h.get_by_label("Запустить RustLoad").click();
        h.run();
        assert!(!h.state().setup.launch);
        h.get_by_label("Закрыть").click();
        h.run();
        assert_eq!(take_actions(&mut h), vec![SetupAction::Close]);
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
    fn snapshots() {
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

        results.unwrap();
    }
}
