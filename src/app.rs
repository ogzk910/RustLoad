use std::path::PathBuf;
use std::process::Command;

use eframe::egui;

use crate::app_ui::{UiAction, UiState, draw_app};
use crate::engine::{EngineCommand, EngineHandle};
use crate::ipc::IpcServer;
use crate::model::Banner;
use crate::paths::validate_writable_dir;
use crate::store::{Config, ThemeChoice, save_config};
use crate::theme::{self, ThemeMode};

pub fn theme_from_choice(choice: ThemeChoice) -> ThemeMode {
    match choice {
        ThemeChoice::Dark => ThemeMode::Dark,
        ThemeChoice::Light => ThemeMode::Light,
    }
}

pub fn choice_from_theme(mode: ThemeMode) -> ThemeChoice {
    match mode {
        ThemeMode::Dark => ThemeChoice::Dark,
        ThemeMode::Light => ThemeChoice::Light,
    }
}

pub struct RustLoadApp {
    handle: EngineHandle,
    ipc_server: Option<IpcServer>,
    ui: UiState,
    data_dir: PathBuf,
    config: Config,
    last_wake_seq: u64,
    last_dialog_dir: PathBuf,
}

impl RustLoadApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        handle: EngineHandle,
        ipc_server: Option<IpcServer>,
        data_dir: PathBuf,
        config: Config,
    ) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        let snapshot = handle.snapshot();
        let theme = theme_from_choice(config.theme);
        let last_wake_seq = snapshot.wake_seq;
        let last_dialog_dir = if config.download_dir.is_dir() {
            config.download_dir.clone()
        } else {
            data_dir.clone()
        };
        Self {
            handle,
            ipc_server,
            ui: UiState::new(snapshot, theme),
            data_dir,
            config,
            last_wake_seq,
            last_dialog_dir,
        }
    }

    pub fn ui_state(&self) -> &UiState {
        &self.ui
    }

    pub fn ui_state_mut(&mut self) -> &mut UiState {
        &mut self.ui
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    fn set_default_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        match validate_writable_dir(&dir) {
            Ok(()) => {
                self.config.download_dir = dir.clone();
                self.last_dialog_dir = dir.clone();
                if let Err(err) = save_config(&self.data_dir, &self.config) {
                    tracing::warn!(error = %err, "failed to save config");
                }
                self.ui.local_banner = None;
                self.handle.send(EngineCommand::SetDownloadDir(dir));
            }
            Err(_) => {
                self.ui.local_banner = Some(Banner::error(
                    "Папка недоступна для записи. Выбрана прежняя папка",
                ));
            }
        }
        ctx.request_repaint();
    }

    pub fn apply_action(&mut self, action: UiAction, ctx: &egui::Context) {
        match action {
            UiAction::OpenFileDialog => {
                let picked = rfd::FileDialog::new()
                    .add_filter("Torrent", &["torrent"])
                    .set_directory(&self.last_dialog_dir)
                    .pick_files();
                if let Some(paths) = picked
                    && !paths.is_empty()
                {
                    if let Some(parent) = paths[0].parent() {
                        self.last_dialog_dir = parent.to_path_buf();
                    }
                    self.handle.send(EngineCommand::AddPaths(paths));
                }
            }
            UiAction::OpenTorrentPaths(paths) => {
                if !paths.is_empty() {
                    self.handle.send(EngineCommand::AddPaths(paths));
                }
            }
            UiAction::ChooseFolder => {
                let start = if self.ui.snapshot.download_dir.is_dir() {
                    self.ui.snapshot.download_dir.clone()
                } else {
                    self.last_dialog_dir.clone()
                };
                if let Some(dir) = rfd::FileDialog::new().set_directory(start).pick_folder() {
                    self.set_default_folder(dir, ctx);
                }
            }
            UiAction::ChooseFolderForFatal => {
                let start = if self.config.download_dir.is_dir() {
                    self.config.download_dir.clone()
                } else {
                    self.last_dialog_dir.clone()
                };
                if let Some(dir) = rfd::FileDialog::new().set_directory(start).pick_folder() {
                    self.set_default_folder(dir, ctx);
                }
            }
            UiAction::Pause(hash) => self.handle.send(EngineCommand::Pause(hash)),
            UiAction::Resume(hash) => self.handle.send(EngineCommand::Resume(hash)),
            UiAction::Retry(hash) => self.handle.send(EngineCommand::Retry(hash)),
            UiAction::OpenFolder(path) => {
                if path.is_dir() {
                    if let Err(err) = Command::new("explorer.exe").arg(&path).spawn() {
                        tracing::warn!(error = %err, "failed to open explorer");
                    }
                }
            }
            UiAction::ConfirmRemove {
                info_hash,
                delete_files,
            } => {
                self.handle.send(EngineCommand::Remove {
                    info_hash,
                    delete_files,
                });
            }
            UiAction::CloseModal => {}
            UiAction::DismissBanner => {
                self.ui.local_banner = None;
                if self.ui.snapshot.banner.is_some() {
                    self.handle.send(EngineCommand::DismissBanner);
                }
            }
            UiAction::ToggleTheme => {
                self.ui.theme = self.ui.theme.toggled();
                self.config.theme = choice_from_theme(self.ui.theme);
                if let Err(err) = save_config(&self.data_dir, &self.config) {
                    tracing::warn!(error = %err, "failed to save config");
                }
            }
            UiAction::RetryStartup => self.handle.send(EngineCommand::RetryStartup),
        }
        ctx.request_repaint();
    }
}

impl eframe::App for RustLoadApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.ui.snapshot = self.handle.snapshot();
        if self.ui.snapshot.wake_seq != self.last_wake_seq {
            self.last_wake_seq = self.ui.snapshot.wake_seq;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let actions = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| draw_app(ui, &mut self.ui))
            .inner;
        let ctx = ui.ctx().clone();
        for action in actions {
            self.apply_action(action, &ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.ipc_server.take();
        self.handle.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_choice_roundtrip() {
        assert_eq!(
            theme_from_choice(choice_from_theme(ThemeMode::Dark)),
            ThemeMode::Dark
        );
        assert_eq!(
            theme_from_choice(choice_from_theme(ThemeMode::Light)),
            ThemeMode::Light
        );
        assert_eq!(choice_from_theme(ThemeMode::Dark), ThemeChoice::Dark);
        assert_eq!(ThemeMode::Dark.toggled(), ThemeMode::Light);
    }
}
