#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use eframe::egui;
use single_instance::SingleInstance;
use tracing_subscriber::EnvFilter;

use rustload::app::RustLoadApp;
use rustload::engine::{EngineCommand, EngineConfig, EngineHandle};
use rustload::i18n::system_language;
use rustload::ipc::{forward_items_with_retry, start_ipc_server};
use rustload::paths::Paths;
use rustload::source::{TorrentSource, parse_source};
use rustload::store::{
    BehaviorSettings, Config, NetworkSettings, SecuritySettings, SpeedSettings, load_config,
    system_theme,
};
use rustload::tray::Tray;
use rustload::tuning::{TuningProfile, probe_hardware};

const SINGLE_INSTANCE_ID: &str = "RustLoad.SingleInstance";
const ICON_RGBA: &[u8] = include_bytes!("../../assets/icon-256.rgba");
const ICON_SIZE: u32 = 256;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %format!("{err:#}"), "RustLoad failed");
            eprintln!("RustLoad: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn torrent_sources_from_args<I: IntoIterator<Item = String>>(args: I) -> Vec<TorrentSource> {
    args.into_iter()
        .filter(|arg| !arg.starts_with('-'))
        .filter_map(|arg| parse_source(&arg))
        .map(|source| match source {
            TorrentSource::File(path) => {
                TorrentSource::File(std::path::absolute(&path).unwrap_or(path))
            }
            TorrentSource::Magnet(uri) => TorrentSource::Magnet(uri),
        })
        .collect()
}

fn whats_new_from_args(args: &[String]) -> Option<String> {
    let pos = args.iter().position(|arg| arg == "--whats-new")?;
    args.get(pos + 1)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn init_logging(data_dir: &Path) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let log_path = data_dir.join("rustload.log");
    if let Ok(meta) = std::fs::metadata(&log_path)
        && meta.len() > 5 * 1024 * 1024
    {
        let rotated = data_dir.join("rustload.log.1");
        let _ = std::fs::remove_file(&rotated);
        let _ = std::fs::rename(&log_path, &rotated);
    }
    let appender = tracing_appender::rolling::never(data_dir, "rustload.log");
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,librqbit=warn"));
    let _ = tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_env_filter(filter)
        .try_init();
    Some(guard)
}

fn run() -> Result<()> {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "RustLoad {}\nОткрывает .torrent и magnet-ссылки и сразу начинает загрузку.\nИспользование: rustload [файл.torrent | magnet:...] ...",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    if raw_args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("RustLoad {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let whats_new = whats_new_from_args(&raw_args);
    let initial_sources = torrent_sources_from_args(raw_args.iter().cloned());

    // ponytail: data dir is validated inside the engine so a broken folder
    // still opens the window with the full-screen error and "Повторить".
    let (paths, paths_error) = match Paths::system() {
        Ok(paths) => (paths, None),
        Err(err) => {
            let fallback = std::env::temp_dir().join("RustLoad");
            (
                Paths::custom(fallback.clone(), fallback.join("Downloads")),
                Some(format!("{err:#}")),
            )
        }
    };
    let _ = std::fs::create_dir_all(&paths.data_dir);
    let _log_guard = if paths.data_dir.is_dir() {
        init_logging(&paths.data_dir)
    } else {
        None
    };
    if let Some(err) = &paths_error {
        tracing::error!(error = %err, "failed to resolve system paths, using temp fallback");
    }

    let instance = SingleInstance::new(SINGLE_INSTANCE_ID).ok();
    let is_primary = instance.as_ref().map(|i| i.is_single()).unwrap_or(true);
    if !is_primary {
        let items: Vec<String> = initial_sources
            .iter()
            .map(TorrentSource::as_input_string)
            .collect();
        match forward_items_with_retry(&paths.data_dir, &items) {
            Ok(true) => tracing::info!("forwarded launch to running instance"),
            Ok(false) => tracing::warn!("no running instance accepted forwarded launch"),
            Err(err) => tracing::warn!(error = %format!("{err:#}"), "IPC forward failed"),
        }
        return Ok(());
    }

    let hardware = probe_hardware();
    let tuning = TuningProfile::from_hardware(&hardware);
    tracing::info!(
        logical_cpus = hardware.logical_cpus,
        total_ram_mb = hardware.total_ram_mb,
        runtime_workers = tuning.runtime_workers,
        blocking_threads = tuning.blocking_threads,
        peer_limit = tuning.peer_limit,
        concurrent_init = tuning.concurrent_init,
        "auto tuning profile"
    );

    let defaults = Config {
        download_dir: paths.default_download_dir.clone(),
        theme: system_theme(),
        language: system_language(),
        speed: SpeedSettings::default(),
        behavior: BehaviorSettings::default(),
        network: NetworkSettings::default(),
        security: SecuritySettings::default(),
        window: None,
        whats_new_seen: None,
    };
    let config_exists = paths.config_file().is_file();
    let config = load_config(&paths.data_dir, defaults);
    let first_run = !config_exists;
    let start_minimized = cfg!(windows)
        && (config.behavior.start_minimized || raw_args.iter().any(|arg| arg == "--minimized"));

    let icon = egui::IconData {
        rgba: ICON_RGBA.to_vec(),
        width: ICON_SIZE,
        height: ICON_SIZE,
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RustLoad")
        .with_inner_size([1000.0, 680.0])
        .with_min_inner_size([760.0, 520.0])
        .with_decorations(false)
        .with_resizable(true)
        .with_icon(Arc::new(icon));
    if let Some(window) = config.window {
        if (760.0..=20_000.0).contains(&window.width) && (520.0..=20_000.0).contains(&window.height)
        {
            viewport = viewport
                .with_inner_size([window.width, window.height])
                .with_position(egui::pos2(window.x, window.y));
        }
        if window.maximized {
            viewport = viewport.with_maximized(true);
        }
    }
    if start_minimized {
        viewport = viewport.with_visible(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let data_dir = paths.data_dir.clone();
    let ui_hidden = Arc::new(AtomicBool::new(start_minimized));
    let quit_requested = Arc::new(AtomicBool::new(false));
    let dark_theme = Arc::new(AtomicBool::new(matches!(
        config.theme,
        rustload::store::ThemeChoice::Dark
    )));
    let result = eframe::run_native(
        "RustLoad",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let on_update_hidden = ui_hidden.clone();
            let on_update: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                if !on_update_hidden.load(Ordering::Relaxed) {
                    ctx.request_repaint();
                }
            });
            let download_dir = config.download_dir.clone();
            let handle = EngineHandle::spawn(
                EngineConfig {
                    data_dir: data_dir.clone(),
                    download_dir,
                    tuning,
                    speed: config.speed.clone(),
                    network: config.network.clone(),
                    security: config.security.clone(),
                    language: config.language,
                },
                on_update,
            );
            let ipc_server = match start_ipc_server(&data_dir, handle.sender()) {
                Ok(server) => Some(server),
                Err(err) => {
                    tracing::error!(error = %format!("{err:#}"), "failed to start IPC server");
                    None
                }
            };
            let mut files = Vec::new();
            for source in initial_sources {
                match source {
                    TorrentSource::File(path) => files.push(path),
                    TorrentSource::Magnet(uri) => {
                        handle.send(EngineCommand::AddMagnet(uri));
                    }
                }
            }
            if !files.is_empty() {
                handle.send(EngineCommand::AddPaths(files));
            }
            let tray = Tray::start(
                cc.egui_ctx.clone(),
                handle.clone(),
                ui_hidden.clone(),
                quit_requested.clone(),
                dark_theme.clone(),
            );
            if tray.is_none() {
                tracing::warn!("tray icon unavailable; close will exit normally");
            }
            Ok(Box::new(RustLoadApp::new(
                cc,
                handle,
                ipc_server,
                tray,
                ui_hidden,
                quit_requested,
                dark_theme,
                data_dir.clone(),
                config,
                first_run,
                start_minimized,
                whats_new,
            )))
        }),
    );

    drop(instance);
    if let Err(err) = result {
        anyhow::bail!("не удалось запустить окно: {err}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_torrent_paths_and_magnets() {
        use rustload::source::parse_source;
        let args = vec![
            "--flag".to_owned(),
            r"C:\Downloads\A.TORRENT".to_owned(),
            "readme.txt".to_owned(),
            "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862".to_owned(),
            r"D:\b.torrent".to_owned(),
            "-x".to_owned(),
        ];
        let sources = torrent_sources_from_args(args);
        assert_eq!(sources.len(), 3);
        assert!(matches!(&sources[0], TorrentSource::File(p) if p.ends_with("A.TORRENT")));
        assert!(matches!(&sources[1], TorrentSource::Magnet(uri) if uri.starts_with("magnet:")));
        assert!(matches!(&sources[2], TorrentSource::File(p) if p.ends_with("b.torrent")));
        assert!(parse_source("readme.txt").is_none());
        assert!(torrent_sources_from_args(Vec::<String>::new()).is_empty());
    }

    #[test]
    fn reads_whats_new_version_argument() {
        let args = vec![
            "--whats-new".to_owned(),
            "0.2.0".to_owned(),
            "file.torrent".to_owned(),
        ];
        assert_eq!(whats_new_from_args(&args).as_deref(), Some("0.2.0"));
        assert_eq!(whats_new_from_args(&["--whats-new".to_owned()]), None);
        assert_eq!(whats_new_from_args(&[]), None);
    }
}
