#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use eframe::egui;
use single_instance::SingleInstance;
use tracing_subscriber::EnvFilter;

use rustload::app::RustLoadApp;
use rustload::engine::{EngineCommand, EngineConfig, EngineHandle};
use rustload::ipc::{forward_with_retry, start_ipc_server};
use rustload::paths::Paths;
use rustload::store::{Config, load_config, save_config, system_theme};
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

fn torrent_paths_from_args<I: IntoIterator<Item = String>>(args: I) -> Vec<PathBuf> {
    args.into_iter()
        .filter(|arg| !arg.starts_with('-'))
        .filter(|arg| arg.to_ascii_lowercase().ends_with(".torrent"))
        .map(PathBuf::from)
        .collect()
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
            "RustLoad {}\nОткрывает .torrent и сразу начинает загрузку.\nИспользование: rustload [файл.torrent ...]",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    if raw_args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("RustLoad {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let initial_paths: Vec<PathBuf> = torrent_paths_from_args(raw_args)
        .into_iter()
        .map(|path| std::path::absolute(&path).unwrap_or(path))
        .collect();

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
        match forward_with_retry(&paths.data_dir, &initial_paths) {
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
    };
    let config_exists = paths.config_file().is_file();
    let config = load_config(&paths.data_dir, defaults);
    if !config_exists && let Err(err) = save_config(&paths.data_dir, &config) {
        tracing::warn!(error = %format!("{err:#}"), "failed to save default config");
    }

    let icon = egui::IconData {
        rgba: ICON_RGBA.to_vec(),
        width: ICON_SIZE,
        height: ICON_SIZE,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustLoad")
            .with_inner_size([1000.0, 680.0])
            .with_min_inner_size([760.0, 520.0])
            .with_decorations(false)
            .with_resizable(true)
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };

    let data_dir = paths.data_dir.clone();
    let ui_hidden = Arc::new(AtomicBool::new(false));
    let quit_requested = Arc::new(AtomicBool::new(false));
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
            if !initial_paths.is_empty() {
                handle.send(EngineCommand::AddPaths(initial_paths));
            }
            let tray = Tray::start(
                cc.egui_ctx.clone(),
                handle.clone(),
                ui_hidden.clone(),
                quit_requested.clone(),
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
                data_dir.clone(),
                config,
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
    fn collects_only_torrent_paths() {
        let args = vec![
            "--flag".to_owned(),
            r"C:\Downloads\A.TORRENT".to_owned(),
            "readme.txt".to_owned(),
            r"D:\b.torrent".to_owned(),
            "-x".to_owned(),
        ];
        let paths = torrent_paths_from_args(args);
        assert_eq!(
            paths,
            vec![
                PathBuf::from(r"C:\Downloads\A.TORRENT"),
                PathBuf::from(r"D:\b.torrent")
            ]
        );
        assert!(torrent_paths_from_args(Vec::<String>::new()).is_empty());
    }
}
