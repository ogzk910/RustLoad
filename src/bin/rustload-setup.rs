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
    default_install_dir, install_app,
};
use rustload::payload::{pack_files, read_embedded_payload};
use rustload::setup_ui::{SetupAction, SetupStage, SetupState, draw_setup};
use rustload::store::system_theme;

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
}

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
                };
                let layout = InstallLayout::system(&request.install_dir);
                let result = install_app(&payload, &request, &layout, &mut |fraction, step| {
                    let _ = progress_tx.send(InstallEvent::Progress { fraction, step });
                    ctx_progress.request_repaint();
                });
                let event = match result {
                    Ok(()) => InstallEvent::Done,
                    Err(err) => {
                        let text = format!("{err:#}");
                        let first = text
                            .lines()
                            .next()
                            .unwrap_or("Не удалось установить RustLoad")
                            .trim()
                            .to_owned();
                        InstallEvent::Failed(first)
                    }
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

    fn poll_events(&mut self) {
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
    }
}

impl eframe::App for SetupApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_events();
        let actions = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| draw_setup(ui, &mut self.state))
            .inner;
        let ctx = ui.ctx().clone();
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
                SetupAction::Close => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                SetupAction::CloseAndLaunch => {
                    let exe = self.state.install_dir.join("rustload.exe");
                    match Command::new(&exe).spawn() {
                        Ok(_) => {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(err) => {
                            self.state.stage =
                                SetupStage::Failed(format!("Не удалось запустить RustLoad: {err}"));
                        }
                    }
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
    let (payload, stage) = match read_embedded_payload(&exe) {
        Ok(bytes) => (Some(Arc::new(bytes)), SetupStage::Choose),
        Err(_) => (None, SetupStage::Failed(PAYLOAD_ERROR.to_owned())),
    };
    let has_payload = payload.is_some();
    let initial = SetupState {
        stage,
        install_dir: default_install_dir(),
        associate: has_payload,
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
            .with_maximize_button(false)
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
