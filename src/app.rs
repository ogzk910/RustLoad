use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::app_ui::{SUPPORT_URL, SettingsDraft, UiAction, UiState, UpdateView, draw_app};
use crate::changelog::release_notes;
use crate::clipboard;
use crate::engine::{EngineCommand, EngineHandle};
use crate::i18n::{Language, pick};
use crate::ipc::IpcServer;
use crate::model::Banner;
use crate::paths::validate_writable_dir;
use crate::source::{TorrentSource, parse_source};
use crate::startup::apply_autostart;
use crate::store::{
    BehaviorSettings, Config, NetworkSettings, SecuritySettings, SpeedSettings, ThemeChoice,
    WindowPlacement, save_config,
};
use crate::taskbar::TaskbarProgress;
use crate::theme::{self, ThemeMode};
use crate::tray::{Tray, open_path, open_url};
use crate::update::{self, UpdateInfo};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDecision {
    Cancel,
    HideToTray,
    Close,
}

/// Closing while a download is active keeps the engine alive in the tray.
pub fn close_decision(quit_requested: bool, active: bool, tray_available: bool) -> CloseDecision {
    if quit_requested {
        CloseDecision::Close
    } else if active && tray_available {
        CloseDecision::HideToTray
    } else {
        CloseDecision::Close
    }
}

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

fn parse_limit(raw: &str) -> Result<u32, ()> {
    let text = raw.trim();
    if text.is_empty() || text == "0" {
        return Ok(0);
    }
    let value: u32 = text.parse().map_err(|_| ())?;
    if value > 10_000_000 {
        return Err(());
    }
    Ok(value)
}

fn parse_ratio(raw: &str) -> Result<Option<f64>, ()> {
    let text = raw.trim().replace(',', ".");
    if text.is_empty() || text == "0" {
        return Ok(None);
    }
    let value: f64 = text.parse().map_err(|_| ())?;
    if !value.is_finite() || value <= 0.0 || value > 100_000.0 {
        return Err(());
    }
    Ok(Some(value))
}

fn parse_queue_limit(raw: &str) -> Result<u32, ()> {
    let text = raw.trim();
    if text.is_empty() || text == "0" {
        return Ok(0);
    }
    let value: u32 = text.parse().map_err(|_| ())?;
    if value > 100 {
        return Err(());
    }
    Ok(value)
}

fn parse_port(raw: &str) -> Result<Option<u16>, ()> {
    let text = raw.trim();
    if text.is_empty() || text == "0" {
        return Ok(None);
    }
    let value: u16 = text.parse().map_err(|_| ())?;
    if value == 0 {
        return Err(());
    }
    Ok(Some(value))
}

fn parse_proxy(raw: &str) -> Result<Option<String>, ()> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let url = reqwest::Url::parse(text).map_err(|_| ())?;
    if url.scheme() != "socks5" || url.host_str().is_none() || url.port().is_none() {
        return Err(());
    }
    Ok(Some(text.to_owned()))
}

enum UpdateEvent {
    Checked(Result<Option<UpdateInfo>, String>),
    Progress { received: u64, total: u64 },
    Downloaded(Result<PathBuf, String>),
}

fn spawn_update_check(tx: Sender<UpdateEvent>, ctx: egui::Context) {
    let _ = std::thread::Builder::new()
        .name("rustload-update-check".to_owned())
        .spawn(move || {
            let result = update::check_for_update(env!("CARGO_PKG_VERSION"))
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(UpdateEvent::Checked(result));
            ctx.request_repaint();
        });
}

fn spawn_update_download(
    info: UpdateInfo,
    updates_dir: PathBuf,
    tx: Sender<UpdateEvent>,
    ctx: egui::Context,
) {
    let _ = std::thread::Builder::new()
        .name("rustload-update-download".to_owned())
        .spawn(move || {
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let last_sent = std::sync::Mutex::new(Instant::now() - Duration::from_secs(1));
            let progress = move |received: u64, total: u64| {
                let Ok(mut last) = last_sent.lock() else {
                    return;
                };
                if last.elapsed() >= Duration::from_millis(150) || (total > 0 && received >= total)
                {
                    *last = Instant::now();
                    let _ = progress_tx.send(UpdateEvent::Progress { received, total });
                    progress_ctx.request_repaint();
                }
            };
            let result = update::download_update(&info, &updates_dir, &progress)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(UpdateEvent::Downloaded(result));
            ctx.request_repaint();
        });
}

pub struct RustLoadApp {
    handle: EngineHandle,
    ipc_server: Option<IpcServer>,
    tray: Option<Tray>,
    ui_hidden: Arc<AtomicBool>,
    quit_requested: Arc<AtomicBool>,
    dark_theme: Arc<AtomicBool>,
    background_hidden: bool,
    ui: UiState,
    data_dir: PathBuf,
    config: Config,
    last_wake_seq: u64,
    last_dialog_dir: PathBuf,
    update_tx: Sender<UpdateEvent>,
    update_rx: Receiver<UpdateEvent>,
    updates_dir: PathBuf,
    update_info: Option<UpdateInfo>,
    downloading_version: Option<String>,
    taskbar: TaskbarProgress,
    pending_whats_new: Option<String>,
    startup_hide_countdown: u8,
    last_window_save: Instant,
}

impl RustLoadApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        handle: EngineHandle,
        ipc_server: Option<IpcServer>,
        tray: Option<Tray>,
        ui_hidden: Arc<AtomicBool>,
        quit_requested: Arc<AtomicBool>,
        dark_theme: Arc<AtomicBool>,
        data_dir: PathBuf,
        config: Config,
        first_run: bool,
        start_minimized: bool,
        whats_new: Option<String>,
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
        if start_minimized {
            ui_hidden.store(true, Ordering::Relaxed);
            handle.send(EngineCommand::SetUiHidden(true));
        }
        if config.behavior.start_with_windows
            && let Ok(exe) = std::env::current_exe()
            && let Err(err) = apply_autostart(true, &exe)
        {
            tracing::warn!(error = %format!("{err:#}"), "failed to refresh autostart entry");
        }
        let updates_dir = data_dir.join("updates");
        let _ = std::fs::create_dir_all(&updates_dir);
        update::cleanup_old_installers(&updates_dir);
        let (update_tx, update_rx) = channel();
        let check_updates = cfg!(windows) && config.behavior.auto_check_updates;
        if check_updates {
            spawn_update_check(update_tx.clone(), cc.egui_ctx.clone());
        }

        let mut ui = UiState::new(snapshot, theme);
        ui.lang = config.language;
        ui.language_chooser = first_run;
        ui.update = if check_updates {
            UpdateView::Checking
        } else {
            UpdateView::Idle
        };
        Self {
            handle,
            ipc_server,
            tray,
            ui_hidden,
            quit_requested,
            dark_theme,
            background_hidden: false,
            ui,
            data_dir,
            config,
            last_wake_seq,
            last_dialog_dir,
            update_tx,
            update_rx,
            updates_dir,
            update_info: None,
            downloading_version: None,
            taskbar: TaskbarProgress::new(),
            pending_whats_new: whats_new,
            // eframe always shows the window for its first painted frame, so
            // hide it right after that frame when starting minimized.
            startup_hide_countdown: if start_minimized { 2 } else { 0 },
            last_window_save: Instant::now() - Duration::from_secs(10),
        }
    }

    fn save_config_now(&mut self) {
        if let Err(err) = save_config(&self.data_dir, &self.config) {
            tracing::warn!(error = %format!("{err:#}"), "failed to save config");
        }
    }

    fn error_text(&self, kind: UpdateErrorKind) -> String {
        match (self.ui.lang, kind) {
            (Language::Russian, UpdateErrorKind::Check) => {
                "Не удалось проверить обновления. Проверьте подключение к интернету".to_owned()
            }
            (Language::English, UpdateErrorKind::Check) => {
                "Could not check for updates. Check your internet connection".to_owned()
            }
            (Language::Russian, UpdateErrorKind::Download) => {
                "Не удалось скачать обновление. Попробуйте ещё раз".to_owned()
            }
            (Language::English, UpdateErrorKind::Download) => {
                "Could not download the update. Try again".to_owned()
            }
            (Language::Russian, UpdateErrorKind::Launch) => {
                "Не удалось запустить установку обновления".to_owned()
            }
            (Language::English, UpdateErrorKind::Launch) => {
                "Could not start the update installer".to_owned()
            }
        }
    }

    fn maybe_show_whats_new(&mut self) {
        if self.ui.language_chooser {
            return;
        }
        let Some(version) = self.pending_whats_new.clone() else {
            return;
        };
        self.pending_whats_new = None;
        if self.config.whats_new_seen.as_deref() == Some(version.as_str()) {
            return;
        }
        if let Some(notes) = release_notes(&version, self.ui.lang) {
            self.config.whats_new_seen = Some(version);
            self.save_config_now();
            self.ui.whats_new = Some(notes);
        }
    }

    fn poll_update_events(&mut self, ctx: &egui::Context) {
        loop {
            match self.update_rx.try_recv() {
                Ok(UpdateEvent::Checked(Ok(Some(info)))) => {
                    self.ui.update = UpdateView::Available {
                        version: info.version.clone(),
                        size: info.size,
                    };
                    self.update_info = Some(info);
                }
                Ok(UpdateEvent::Checked(Ok(None))) => {
                    self.update_info = None;
                    self.ui.update = UpdateView::UpToDate;
                }
                Ok(UpdateEvent::Checked(Err(err))) => {
                    tracing::warn!(error = %err, "update check failed");
                    self.update_info = None;
                    self.ui.update = UpdateView::Failed {
                        message: self.error_text(UpdateErrorKind::Check),
                    };
                }
                Ok(UpdateEvent::Progress { received, total }) => {
                    if let Some(version) = &self.downloading_version {
                        self.ui.update = UpdateView::Downloading {
                            version: version.clone(),
                            received,
                            total,
                        };
                    }
                }
                Ok(UpdateEvent::Downloaded(Ok(path))) => {
                    let Some(info) = self.update_info.clone() else {
                        continue;
                    };
                    self.ui.update = UpdateView::Installing {
                        version: info.version.clone(),
                    };
                    self.downloading_version = None;
                    match self.launch_updater(&path, &info.version) {
                        Ok(()) => {
                            self.capture_window(ctx, true);
                            self.save_config_now();
                            self.quit_requested.store(true, Ordering::Relaxed);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "failed to launch updater");
                            self.ui.update = UpdateView::Failed {
                                message: self.error_text(UpdateErrorKind::Launch),
                            };
                        }
                    }
                }
                Ok(UpdateEvent::Downloaded(Err(err))) => {
                    tracing::warn!(error = %err, "update download failed");
                    self.downloading_version = None;
                    self.ui.update = UpdateView::Failed {
                        message: self.error_text(UpdateErrorKind::Download),
                    };
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn launch_updater(&self, setup_path: &Path, version: &str) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|err| format!("{err:#}"))?;
        Command::new(setup_path)
            .arg("--update")
            .arg(std::process::id().to_string())
            .arg(&exe)
            .arg(version)
            .spawn()
            .map_err(|err| format!("{err:#}"))?;
        Ok(())
    }

    fn start_update_check(&mut self, ctx: &egui::Context) {
        if matches!(
            self.ui.update,
            UpdateView::Checking | UpdateView::Downloading { .. } | UpdateView::Installing { .. }
        ) {
            return;
        }
        self.ui.update = UpdateView::Checking;
        spawn_update_check(self.update_tx.clone(), ctx.clone());
    }

    fn start_update_download(&mut self, ctx: &egui::Context) {
        let UpdateView::Available { version, .. } = &self.ui.update else {
            return;
        };
        let Some(info) = self.update_info.clone() else {
            return;
        };
        if info.version != *version {
            return;
        }
        self.downloading_version = Some(info.version.clone());
        self.ui.update = UpdateView::Downloading {
            version: info.version.clone(),
            received: 0,
            total: info.size,
        };
        spawn_update_download(
            info,
            self.updates_dir.clone(),
            self.update_tx.clone(),
            ctx.clone(),
        );
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context, snapshot: &crate::model::EngineSnapshot) {
        self.ui_hidden.store(true, Ordering::Relaxed);
        self.handle.send(EngineCommand::SetUiHidden(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        if let Some(tray) = &self.tray {
            let active = snapshot
                .torrents
                .iter()
                .filter(|t| t.status.is_active())
                .count();
            let lang = self.config.language;
            let title = pick(
                lang,
                "RustLoad свёрнут в трей",
                "RustLoad minimized to tray",
            );
            let body = match (lang, active) {
                (Language::Russian, 1) => {
                    "Загрузка продолжается в трее. Скорость не изменится".to_owned()
                }
                (Language::Russian, n) => {
                    format!("Загрузки продолжаются в трее: {n}. Скорость не изменится")
                }
                (Language::English, 1) => {
                    "The download keeps running in the tray. Speed stays the same".to_owned()
                }
                (Language::English, n) => {
                    format!("{n} downloads keep running in the tray. Speed stays the same")
                }
            };
            tray.notify(title, &body);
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

    fn paste_magnet(&mut self, ctx: &egui::Context) {
        let parsed = crate::clipboard::read_text().and_then(|text| parse_source(&text));
        match parsed {
            Some(TorrentSource::Magnet(uri)) => {
                self.ui.local_banner = None;
                self.handle.send(EngineCommand::AddMagnet(uri));
            }
            _ => {
                self.ui.local_banner = Some(Banner::error(pick(
                    self.ui.lang,
                    "В буфере нет magnet-ссылки",
                    "No magnet link in the clipboard",
                )));
            }
        }
        ctx.request_repaint();
    }

    fn set_default_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        match validate_writable_dir(&dir) {
            Ok(()) => {
                self.config.download_dir = dir.clone();
                self.last_dialog_dir = dir.clone();
                self.save_config_now();
                self.ui.local_banner = None;
                self.handle.send(EngineCommand::SetDownloadDir(dir));
            }
            Err(_) => {
                self.ui.local_banner = Some(Banner::error(pick(
                    self.config.language,
                    "Папка недоступна для записи. Выбрана прежняя папка",
                    "The folder is not writable. The previous folder is kept",
                )));
            }
        }
        ctx.request_repaint();
    }

    fn save_settings(&mut self, draft: SettingsDraft, ctx: &egui::Context) {
        let lang = self.ui.lang;
        let download_limit = match parse_limit(&draft.download_limit) {
            Ok(value) => value,
            Err(()) => {
                self.settings_error(pick(
                    lang,
                    "Проверьте числа: лимиты и ratio должны быть положительными",
                    "Check the numbers: limits and ratio must be positive",
                ));
                return;
            }
        };
        let upload_limit = match parse_limit(&draft.upload_limit) {
            Ok(value) => value,
            Err(()) => {
                self.settings_error(pick(
                    lang,
                    "Проверьте числа: лимиты и ratio должны быть положительными",
                    "Check the numbers: limits and ratio must be positive",
                ));
                return;
            }
        };
        let stop_ratio = match parse_ratio(&draft.stop_ratio) {
            Ok(value) => value,
            Err(()) => {
                self.settings_error(pick(
                    lang,
                    "Проверьте числа: лимиты и ratio должны быть положительными",
                    "Check the numbers: limits and ratio must be positive",
                ));
                return;
            }
        };
        let max_active_downloads = match parse_queue_limit(&draft.queue_limit) {
            Ok(value) => value,
            Err(()) => {
                self.settings_error(pick(
                    lang,
                    "Одновременных загрузок может быть от 0 до 100",
                    "Concurrent downloads must be between 0 and 100",
                ));
                return;
            }
        };
        let listen_port = match parse_port(&draft.listen_port) {
            Ok(value) => value,
            Err(()) => {
                self.settings_error(pick(
                    lang,
                    "Порт должен быть от 1 до 65535 или пустым",
                    "Port must be between 1 and 65535 or empty",
                ));
                return;
            }
        };
        let proxy_url = match parse_proxy(&draft.proxy_url) {
            Ok(value) => value,
            Err(()) => {
                self.settings_error(pick(
                    lang,
                    "Прокси должен быть вида socks5://хост:порт",
                    "Proxy must look like socks5://host:port",
                ));
                return;
            }
        };
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                tracing::warn!(error = %format!("{err:#}"), "current_exe failed");
                self.settings_error(pick(
                    lang,
                    "Не удалось изменить автозапуск",
                    "Could not change autostart settings",
                ));
                return;
            }
        };
        if let Err(err) = apply_autostart(draft.start_with_windows, &exe) {
            tracing::warn!(error = %format!("{err:#}"), "failed to update autostart");
            self.settings_error(pick(
                lang,
                "Не удалось изменить автозапуск",
                "Could not change autostart settings",
            ));
            return;
        }
        let speed = SpeedSettings {
            download_limit_kbps: download_limit,
            upload_limit_kbps: upload_limit,
            stop_seed_ratio: stop_ratio,
            pause_on_complete: draft.pause_on_complete,
            max_active_downloads,
        };
        let network = NetworkSettings {
            listen_port,
            proxy_url,
            upnp: draft.upnp,
        }
        .sanitized();
        self.config.language = draft.language;
        self.config.theme = choice_from_theme(draft.theme);
        self.config.speed = speed.clone();
        self.config.network = network;
        self.config.behavior = BehaviorSettings {
            start_with_windows: draft.start_with_windows,
            start_minimized: draft.start_minimized,
            auto_check_updates: draft.auto_check_updates,
        };
        self.config.security = SecuritySettings {
            check_after_complete: draft.check_after_complete,
        };
        if let Err(err) = save_config(&self.data_dir, &self.config) {
            tracing::warn!(error = %format!("{err:#}"), "failed to save config");
            self.settings_error(pick(
                lang,
                "Не удалось сохранить настройки",
                "Could not save the settings",
            ));
            return;
        }
        self.ui.settings = None;
        self.ui.lang = draft.language;
        self.ui.theme = draft.theme;
        self.ui.snapshot.lang = draft.language;
        self.dark_theme
            .store(draft.theme == ThemeMode::Dark, Ordering::Relaxed);
        self.handle.send(EngineCommand::UpdateSettings {
            speed,
            language: draft.language,
            security: self.config.security.clone(),
        });
        ctx.request_repaint();
    }

    fn settings_error(&mut self, message: &str) {
        if let Some(settings) = self.ui.settings.as_mut() {
            settings.error = Some(message.to_owned());
        }
    }

    fn choose_language(&mut self, lang: Language, ctx: &egui::Context) {
        self.config.language = lang;
        self.save_config_now();
        self.ui.lang = lang;
        self.ui.snapshot.lang = lang;
        self.ui.language_chooser = false;
        self.handle.send(EngineCommand::UpdateSettings {
            speed: self.config.speed.clone(),
            language: lang,
            security: self.config.security.clone(),
        });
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
            UiAction::PasteMagnet => self.paste_magnet(ctx),
            UiAction::CancelMagnet => self.handle.send(EngineCommand::CancelMagnet),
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
            UiAction::ChooseAddFolder => {
                let start = self
                    .ui
                    .snapshot
                    .pending_add
                    .as_ref()
                    .map(|pending| pending.folder.clone())
                    .filter(|dir| dir.is_dir())
                    .unwrap_or_else(|| self.last_dialog_dir.clone());
                if let Some(dir) = rfd::FileDialog::new().set_directory(start).pick_folder() {
                    self.handle.send(EngineCommand::SetPendingFolder(dir));
                }
            }
            UiAction::ConfirmAdd => self.handle.send(EngineCommand::ConfirmAdd),
            UiAction::CancelAdd => self.handle.send(EngineCommand::CancelAdd),
            UiAction::TogglePendingFile {
                torrent_index,
                file_index,
                selected,
            } => self.handle.send(EngineCommand::SetPendingFile {
                torrent_index,
                file_index,
                selected,
            }),
            UiAction::SetPendingAll(selected) => {
                self.handle.send(EngineCommand::SetPendingAll(selected));
            }
            UiAction::Pause(hash) => self.handle.send(EngineCommand::Pause(hash)),
            UiAction::Resume(hash) => self.handle.send(EngineCommand::Resume(hash)),
            UiAction::PauseAll => self.handle.send(EngineCommand::PauseAll),
            UiAction::ResumeAll => self.handle.send(EngineCommand::ResumeAll),
            UiAction::Retry(hash) => self.handle.send(EngineCommand::Retry(hash)),
            UiAction::OpenFolder(path) => {
                if path.is_dir() {
                    open_path(&path);
                }
            }
            UiAction::CopyText(text) => {
                if clipboard::write_text(&text) {
                    self.ui.local_banner = Some(Banner::info(pick(
                        self.ui.lang,
                        "Скопировано в буфер обмена",
                        "Copied to clipboard",
                    )));
                } else {
                    self.ui.local_banner = Some(Banner::error(pick(
                        self.ui.lang,
                        "Не удалось скопировать",
                        "Could not copy",
                    )));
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
            UiAction::RetryStartup => self.handle.send(EngineCommand::RetryStartup),
            UiAction::OpenSupport => open_url(SUPPORT_URL),
            UiAction::OpenSettings => {
                self.ui.settings = Some(SettingsDraft::from_config(&self.config));
            }
            UiAction::CloseSettings => {
                self.ui.settings = None;
            }
            UiAction::SaveSettings(draft) => self.save_settings(draft, ctx),
            UiAction::ChooseLanguage(lang) => self.choose_language(lang, ctx),
            UiAction::CheckUpdates => self.start_update_check(ctx),
            UiAction::StartUpdate => self.start_update_download(ctx),
            UiAction::OpenReleases => open_url(&update::releases_url()),
            UiAction::DismissWhatsNew => {
                self.ui.whats_new = None;
            }
        }
        ctx.request_repaint();
    }

    fn capture_window(&mut self, ctx: &egui::Context, force: bool) {
        if self.ui_hidden.load(Ordering::Relaxed) || self.background_hidden {
            return;
        }
        let (outer, minimized, maximized) = ctx.input(|i| {
            let viewport = i.viewport();
            (
                viewport.outer_rect,
                viewport.minimized.unwrap_or(false),
                viewport.maximized.unwrap_or(false),
            )
        });
        if minimized {
            return;
        }
        let Some(rect) = outer else {
            return;
        };
        let width = rect.width();
        let height = rect.height();
        if !(760.0..20_000.0).contains(&width) || !(520.0..20_000.0).contains(&height) {
            return;
        }
        let mut changed = false;
        if maximized {
            if !self.config.window.is_some_and(|w| w.maximized) {
                let mut placement = self.config.window.unwrap_or(WindowPlacement {
                    x: rect.left(),
                    y: rect.top(),
                    width,
                    height,
                    maximized: true,
                });
                placement.maximized = true;
                self.config.window = Some(placement);
                changed = true;
            }
        } else {
            let differs = self.config.window.is_none_or(|w| {
                w.maximized
                    || (w.x - rect.left()).abs() > 0.5
                    || (w.y - rect.top()).abs() > 0.5
                    || (w.width - width).abs() > 0.5
                    || (w.height - height).abs() > 0.5
            });
            if differs {
                self.config.window = Some(WindowPlacement {
                    x: rect.left(),
                    y: rect.top(),
                    width,
                    height,
                    maximized: false,
                });
                changed = true;
            }
        }
        if changed && (force || self.last_window_save.elapsed() >= Duration::from_secs(1)) {
            self.last_window_save = Instant::now();
            self.save_config_now();
        }
    }
}

enum UpdateErrorKind {
    Check,
    Download,
    Launch,
}

fn viewport_background(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        let viewport = i.viewport();
        viewport.minimized.unwrap_or(false) || viewport.occluded.unwrap_or(false)
    })
}

impl eframe::App for RustLoadApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_update_events(ctx);
        if self.startup_hide_countdown > 0 {
            self.startup_hide_countdown -= 1;
            if self.startup_hide_countdown == 0 {
                self.ui_hidden.store(true, Ordering::Relaxed);
                self.handle.send(EngineCommand::SetUiHidden(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                ctx.request_repaint();
            }
        }
        let background = viewport_background(ctx);
        if background != self.background_hidden {
            self.background_hidden = background;
            if background {
                self.ui_hidden.store(true, Ordering::Relaxed);
                self.handle.send(EngineCommand::SetUiHidden(true));
            } else {
                self.ui_hidden.store(false, Ordering::Relaxed);
                self.handle.send(EngineCommand::SetUiHidden(false));
                ctx.request_repaint();
            }
        }
        let progress = self.handle.observe(|snapshot| {
            let mut done = 0u64;
            let mut total = 0u64;
            let mut any = false;
            let mut any_active = false;
            let mut any_paused = false;
            for view in &snapshot.torrents {
                match view.status {
                    crate::model::TorrentStatus::Downloading
                    | crate::model::TorrentStatus::SearchingPeers
                    | crate::model::TorrentStatus::Connecting => {
                        any = true;
                        any_active = true;
                        done = done.saturating_add(view.progress_bytes);
                        total = total.saturating_add(view.total_bytes);
                    }
                    crate::model::TorrentStatus::Paused => {
                        any = true;
                        any_paused = true;
                        done = done.saturating_add(view.progress_bytes);
                        total = total.saturating_add(view.total_bytes);
                    }
                    _ => {}
                }
            }
            if any {
                (Some((done, total)), any_paused && !any_active)
            } else {
                (None, false)
            }
        });
        self.taskbar.update(progress.0, progress.1);
        self.capture_window(ctx, false);

        if ctx.input(|i| i.viewport().close_requested()) {
            self.capture_window(ctx, true);
            let snapshot = self.handle.snapshot();
            let decision = close_decision(
                self.quit_requested.load(Ordering::Relaxed),
                snapshot.is_active(),
                self.tray.is_some(),
            );
            if decision == CloseDecision::HideToTray {
                self.hide_to_tray(ctx, &snapshot);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.maybe_show_whats_new();
        let snapshot = self.handle.snapshot();
        self.ui.snapshot = snapshot;
        self.ui.lang = self.config.language;
        let background = viewport_background(&ctx)
            || self.background_hidden
            || self.ui_hidden.load(Ordering::Relaxed);
        self.ui.background = background;
        self.ui.record_speed_sample(
            self.ui.snapshot.total_speed_bps(),
            Instant::now(),
            background,
        );
        if self.ui.snapshot.wake_seq != self.last_wake_seq {
            self.last_wake_seq = self.ui.snapshot.wake_seq;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let actions = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| draw_app(ui, &mut self.ui))
            .inner;
        for action in actions {
            self.apply_action(action, &ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_config_now();
        self.ipc_server.take();
        self.tray.take();
        self.handle.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_to_tray_only_while_active_and_available() {
        assert_eq!(close_decision(false, true, true), CloseDecision::HideToTray);
        assert_eq!(close_decision(false, false, true), CloseDecision::Close);
        assert_eq!(close_decision(false, true, false), CloseDecision::Close);
        assert_eq!(close_decision(true, true, true), CloseDecision::Close);
    }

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

    #[test]
    fn parses_settings_numbers() {
        assert_eq!(parse_limit(""), Ok(0));
        assert_eq!(parse_limit(" 0 "), Ok(0));
        assert_eq!(parse_limit("2048"), Ok(2048));
        assert_eq!(parse_limit("-1"), Err(()));
        assert_eq!(parse_limit("abc"), Err(()));
        assert_eq!(parse_ratio(""), Ok(None));
        assert_eq!(parse_ratio("1,5"), Ok(Some(1.5)));
        assert_eq!(parse_ratio("2"), Ok(Some(2.0)));
        assert_eq!(parse_ratio("0"), Ok(None));
        assert_eq!(parse_ratio("-1"), Err(()));
        assert_eq!(parse_ratio("NaN"), Err(()));

        assert_eq!(parse_queue_limit(""), Ok(0));
        assert_eq!(parse_queue_limit(" 3 "), Ok(3));
        assert_eq!(parse_queue_limit("100"), Ok(100));
        assert_eq!(parse_queue_limit("101"), Err(()));
        assert_eq!(parse_queue_limit("abc"), Err(()));

        assert_eq!(parse_port(""), Ok(None));
        assert_eq!(parse_port("0"), Ok(None));
        assert_eq!(parse_port("51413"), Ok(Some(51413)));
        assert_eq!(parse_port("65536"), Err(()));
        assert_eq!(parse_port("abc"), Err(()));

        assert_eq!(parse_proxy(""), Ok(None));
        assert_eq!(
            parse_proxy(" socks5://user:pass@127.0.0.1:1080 "),
            Ok(Some("socks5://user:pass@127.0.0.1:1080".to_owned()))
        );
        assert_eq!(
            parse_proxy("socks5://proxy.local:1080"),
            Ok(Some("socks5://proxy.local:1080".to_owned()))
        );
        assert_eq!(parse_proxy("http://127.0.0.1:8080"), Err(()));
        assert_eq!(parse_proxy("socks5://127.0.0.1"), Err(()));
        assert_eq!(parse_proxy("not a url"), Err(()));
    }
}
