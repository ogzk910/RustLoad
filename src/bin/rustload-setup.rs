#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};

use anyhow::Result;
use eframe::egui;

use rustload::app::theme_from_choice;
use rustload::install::{
    InstallLayout, InstallRequest, InstallStep, association_user_choice_conflict,
    default_install_dir, detect_installed, install_app, run_uninstall_script, uninstall_survey_url,
};
use rustload::payload::{pack_files, read_embedded_payload};
use rustload::setup_ui::{SetupAction, SetupStage, SetupState, draw_setup};
use rustload::store::system_theme;
use rustload::tray::open_url;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("pack") {
        if args.len() != 4 {
            eprintln!("usage: rustload-setup pack <stub> <app> <out>");
            return ExitCode::FAILURE;
        }
        return match pack_files(
            Path::new(&args[1]),
            Path::new(&args[2]),
            Path::new(&args[3]),
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("pack failed: {err:#}");
                ExitCode::FAILURE
            }
        };
    }
    match run_gui() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("RustLoad setup: {err:#}");
            ExitCode::FAILURE
        }
    }
}

const PAYLOAD_ERROR: &str = "Повреждён установочный файл. Скачайте RustLoad-Setup.exe заново";

enum InstallEvent {
    Progress { fraction: f32, step: InstallStep },
    Done,
    Failed(String),
    Uninstalled,
    UninstallFailed(String),
}

fn first_line(text: &str, fallback: &str) -> String {
    text.lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

const ERROR_VIRUS_INFECTED: i32 = 225;

fn launch_error(err: &std::io::Error) -> String {
    if err.raw_os_error() == Some(ERROR_VIRUS_INFECTED) {
        "Антивирус заблокировал запуск RustLoad (ошибка 225). Разрешите rustload.exe в Защитнике Windows или добавьте папку установки в исключения и нажмите «Повторить»".to_owned()
    } else {
        format!("Не удалось запустить RustLoad: {err}")
    }
}

const LAUNCH_EXE_MISSING: &str = "Файл rustload.exe не найден после установки. Возможно, его удалил антивирус. Разрешите файл в Защитнике Windows и нажмите «Повторить»";

struct SetupApp {
    state: SetupState,
    payload: Option<Arc<Vec<u8>>>,
    events_rx: Option<Receiver<InstallEvent>>,
    worker: Option<JoinHandle<()>>,
}

impl SetupApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        state: SetupState,
        payload: Option<Arc<Vec<u8>>>,
    ) -> Self {
        rustload::theme::install_fonts(&cc.egui_ctx);
        Self {
            state,
            payload,
            events_rx: None,
            worker: None,
        }
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        let Some(payload) = self.payload.clone() else {
            self.state.stage = SetupStage::Failed(PAYLOAD_ERROR.to_owned());
            return;
        };
        self.state.stage = SetupStage::Installing {
            fraction: 0.0,
            step: InstallStep::Files,
        };
        let (tx, rx) = mpsc::channel();
        self.events_rx = Some(rx);
        let install_dir = self.state.install_dir.clone();
        let associate = self.state.associate;
        let desktop_shortcut = self.state.desktop_shortcut;
        let start_menu_shortcut = self.state.start_menu_shortcut;
        let ctx_progress = ctx.clone();
        let ctx_done = ctx.clone();
        let progress_tx = tx.clone();
        let handle = thread::Builder::new()
            .name("rustload-install".to_owned())
            .spawn(move || {
                let request = InstallRequest {
                    install_dir,
                    app_version: env!("CARGO_PKG_VERSION").to_owned(),
                    associate,
                    desktop_shortcut,
                    start_menu_shortcut,
                };
                let layout = InstallLayout::system(&request.install_dir);
                let result = install_app(&payload, &request, &layout, &mut |fraction, step| {
                    let _ = progress_tx.send(InstallEvent::Progress { fraction, step });
                    ctx_progress.request_repaint();
                });
                let event = match result {
                    Ok(()) => InstallEvent::Done,
                    Err(err) => InstallEvent::Failed(first_line(
                        &format!("{err:#}"),
                        "Не удалось установить RustLoad",
                    )),
                };
                let _ = tx.send(event);
                ctx_done.request_repaint();
            });
        match handle {
            Ok(handle) => self.worker = Some(handle),
            Err(err) => {
                self.state.stage =
                    SetupStage::Failed(format!("Не удалось запустить установку: {err}"));
            }
        }
    }

    fn start_uninstall(&mut self, ctx: &egui::Context) {
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.state.stage = SetupStage::Uninstalling;
        let (tx, rx) = mpsc::channel();
        self.events_rx = Some(rx);
        let install_dir = self.state.install_dir.clone();
        let ctx_done = ctx.clone();
        let handle = thread::Builder::new()
            .name("rustload-uninstall".to_owned())
            .spawn(move || {
                let event = match run_uninstall_script(&install_dir) {
                    Ok(()) => InstallEvent::Uninstalled,
                    Err(err) => InstallEvent::UninstallFailed(first_line(
                        &format!("{err:#}"),
                        "Не удалось удалить RustLoad. Закройте приложение и повторите",
                    )),
                };
                let _ = tx.send(event);
                ctx_done.request_repaint();
            });
        match handle {
            Ok(handle) => self.worker = Some(handle),
            Err(err) => {
                self.state.stage =
                    SetupStage::UninstallFailed(format!("Не удалось запустить удаление: {err}"));
            }
        }
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        if let Some(rx) = &self.events_rx {
            loop {
                match rx.try_recv() {
                    Ok(InstallEvent::Progress { fraction, step }) => {
                        self.state.stage = SetupStage::Installing { fraction, step };
                    }
                    Ok(InstallEvent::Done) => {
                        self.state.stage = SetupStage::Done;
                        if self.state.associate
                            && let Some(progid) = association_user_choice_conflict()
                        {
                            self.state.association_notice = Some(format!(
                                "Windows сохраняет другой обработчик .torrent ({progid}). Чтобы открывать торренты в RustLoad, выберите его в «Открыть с помощью» → «Выбрать другое приложение»."
                            ));
                        }
                        finished = true;
                    }
                    Ok(InstallEvent::Failed(message)) => {
                        self.state.stage = SetupStage::Failed(message);
                        finished = true;
                    }
                    Ok(InstallEvent::Uninstalled) => {
                        self.state.stage = SetupStage::Uninstalled;
                        if let Some(url) = uninstall_survey_url() {
                            open_url(url);
                        }
                        finished = true;
                    }
                    Ok(InstallEvent::UninstallFailed(message)) => {
                        self.state.stage = SetupStage::UninstallFailed(message);
                        finished = true;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        finished = true;
                        break;
                    }
                }
            }
        }
        if finished {
            self.events_rx = None;
        }
        if self.state.stage == SetupStage::Done && self.state.launch {
            let exe = self.state.install_dir.join("rustload.exe");
            if !exe.is_file() {
                self.state.launch = true;
                self.state.stage = SetupStage::Failed(LAUNCH_EXE_MISSING.to_owned());
            } else {
                self.state.launch = false;
                match Command::new(&exe).spawn() {
                    Ok(_) => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(err) => {
                        self.state.launch = true;
                        self.state.stage = SetupStage::Failed(launch_error(&err));
                    }
                }
            }
        }
    }
}

impl eframe::App for SetupApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_events(&ctx);
        let actions = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| draw_setup(ui, &mut self.state))
            .inner;
        for action in actions {
            match action {
                SetupAction::PickFolder => {
                    if let Some(dir) = rfd::FileDialog::new()
                        .set_directory(&self.state.install_dir)
                        .pick_folder()
                    {
                        self.state.install_dir = dir;
                    }
                }
                SetupAction::ToggleTheme => {
                    self.state.theme = self.state.theme.toggled();
                }
                SetupAction::StartInstall => {
                    self.start_install(&ctx);
                }
                SetupAction::StartUninstall => {
                    self.start_uninstall(&ctx);
                }
                SetupAction::Close => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_gui() -> Result<()> {
    let exe = std::env::current_exe()?;
    let payload = read_embedded_payload(&exe).ok().map(Arc::new);
    let has_payload = payload.is_some();
    let default_dir = default_install_dir();
    let default_layout = InstallLayout::system(&default_dir);
    let (stage, install_dir, installed_version) =
        if let Some(installed) = detect_installed(&default_layout) {
            (
                SetupStage::Installed,
                installed.install_dir,
                installed.version,
            )
        } else if has_payload {
            (SetupStage::Choose, default_dir, None)
        } else {
            (
                SetupStage::Failed(PAYLOAD_ERROR.to_owned()),
                default_dir,
                None,
            )
        };
    let initial = SetupState {
        stage,
        install_dir,
        installed_version,
        associate: has_payload,
        desktop_shortcut: has_payload,
        start_menu_shortcut: has_payload,
        launch: has_payload,
        theme: theme_from_choice(system_theme()),
        installed_theme: None,
        association_notice: None,
    };
    let icon = egui::IconData {
        rgba: include_bytes!("../../assets/icon-256.rgba").to_vec(),
        width: 256,
        height: 256,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Установка RustLoad")
            .with_inner_size([720.0, 520.0])
            .with_resizable(false)
            .with_decorations(false)
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };
    eframe::run_native(
        "Установка RustLoad",
        options,
        Box::new(move |cc| Ok(Box::new(SetupApp::new(cc, initial, payload)))),
    )
    .map_err(|err| anyhow::anyhow!("не удалось открыть окно установщика: {err}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_error_explains_antivirus_block() {
        let blocked = std::io::Error::from_raw_os_error(ERROR_VIRUS_INFECTED);
        let text = launch_error(&blocked);
        assert!(text.contains("Антивирус"), "{text}");
        assert!(text.contains("225"), "{text}");
        assert!(text.contains("Повторить"), "{text}");

        let other = std::io::Error::new(std::io::ErrorKind::NotFound, "нет файла");
        let text = launch_error(&other);
        assert!(text.contains("Не удалось запустить RustLoad"), "{text}");
        assert!(text.contains("нет файла"), "{text}");
    }
}
