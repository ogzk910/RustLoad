use std::collections::HashMap;
use std::fs;
use std::net::{Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bytes::Bytes;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::DhtPersistenceConfig;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ConnectionOptions, DhtSessionConfig,
    ListenerMode, ListenerOptions, ManagedTorrent, PeerConnectionOptions, Session, SessionOptions,
    SessionPersistenceConfig, TorrentStatsState, torrent_from_bytes,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{info, warn};

use crate::format::{sanitize_folder_name, unique_folder_path};
use crate::i18n::{Language, pick};
#[cfg(windows)]
use crate::model::CheckState;
use crate::model::{
    Banner, EngineSnapshot, FatalError, FileDigest, HashCheck, LoadState, PendingAddView,
    PendingFileView, RawStats, SafetyView, TorrentStatus, TorrentView, derive_status,
};
use crate::paths::{check_download_dir_ready, validate_writable_dir};
use crate::source::{magnet_display_label, parse_magnet_info_hash};
use crate::store::{
    NetworkSettings, PersistedState, SecuritySettings, SpeedSettings, TorrentRecord, cache_torrent,
    load_state, read_cached_torrent, remove_cached_torrent, save_state,
};
use crate::tuning::TuningProfile;

pub type EngineCommandSender = UnboundedSender<EngineCommand>;
type ManagedHandle = Arc<ManagedTorrent>;

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub data_dir: PathBuf,
    pub download_dir: PathBuf,
    pub tuning: TuningProfile,
    pub speed: SpeedSettings,
    pub network: NetworkSettings,
    pub security: SecuritySettings,
    pub language: Language,
}

#[derive(Debug)]
pub enum EngineCommand {
    AddPaths(Vec<PathBuf>),
    AddMagnet(String),
    CancelMagnet,
    ConfirmAdd,
    CancelAdd,
    SetPendingFolder(PathBuf),
    SetPendingFile {
        torrent_index: usize,
        file_index: usize,
        selected: bool,
    },
    SetPendingAll(bool),
    Pause(String),
    Resume(String),
    PauseAll,
    ResumeAll,
    Retry(String),
    Remove {
        info_hash: String,
        delete_files: bool,
    },
    SetDownloadDir(PathBuf),
    UpdateSettings {
        speed: SpeedSettings,
        language: Language,
        security: SecuritySettings,
    },
    SetUiHidden(bool),
    RetryStartup,
    DismissBanner,
    Wake,
    Shutdown,
}

#[derive(Clone)]
pub struct EngineHandle {
    commands: EngineCommandSender,
    snapshot: Arc<Mutex<EngineSnapshot>>,
    join: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
}

impl EngineHandle {
    pub fn spawn(cfg: EngineConfig, on_update: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = unbounded_channel();
        let initial = EngineSnapshot {
            load: LoadState::Restoring,
            torrents: Vec::new(),
            pending_add: None,
            pending_magnet: None,
            banner: None,
            fatal: None,
            download_dir: cfg.download_dir.clone(),
            tuning_line: cfg.tuning.footer_line(cfg.language),
            wake_seq: 0,
            lang: cfg.language,
        };
        let snapshot = Arc::new(Mutex::new(initial));
        let snapshot_for_thread = snapshot.clone();
        let join = std::thread::Builder::new()
            .name("rustload-engine".to_owned())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(cfg.tuning.runtime_workers)
                    .max_blocking_threads(cfg.tuning.blocking_threads)
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => {
                        runtime.block_on(run_engine(cfg, rx, snapshot_for_thread, on_update));
                        // Do not wait on still-running hash/Defender blocking tasks.
                        runtime.shutdown_timeout(Duration::from_millis(100));
                    }
                    Err(err) => {
                        {
                            let mut snap = snapshot_for_thread.lock().unwrap();
                            snap.load = LoadState::Ready;
                            snap.fatal = Some(FatalError {
                                title: pick(
                                    cfg.language,
                                    "Не удалось запустить загрузчик",
                                    "Could not start the engine",
                                )
                                .to_owned(),
                                message: short_error(&err.into()),
                                can_change_folder: false,
                            });
                        }
                        on_update();
                    }
                }
            })
            .expect("spawn engine thread");
        Self {
            commands: tx,
            snapshot,
            join: Arc::new(Mutex::new(Some(join))),
        }
    }

    pub fn sender(&self) -> EngineCommandSender {
        self.commands.clone()
    }

    pub fn snapshot(&self) -> EngineSnapshot {
        self.snapshot.lock().unwrap().clone()
    }

    /// Reads the latest snapshot without cloning the torrent list.
    pub fn observe<R>(&self, f: impl FnOnce(&EngineSnapshot) -> R) -> R {
        let snapshot = self.snapshot.lock().unwrap();
        f(&snapshot)
    }

    pub fn send(&self, command: EngineCommand) {
        let _ = self.commands.send(command);
    }

    pub fn shutdown(&self) {
        let _ = self.commands.send(EngineCommand::Shutdown);
        let join = self.join.lock().unwrap().take();
        if let Some(join) = join {
            let _ = join.join();
        }
    }
}

fn path_start(text: &str, i: usize) -> bool {
    let bytes = text.as_bytes();
    let boundary = text[..i]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '"' | '\'' | '<' | '«' | '='));
    if !boundary {
        return false;
    }
    if i + 2 < bytes.len()
        && bytes[i].is_ascii_alphabetic()
        && bytes[i + 1] == b':'
        && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
    {
        return true;
    }
    text[i..].starts_with(r"\\")
}

fn strip_internal_paths(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if path_start(text, i) {
            if i > 0 && bytes[i - 1] == b'"' {
                if let Some(end) = text[i..].find('"') {
                    i += end;
                    continue;
                }
                break;
            }
            if let Some(rel) = text[i..].find(": ") {
                i += rel;
                continue;
            }
            break;
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    let cleaned = out.replace("\"\"", "");
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.trim_end_matches([',', ';', ':']).trim().to_owned()
}

fn short_error(err: &anyhow::Error) -> String {
    let text = format!("{err:#}");
    let first = text.lines().next().unwrap_or("неизвестная ошибка").trim();
    let cleaned = strip_internal_paths(&first.replace(['\r', '\n'], " "));
    if cleaned.chars().count() > 160 {
        let mut cut: String = cleaned.chars().take(160).collect();
        cut.push('…');
        cut
    } else if cleaned.is_empty() {
        "неизвестная ошибка".to_owned()
    } else {
        cleaned
    }
}

fn ensure_dir_writable(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)
        .with_context(|| format!("не удалось создать папку {}", dir.display()))?;
    validate_writable_dir(dir)
}

fn quote_name(lang: Language, name: &str) -> String {
    match lang {
        Language::Russian => format!("«{name}»"),
        Language::English => format!("\"{name}\""),
    }
}

fn format_destination_error(lang: Language, err: &anyhow::Error) -> String {
    format!(
        "{}: {}",
        pick(
            lang,
            "Папка недоступна для записи",
            "Folder is not writable"
        ),
        short_error(err)
    )
}

fn start_download_error(lang: Language, err: &anyhow::Error) -> String {
    format!(
        "{}: {}",
        pick(
            lang,
            "Не удалось начать загрузку",
            "Could not start the download"
        ),
        short_error(err)
    )
}

fn owned_folder_for_delete(
    record: &TorrentRecord,
    lang: Language,
) -> std::result::Result<PathBuf, &'static str> {
    let Some(root) = &record.download_root else {
        return Err(pick(
            lang,
            "папка торрента не подтверждена",
            "the torrent folder is not confirmed",
        ));
    };
    let folder = &record.output_folder;
    if !root.is_absolute() || !folder.is_absolute() {
        return Err(pick(
            lang,
            "путь папки торрента некорректен",
            "the torrent folder path is invalid",
        ));
    }
    if folder
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || root
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(pick(
            lang,
            "путь папки торрента некорректен",
            "the torrent folder path is invalid",
        ));
    }
    let abs_root = std::path::absolute(root).map_err(|_| {
        pick(
            lang,
            "путь папки загрузок некорректен",
            "the download folder path is invalid",
        )
    })?;
    let abs_folder = std::path::absolute(folder).map_err(|_| {
        pick(
            lang,
            "путь папки торрента некорректен",
            "the torrent folder path is invalid",
        )
    })?;
    if abs_folder.parent() != Some(abs_root.as_path()) {
        return Err(pick(
            lang,
            "папка торрента вне папки загрузок",
            "the torrent folder is outside the download folder",
        ));
    }
    let Some(name) = abs_folder.file_name().and_then(|n| n.to_str()) else {
        return Err(pick(
            lang,
            "путь папки торрента некорректен",
            "the torrent folder path is invalid",
        ));
    };
    let base = sanitize_folder_name(&record.name);
    let exact = name == base;
    let numbered = name
        .strip_prefix(&format!("{base} ("))
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()));
    if !exact && !numbered {
        return Err(pick(
            lang,
            "имя папки не совпадает с торрентом",
            "the folder name does not match the torrent",
        ));
    }
    if abs_folder.exists()
        && abs_folder
            .symlink_metadata()
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
    {
        return Err(pick(
            lang,
            "папка торрента является ссылкой",
            "the torrent folder is a link",
        ));
    }
    Ok(abs_folder)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueAction {
    None,
    Pause,
    Resume,
}

#[derive(Clone, Copy, Debug)]
struct QueueCandidate {
    is_candidate: bool,
    active: bool,
    order: u64,
}

/// Chooses which unfinished downloads should run under `limit` (0 = unlimited).
/// Active downloads keep their slots, oldest first; freed slots go to waiting
/// downloads in FIFO order so a newly added torrent never preempts an active one.
fn plan_queue(limit: u32, rows: &[QueueCandidate]) -> Vec<QueueAction> {
    let limit = if limit == 0 {
        usize::MAX
    } else {
        limit as usize
    };
    let mut active: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.is_candidate && row.active)
        .map(|(idx, _)| idx)
        .collect();
    active.sort_by_key(|&idx| rows[idx].order);

    let mut allowed = vec![false; rows.len()];
    let used = active.len().min(limit);
    for &idx in active.iter().take(limit) {
        allowed[idx] = true;
    }

    let mut waiting: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.is_candidate && !row.active)
        .map(|(idx, _)| idx)
        .collect();
    waiting.sort_by_key(|&idx| rows[idx].order);
    for &idx in waiting.iter().take(limit.saturating_sub(used)) {
        allowed[idx] = true;
    }

    rows.iter()
        .enumerate()
        .map(|(idx, row)| {
            if !row.is_candidate {
                QueueAction::None
            } else if allowed[idx] {
                if row.active {
                    QueueAction::None
                } else {
                    QueueAction::Resume
                }
            } else if row.active {
                QueueAction::Pause
            } else {
                QueueAction::None
            }
        })
        .collect()
}

struct Row {
    record: TorrentRecord,
    handle: Option<ManagedHandle>,
    saved_total_bytes: u64,
    restore_error: Option<String>,
    folder_exists: bool,
    folder_checked_at: Instant,
    auto_paused: bool,
    queued: bool,
    queue_order: u64,
    safety: SafetyView,
    checks_started: bool,
    safety_token: u64,
}

struct SafetyOutcome {
    info_hash: String,
    token: u64,
    result: SafetyResult,
}

enum SafetyResult {
    #[cfg(windows)]
    Scan(CheckState),
    Hashes(HashCheck),
}

struct PendingFile {
    index: usize,
    name: String,
    length: u64,
    selected: bool,
}

struct PendingTorrent {
    label: String,
    name: String,
    info_hash: String,
    bytes: Vec<u8>,
    files: Vec<PendingFile>,
}

struct PendingAdd {
    items: Vec<PendingTorrent>,
    folder: PathBuf,
    error: Option<String>,
}

struct PendingMagnet {
    label: String,
    info_hash: String,
    task: Option<tokio::task::JoinHandle<()>>,
}

enum MagnetFailure {
    Timeout,
    Failed(String),
}

struct MagnetOutcome {
    info_hash: String,
    result: Result<PendingTorrent, MagnetFailure>,
}

impl PendingAdd {
    fn view(&self) -> PendingAddView {
        let mut total_bytes = 0u64;
        let mut all_total_bytes = 0u64;
        let mut files = Vec::new();
        for (torrent_index, item) in self.items.iter().enumerate() {
            for file in &item.files {
                all_total_bytes = all_total_bytes.saturating_add(file.length);
                if file.selected {
                    total_bytes = total_bytes.saturating_add(file.length);
                }
                files.push(PendingFileView {
                    torrent_index,
                    file_index: file.index,
                    name: file.name.clone(),
                    length: file.length,
                    selected: file.selected,
                });
            }
        }
        PendingAddView {
            names: self.items.iter().map(|item| item.name.clone()).collect(),
            total_bytes,
            all_total_bytes,
            folder: self.folder.clone(),
            error: self.error.clone(),
            files,
        }
    }
}

struct Engine {
    data_dir: PathBuf,
    download_dir: PathBuf,
    tuning: TuningProfile,
    speed: SpeedSettings,
    network: NetworkSettings,
    security: SecuritySettings,
    language: Language,
    session: Option<Arc<Session>>,
    rows: Vec<Row>,
    pending_add: Option<PendingAdd>,
    pending_magnet: Option<PendingMagnet>,
    magnet_tx: UnboundedSender<MagnetOutcome>,
    safety_tx: UnboundedSender<SafetyOutcome>,
    banner: Option<Banner>,
    fatal: Option<FatalError>,
    load: LoadState,
    wake_seq: u64,
    ui_hidden: bool,
    wants_session: bool,
    next_queue_order: u64,
    next_safety_token: u64,
    snapshot: Arc<Mutex<EngineSnapshot>>,
    on_update: Arc<dyn Fn() + Send + Sync>,
}

fn tick_delay(has_session: bool, active: bool, ui_hidden: bool) -> Duration {
    if !has_session || !active {
        // No periodic wakeups while idle: every command publishes immediately.
        Duration::from_secs(60)
    } else if ui_hidden {
        // Minimized, covered or in tray: coarse 1 Hz updates.
        Duration::from_millis(1000)
    } else {
        // Visible: 4 Hz feeds the smooth speed curve.
        Duration::from_millis(250)
    }
}

async fn run_engine(
    cfg: EngineConfig,
    mut rx: UnboundedReceiver<EngineCommand>,
    snapshot: Arc<Mutex<EngineSnapshot>>,
    on_update: Arc<dyn Fn() + Send + Sync>,
) {
    let (magnet_tx, mut magnet_rx) = unbounded_channel::<MagnetOutcome>();
    let (safety_tx, mut safety_rx) = unbounded_channel::<SafetyOutcome>();
    let mut engine = Engine {
        data_dir: cfg.data_dir,
        download_dir: cfg.download_dir,
        tuning: cfg.tuning,
        speed: cfg.speed.sanitized(),
        network: cfg.network.sanitized(),
        security: cfg.security,
        language: cfg.language,
        session: None,
        rows: Vec::new(),
        pending_add: None,
        pending_magnet: None,
        magnet_tx,
        safety_tx,
        banner: None,
        fatal: None,
        load: LoadState::Restoring,
        wake_seq: 0,
        ui_hidden: false,
        wants_session: false,
        next_queue_order: 0,
        next_safety_token: 0,
        snapshot,
        on_update,
    };
    engine.initialize().await;

    loop {
        let active = engine.snapshot.lock().unwrap().is_active()
            || engine.has_live_rows()
            || engine.has_queued_rows();
        let next_tick = tokio::time::Instant::now()
            + tick_delay(engine.session.is_some(), active, engine.ui_hidden);
        tokio::select! {
            command = rx.recv() => {
                let Some(command) = command else { break };
                if !engine.handle_command(command).await {
                    break;
                }
            }
            outcome = magnet_rx.recv() => {
                if let Some(outcome) = outcome {
                    engine.finish_magnet(outcome);
                }
            }
            outcome = safety_rx.recv() => {
                if let Some(outcome) = outcome {
                    engine.finish_safety(outcome);
                }
            }
            _ = tokio::time::sleep_until(next_tick) => {
                if engine.session.is_some()
                    && (engine.snapshot.lock().unwrap().is_active()
                        || engine.has_live_rows()
                        || engine.has_queued_rows())
                {
                    engine.tick().await;
                }
            }
        }
    }

    engine.shutdown().await;
}

fn kbps_to_bps(kbps: u32) -> Option<NonZeroU32> {
    if kbps == 0 {
        return None;
    }
    NonZeroU32::new(kbps.saturating_mul(1024))
}

fn limits_config(speed: &SpeedSettings) -> LimitsConfig {
    LimitsConfig {
        upload_bps: kbps_to_bps(speed.upload_limit_kbps),
        download_bps: kbps_to_bps(speed.download_limit_kbps),
    }
}

fn apply_session_limits(session: &Session, speed: &SpeedSettings) {
    session
        .ratelimits
        .set_upload_bps(kbps_to_bps(speed.upload_limit_kbps));
    session
        .ratelimits
        .set_download_bps(kbps_to_bps(speed.download_limit_kbps));
}

fn should_pause_finished(
    pause_on_complete: bool,
    ratio_limit: Option<f64>,
    uploaded_bytes: u64,
    downloaded_bytes: u64,
) -> bool {
    if pause_on_complete {
        return true;
    }
    match ratio_limit {
        Some(limit) if limit > 0.0 => {
            uploaded_bytes as f64 / downloaded_bytes.max(1) as f64 >= limit
        }
        _ => false,
    }
}

fn session_options(
    cfg_dir: &Path,
    tuning: &TuningProfile,
    speed: &SpeedSettings,
    network: &NetworkSettings,
    port: u16,
) -> SessionOptions {
    SessionOptions {
        dht: Some(DhtSessionConfig {
            persistence: Some(DhtPersistenceConfig {
                config_filename: Some(cfg_dir.join("dht.json")),
                ..Default::default()
            }),
            ..Default::default()
        }),
        bind_device_name: None,
        disable_trackers: false,
        fastresume: true,
        persistence: Some(SessionPersistenceConfig::Json {
            folder: Some(cfg_dir.join("session")),
        }),
        peer_id: None,
        listen: Some(ListenerOptions {
            mode: ListenerMode::TcpAndUtp,
            listen_addr: SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
            enable_upnp_port_forwarding: network.upnp,
            ..Default::default()
        }),
        connect: Some(ConnectionOptions {
            proxy_url: network.proxy_url.clone(),
            enable_tcp: true,
            peer_opts: Some(PeerConnectionOptions {
                connect_timeout: Some(Duration::from_secs(tuning.connect_timeout_secs)),
                read_write_timeout: Some(Duration::from_secs(tuning.read_write_timeout_secs)),
                // Keep the librqbit request window default (128): larger windows
                // measured slower on real swarms.
                ..Default::default()
            }),
        }),
        default_storage_factory: None,
        cancellation_token: None,
        concurrent_init_limit: Some(tuning.concurrent_init),
        runtime_worker_threads: Some(tuning.blocking_threads),
        root_span: None,
        ratelimits: limits_config(speed),
        blocklist_url: None,
        allowlist_url: None,
        trackers: Default::default(),
        peer_limit: Some(tuning.peer_limit),
        disable_local_service_discovery: false,
        ipv4_only: false,
        client_name_and_version: Some(format!("RustLoad {}", env!("CARGO_PKG_VERSION"))),
    }
}

async fn open_session(
    data_dir: &Path,
    tuning: &TuningProfile,
    speed: &SpeedSettings,
    network: &NetworkSettings,
) -> Result<(Arc<Session>, Option<u16>)> {
    // The session's default output folder is never used: every torrent gets
    // its own personal folder via AddTorrentOptions.output_folder.
    if let Some(preferred) = network.listen_port {
        return match Session::new_with_opts(
            data_dir.to_path_buf(),
            session_options(data_dir, tuning, speed, network, preferred),
        )
        .await
        {
            Ok(session) => Ok((session, None)),
            Err(first) => {
                warn!(
                    error = %short_error(&first),
                    port = preferred,
                    "configured port unavailable, retrying with a free port"
                );
                let session = Session::new_with_opts(
                    data_dir.to_path_buf(),
                    session_options(data_dir, tuning, speed, network, 0),
                )
                .await
                .with_context(|| {
                    format!(
                        "не удалось открыть порт {preferred}: {}",
                        short_error(&first)
                    )
                })?;
                Ok((session, Some(preferred)))
            }
        };
    }
    match Session::new_with_opts(
        data_dir.to_path_buf(),
        session_options(data_dir, tuning, speed, network, 42413),
    )
    .await
    {
        Ok(session) => Ok((session, None)),
        Err(first) => {
            warn!(error = %short_error(&first), "port 42413 unavailable, retrying with a free port");
            let session = Session::new_with_opts(
                data_dir.to_path_buf(),
                session_options(data_dir, tuning, speed, network, 0),
            )
            .await
            .with_context(|| format!("не удалось открыть порт 42413: {}", short_error(&first)))?;
            Ok((session, None))
        }
    }
}

fn unknown_error() -> anyhow::Error {
    anyhow::anyhow!("торрент не был добавлен")
}

fn port_busy_banner(lang: Language, port: u16) -> Banner {
    Banner::error(match lang {
        Language::Russian => format!("Порт {port} занят, используется свободный порт"),
        Language::English => format!("Port {port} is busy, using a free port instead"),
    })
}

async fn add_torrent_to_session(
    session: &Arc<Session>,
    bytes: &Bytes,
    folder: &Path,
    paused: bool,
    only_files: Option<&[usize]>,
) -> Result<ManagedHandle> {
    let response = session
        .add_torrent(
            AddTorrent::from_bytes(bytes.clone()),
            Some(AddTorrentOptions {
                output_folder: Some(folder.to_string_lossy().into_owned()),
                overwrite: true,
                paused,
                only_files: only_files.map(|files| files.to_vec()),
                ..Default::default()
            }),
        )
        .await?;
    response.into_handle().ok_or_else(unknown_error)
}

fn read_pending_torrent(
    path: &Path,
    label: &str,
    lang: Language,
) -> std::result::Result<PendingTorrent, String> {
    let bad_file = || match lang {
        Language::Russian => format!("«{label}» не открылся: это не .torrent или файл повреждён"),
        Language::English => {
            format!("{label} could not be opened: not a .torrent or the file is damaged")
        }
    };
    let bytes = fs::read(path).map_err(|_| match lang {
        Language::Russian => format!("«{label}» не открылся: не удалось прочитать файл"),
        Language::English => format!("{label} could not be opened: unable to read the file"),
    })?;
    let meta = torrent_from_bytes(&bytes).map_err(|_| bad_file())?;
    let info_hash = meta.info_hash.as_string();
    let validated = meta.info.data.validate().map_err(|_| bad_file())?;
    let name = validated
        .name()
        .map(|n| n.into_owned())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| label.strip_suffix(".torrent").unwrap_or(label).to_owned());
    let files: Vec<PendingFile> = validated
        .iter_file_details()
        .enumerate()
        .filter(|(_, file)| !file.attrs().padding)
        .map(|(index, file)| PendingFile {
            index,
            name: file.filename.to_string(),
            length: file.len,
            selected: true,
        })
        .collect();
    Ok(PendingTorrent {
        label: label.to_owned(),
        name,
        info_hash,
        bytes,
        files,
    })
}

fn files_to_hash(data_dir: &Path, record: &TorrentRecord) -> Result<Vec<(String, PathBuf)>> {
    let bytes = read_cached_torrent(data_dir, record)?;
    let meta = torrent_from_bytes(&bytes)?;
    let validated = meta.info.data.validate()?;
    let mut files = Vec::new();
    for (index, file) in validated.iter_file_details().enumerate() {
        if file.attrs().padding {
            continue;
        }
        if let Some(only) = &record.only_files
            && !only.contains(&index)
        {
            continue;
        }
        let name = file.filename.to_string();
        files.push((name.clone(), record.output_folder.join(&name)));
    }
    Ok(files)
}

impl Engine {
    fn save_rows(&self) {
        let state = PersistedState {
            torrents: self.rows.iter().map(|r| r.record.clone()).collect(),
        };
        if let Err(err) = save_state(&self.data_dir, &state) {
            warn!(error = %short_error(&err), "failed to save state");
        }
    }

    fn row_index(&self, info_hash: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| r.record.info_hash == info_hash)
    }

    async fn initialize(&mut self) {
        self.load = LoadState::Restoring;
        self.fatal = None;
        self.rows.clear();
        self.session = None;
        self.publish_snapshot();

        if let Err(err) = validate_writable_dir(&self.data_dir) {
            self.set_fatal(
                pick(
                    self.language,
                    "Не удалось открыть данные RustLoad",
                    "Could not open RustLoad data",
                ),
                short_error(&err),
                false,
            );
            return;
        }
        if let Err(err) = check_download_dir_ready(&self.download_dir) {
            self.set_fatal(
                pick(
                    self.language,
                    "Папка загрузок недоступна",
                    "Download folder is unavailable",
                ),
                short_error(&err),
                true,
            );
            return;
        }

        let persisted = load_state(&self.data_dir);
        let session_dir_has_data = self
            .data_dir
            .join("session")
            .read_dir()
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false);
        if !self.wants_session && persisted.torrents.is_empty() && !session_dir_has_data {
            // Nothing to restore: keep librqbit, DHT and its threads out of
            // memory until the first torrent is added.
            self.load = LoadState::Ready;
            self.publish_snapshot();
            return;
        }

        let (session, busy_port) =
            match open_session(&self.data_dir, &self.tuning, &self.speed, &self.network).await {
                Ok(opened) => opened,
                Err(err) => {
                    self.set_fatal(
                        pick(
                            self.language,
                            "Не удалось запустить загрузчик",
                            "Could not start the engine",
                        ),
                        short_error(&err),
                        false,
                    );
                    return;
                }
            };
        if let Some(port) = busy_port {
            self.banner = Some(port_busy_banner(self.language, port));
        }

        let mut restored: HashMap<String, ManagedHandle> = session.with_torrents(|iter| {
            iter.map(|(_, handle)| (handle.info_hash().as_string(), handle.clone()))
                .collect()
        });
        let mut state_changed = false;
        let mut rows: Vec<Row> = Vec::new();
        let persisted_len = persisted.torrents.len() as u64;
        let mut next_order = persisted_len + 1;

        for (persisted_index, mut record) in persisted.torrents.into_iter().enumerate() {
            let existing = restored.remove(&record.info_hash);
            let mut handle: Option<ManagedHandle> = existing;
            let mut restore_error: Option<String> = None;

            if handle.is_none() {
                match read_cached_torrent(&self.data_dir, &record) {
                    Ok(bytes) => {
                        match add_torrent_to_session(
                            &session,
                            &Bytes::from(bytes),
                            &record.output_folder,
                            true,
                            record.only_files.as_deref(),
                        )
                        .await
                        {
                            Ok(new_handle) => {
                                handle = Some(new_handle);
                                if record.had_error {
                                    record.had_error = false;
                                    state_changed = true;
                                }
                            }
                            Err(err) => {
                                restore_error = Some(short_error(&err));
                                if !record.had_error {
                                    record.had_error = true;
                                    state_changed = true;
                                }
                            }
                        }
                    }
                    Err(_) => {
                        restore_error = Some(
                            pick(
                                self.language,
                                "Файл торрента не найден",
                                "Torrent file not found",
                            )
                            .to_owned(),
                        );
                        if !record.had_error {
                            record.had_error = true;
                            state_changed = true;
                        }
                    }
                }
            } else if record.had_error && !record.paused {
                // One automatic retry for rows that were saved in the Error state.
                if let Ok(bytes) = read_cached_torrent(&self.data_dir, &record) {
                    if let Some(old) = handle.take() {
                        let _ = session
                            .delete(TorrentIdOrHash::Hash(old.info_hash()), false)
                            .await;
                    }
                    match add_torrent_to_session(
                        &session,
                        &Bytes::from(bytes),
                        &record.output_folder,
                        true,
                        record.only_files.as_deref(),
                    )
                    .await
                    {
                        Ok(new_handle) => {
                            handle = Some(new_handle);
                            record.had_error = false;
                            state_changed = true;
                        }
                        Err(err) => {
                            restore_error = Some(short_error(&err));
                        }
                    }
                }
            }

            if let Some(current) = &handle {
                let is_paused = matches!(
                    current.stats().state,
                    TorrentStatsState::Paused | TorrentStatsState::Initializing { paused: true }
                );
                if record.paused
                    && !is_paused
                    && let Err(err) = session.pause(current).await
                {
                    warn!(error = %short_error(&err), "failed to pause restored torrent");
                }
            }

            let folder_exists = record.output_folder.is_dir();
            let auto_paused = record.auto_paused
                || (record.paused
                    && handle.as_ref().is_some_and(|h| {
                        let stats = h.stats();
                        stats.finished
                            && should_pause_finished(
                                self.speed.pause_on_complete,
                                self.speed.stop_seed_ratio,
                                stats.uploaded_bytes,
                                stats.progress_bytes,
                            )
                    }));
            if auto_paused && !record.auto_paused {
                record.auto_paused = true;
                state_changed = true;
            }
            let checks_started = record.finished;
            rows.push(Row {
                record,
                handle,
                saved_total_bytes: 0,
                restore_error,
                folder_exists,
                folder_checked_at: Instant::now(),
                auto_paused,
                queued: false,
                queue_order: persisted_len - persisted_index as u64,
                safety: SafetyView::default(),
                checks_started,
                safety_token: 0,
            });
        }

        for (hash, handle) in restored {
            let record = TorrentRecord {
                info_hash: hash,
                name: handle
                    .name()
                    .unwrap_or_else(|| pick(self.language, "Торрент", "Torrent").to_owned()),
                output_folder: handle.output_folder().to_path_buf(),
                torrent_file: String::new(),
                paused: matches!(handle.stats().state, TorrentStatsState::Paused),
                had_error: false,
                auto_paused: false,
                download_root: None,
                only_files: handle.only_files(),
                finished: false,
            };
            let folder_exists = record.output_folder.is_dir();
            let checks_started = handle.stats().finished;
            rows.push(Row {
                record,
                handle: Some(handle),
                saved_total_bytes: 0,
                restore_error: None,
                folder_exists,
                folder_checked_at: Instant::now(),
                auto_paused: false,
                queued: false,
                queue_order: next_order,
                safety: SafetyView::default(),
                checks_started,
                safety_token: 0,
            });
            next_order += 1;
            state_changed = true;
        }

        self.rows = rows;
        self.session = Some(session);
        self.next_queue_order = next_order;
        self.reconcile_queue().await;
        if state_changed {
            self.save_rows();
        }
        self.load = LoadState::Ready;
        self.publish_snapshot();
    }

    fn set_fatal(&mut self, title: &str, message: String, can_change_folder: bool) {
        self.fatal = Some(FatalError {
            title: title.to_owned(),
            message,
            can_change_folder,
        });
        self.load = LoadState::Ready;
        self.publish_snapshot();
    }

    async fn handle_command(&mut self, command: EngineCommand) -> bool {
        match command {
            EngineCommand::AddPaths(paths) => {
                self.prepare_paths(paths).await;
                self.publish_snapshot();
            }
            EngineCommand::AddMagnet(uri) => {
                self.prepare_magnet(uri).await;
                self.publish_snapshot();
            }
            EngineCommand::CancelMagnet => {
                self.cancel_magnet();
                self.publish_snapshot();
            }
            EngineCommand::ConfirmAdd => {
                self.confirm_add().await;
                self.publish_snapshot();
            }
            EngineCommand::CancelAdd => {
                self.cancel_add().await;
                self.publish_snapshot();
            }
            EngineCommand::SetPendingFolder(dir) => {
                self.set_pending_folder(dir);
                self.publish_snapshot();
            }
            EngineCommand::SetPendingFile {
                torrent_index,
                file_index,
                selected,
            } => {
                self.set_pending_file(torrent_index, file_index, selected);
                self.publish_snapshot();
            }
            EngineCommand::SetPendingAll(selected) => {
                self.set_pending_all(selected);
                self.publish_snapshot();
            }
            EngineCommand::Pause(hash) => {
                self.pause(&hash).await;
                self.publish_snapshot();
            }
            EngineCommand::Resume(hash) => {
                self.resume(&hash).await;
                self.publish_snapshot();
            }
            EngineCommand::PauseAll => {
                self.pause_all().await;
                self.publish_snapshot();
            }
            EngineCommand::ResumeAll => {
                self.resume_all().await;
                self.publish_snapshot();
            }
            EngineCommand::Retry(hash) => {
                self.retry(&hash).await;
                self.publish_snapshot();
            }
            EngineCommand::Remove {
                info_hash,
                delete_files,
            } => {
                self.remove(&info_hash, delete_files).await;
                self.publish_snapshot();
            }
            EngineCommand::SetDownloadDir(dir) => {
                if self.session.is_none() && self.fatal.is_some() {
                    self.download_dir = dir;
                    self.initialize().await;
                } else {
                    match validate_writable_dir(&dir) {
                        Ok(()) => self.download_dir = dir,
                        Err(err) => {
                            self.banner =
                                Some(Banner::error(format_destination_error(self.language, &err)));
                        }
                    }
                    self.publish_snapshot();
                }
            }
            EngineCommand::UpdateSettings {
                speed,
                language,
                security,
            } => {
                self.speed = speed.sanitized();
                self.language = language;
                self.security = security;
                if let Some(session) = &self.session {
                    apply_session_limits(session, &self.speed);
                }
                self.reconcile_queue().await;
                self.publish_snapshot();
            }
            EngineCommand::SetUiHidden(hidden) => {
                self.ui_hidden = hidden;
                if !hidden {
                    self.publish_snapshot();
                }
            }
            EngineCommand::RetryStartup => {
                if self.session.is_none() {
                    self.initialize().await;
                } else {
                    self.publish_snapshot();
                }
            }
            EngineCommand::DismissBanner => {
                self.banner = None;
                self.publish_snapshot();
            }
            EngineCommand::Wake => {
                self.wake_seq += 1;
                self.publish_snapshot();
            }
            EngineCommand::Shutdown => return false,
        }
        true
    }

    async fn shutdown(&mut self) {
        self.pending_add = None;
        self.cancel_magnet();
        self.save_rows();
        if let Some(session) = self.session.take() {
            // librqbit's stop() always sleeps one second after cancelling its
            // tasks; waiting that out blocks the window close on the UI thread.
            let _ = tokio::time::timeout(Duration::from_millis(100), session.stop()).await;
            info!("engine stopped");
        }
    }

    async fn ensure_session(&mut self) -> std::result::Result<Arc<Session>, ()> {
        if let Some(session) = &self.session {
            return Ok(session.clone());
        }
        self.wants_session = true;
        match open_session(&self.data_dir, &self.tuning, &self.speed, &self.network).await {
            Ok((session, busy_port)) => {
                if let Some(port) = busy_port {
                    self.banner = Some(port_busy_banner(self.language, port));
                }
                self.session = Some(session.clone());
                Ok(session)
            }
            Err(err) => {
                self.set_fatal(
                    pick(
                        self.language,
                        "Не удалось запустить загрузчик",
                        "Could not start the engine",
                    ),
                    short_error(&err),
                    false,
                );
                Err(())
            }
        }
    }

    fn has_live_rows(&self) -> bool {
        self.rows.iter().any(|row| {
            !row.record.paused
                && row
                    .handle
                    .as_ref()
                    .is_some_and(|handle| handle.stats().live.is_some())
        })
    }

    fn has_queued_rows(&self) -> bool {
        self.rows.iter().any(|row| row.queued)
    }

    async fn tick(&mut self) {
        self.apply_auto_pauses().await;
        self.start_safety_checks().await;
        self.reconcile_queue().await;
        self.publish_snapshot();
    }

    async fn start_safety_checks(&mut self) {
        for idx in 0..self.rows.len() {
            let Some(handle) = self.rows[idx].handle.clone() else {
                continue;
            };
            if self.rows[idx].checks_started || !handle.stats().finished {
                continue;
            }
            self.rows[idx].checks_started = true;
            if !self.security.check_after_complete {
                continue;
            }
            self.next_safety_token = self.next_safety_token.wrapping_add(1);
            let token = self.next_safety_token;
            self.rows[idx].safety_token = token;
            let info_hash = self.rows[idx].record.info_hash.clone();
            {
                self.rows[idx].safety.hashes = Some(HashCheck::Running);
                let tx = self.safety_tx.clone();
                match files_to_hash(&self.data_dir, &self.rows[idx].record) {
                    Ok(files) => {
                        let hash = info_hash.clone();
                        tokio::task::spawn_blocking(move || {
                            let mut digests = Vec::with_capacity(files.len());
                            let mut ok = true;
                            for (name, path) in files {
                                match crate::update::sha256_file(&path) {
                                    Ok(sha256) => digests.push(FileDigest { name, sha256 }),
                                    Err(_) => {
                                        ok = false;
                                        break;
                                    }
                                }
                            }
                            let result = if ok {
                                HashCheck::Ready(digests)
                            } else {
                                HashCheck::Failed
                            };
                            let _ = tx.send(SafetyOutcome {
                                info_hash: hash,
                                token,
                                result: SafetyResult::Hashes(result),
                            });
                        });
                    }
                    Err(_) => {
                        let _ = self.safety_tx.send(SafetyOutcome {
                            info_hash: info_hash.clone(),
                            token,
                            result: SafetyResult::Hashes(HashCheck::Failed),
                        });
                    }
                }
            }
            #[cfg(windows)]
            {
                self.rows[idx].safety.scan = Some(CheckState::Running);
                let folder = self.rows[idx].record.output_folder.clone();
                let tx = self.safety_tx.clone();
                let hash = info_hash.clone();
                tokio::task::spawn_blocking(move || {
                    let state = crate::safety::scan_with_defender(&folder);
                    let _ = tx.send(SafetyOutcome {
                        info_hash: hash,
                        token,
                        result: SafetyResult::Scan(state),
                    });
                });
            }
            #[cfg(not(windows))]
            let _ = info_hash;
        }
    }

    fn finish_safety(&mut self, outcome: SafetyOutcome) {
        let Some(idx) = self.row_index(&outcome.info_hash) else {
            return;
        };
        if self.rows[idx].safety_token != outcome.token {
            return;
        }
        match outcome.result {
            #[cfg(windows)]
            SafetyResult::Scan(state) => {
                self.rows[idx].safety.scan = Some(state.clone());
                if state == CheckState::Threats {
                    let name = self.rows[idx].record.name.clone();
                    let text = match self.language {
                        Language::Russian => {
                            format!(
                                "Microsoft Defender нашёл угрозу в «{name}». Не открывайте скачанные файлы"
                            )
                        }
                        Language::English => format!(
                            "Microsoft Defender found a threat in \"{name}\". Do not open the downloaded files"
                        ),
                    };
                    self.banner = Some(Banner::error(text));
                }
            }
            SafetyResult::Hashes(hashes) => self.rows[idx].safety.hashes = Some(hashes),
        }
        self.publish_snapshot();
    }

    async fn reconcile_queue(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let states: Vec<QueueCandidate> = self
            .rows
            .iter()
            .map(|row| {
                let (is_candidate, active) = match &row.handle {
                    Some(handle) => {
                        let stats = handle.stats();
                        let is_error = matches!(stats.state, TorrentStatsState::Error);
                        let is_candidate = !row.record.paused
                            && !row.auto_paused
                            && !stats.finished
                            && !row.record.had_error
                            && row.restore_error.is_none()
                            && !is_error;
                        let active = matches!(
                            stats.state,
                            TorrentStatsState::Live
                                | TorrentStatsState::Initializing { paused: false }
                        );
                        (is_candidate, active)
                    }
                    None => (false, false),
                };
                QueueCandidate {
                    is_candidate,
                    active,
                    order: row.queue_order,
                }
            })
            .collect();
        let actions = plan_queue(self.speed.max_active_downloads, &states);
        for (idx, action) in actions.into_iter().enumerate() {
            let Some(handle) = self.rows[idx].handle.clone() else {
                self.rows[idx].queued = false;
                continue;
            };
            match action {
                QueueAction::Pause => match session.pause(&handle).await {
                    Ok(()) => self.rows[idx].queued = true,
                    Err(err) => warn!(error = %short_error(&err), "failed to queue torrent"),
                },
                QueueAction::Resume => {
                    if matches!(handle.stats().state, TorrentStatsState::Initializing { .. }) {
                        // librqbit ignores peer_rx when unpausing during the
                        // initial check, so wait until it settles to Paused.
                        self.rows[idx].queued = true;
                        continue;
                    }
                    match session.unpause(&handle).await {
                        Ok(()) => self.rows[idx].queued = false,
                        Err(err) => {
                            warn!(error = %short_error(&err), "failed to start queued torrent");
                            self.rows[idx].queued = true;
                        }
                    }
                }
                QueueAction::None => {
                    self.rows[idx].queued = states[idx].is_candidate && !states[idx].active;
                }
            }
        }
    }

    async fn apply_auto_pauses(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let pause_on_complete = self.speed.pause_on_complete;
        let ratio_limit = self.speed.stop_seed_ratio;
        if !pause_on_complete && ratio_limit.is_none() {
            return;
        }
        let mut changed = false;
        for row in &mut self.rows {
            if row.record.paused {
                continue;
            }
            let Some(handle) = row.handle.clone() else {
                continue;
            };
            let stats = handle.stats();
            if !stats.finished {
                continue;
            }
            if !should_pause_finished(
                pause_on_complete,
                ratio_limit,
                stats.uploaded_bytes,
                stats.progress_bytes,
            ) {
                continue;
            }
            match session.pause(&handle).await {
                Ok(()) => {
                    row.record.paused = true;
                    row.record.auto_paused = true;
                    row.auto_paused = true;
                    changed = true;
                }
                Err(err) => {
                    warn!(error = %short_error(&err), "failed to auto-pause finished torrent");
                }
            }
        }
        if changed {
            self.save_rows();
        }
    }

    async fn pause_all(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let indices: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.record.paused)
            .map(|(idx, _)| idx)
            .collect();
        let mut changed = false;
        for idx in indices {
            let Some(handle) = self.rows[idx].handle.clone() else {
                continue;
            };
            let active = matches!(
                handle.stats().state,
                TorrentStatsState::Live | TorrentStatsState::Initializing { paused: false }
            );
            if active && let Err(err) = session.pause(&handle).await {
                warn!(error = %short_error(&err), "failed to pause torrent");
                continue;
            }
            self.rows[idx].record.paused = true;
            self.rows[idx].queued = false;
            changed = true;
        }
        if changed {
            self.save_rows();
        }
    }

    async fn resume_all(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let indices: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.record.paused)
            .map(|(idx, _)| idx)
            .collect();
        let mut changed = false;
        for idx in indices {
            let Some(handle) = self.rows[idx].handle.clone() else {
                continue;
            };
            let stats = handle.stats();
            // Completed torrents paused by the seeding rules or by "pause on
            // complete" stay stopped so "Resume all" cannot bypass them.
            if stats.finished && self.rows[idx].auto_paused {
                continue;
            }
            if stats.finished {
                match session.unpause(&handle).await {
                    Ok(()) => {
                        self.rows[idx].record.paused = false;
                        self.rows[idx].record.auto_paused = false;
                        self.rows[idx].auto_paused = false;
                        self.rows[idx].queued = false;
                        changed = true;
                    }
                    Err(err) => {
                        warn!(error = %short_error(&err), "failed to resume torrent");
                    }
                }
            } else {
                self.rows[idx].record.paused = false;
                self.rows[idx].record.auto_paused = false;
                self.rows[idx].auto_paused = false;
                self.rows[idx].queued = false;
                changed = true;
            }
        }
        if changed {
            self.reconcile_queue().await;
            self.save_rows();
        }
    }

    fn set_pending_file(&mut self, torrent_index: usize, file_index: usize, selected: bool) {
        let Some(pending) = self.pending_add.as_mut() else {
            return;
        };
        let Some(item) = pending.items.get_mut(torrent_index) else {
            return;
        };
        if let Some(file) = item.files.iter_mut().find(|f| f.index == file_index) {
            file.selected = selected;
        }
    }

    fn set_pending_all(&mut self, selected: bool) {
        let Some(pending) = self.pending_add.as_mut() else {
            return;
        };
        for item in &mut pending.items {
            for file in &mut item.files {
                file.selected = selected;
            }
        }
    }

    async fn prepare_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.fatal.is_some() {
            self.banner = Some(Banner::error(pick(
                self.language,
                "Загрузчик ещё не готов. Повторите попытку",
                "The engine is not ready yet. Try again",
            )));
            return;
        }
        let total = paths.len();
        let mut failed: Vec<String> = Vec::new();
        let mut single_error: Option<String> = None;
        let mut duplicate: Option<String> = None;
        let mut fresh: Vec<PendingTorrent> = Vec::new();

        for path in paths {
            let label = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            match read_pending_torrent(&path, &label, self.language) {
                Ok(item) => {
                    let known = self.row_index(&item.info_hash).is_some()
                        || fresh.iter().any(|p| p.info_hash == item.info_hash)
                        || self.pending_add.as_ref().is_some_and(|pending| {
                            pending.items.iter().any(|p| p.info_hash == item.info_hash)
                        });
                    if known {
                        duplicate = Some(item.info_hash);
                    } else {
                        fresh.push(item);
                    }
                }
                Err(message) => {
                    failed.push(label);
                    single_error = Some(message);
                }
            }
        }

        if !failed.is_empty() {
            let text = if total == 1 {
                single_error.unwrap_or_else(|| {
                    pick(
                        self.language,
                        "Не удалось открыть файл",
                        "Could not open the file",
                    )
                    .to_owned()
                })
            } else {
                let names: Vec<String> = failed
                    .iter()
                    .map(|n| quote_name(self.language, n))
                    .collect();
                match self.language {
                    Language::Russian => format!(
                        "Не удалось открыть {} файлов: {}",
                        failed.len(),
                        names.join(", ")
                    ),
                    Language::English => format!(
                        "Could not open {} files: {}",
                        failed.len(),
                        names.join(", ")
                    ),
                }
            };
            self.banner = Some(Banner::error(text));
        } else if let Some(hash) = duplicate {
            self.banner = Some(Banner::highlight(
                pick(
                    self.language,
                    "Этот торрент уже в списке",
                    "This torrent is already in the list",
                ),
                hash,
            ));
        }

        if fresh.is_empty() {
            return;
        }
        match &mut self.pending_add {
            Some(pending) => {
                pending.items.extend(fresh);
                pending.error = None;
            }
            None => {
                self.pending_add = Some(PendingAdd {
                    items: fresh,
                    folder: self.download_dir.clone(),
                    error: None,
                });
            }
        }
        // Show the folder prompt before librqbit starts: opening the session
        // bootstraps DHT and UPnP while the user chooses the destination.
        self.publish_snapshot();
        if self.ensure_session().await.is_err() {
            self.pending_add = None;
        }
    }

    async fn prepare_magnet(&mut self, uri: String) {
        if self.fatal.is_some() || self.load != LoadState::Ready {
            self.banner = Some(Banner::error(pick(
                self.language,
                "Загрузчик ещё не готов. Повторите попытку",
                "The engine is not ready yet. Try again",
            )));
            return;
        }
        let Some(info_hash) = parse_magnet_info_hash(&uri) else {
            self.banner = Some(Banner::error(pick(
                self.language,
                "Не удалось разобрать magnet-ссылку",
                "Could not parse the magnet link",
            )));
            return;
        };
        let duplicate = self.row_index(&info_hash).is_some()
            || self.pending_add.as_ref().is_some_and(|pending| {
                pending.items.iter().any(|item| item.info_hash == info_hash)
            })
            || self
                .pending_magnet
                .as_ref()
                .is_some_and(|pending| pending.info_hash == info_hash);
        if duplicate {
            self.banner = Some(Banner::highlight(
                pick(
                    self.language,
                    "Этот торрент уже в списке",
                    "This torrent is already in the list",
                ),
                info_hash,
            ));
            return;
        }
        if self.pending_magnet.is_some() {
            self.banner = Some(Banner::error(pick(
                self.language,
                "Сначала дождитесь данных другой magnet-ссылки или отмените её",
                "Wait for the other magnet link or cancel it first",
            )));
            return;
        }
        let label = magnet_display_label(&uri);
        self.pending_magnet = Some(PendingMagnet {
            label: label.clone(),
            info_hash: info_hash.clone(),
            task: None,
        });
        self.publish_snapshot();
        let session = match self.ensure_session().await {
            Ok(session) => session,
            Err(()) => {
                self.pending_magnet = None;
                return;
            }
        };
        let task = self.spawn_magnet_lookup(session, uri, info_hash, label);
        if let Some(pending) = self.pending_magnet.as_mut() {
            pending.task = Some(task);
        }
    }

    fn spawn_magnet_lookup(
        &self,
        session: Arc<Session>,
        uri: String,
        info_hash: String,
        label: String,
    ) -> tokio::task::JoinHandle<()> {
        let tx = self.magnet_tx.clone();
        tokio::spawn(async move {
            let request = async {
                let response = session
                    .add_torrent(
                        AddTorrent::from_url(uri.as_str()),
                        Some(AddTorrentOptions {
                            paused: true,
                            list_only: true,
                            ..Default::default()
                        }),
                    )
                    .await?;
                match response {
                    AddTorrentResponse::ListOnly(list) => {
                        let name = list
                            .info
                            .name()
                            .map(|name| name.into_owned())
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or_else(|| label.clone());
                        let files = list
                            .info
                            .iter_file_details()
                            .enumerate()
                            .filter(|(_, file)| !file.attrs().padding)
                            .map(|(index, file)| PendingFile {
                                index,
                                name: file.filename.to_string(),
                                length: file.len,
                                selected: true,
                            })
                            .collect();
                        Ok(PendingTorrent {
                            label,
                            name,
                            info_hash: list.info_hash.as_string(),
                            bytes: list.torrent_bytes.to_vec(),
                            files,
                        })
                    }
                    _ => anyhow::bail!("magnet metadata response is not list-only"),
                }
            };
            let result = match tokio::time::timeout(Duration::from_secs(90), request).await {
                Ok(Ok(item)) => Ok(item),
                Ok(Err(err)) => Err(MagnetFailure::Failed(short_error(&err))),
                Err(_) => Err(MagnetFailure::Timeout),
            };
            let _ = tx.send(MagnetOutcome { info_hash, result });
        })
    }

    fn finish_magnet(&mut self, outcome: MagnetOutcome) {
        let matches_pending = self.pending_magnet.as_ref().is_some_and(|pending| {
            pending.info_hash == outcome.info_hash && pending.task.is_some()
        });
        if !matches_pending {
            return;
        }
        self.pending_magnet = None;
        match outcome.result {
            Ok(item) => {
                let duplicate = self.row_index(&item.info_hash).is_some()
                    || self.pending_add.as_ref().is_some_and(|pending| {
                        pending
                            .items
                            .iter()
                            .any(|existing| existing.info_hash == item.info_hash)
                    });
                if duplicate {
                    self.banner = Some(Banner::highlight(
                        pick(
                            self.language,
                            "Этот торрент уже в списке",
                            "This torrent is already in the list",
                        ),
                        item.info_hash.clone(),
                    ));
                } else {
                    match &mut self.pending_add {
                        Some(pending) => {
                            pending.items.push(item);
                            pending.error = None;
                        }
                        None => {
                            self.pending_add = Some(PendingAdd {
                                items: vec![item],
                                folder: self.download_dir.clone(),
                                error: None,
                            });
                        }
                    }
                }
            }
            Err(MagnetFailure::Timeout) => {
                self.banner = Some(Banner::error(pick(
                    self.language,
                    "Не дождались данных magnet-ссылки. Попробуйте позже",
                    "Timed out waiting for magnet metadata. Try again later",
                )));
            }
            Err(MagnetFailure::Failed(err)) => {
                warn!(error = %err, "magnet metadata lookup failed");
                self.banner = Some(Banner::error(pick(
                    self.language,
                    "Не удалось получить данные magnet-ссылки. Проверьте ссылку и попробуйте ещё раз",
                    "Could not fetch magnet metadata. Check the link and try again",
                )));
            }
        }
        self.publish_snapshot();
    }

    fn cancel_magnet(&mut self) {
        if let Some(pending) = self.pending_magnet.take()
            && let Some(task) = pending.task
        {
            task.abort();
        }
    }

    async fn cancel_add(&mut self) {
        self.pending_add = None;
        if self.rows.is_empty()
            && let Some(session) = self.session.take()
        {
            session.stop().await;
            // Drop the warmed-up session so a cancelled prompt leaves the
            // app back in its lazy, no-threads state.
            self.wants_session = false;
        }
    }

    fn set_pending_folder(&mut self, dir: PathBuf) {
        let Some(pending) = self.pending_add.as_mut() else {
            return;
        };
        match validate_writable_dir(&dir) {
            Ok(()) => {
                pending.folder = dir;
                pending.error = None;
            }
            Err(err) => {
                pending.error = Some(format_destination_error(self.language, &err));
            }
        }
    }

    async fn confirm_add(&mut self) {
        let Some(mut pending) = self.pending_add.take() else {
            return;
        };
        if self.fatal.is_some() {
            self.banner = Some(Banner::error(pick(
                self.language,
                "Загрузчик ещё не готов. Повторите попытку",
                "The engine is not ready yet. Try again",
            )));
            return;
        }
        if let Err(err) = ensure_dir_writable(&pending.folder) {
            warn!(error = %short_error(&err), "failed to prepare destination folder");
            pending.error = Some(format_destination_error(self.language, &err));
            self.pending_add = Some(pending);
            return;
        }
        let session = match self.ensure_session().await {
            Ok(session) => session,
            Err(()) => return,
        };
        let root = pending.folder.clone();
        let total = pending.items.len();
        let mut failed: Vec<String> = Vec::new();
        let mut single_error: Option<String> = None;
        let mut added = false;
        let lang = self.language;

        for item in pending.items {
            if self.row_index(&item.info_hash).is_some() {
                continue;
            }
            let selected: Vec<usize> = item
                .files
                .iter()
                .filter(|file| file.selected)
                .map(|file| file.index)
                .collect();
            if selected.is_empty() {
                failed.push(item.label);
                single_error =
                    Some(pick(lang, "Не выбран ни один файл", "No files selected").to_owned());
                continue;
            }
            let all_selected = item.files.iter().all(|file| file.selected);
            let only_files = if all_selected { None } else { Some(selected) };
            let selected_total: u64 = item
                .files
                .iter()
                .filter(|file| file.selected)
                .fold(0u64, |acc, file| acc.saturating_add(file.length));
            let folder = unique_folder_path(&root, &sanitize_folder_name(&item.name));
            if let Err(err) = ensure_dir_writable(&folder) {
                warn!(error = %short_error(&err), "failed to prepare torrent folder");
                failed.push(item.label);
                single_error = Some(
                    pick(
                        lang,
                        "Не удалось начать загрузку: папка недоступна для записи",
                        "Could not start the download: folder is not writable",
                    )
                    .to_owned(),
                );
                continue;
            }
            let cached_rel = match cache_torrent(&self.data_dir, &item.info_hash, &item.bytes) {
                Ok(rel) => rel,
                Err(err) => {
                    let _ = fs::remove_dir_all(&folder);
                    failed.push(item.label);
                    single_error = Some(start_download_error(lang, &err));
                    continue;
                }
            };
            let payload = Bytes::from(item.bytes);
            match add_torrent_to_session(&session, &payload, &folder, true, only_files.as_deref())
                .await
            {
                Ok(handle) => {
                    let record = TorrentRecord {
                        info_hash: item.info_hash,
                        name: item.name,
                        output_folder: folder,
                        torrent_file: cached_rel,
                        paused: false,
                        had_error: false,
                        auto_paused: false,
                        download_root: Some(root.clone()),
                        only_files,
                        finished: false,
                    };
                    let queue_order = self.next_queue_order;
                    self.next_queue_order += 1;
                    self.rows.insert(
                        0,
                        Row {
                            record,
                            handle: Some(handle),
                            saved_total_bytes: selected_total,
                            restore_error: None,
                            folder_exists: true,
                            folder_checked_at: Instant::now(),
                            auto_paused: false,
                            queued: false,
                            queue_order,
                            safety: SafetyView::default(),
                            checks_started: false,
                            safety_token: 0,
                        },
                    );
                    added = true;
                }
                Err(err) => {
                    let _ = fs::remove_dir_all(&folder);
                    let _ = fs::remove_file(self.data_dir.join(&cached_rel));
                    failed.push(item.label);
                    single_error = Some(start_download_error(lang, &err));
                }
            }
        }
        if added {
            self.reconcile_queue().await;
            self.save_rows();
        }
        if !failed.is_empty() {
            let text = if total == 1 {
                single_error.unwrap_or_else(|| {
                    pick(
                        lang,
                        "Не удалось начать загрузку",
                        "Could not start the download",
                    )
                    .to_owned()
                })
            } else {
                let names: Vec<String> = failed.iter().map(|n| quote_name(lang, n)).collect();
                match lang {
                    Language::Russian => format!(
                        "Не удалось начать {} загрузок: {}",
                        failed.len(),
                        names.join(", ")
                    ),
                    Language::English => format!(
                        "Could not start {} downloads: {}",
                        failed.len(),
                        names.join(", ")
                    ),
                }
            };
            self.banner = Some(Banner::error(text));
        }
    }

    async fn pause(&mut self, info_hash: &str) {
        let Some(idx) = self.row_index(info_hash) else {
            return;
        };
        let Some(handle) = self.rows[idx].handle.clone() else {
            return;
        };
        let Some(session) = self.session.clone() else {
            return;
        };
        let active = matches!(
            handle.stats().state,
            TorrentStatsState::Live | TorrentStatsState::Initializing { paused: false }
        );
        if active {
            match session.pause(&handle).await {
                Ok(()) => {}
                Err(err) => {
                    warn!(error = %short_error(&err), "failed to pause torrent");
                    return;
                }
            }
        }
        self.rows[idx].record.paused = true;
        self.rows[idx].queued = false;
        self.save_rows();
        self.reconcile_queue().await;
    }

    async fn resume(&mut self, info_hash: &str) {
        let Some(idx) = self.row_index(info_hash) else {
            return;
        };
        let Some(handle) = self.rows[idx].handle.clone() else {
            return;
        };
        let Some(session) = self.session.clone() else {
            return;
        };
        let finished = handle.stats().finished;
        if finished {
            match session.unpause(&handle).await {
                Ok(()) => {
                    self.rows[idx].record.paused = false;
                    self.rows[idx].record.auto_paused = false;
                    self.rows[idx].auto_paused = false;
                    self.rows[idx].queued = false;
                    self.save_rows();
                }
                Err(err) => warn!(error = %short_error(&err), "failed to resume torrent"),
            }
        } else {
            self.rows[idx].record.paused = false;
            self.rows[idx].record.auto_paused = false;
            self.rows[idx].auto_paused = false;
            self.reconcile_queue().await;
            self.save_rows();
        }
    }

    async fn retry(&mut self, info_hash: &str) {
        let Some(idx) = self.row_index(info_hash) else {
            return;
        };
        let record = self.rows[idx].record.clone();
        let lang = self.language;
        let bytes = match read_cached_torrent(&self.data_dir, &record) {
            Ok(bytes) => bytes,
            Err(_) => {
                let message = pick(lang, "Файл торрента не найден", "Torrent file not found");
                self.rows[idx].record.had_error = true;
                self.rows[idx].restore_error = Some(message.to_owned());
                self.banner = Some(Banner::error(message));
                self.save_rows();
                return;
            }
        };
        let Some(session) = self.session.clone() else {
            return;
        };

        let folder_ready = ensure_dir_writable(&record.output_folder);
        if let Err(err) = folder_ready {
            let message = pick(
                lang,
                "Папка недоступна для записи",
                "Folder is not writable",
            );
            self.rows[idx].record.had_error = true;
            self.rows[idx].restore_error = Some(message.to_owned());
            let text = match lang {
                Language::Russian => format!(
                    "Не удалось повторить загрузку: {message}: {}",
                    short_error(&err)
                ),
                Language::English => format!(
                    "Could not retry the download: {message}: {}",
                    short_error(&err)
                ),
            };
            self.banner = Some(Banner::error(text));
            self.save_rows();
            return;
        }

        if let Some(old) = self.rows[idx].handle.take()
            && let Err(err) = session
                .delete(TorrentIdOrHash::Hash(old.info_hash()), false)
                .await
        {
            warn!(error = %short_error(&err), "failed to delete failed torrent before retry");
        }

        let retry_order = self.next_queue_order;
        self.next_queue_order += 1;
        match add_torrent_to_session(
            &session,
            &Bytes::from(bytes),
            &record.output_folder,
            true,
            record.only_files.as_deref(),
        )
        .await
        {
            Ok(handle) => {
                let row = &mut self.rows[idx];
                row.handle = Some(handle);
                row.restore_error = None;
                row.record.had_error = false;
                row.record.paused = false;
                row.record.auto_paused = false;
                row.auto_paused = false;
                row.queued = false;
                row.queue_order = retry_order;
                self.banner = None;
                self.reconcile_queue().await;
                self.save_rows();
            }
            Err(err) => {
                let message = short_error(&err);
                let row = &mut self.rows[idx];
                row.record.had_error = true;
                row.restore_error = Some(message.clone());
                let text = match lang {
                    Language::Russian => {
                        format!("Не удалось повторить загрузку: {message}")
                    }
                    Language::English => {
                        format!("Could not retry the download: {message}")
                    }
                };
                self.banner = Some(Banner::error(text));
                self.save_rows();
            }
        }
    }

    async fn remove(&mut self, info_hash: &str, delete_files: bool) {
        let Some(idx) = self.row_index(info_hash) else {
            return;
        };
        if let (Some(handle), Some(session)) = (self.rows[idx].handle.clone(), self.session.clone())
            && let Err(err) = session
                .delete(TorrentIdOrHash::Hash(handle.info_hash()), false)
                .await
        {
            warn!(error = %short_error(&err), "failed to delete torrent from session");
        }
        let removed = self.rows.remove(idx);
        if let Err(err) = remove_cached_torrent(&self.data_dir, &removed.record) {
            warn!(error = %short_error(&err), "refused to delete torrent cache");
        }
        self.reconcile_queue().await;
        self.save_rows();
        let lang = self.language;
        if delete_files {
            match owned_folder_for_delete(&removed.record, lang) {
                Ok(folder) => {
                    if folder.is_dir()
                        && let Err(err) = fs::remove_dir_all(&folder)
                    {
                        let text = match lang {
                            Language::Russian => {
                                format!("Не удалось удалить файлы: {}", short_error(&err.into()))
                            }
                            Language::English => {
                                format!("Could not delete the files: {}", short_error(&err.into()))
                            }
                        };
                        self.banner = Some(Banner::error(text));
                    }
                }
                Err(reason) => {
                    let text = match lang {
                        Language::Russian => format!("Файлы не удалены: {reason}"),
                        Language::English => format!("Files were not deleted: {reason}"),
                    };
                    self.banner = Some(Banner::error(text));
                }
            }
        }
    }

    fn publish_snapshot(&mut self) {
        let mut state_changed = false;
        let mut views = Vec::with_capacity(self.rows.len());
        let pending_magnet = self
            .pending_magnet
            .as_ref()
            .map(|pending| pending.label.clone());
        for row in &mut self.rows {
            let handle_opt = row.handle.clone();
            let (
                status,
                speed_bps,
                upload_speed_bps,
                uploaded_bytes,
                peers,
                eta_secs,
                progress_bytes,
                total_bytes,
            ) = match handle_opt {
                Some(handle) => {
                    let stats = handle.stats();
                    let total = if stats.total_bytes > 0 {
                        row.saved_total_bytes = stats.total_bytes;
                        stats.total_bytes
                    } else {
                        row.saved_total_bytes
                    };
                    let (mut speed, mut upload_speed, mut peers) = (0u64, 0u64, 0usize);
                    let mut eta = None;
                    if let Some(live) = &stats.live {
                        speed = live.download_speed.as_bytes();
                        upload_speed = live.upload_speed.as_bytes();
                        peers = live.snapshot.peer_stats.live as usize;
                        let remaining = total.saturating_sub(stats.progress_bytes);
                        if !stats.finished && speed > 0 && remaining > 0 {
                            eta = Some(remaining / speed);
                        }
                    }
                    let status = match stats.state {
                        TorrentStatsState::Initializing { paused: true }
                        | TorrentStatsState::Paused
                            if row.queued =>
                        {
                            TorrentStatus::Queued
                        }
                        TorrentStatsState::Initializing { paused: true } => TorrentStatus::Paused,
                        TorrentStatsState::Initializing { paused: false } => {
                            TorrentStatus::Connecting
                        }
                        TorrentStatsState::Paused if stats.finished && row.auto_paused => {
                            TorrentStatus::Completed
                        }
                        TorrentStatsState::Paused => TorrentStatus::Paused,
                        TorrentStatsState::Error => TorrentStatus::Error(
                            row.restore_error
                                .clone()
                                .or_else(|| stats.error.clone())
                                .unwrap_or_else(|| {
                                    pick(self.language, "Ошибка загрузки", "Download error")
                                        .to_owned()
                                }),
                        ),
                        TorrentStatsState::Live => {
                            let raw = RawStats {
                                live: true,
                                paused: false,
                                finished: stats.finished,
                                error: stats.error.clone(),
                                progress_bytes: stats.progress_bytes,
                                total_bytes: total,
                                speed_bps: speed,
                                upload_speed_bps: upload_speed,
                                peers,
                                eta_secs: eta,
                            };
                            derive_status(&raw)
                        }
                    };
                    if matches!(status, TorrentStatus::Error(_)) && !row.record.had_error {
                        row.record.had_error = true;
                        state_changed = true;
                    }
                    if matches!(status, TorrentStatus::Completed | TorrentStatus::Seeding)
                        && row.record.had_error
                    {
                        row.record.had_error = false;
                        state_changed = true;
                    }
                    if matches!(status, TorrentStatus::Completed | TorrentStatus::Seeding)
                        && !row.record.finished
                    {
                        row.record.finished = true;
                        state_changed = true;
                    }
                    if !matches!(status, TorrentStatus::Downloading) {
                        speed = 0;
                        eta = None;
                    }
                    if !matches!(status, TorrentStatus::Seeding) {
                        upload_speed = 0;
                    }
                    (
                        status,
                        speed,
                        upload_speed,
                        stats.uploaded_bytes,
                        peers,
                        eta,
                        stats.progress_bytes,
                        total,
                    )
                }
                None => {
                    let message = row.restore_error.clone().unwrap_or_else(|| {
                        pick(
                            self.language,
                            "Файл торрента не найден",
                            "Torrent file not found",
                        )
                        .to_owned()
                    });
                    if !row.record.had_error {
                        row.record.had_error = true;
                        state_changed = true;
                    }
                    (
                        TorrentStatus::Error(message),
                        0,
                        0,
                        0,
                        0,
                        None,
                        0,
                        row.saved_total_bytes,
                    )
                }
            };
            // Folder checks are filesystem calls; throttle while visible and
            // skip them entirely while hidden in the tray.
            if !self.ui_hidden && row.folder_checked_at.elapsed() >= Duration::from_secs(2) {
                row.folder_exists = row.record.output_folder.is_dir();
                row.folder_checked_at = Instant::now();
            }
            views.push(TorrentView {
                info_hash: row.record.info_hash.clone(),
                name: row.record.name.clone(),
                total_bytes,
                progress_bytes,
                speed_bps,
                upload_speed_bps,
                uploaded_bytes,
                peers,
                eta_secs,
                status,
                output_folder: row.record.output_folder.clone(),
                folder_exists: row.folder_exists,
                safety: row.safety.clone(),
            });
        }

        let snapshot = EngineSnapshot {
            load: self.load,
            torrents: views,
            pending_add: self.pending_add.as_ref().map(PendingAdd::view),
            pending_magnet,
            banner: self.banner.clone(),
            fatal: self.fatal.clone(),
            download_dir: self.download_dir.clone(),
            tuning_line: self.tuning.footer_line(self.language),
            wake_seq: self.wake_seq,
            lang: self.language,
        };
        let changed = {
            let mut guard = self.snapshot.lock().unwrap();
            if *guard != snapshot {
                *guard = snapshot;
                true
            } else {
                false
            }
        };
        if state_changed {
            self.save_rows();
        }
        if changed {
            (self.on_update)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LoadState, TorrentStatus};
    use crate::store::{PersistedState, TorrentRecord, cache_torrent, load_state, save_state};
    use crate::test_support::{TempDir, write_file};
    use crate::tuning::{HardwareProfile, TuningProfile};
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    fn is_finished(status: &TorrentStatus) -> bool {
        matches!(status, TorrentStatus::Completed | TorrentStatus::Seeding)
    }

    fn wait_until<F>(handle: &EngineHandle, timeout: Duration, pred: F) -> EngineSnapshot
    where
        F: Fn(&EngineSnapshot) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            let snap = handle.snapshot();
            if pred(&snap) {
                return snap;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for snapshot; last: {snap:#?}"
            );
            thread::sleep(Duration::from_millis(40));
        }
    }

    fn tuning_for_test() -> TuningProfile {
        TuningProfile::from_hardware(&HardwareProfile {
            logical_cpus: 4,
            total_ram_mb: 8192,
        })
    }

    fn engine_config(data: &std::path::Path, downloads: &std::path::Path) -> EngineConfig {
        EngineConfig {
            data_dir: data.to_path_buf(),
            download_dir: downloads.to_path_buf(),
            tuning: tuning_for_test(),
            speed: SpeedSettings::default(),
            network: NetworkSettings::default(),
            security: SecuritySettings::default(),
            language: Language::Russian,
        }
    }

    fn add_and_confirm(handle: &EngineHandle, paths: Vec<PathBuf>) {
        handle.send(EngineCommand::AddPaths(paths));
        wait_until(handle, Duration::from_secs(10), |s| s.pending_add.is_some());
        handle.send(EngineCommand::ConfirmAdd);
    }

    struct Tracker {
        addr: SocketAddr,
        stop: Arc<AtomicBool>,
        join: Option<thread::JoinHandle<()>>,
    }

    impl Tracker {
        fn start(peers: Arc<Mutex<Vec<SocketAddr>>>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind tracker");
            let addr = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_thread = stop.clone();
            let join = thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                            let mut buf = [0u8; 4096];
                            let n = stream.read(&mut buf).unwrap_or(0);
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let body = if req.contains("/announce") {
                                let mut raw = Vec::new();
                                for peer in peers.lock().unwrap().iter() {
                                    if let SocketAddr::V4(v4) = peer {
                                        raw.extend_from_slice(&v4.ip().octets());
                                        raw.extend_from_slice(&v4.port().to_be_bytes());
                                    }
                                }
                                let mut body = Vec::new();
                                body.extend_from_slice(b"d8:intervali1e5:peers");
                                body.extend_from_slice(format!("{}:", raw.len()).as_bytes());
                                body.extend_from_slice(&raw);
                                body.push(b'e');
                                body
                            } else {
                                b"not found".to_vec()
                            };
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&body);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                addr,
                stop,
                join: Some(join),
            }
        }
    }

    impl Drop for Tracker {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }

    fn payload_bytes() -> Vec<u8> {
        (0..256 * 1024u32)
            .map(|i| ((i.wrapping_mul(31) ^ (i >> 3)) & 0xff) as u8)
            .collect()
    }

    #[test]
    fn engine_downloads_pauses_restores_and_removes() {
        let tmp = TempDir::new("engine-e2e");
        let seed_root = tmp.join("seed");
        let payload = payload_bytes();
        write_file(&seed_root.join("payload.bin"), &payload);
        let leech_data = tmp.join("leech-data");
        let leech_downloads = tmp.join("leech-downloads");

        let peers = Arc::new(Mutex::new(Vec::new()));
        let tracker = Tracker::start(peers.clone());
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        let (torrent_bytes, info_hash, seed_session) = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Тестовая раздача"),
                    trackers: vec![format!("http://{}/announce", tracker.addr)],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(2),
            )
            .await
            .unwrap();
            let bytes = res.as_bytes().unwrap().to_vec();
            let info_hash = res.info_hash().as_string();
            let session = librqbit::Session::new_with_opts(
                seed_root.clone(),
                librqbit::SessionOptions {
                    dht: None,
                    persistence: None,
                    fastresume: false,
                    listen: Some(librqbit::ListenerOptions {
                        mode: librqbit::ListenerMode::TcpOnly,
                        listen_addr: "127.0.0.1:0".parse().unwrap(),
                        enable_upnp_port_forwarding: false,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            let handle = session
                .add_torrent(
                    librqbit::AddTorrent::from_bytes(bytes.clone()),
                    Some(librqbit::AddTorrentOptions {
                        output_folder: Some(seed_root.to_string_lossy().into_owned()),
                        overwrite: true,
                        ..Default::default()
                    }),
                )
                .await
                .unwrap()
                .into_handle()
                .unwrap();
            handle.wait_until_initialized().await.unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while !handle.stats().finished && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(handle.stats().finished, "seeder did not finish checking");
            let addr = session.listen_addr().expect("seeder listen addr");
            peers.lock().unwrap().push(addr);
            (bytes, info_hash, session)
        });

        let test_torrent = tmp.join("test.torrent");
        write_file(&test_torrent, &torrent_bytes);

        let handle = EngineHandle::spawn(
            engine_config(&leech_data, &leech_downloads),
            Arc::new(|| {}),
        );
        wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready
        });
        handle.send(EngineCommand::AddPaths(vec![test_torrent.clone()]));
        let prompt = wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add.is_some()
        });
        let pending = prompt.pending_add.unwrap();
        assert_eq!(pending.names, vec!["Тестовая раздача"]);
        assert_eq!(pending.folder, leech_downloads);
        assert_eq!(pending.total_bytes, payload.len() as u64);
        assert!(prompt.torrents.is_empty());
        handle.send(EngineCommand::ConfirmAdd);

        let snap = wait_until(&handle, Duration::from_secs(30), |s| {
            s.torrents.iter().any(|t| is_finished(&t.status))
        });
        assert_eq!(snap.torrents.len(), 1);
        let row = &snap.torrents[0];
        assert_eq!(row.info_hash, info_hash);
        assert_eq!(row.name, "Тестовая раздача");
        assert_eq!(row.status, TorrentStatus::Seeding);
        let personal = leech_downloads.join("Тестовая раздача");
        assert_eq!(row.output_folder, personal);
        assert_eq!(
            std::fs::read(personal.join("payload.bin")).unwrap(),
            payload
        );

        let state = load_state(&leech_data);
        assert_eq!(state.torrents.len(), 1);
        assert_eq!(state.torrents[0].info_hash, info_hash);
        assert_eq!(state.torrents[0].output_folder, personal);

        handle.send(EngineCommand::Pause(info_hash.clone()));
        let paused = wait_until(&handle, Duration::from_secs(30), |s| {
            s.torrents.iter().any(|t| t.status == TorrentStatus::Paused)
        });
        assert_eq!(paused.torrents[0].status, TorrentStatus::Paused);

        handle.send(EngineCommand::Resume(info_hash.clone()));
        wait_until(&handle, Duration::from_secs(30), |s| {
            s.torrents.iter().any(|t| is_finished(&t.status))
        });

        handle.shutdown();

        let handle = EngineHandle::spawn(
            engine_config(&leech_data, &leech_downloads),
            Arc::new(|| {}),
        );
        let restored = wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready && s.torrents.iter().any(|t| is_finished(&t.status))
        });
        assert_eq!(restored.torrents.len(), 1);
        assert!(personal.join("payload.bin").is_file());

        handle.send(EngineCommand::Remove {
            info_hash: info_hash.clone(),
            delete_files: false,
        });
        wait_until(&handle, Duration::from_secs(30), |s| s.torrents.is_empty());
        assert!(personal.join("payload.bin").is_file());

        add_and_confirm(&handle, vec![test_torrent.clone()]);
        let again = wait_until(&handle, Duration::from_secs(30), |s| {
            s.torrents.iter().any(|t| is_finished(&t.status))
        });
        let second_folder = leech_downloads.join("Тестовая раздача (2)");
        assert_eq!(again.torrents[0].output_folder, second_folder);
        assert_eq!(
            std::fs::read(second_folder.join("payload.bin")).unwrap(),
            payload
        );
        assert!(personal.join("payload.bin").is_file());

        handle.send(EngineCommand::Remove {
            info_hash: info_hash.clone(),
            delete_files: true,
        });
        wait_until(&handle, Duration::from_secs(30), |s| s.torrents.is_empty());
        assert!(!second_folder.exists());
        assert!(personal.join("payload.bin").is_file());
        handle.shutdown();

        rt.block_on(seed_session.stop());
        drop(tracker);
    }

    #[test]
    fn engine_reports_bad_and_duplicate_files() {
        let tmp = TempDir::new("engine-banners");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let bad = tmp.join("bad.torrent");
        write_file(&bad, b"this is not a torrent");

        let seed_root = tmp.join("seed");
        write_file(&seed_root.join("file.bin"), b"hello rustload");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let bytes = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Offline"),
                    trackers: vec!["http://127.0.0.1:1/announce".to_owned()],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(1),
            )
            .await
            .unwrap();
            res.as_bytes().unwrap().to_vec()
        });
        let valid = tmp.join("valid.torrent");
        write_file(&valid, &bytes);

        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(20), |s| {
            s.load == LoadState::Ready
        });

        handle.send(EngineCommand::AddPaths(vec![bad]));
        let snap = wait_until(&handle, Duration::from_secs(10), |s| {
            s.banner.is_some() && s.pending_add.is_none()
        });
        let banner = snap.banner.unwrap();
        assert!(banner.is_error);
        assert!(banner.text.contains("не открылся"), "{}", banner.text);
        assert!(snap.torrents.is_empty());

        handle.send(EngineCommand::DismissBanner);
        wait_until(&handle, Duration::from_secs(10), |s| s.banner.is_none());

        add_and_confirm(&handle, vec![valid.clone()]);
        let with_one = wait_until(&handle, Duration::from_secs(20), |s| s.torrents.len() == 1);
        let info_hash = with_one.torrents[0].info_hash.clone();

        handle.send(EngineCommand::AddPaths(vec![valid]));
        let duplicate = wait_until(&handle, Duration::from_secs(10), |s| s.banner.is_some());
        let banner = duplicate.banner.unwrap();
        assert_eq!(banner.text, "Этот торрент уже в списке");
        assert_eq!(banner.highlight_hash.as_deref(), Some(info_hash.as_str()));
        assert_eq!(duplicate.torrents.len(), 1);
        assert!(duplicate.pending_add.is_none());

        handle.send(EngineCommand::DismissBanner);
        wait_until(&handle, Duration::from_secs(10), |s| s.banner.is_none());
        handle.shutdown();
    }

    #[test]
    fn folder_prompt_cancel_and_custom_destination() {
        let tmp = TempDir::new("engine-folder-prompt");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let chosen = tmp.join("chosen");
        let seed_root = tmp.join("seed");
        write_file(&seed_root.join("file.bin"), b"hello rustload");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (bytes, hash) = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Папка на выбор"),
                    trackers: vec!["http://127.0.0.1:1/announce".to_owned()],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(1),
            )
            .await
            .unwrap();
            (
                res.as_bytes().unwrap().to_vec(),
                res.info_hash().as_string(),
            )
        });
        let torrent = tmp.join("pick.torrent");
        write_file(&torrent, &bytes);

        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(20), |s| {
            s.load == LoadState::Ready
        });

        handle.send(EngineCommand::AddPaths(vec![torrent.clone()]));
        let snap = wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add.is_some()
        });
        let pending = snap.pending_add.unwrap();
        assert_eq!(pending.folder, downloads);
        assert!(snap.torrents.is_empty());
        assert!(!downloads.exists(), "no folder before confirmation");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !data.join("session").is_dir() {
            assert!(Instant::now() < deadline, "session did not start");
            thread::sleep(Duration::from_millis(40));
        }
        handle.send(EngineCommand::CancelAdd);
        let cancelled = wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add.is_none()
        });
        assert!(cancelled.torrents.is_empty());
        assert!(!downloads.join("Папка на выбор").exists());

        handle.send(EngineCommand::AddPaths(vec![torrent]));
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add.is_some()
        });
        handle.send(EngineCommand::SetPendingFolder(chosen.clone()));
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add
                .as_ref()
                .is_some_and(|p| p.folder == chosen && p.error.is_none())
        });

        let blocker = tmp.join("not-a-folder");
        write_file(&blocker, b"x");
        handle.send(EngineCommand::SetPendingFolder(blocker));
        let invalid = wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add.as_ref().is_some_and(|p| p.error.is_some())
        });
        let pending = invalid.pending_add.unwrap();
        assert_eq!(pending.folder, chosen);
        assert!(pending.error.unwrap().contains("недоступна"));

        handle.send(EngineCommand::SetPendingFolder(chosen.clone()));
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add
                .as_ref()
                .is_some_and(|p| p.folder == chosen && p.error.is_none())
        });
        handle.send(EngineCommand::ConfirmAdd);
        let added = wait_until(&handle, Duration::from_secs(20), |s| {
            s.torrents.len() == 1 && s.pending_add.is_none()
        });
        assert_eq!(added.torrents[0].info_hash, hash);
        let expected = chosen.join("Папка на выбор");
        assert_eq!(added.torrents[0].output_folder, expected);
        let saved = load_state(&data);
        assert_eq!(
            saved.torrents[0].download_root.as_deref(),
            Some(chosen.as_path())
        );

        handle.send(EngineCommand::Remove {
            info_hash: hash,
            delete_files: true,
        });
        wait_until(&handle, Duration::from_secs(10), |s| s.torrents.is_empty());
        assert!(!expected.exists());
        assert!(chosen.is_dir());
        handle.shutdown();
    }

    #[test]
    fn pause_all_and_resume_all_toggle_downloads() {
        let tmp = TempDir::new("engine-pause-all");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let seed_root = tmp.join("seed");
        write_file(&seed_root.join("file.bin"), b"hello rustload");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let bytes = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Offline pause"),
                    trackers: vec!["http://127.0.0.1:1/announce".to_owned()],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(1),
            )
            .await
            .unwrap();
            res.as_bytes().unwrap().to_vec()
        });
        let torrent = tmp.join("pause.torrent");
        write_file(&torrent, &bytes);

        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(20), |s| {
            s.load == LoadState::Ready
        });
        add_and_confirm(&handle, vec![torrent]);
        wait_until(&handle, Duration::from_secs(20), |s| {
            s.torrents.len() == 1 && s.pending_add.is_none()
        });
        handle.send(EngineCommand::PauseAll);
        let paused = wait_until(&handle, Duration::from_secs(10), |s| {
            s.torrents
                .first()
                .is_some_and(|t| t.status == TorrentStatus::Paused)
        });
        assert_eq!(paused.torrents.len(), 1);
        handle.send(EngineCommand::ResumeAll);
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.torrents
                .first()
                .is_some_and(|t| t.status != TorrentStatus::Paused)
        });
        handle.send(EngineCommand::PauseAll);
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.torrents
                .first()
                .is_some_and(|t| t.status == TorrentStatus::Paused)
        });
        handle.shutdown();
    }

    #[test]
    fn shutdown_with_session_is_prompt() {
        let tmp = TempDir::new("engine-shutdown-prompt");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let seed_root = tmp.join("seed");
        write_file(&seed_root.join("file.bin"), b"hello rustload");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let bytes = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Shutdown latency"),
                    trackers: vec!["http://127.0.0.1:1/announce".to_owned()],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(1),
            )
            .await
            .unwrap();
            res.as_bytes().unwrap().to_vec()
        });
        let torrent = tmp.join("shutdown.torrent");
        write_file(&torrent, &bytes);

        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(20), |s| {
            s.load == LoadState::Ready
        });
        add_and_confirm(&handle, vec![torrent]);
        wait_until(&handle, Duration::from_secs(20), |s| {
            s.torrents.len() == 1 && s.pending_add.is_none()
        });
        let started = Instant::now();
        handle.shutdown();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(800),
            "shutdown took {elapsed:?}"
        );
    }

    #[test]
    fn completed_download_reports_sha256() {
        let tmp = TempDir::new("engine-safety-hash");
        let seed_root = tmp.join("seed");
        let payload = payload_bytes();
        write_file(&seed_root.join("payload.bin"), &payload);
        let leech_data = tmp.join("leech-data");
        let leech_downloads = tmp.join("leech-downloads");

        let peers = Arc::new(Mutex::new(Vec::new()));
        let tracker = Tracker::start(peers.clone());
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (torrent_bytes, seed_session) = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Проверка хеша"),
                    trackers: vec![format!("http://{}/announce", tracker.addr)],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(2),
            )
            .await
            .unwrap();
            let bytes = res.as_bytes().unwrap().to_vec();
            let session = librqbit::Session::new_with_opts(
                seed_root.clone(),
                librqbit::SessionOptions {
                    dht: None,
                    persistence: None,
                    fastresume: false,
                    listen: Some(librqbit::ListenerOptions {
                        mode: librqbit::ListenerMode::TcpOnly,
                        listen_addr: "127.0.0.1:0".parse().unwrap(),
                        enable_upnp_port_forwarding: false,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            let handle = session
                .add_torrent(
                    librqbit::AddTorrent::from_bytes(bytes.clone()),
                    Some(librqbit::AddTorrentOptions {
                        output_folder: Some(seed_root.to_string_lossy().into_owned()),
                        overwrite: true,
                        ..Default::default()
                    }),
                )
                .await
                .unwrap()
                .into_handle()
                .unwrap();
            handle.wait_until_initialized().await.unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while !handle.stats().finished && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(handle.stats().finished, "seeder did not finish checking");
            let addr = session.listen_addr().expect("seeder listen addr");
            peers.lock().unwrap().push(addr);
            (bytes, session)
        });
        let torrent = tmp.join("hash.torrent");
        write_file(&torrent, &torrent_bytes);

        let mut cfg = engine_config(&leech_data, &leech_downloads);
        cfg.security.check_after_complete = true;
        let handle = EngineHandle::spawn(cfg, Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready
        });
        add_and_confirm(&handle, vec![torrent]);
        let done = wait_until(&handle, Duration::from_secs(30), |s| {
            s.torrents.iter().any(|t| {
                matches!(
                    t.safety.hashes,
                    Some(HashCheck::Ready(_)) | Some(HashCheck::Failed)
                )
            })
        });
        let row = &done.torrents[0];
        #[cfg(windows)]
        assert!(row.safety.scan.is_some());
        #[cfg(not(windows))]
        assert!(row.safety.scan.is_none());
        let expected =
            crate::update::sha256_file(&leech_downloads.join("Проверка хеша").join("payload.bin"))
                .unwrap();
        match row.safety.hashes.as_ref().unwrap() {
            HashCheck::Ready(digests) => {
                assert_eq!(digests.len(), 1);
                assert_eq!(digests[0].sha256, expected);
                assert!(digests[0].name.ends_with("payload.bin"));
            }
            other => panic!("unexpected hash state: {other:?}"),
        }
        handle.shutdown();
        assert!(load_state(&leech_data).torrents[0].finished);
        let mut cfg = engine_config(&leech_data, &leech_downloads);
        cfg.security.check_after_complete = true;
        let restored_handle = EngineHandle::spawn(cfg, Arc::new(|| {}));
        let restored = wait_until(&restored_handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready && s.torrents.len() == 1
        });
        assert!(restored.torrents[0].safety.hashes.is_none());
        thread::sleep(Duration::from_millis(600));
        let settled = restored_handle.snapshot();
        assert!(
            settled.torrents[0].safety.hashes.is_none(),
            "{:?}",
            settled.torrents[0].safety
        );
        assert!(settled.torrents[0].safety.scan.is_none());
        restored_handle.shutdown();
        rt.block_on(seed_session.stop());
        drop(tracker);
    }

    #[test]
    fn seeding_rules_decide_auto_pause() {
        assert!(should_pause_finished(true, None, 0, 100));
        assert!(!should_pause_finished(false, None, 500, 100));
        assert!(should_pause_finished(false, Some(1.5), 150, 100));
        assert!(!should_pause_finished(false, Some(1.5), 149, 100));
        assert!(!should_pause_finished(false, Some(0.0), 500, 100));
    }

    #[test]
    fn selected_files_only_are_downloaded_and_restored() {
        let tmp = TempDir::new("engine-selected-files");
        let seed_root = tmp.join("seed");
        let keep = payload_bytes();
        let skip = vec![0xA5u8; 64 * 1024];
        write_file(&seed_root.join("keep.bin"), &keep);
        write_file(&seed_root.join("skip.bin"), &skip);
        let leech_data = tmp.join("leech-data");
        let leech_downloads = tmp.join("leech-downloads");

        let peers = Arc::new(Mutex::new(Vec::new()));
        let tracker = Tracker::start(peers.clone());
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (torrent_bytes, info_hash, seed_session) = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Два файла"),
                    trackers: vec![format!("http://{}/announce", tracker.addr)],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(2),
            )
            .await
            .unwrap();
            let bytes = res.as_bytes().unwrap().to_vec();
            let info_hash = res.info_hash().as_string();
            let session = librqbit::Session::new_with_opts(
                seed_root.clone(),
                librqbit::SessionOptions {
                    dht: None,
                    persistence: None,
                    fastresume: false,
                    listen: Some(librqbit::ListenerOptions {
                        mode: librqbit::ListenerMode::TcpOnly,
                        listen_addr: "127.0.0.1:0".parse().unwrap(),
                        enable_upnp_port_forwarding: false,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            let handle = session
                .add_torrent(
                    librqbit::AddTorrent::from_bytes(bytes.clone()),
                    Some(librqbit::AddTorrentOptions {
                        output_folder: Some(seed_root.to_string_lossy().into_owned()),
                        overwrite: true,
                        ..Default::default()
                    }),
                )
                .await
                .unwrap()
                .into_handle()
                .unwrap();
            handle.wait_until_initialized().await.unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while !handle.stats().finished && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(handle.stats().finished, "seeder did not finish checking");
            peers
                .lock()
                .unwrap()
                .push(session.listen_addr().expect("seeder listen addr"));
            (bytes, info_hash, session)
        });
        let torrent = tmp.join("two.torrent");
        write_file(&torrent, &torrent_bytes);

        let handle = EngineHandle::spawn(
            engine_config(&leech_data, &leech_downloads),
            Arc::new(|| {}),
        );
        wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready
        });
        handle.send(EngineCommand::AddPaths(vec![torrent]));
        let prompt = wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add.is_some()
        });
        let pending = prompt.pending_add.unwrap();
        assert_eq!(pending.files.len(), 2);
        assert_eq!(pending.total_bytes, (keep.len() + skip.len()) as u64);
        let skip_index = pending
            .files
            .iter()
            .find(|file| file.name.ends_with("skip.bin"))
            .expect("skip file")
            .file_index;
        let keep_index = pending
            .files
            .iter()
            .find(|file| file.name.ends_with("keep.bin"))
            .expect("keep file")
            .file_index;
        handle.send(EngineCommand::SetPendingFile {
            torrent_index: 0,
            file_index: skip_index,
            selected: false,
        });
        let narrowed = wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add
                .as_ref()
                .is_some_and(|p| p.total_bytes == keep.len() as u64)
        });
        let pending = narrowed.pending_add.unwrap();
        assert!(
            !pending
                .files
                .iter()
                .find(|file| file.file_index == skip_index)
                .unwrap()
                .selected
        );
        assert!(
            pending
                .files
                .iter()
                .find(|file| file.file_index == keep_index)
                .unwrap()
                .selected
        );
        handle.send(EngineCommand::ConfirmAdd);
        let done = wait_until(&handle, Duration::from_secs(30), |s| {
            s.torrents
                .iter()
                .any(|t| t.info_hash == info_hash && is_finished(&t.status))
        });
        let personal = leech_downloads.join("Два файла");
        assert_eq!(done.torrents[0].output_folder, personal);
        assert_eq!(std::fs::read(personal.join("keep.bin")).unwrap(), keep);
        let saved = load_state(&leech_data);
        assert_eq!(saved.torrents[0].only_files, Some(vec![keep_index]));
        handle.shutdown();

        let handle = EngineHandle::spawn(
            engine_config(&leech_data, &leech_downloads),
            Arc::new(|| {}),
        );
        let restored = wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready && s.torrents.iter().any(|t| is_finished(&t.status))
        });
        assert_eq!(restored.torrents.len(), 1);
        assert_eq!(std::fs::read(personal.join("keep.bin")).unwrap(), keep);
        handle.shutdown();
        rt.block_on(seed_session.stop());
        drop(tracker);
    }

    #[test]
    fn restore_handles_missing_cached_torrent() {
        let tmp = TempDir::new("engine-restore");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let seed_root = tmp.join("seed");
        write_file(&seed_root.join("keep.bin"), b"keep me");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (bytes, keep_hash) = rt.block_on(async {
            let res = librqbit::create_torrent(
                &seed_root,
                librqbit::CreateTorrentOptions {
                    name: Some("Целая раздача"),
                    trackers: vec!["http://127.0.0.1:1/announce".to_owned()],
                    piece_length: Some(16384),
                },
                &librqbit::spawn_utils::BlockingSpawner::new(1),
            )
            .await
            .unwrap();
            let bytes = res.as_bytes().unwrap().to_vec();
            (bytes, res.info_hash().as_string())
        });

        let keep_folder = downloads.join("Целая раздача");
        let cached = cache_torrent(&data, &keep_hash, &bytes).unwrap();
        let state = PersistedState {
            torrents: vec![
                TorrentRecord {
                    info_hash: keep_hash.clone(),
                    name: "Целая раздача".to_owned(),
                    output_folder: keep_folder.clone(),
                    torrent_file: cached,
                    paused: true,
                    had_error: false,
                    auto_paused: false,
                    download_root: Some(downloads.clone()),
                    only_files: None,
                    finished: false,
                },
                TorrentRecord {
                    info_hash: "deadbeef".to_owned(),
                    name: "Пропавшая".to_owned(),
                    output_folder: downloads.join("Пропавшая"),
                    torrent_file: "torrents/deadbeef.torrent".to_owned(),
                    paused: false,
                    had_error: false,
                    auto_paused: false,
                    download_root: None,
                    only_files: None,
                    finished: false,
                },
            ],
        };
        save_state(&data, &state).unwrap();

        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        let snap = wait_until(&handle, Duration::from_secs(20), |s| {
            s.load == LoadState::Ready && s.torrents.len() == 2
        });
        assert!(snap.fatal.is_none());
        assert_eq!(snap.torrents[0].info_hash, keep_hash);
        assert_eq!(snap.torrents[1].info_hash, "deadbeef");
        assert_eq!(
            snap.torrents[1].status,
            TorrentStatus::Error("Файл торрента не найден".to_owned())
        );
        assert_ne!(
            snap.torrents[0].status,
            TorrentStatus::Error("Файл торрента не найден".to_owned())
        );

        let paused = wait_until(&handle, Duration::from_secs(20), |s| {
            s.torrents
                .iter()
                .any(|t| t.info_hash == keep_hash && t.status == TorrentStatus::Paused)
        });
        assert_eq!(paused.torrents.len(), 2);

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let saved = load_state(&data);
            let bad = saved
                .torrents
                .iter()
                .find(|t| t.info_hash == "deadbeef")
                .unwrap();
            if bad.had_error {
                break;
            }
            assert!(Instant::now() < deadline, "had_error was not persisted");
            thread::sleep(Duration::from_millis(40));
        }

        handle.send(EngineCommand::Retry("deadbeef".to_owned()));
        let snap = wait_until(&handle, Duration::from_secs(10), |s| s.banner.is_some());
        let banner = snap.banner.unwrap();
        assert!(banner.is_error);
        assert!(banner.text.contains("не найден"), "{}", banner.text);

        handle.send(EngineCommand::Wake);
        wait_until(&handle, Duration::from_secs(10), |s| s.wake_seq >= 1);
        handle.shutdown();
    }

    #[test]
    fn queue_planner_keeps_active_and_fills_fifo() {
        let c = |is_candidate: bool, active: bool, order: u64| QueueCandidate {
            is_candidate,
            active,
            order,
        };
        let rows = [
            c(true, false, 3),
            c(true, true, 1),
            c(true, false, 2),
            c(false, true, 0),
        ];
        assert_eq!(
            plan_queue(1, &rows),
            vec![
                QueueAction::None,
                QueueAction::None,
                QueueAction::None,
                QueueAction::None
            ]
        );
        assert_eq!(
            plan_queue(2, &rows),
            vec![
                QueueAction::None,
                QueueAction::None,
                QueueAction::Resume,
                QueueAction::None
            ]
        );
        assert_eq!(
            plan_queue(0, &rows),
            vec![
                QueueAction::Resume,
                QueueAction::None,
                QueueAction::Resume,
                QueueAction::None
            ]
        );

        let two_active = [c(true, true, 5), c(true, true, 2), c(true, false, 1)];
        assert_eq!(
            plan_queue(1, &two_active),
            vec![QueueAction::Pause, QueueAction::None, QueueAction::None]
        );
        assert_eq!(
            plan_queue(2, &two_active),
            vec![QueueAction::None, QueueAction::None, QueueAction::None]
        );
        assert_eq!(
            plan_queue(3, &two_active),
            vec![QueueAction::None, QueueAction::None, QueueAction::Resume]
        );
    }

    async fn spawn_test_seeder(
        root: &std::path::Path,
        name: &str,
        file_name: &str,
        payload: &[u8],
        tracker_addr: SocketAddr,
        peers: &Arc<Mutex<Vec<SocketAddr>>>,
    ) -> (Vec<u8>, String, Arc<Session>) {
        std::fs::create_dir_all(root).unwrap();
        write_file(&root.join(file_name), payload);
        let res = librqbit::create_torrent(
            root,
            librqbit::CreateTorrentOptions {
                name: Some(name),
                trackers: vec![format!("http://{tracker_addr}/announce")],
                piece_length: Some(16384),
            },
            &librqbit::spawn_utils::BlockingSpawner::new(1),
        )
        .await
        .unwrap();
        let bytes = res.as_bytes().unwrap().to_vec();
        let info_hash = res.info_hash().as_string();
        let session = Session::new_with_opts(
            root.to_path_buf(),
            SessionOptions {
                dht: None,
                persistence: None,
                fastresume: false,
                listen: Some(ListenerOptions {
                    mode: ListenerMode::TcpOnly,
                    listen_addr: "127.0.0.1:0".parse().unwrap(),
                    enable_upnp_port_forwarding: false,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let handle = session
            .add_torrent(
                AddTorrent::from_bytes(bytes.clone()),
                Some(AddTorrentOptions {
                    output_folder: Some(root.to_string_lossy().into_owned()),
                    overwrite: true,
                    ..Default::default()
                }),
            )
            .await
            .unwrap()
            .into_handle()
            .unwrap();
        handle.wait_until_initialized().await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !handle.stats().finished && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            handle.stats().finished,
            "test seeder did not finish checking"
        );
        let addr = session.listen_addr().expect("seeder listen addr");
        peers.lock().unwrap().push(addr);
        (bytes, info_hash, session)
    }

    #[test]
    fn queue_limit_one_runs_second_when_first_finishes() {
        let tmp = TempDir::new("engine-queue");
        let peers = Arc::new(Mutex::new(Vec::new()));
        let tracker = Tracker::start(peers.clone());
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let payload_a = vec![0x1bu8; 96 * 1024];
        let payload_b = vec![0x2du8; 96 * 1024];
        let (bytes_a, hash_a, seed_a, bytes_b, hash_b, seed_b) = rt.block_on(async {
            let (bytes_a, hash_a, seed_a) = spawn_test_seeder(
                &tmp.join("seed-a"),
                "Queue A",
                "a.bin",
                &payload_a,
                tracker.addr,
                &peers,
            )
            .await;
            let (bytes_b, hash_b, seed_b) = spawn_test_seeder(
                &tmp.join("seed-b"),
                "Queue B",
                "b.bin",
                &payload_b,
                tracker.addr,
                &peers,
            )
            .await;
            (bytes_a, hash_a, seed_a, bytes_b, hash_b, seed_b)
        });
        let torrent_a = tmp.join("a.torrent");
        let torrent_b = tmp.join("b.torrent");
        write_file(&torrent_a, &bytes_a);
        write_file(&torrent_b, &bytes_b);

        let data = tmp.join("leech-data");
        let downloads = tmp.join("leech-downloads");
        let mut cfg = engine_config(&data, &downloads);
        cfg.speed.max_active_downloads = 1;
        let handle = EngineHandle::spawn(cfg, Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready
        });
        handle.send(EngineCommand::AddPaths(vec![torrent_a, torrent_b]));
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_add
                .as_ref()
                .is_some_and(|pending| pending.names.len() == 2)
        });
        handle.send(EngineCommand::ConfirmAdd);
        let queued = wait_until(&handle, Duration::from_secs(30), |s| {
            s.torrents.len() == 2
                && s.torrents
                    .iter()
                    .any(|t| t.info_hash == hash_b && t.status == TorrentStatus::Queued)
                && s.torrents
                    .iter()
                    .any(|t| t.info_hash == hash_a && t.status != TorrentStatus::Queued)
        });
        let row_b = queued
            .torrents
            .iter()
            .find(|t| t.info_hash == hash_b)
            .unwrap();
        let row_a = queued
            .torrents
            .iter()
            .find(|t| t.info_hash == hash_a)
            .unwrap();
        assert_eq!(row_b.name, "Queue B");
        assert_eq!(row_a.name, "Queue A");
        assert!(
            queued
                .torrents
                .iter()
                .all(|t| t.info_hash != hash_b || t.name == "Queue B")
        );
        let state = load_state(&data);
        assert_eq!(state.torrents.len(), 2);
        assert!(state.torrents.iter().all(|record| !record.paused));

        let finished = wait_until(&handle, Duration::from_secs(60), |s| {
            s.torrents.len() == 2 && s.torrents.iter().all(|t| is_finished(&t.status))
        });
        assert!(
            finished
                .torrents
                .iter()
                .all(|t| t.status == TorrentStatus::Seeding)
        );
        assert_eq!(
            std::fs::read(downloads.join("Queue A").join("a.bin")).unwrap(),
            payload_a
        );
        assert_eq!(
            std::fs::read(downloads.join("Queue B").join("b.bin")).unwrap(),
            payload_b
        );
        handle.shutdown();
        rt.block_on(seed_a.stop());
        rt.block_on(seed_b.stop());
        drop(tracker);
    }

    #[test]
    fn magnet_link_resolves_metadata_and_downloads() {
        let tmp = TempDir::new("engine-magnet");
        let peers = Arc::new(Mutex::new(Vec::new()));
        let tracker = Tracker::start(peers.clone());
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let payload = vec![0x5au8; 64 * 1024];
        let (_bytes, hash, seed) = rt.block_on(spawn_test_seeder(
            &tmp.join("seed"),
            "Magnet Test",
            "data.bin",
            &payload,
            tracker.addr,
            &peers,
        ));
        let magnet = format!(
            "magnet:?xt=urn:btih:{hash}&dn=Magnet%20Test&tr=http://{}/announce",
            tracker.addr
        );
        let data = tmp.join("leech-data");
        let downloads = tmp.join("leech-downloads");
        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready
        });
        handle.send(EngineCommand::AddMagnet(magnet));
        let prompt = wait_until(&handle, Duration::from_secs(30), |s| {
            s.pending_magnet.is_none()
                && s.pending_add
                    .as_ref()
                    .is_some_and(|pending| pending.names == vec!["Magnet Test"])
        });
        let pending = prompt.pending_add.unwrap();
        assert!(
            pending
                .files
                .iter()
                .any(|file| file.name == "data.bin" && file.selected)
        );
        handle.send(EngineCommand::ConfirmAdd);
        let finished = wait_until(&handle, Duration::from_secs(60), |s| {
            s.torrents
                .iter()
                .any(|t| t.info_hash == hash && is_finished(&t.status))
        });
        assert_eq!(finished.torrents.len(), 1);
        assert_eq!(
            std::fs::read(downloads.join("Magnet Test").join("data.bin")).unwrap(),
            payload
        );
        handle.shutdown();
        rt.block_on(seed.stop());
        drop(tracker);
    }

    #[test]
    fn cancel_magnet_clears_pending_lookup() {
        let tmp = TempDir::new("engine-magnet-cancel");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(30), |s| {
            s.load == LoadState::Ready
        });
        handle.send(EngineCommand::AddMagnet(
            "magnet:?xt=urn:btih:0000000000000000000000000000000000000001&dn=No%20Peers".to_owned(),
        ));
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_magnet.as_deref() == Some("No Peers")
        });
        handle.send(EngineCommand::CancelMagnet);
        wait_until(&handle, Duration::from_secs(10), |s| {
            s.pending_magnet.is_none()
        });
        handle.shutdown();
    }

    #[test]
    fn tick_delay_adapts_to_activity_and_tray() {
        assert_eq!(tick_delay(true, false, false), Duration::from_secs(60));
        assert_eq!(tick_delay(true, false, true), Duration::from_secs(60));
        assert_eq!(tick_delay(false, true, false), Duration::from_secs(60));
        assert_eq!(tick_delay(true, true, false), Duration::from_millis(250));
        assert_eq!(tick_delay(true, true, true), Duration::from_millis(1000));
    }

    #[test]
    fn session_options_apply_speed_tuning() {
        let tuning = tuning_for_test();
        let speed = SpeedSettings {
            download_limit_kbps: 1024,
            upload_limit_kbps: 256,
            ..Default::default()
        };
        let opts = session_options(
            Path::new("."),
            &tuning,
            &speed,
            &NetworkSettings::default(),
            0,
        );
        assert_eq!(
            opts.ratelimits.download_bps.map(|v| v.get()),
            Some(1024 * 1024)
        );
        assert_eq!(
            opts.ratelimits.upload_bps.map(|v| v.get()),
            Some(256 * 1024)
        );
        assert_eq!(opts.peer_limit, Some(tuning.peer_limit));
        assert_eq!(opts.concurrent_init_limit, Some(tuning.concurrent_init));
        assert_eq!(opts.runtime_worker_threads, Some(tuning.blocking_threads));
        let peer_opts = opts
            .connect
            .as_ref()
            .and_then(|connect| connect.peer_opts)
            .expect("peer options");
        assert_eq!(peer_opts.max_request_window, None);
        assert_eq!(
            peer_opts.connect_timeout,
            Some(Duration::from_secs(tuning.connect_timeout_secs))
        );
    }

    #[test]
    fn session_options_apply_network_settings() {
        let tuning = tuning_for_test();
        let speed = SpeedSettings::default();
        let network = NetworkSettings {
            listen_port: Some(51413),
            proxy_url: Some("socks5://user:pass@127.0.0.1:1080".to_owned()),
            upnp: false,
        };
        let opts = session_options(Path::new("."), &tuning, &speed, &network, 51413);
        let listen = opts.listen.expect("listen options");
        assert!(!listen.enable_upnp_port_forwarding);
        assert_eq!(listen.listen_addr.port(), 51413);
        let connect = opts.connect.expect("connect options");
        assert_eq!(
            connect.proxy_url.as_deref(),
            Some("socks5://user:pass@127.0.0.1:1080")
        );
        let auto = NetworkSettings::default();
        let opts = session_options(Path::new("."), &tuning, &speed, &auto, 42413);
        let listen = opts.listen.expect("listen options");
        assert!(listen.enable_upnp_port_forwarding);
        assert!(opts.connect.and_then(|c| c.proxy_url).is_none());
    }

    #[test]
    fn fresh_engine_defers_session_until_first_torrent() {
        let tmp = TempDir::new("engine-lazy-session");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        let snap = wait_until(&handle, Duration::from_secs(10), |s| {
            s.load == LoadState::Ready
        });
        assert!(snap.torrents.is_empty());
        assert!(snap.fatal.is_none());
        assert!(!data.join("session").exists());
        assert!(!data.join("dht.json").exists());
        handle.send(EngineCommand::Wake);
        wait_until(&handle, Duration::from_secs(5), |s| s.wake_seq >= 1);
        assert!(!data.join("session").exists());
        handle.shutdown();
    }

    #[test]
    fn short_error_hides_internal_paths() {
        let err = anyhow::anyhow!("Отказано в доступе")
            .context(r"не удалось создать папку C:\Users\John Doe\AppData\Local\RustLoad");
        let text = short_error(&err);
        assert!(!text.contains("C:\\"), "{text}");
        assert!(!text.contains("John"), "{text}");
        assert!(text.starts_with("не удалось создать папку"), "{text}");

        let quoted = anyhow::anyhow!(r#"failed to open "D:\Secret Files\a.torrent" for reading"#);
        let text = short_error(&quoted);
        assert!(!text.contains("Secret"), "{text}");
        assert!(text.contains("failed to open"), "{text}");
        assert!(text.contains("for reading"), "{text}");

        let plain = anyhow::anyhow!("путь занят файлом, а не папкой");
        assert_eq!(short_error(&plain), "путь занят файлом, а не папкой");
    }

    #[test]
    fn remove_refuses_unconfirmed_output_folder() {
        let tmp = TempDir::new("engine-remove-guard");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let outside = tmp.join("outside");
        let sentinel = outside.join("sentinel.txt");
        write_file(&sentinel, b"keep me");
        save_state(
            &data,
            &PersistedState {
                torrents: vec![TorrentRecord {
                    info_hash: "deadbeef".to_owned(),
                    name: "Чужое".to_owned(),
                    output_folder: outside.clone(),
                    torrent_file: "torrents/deadbeef.torrent".to_owned(),
                    paused: false,
                    had_error: false,
                    auto_paused: false,
                    download_root: Some(downloads.clone()),
                    only_files: None,
                    finished: false,
                }],
            },
        )
        .unwrap();

        let handle = EngineHandle::spawn(engine_config(&data, &downloads), Arc::new(|| {}));
        wait_until(&handle, Duration::from_secs(20), |s| {
            s.load == LoadState::Ready && s.torrents.len() == 1
        });
        handle.send(EngineCommand::Remove {
            info_hash: "deadbeef".to_owned(),
            delete_files: true,
        });
        let snap = wait_until(&handle, Duration::from_secs(10), |s| s.torrents.is_empty());
        assert!(sentinel.is_file(), "foreign folder must not be deleted");
        let banner = snap.banner.expect("refusal banner expected");
        assert!(banner.is_error);
        assert!(banner.text.contains("не удалены"), "{}", banner.text);
        handle.shutdown();
    }

    #[test]
    fn fatal_data_dir_can_be_retried() {
        let tmp = TempDir::new("engine-fatal-data");
        let data_path = tmp.join("data-blocked");
        write_file(&data_path, b"x");
        let downloads = tmp.join("downloads");
        let handle = EngineHandle::spawn(engine_config(&data_path, &downloads), Arc::new(|| {}));
        let snap = wait_until(&handle, Duration::from_secs(10), |s| {
            s.load == LoadState::Ready
        });
        let fatal = snap.fatal.expect("fatal error expected");
        assert_eq!(fatal.title, "Не удалось открыть данные RustLoad");
        assert!(!fatal.can_change_folder);
        assert!(snap.torrents.is_empty());

        fs::remove_file(&data_path).unwrap();
        handle.send(EngineCommand::RetryStartup);
        let snap = wait_until(&handle, Duration::from_secs(20), |s| {
            s.load == LoadState::Ready && s.fatal.is_none()
        });
        assert!(data_path.is_dir());
        assert!(snap.banner.is_none());
        handle.shutdown();
    }
}
