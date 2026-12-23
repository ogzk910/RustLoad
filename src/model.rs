use std::path::PathBuf;

use crate::i18n::Language;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckState {
    Running,
    Clean,
    Threats,
    Unavailable,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDigest {
    pub name: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HashCheck {
    Running,
    Ready(Vec<FileDigest>),
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SafetyView {
    pub scan: Option<CheckState>,
    pub hashes: Option<HashCheck>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TorrentStatus {
    Connecting,
    SearchingPeers,
    Downloading,
    Seeding,
    Queued,
    Paused,
    Completed,
    Error(String),
}

impl TorrentStatus {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Connecting | Self::SearchingPeers | Self::Downloading
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TorrentView {
    pub info_hash: String,
    pub name: String,
    pub total_bytes: u64,
    pub progress_bytes: u64,
    pub speed_bps: u64,
    pub upload_speed_bps: u64,
    pub uploaded_bytes: u64,
    pub peers: usize,
    pub eta_secs: Option<u64>,
    pub status: TorrentStatus,
    pub output_folder: PathBuf,
    pub folder_exists: bool,
    pub safety: SafetyView,
}

impl TorrentView {
    pub fn fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.progress_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }

    pub fn ratio(&self) -> f64 {
        self.uploaded_bytes as f64 / self.progress_bytes.max(1) as f64
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawStats {
    pub live: bool,
    pub paused: bool,
    pub finished: bool,
    pub error: Option<String>,
    pub progress_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers: usize,
    pub eta_secs: Option<u64>,
}

pub fn derive_status(raw: &RawStats) -> TorrentStatus {
    if raw.finished {
        if raw.live && !raw.paused {
            TorrentStatus::Seeding
        } else {
            TorrentStatus::Completed
        }
    } else if let Some(error) = &raw.error {
        TorrentStatus::Error(error.clone())
    } else if raw.paused {
        TorrentStatus::Paused
    } else if !raw.live {
        TorrentStatus::Connecting
    } else if raw.speed_bps == 0 {
        TorrentStatus::SearchingPeers
    } else {
        TorrentStatus::Downloading
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub is_error: bool,
    pub text: String,
    pub highlight_hash: Option<String>,
}

impl Banner {
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            is_error: true,
            text: text.into(),
            highlight_hash: None,
        }
    }

    pub fn info(text: impl Into<String>) -> Self {
        Self {
            is_error: false,
            text: text.into(),
            highlight_hash: None,
        }
    }

    pub fn highlight(text: impl Into<String>, info_hash: impl Into<String>) -> Self {
        Self {
            is_error: false,
            text: text.into(),
            highlight_hash: Some(info_hash.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FatalError {
    pub title: String,
    pub message: String,
    pub can_change_folder: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFileView {
    pub torrent_index: usize,
    pub file_index: usize,
    pub name: String,
    pub length: u64,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingAddView {
    pub names: Vec<String>,
    pub total_bytes: u64,
    pub all_total_bytes: u64,
    pub folder: PathBuf,
    pub error: Option<String>,
    pub files: Vec<PendingFileView>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadState {
    #[default]
    Restoring,
    Ready,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EngineSnapshot {
    pub load: LoadState,
    pub torrents: Vec<TorrentView>,
    pub pending_add: Option<PendingAddView>,
    pub pending_magnet: Option<String>,
    pub banner: Option<Banner>,
    pub fatal: Option<FatalError>,
    pub download_dir: PathBuf,
    pub tuning_line: String,
    pub wake_seq: u64,
    pub lang: Language,
}

impl Default for EngineSnapshot {
    fn default() -> Self {
        Self {
            load: LoadState::Restoring,
            torrents: Vec::new(),
            pending_add: None,
            pending_magnet: None,
            banner: None,
            fatal: None,
            download_dir: PathBuf::new(),
            tuning_line: String::new(),
            wake_seq: 0,
            lang: Language::Russian,
        }
    }
}

impl EngineSnapshot {
    pub fn is_active(&self) -> bool {
        self.torrents.iter().any(|t| t.status.is_active())
    }

    pub fn total_speed_bps(&self) -> u64 {
        self.torrents
            .iter()
            .filter(|t| matches!(t.status, TorrentStatus::Downloading))
            .map(|t| t.speed_bps)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn raw() -> RawStats {
        RawStats {
            live: true,
            paused: false,
            finished: false,
            error: None,
            progress_bytes: 50,
            total_bytes: 100,
            speed_bps: 1024,
            upload_speed_bps: 0,
            peers: 3,
            eta_secs: Some(5),
        }
    }

    fn view(hash: &str, status: TorrentStatus, speed_bps: u64) -> TorrentView {
        TorrentView {
            info_hash: hash.to_owned(),
            name: hash.to_owned(),
            total_bytes: 100,
            progress_bytes: 50,
            speed_bps,
            upload_speed_bps: 0,
            uploaded_bytes: 0,
            peers: 2,
            eta_secs: None,
            status,
            output_folder: PathBuf::from("C:/Downloads/x"),
            folder_exists: true,
            safety: SafetyView::default(),
        }
    }

    #[test]
    fn derives_status_in_priority_order() {
        let mut r = raw();
        assert_eq!(derive_status(&r), TorrentStatus::Downloading);

        r.speed_bps = 0;
        assert_eq!(derive_status(&r), TorrentStatus::SearchingPeers);

        r.live = false;
        assert_eq!(derive_status(&r), TorrentStatus::Connecting);

        r.paused = true;
        assert_eq!(derive_status(&r), TorrentStatus::Paused);

        r.error = Some("диск переполнен".to_owned());
        assert_eq!(
            derive_status(&r),
            TorrentStatus::Error("диск переполнен".to_owned())
        );

        r.finished = true;
        assert_eq!(derive_status(&r), TorrentStatus::Completed);
    }

    #[test]
    fn finished_live_torrent_is_seeding_and_ratio_uses_progress() {
        let mut r = raw();
        r.finished = true;
        r.live = true;
        r.paused = false;
        r.speed_bps = 0;
        r.upload_speed_bps = 2048;
        assert_eq!(derive_status(&r), TorrentStatus::Seeding);

        r.live = false;
        assert_eq!(derive_status(&r), TorrentStatus::Completed);
        r.live = true;
        r.paused = true;
        assert_eq!(derive_status(&r), TorrentStatus::Completed);

        let mut v = view("a", TorrentStatus::Seeding, 0);
        v.progress_bytes = 100;
        v.uploaded_bytes = 150;
        v.upload_speed_bps = 2048;
        assert!((v.ratio() - 1.5).abs() < f64::EPSILON);
        assert!(!TorrentStatus::Seeding.is_active());
        assert!(!TorrentStatus::Queued.is_active());
    }

    #[test]
    fn snapshot_totals_and_activity() {
        let snapshot = EngineSnapshot {
            load: LoadState::Ready,
            torrents: vec![
                view("a", TorrentStatus::Downloading, 100),
                view("b", TorrentStatus::Downloading, 50),
                view("c", TorrentStatus::SearchingPeers, 999),
                view("d", TorrentStatus::Paused, 999),
                view("e", TorrentStatus::Completed, 999),
                view("f", TorrentStatus::Error("x".into()), 999),
            ],
            pending_add: None,
            pending_magnet: None,
            banner: None,
            fatal: None,
            download_dir: PathBuf::from("C:/Downloads"),
            tuning_line: "Авторежим · 4 потока · до 80 пиров".to_owned(),
            wake_seq: 0,
            lang: Language::Russian,
        };
        assert_eq!(snapshot.total_speed_bps(), 150);
        assert!(snapshot.is_active());

        let idle = EngineSnapshot {
            torrents: vec![
                view("d", TorrentStatus::Paused, 0),
                view("e", TorrentStatus::Completed, 0),
            ],
            ..snapshot
        };
        assert!(!idle.is_active());
        assert_eq!(idle.total_speed_bps(), 0);

        for status in [
            TorrentStatus::Connecting,
            TorrentStatus::SearchingPeers,
            TorrentStatus::Downloading,
        ] {
            assert!(status.is_active(), "{status:?}");
        }
        for status in [
            TorrentStatus::Paused,
            TorrentStatus::Completed,
            TorrentStatus::Error("x".into()),
        ] {
            assert!(!status.is_active(), "{status:?}");
        }
    }

    #[test]
    fn fraction_is_clamped() {
        let mut v = view("a", TorrentStatus::Downloading, 1);
        v.progress_bytes = 50;
        v.total_bytes = 100;
        assert!((v.fraction() - 0.5).abs() < f32::EPSILON);
        v.progress_bytes = 500;
        assert_eq!(v.fraction(), 1.0);
        v.total_bytes = 0;
        assert_eq!(v.fraction(), 0.0);
    }
}
