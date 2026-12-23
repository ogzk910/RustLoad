use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::i18n::{Language, system_language};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    Dark,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SpeedSettings {
    /// 0 means unlimited. Values are in KiB/s.
    pub download_limit_kbps: u32,
    pub upload_limit_kbps: u32,
    pub stop_seed_ratio: Option<f64>,
    pub pause_on_complete: bool,
    /// 0 means unlimited. Limits how many unfinished downloads run at once.
    pub max_active_downloads: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct NetworkSettings {
    /// None uses 42413, then any free port. Some(port) uses that exact port first.
    pub listen_port: Option<u16>,
    /// Optional socks5://[user:pass@]host:port proxy for peers and trackers.
    pub proxy_url: Option<String>,
    pub upnp: bool,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            listen_port: None,
            proxy_url: None,
            upnp: true,
        }
    }
}

impl NetworkSettings {
    pub fn sanitized(mut self) -> Self {
        if self.listen_port == Some(0) {
            self.listen_port = None;
        }
        self.proxy_url = self
            .proxy_url
            .take()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        self
    }
}

impl SpeedSettings {
    pub fn sanitized(mut self) -> Self {
        if let Some(ratio) = self.stop_seed_ratio
            && (!ratio.is_finite() || ratio <= 0.0)
        {
            self.stop_seed_ratio = None;
        }
        self.max_active_downloads = self.max_active_downloads.min(100);
        self
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SecuritySettings {
    /// Off by default: compute SHA-256 and run Microsoft Defender after completion.
    pub check_after_complete: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct BehaviorSettings {
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub auto_check_updates: bool,
}

impl Default for BehaviorSettings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            start_minimized: false,
            auto_check_updates: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct WindowPlacement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Config {
    pub download_dir: PathBuf,
    pub theme: ThemeChoice,
    #[serde(default = "system_language")]
    pub language: Language,
    #[serde(default)]
    pub speed: SpeedSettings,
    #[serde(default)]
    pub behavior: BehaviorSettings,
    #[serde(default)]
    pub network: NetworkSettings,
    #[serde(default)]
    pub security: SecuritySettings,
    #[serde(default)]
    pub window: Option<WindowPlacement>,
    #[serde(default)]
    pub whats_new_seen: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TorrentRecord {
    pub info_hash: String,
    pub name: String,
    pub output_folder: PathBuf,
    pub torrent_file: String,
    pub paused: bool,
    pub had_error: bool,
    #[serde(default)]
    pub auto_paused: bool,
    #[serde(default)]
    pub download_root: Option<PathBuf>,
    #[serde(default)]
    pub only_files: Option<Vec<usize>>,
    #[serde(default)]
    pub finished: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct PersistedState {
    pub torrents: Vec<TorrentRecord>,
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("не удалось создать папку {}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    let tmp = path.with_file_name(format!("{file_name}.tmp"));
    fs::write(&tmp, bytes).with_context(|| format!("не удалось записать {}", tmp.display()))?;
    if let Err(first_err) = fs::rename(&tmp, path) {
        if path.exists() {
            fs::remove_file(path).ok();
            fs::rename(&tmp, path).with_context(|| {
                let _ = fs::remove_file(&tmp);
                format!("не удалось заменить {}", path.display())
            })?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(first_err)
                .with_context(|| format!("не удалось заменить {}", path.display()));
        }
    }
    Ok(())
}

pub fn system_theme() -> ThemeChoice {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        let value = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"));
        match value {
            Ok(1) => ThemeChoice::Light,
            _ => ThemeChoice::Dark,
        }
    }
    #[cfg(not(windows))]
    {
        ThemeChoice::Dark
    }
}

pub fn load_config(data_dir: &Path, defaults: Config) -> Config {
    let path = data_dir.join("config.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return defaults;
    };
    serde_json::from_str(&text).unwrap_or(defaults)
}

pub fn save_config(data_dir: &Path, cfg: &Config) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(cfg).context("не удалось сериализовать конфиг")?;
    atomic_write(&data_dir.join("config.json"), &bytes)
}

/// Persists the update check preference written by the installer.
pub fn set_auto_check_updates(
    data_dir: &Path,
    default_download_dir: &Path,
    enabled: bool,
) -> Result<()> {
    let defaults = Config {
        download_dir: default_download_dir.to_path_buf(),
        theme: system_theme(),
        language: system_language(),
        speed: SpeedSettings::default(),
        behavior: BehaviorSettings::default(),
        network: NetworkSettings::default(),
        security: SecuritySettings::default(),
        window: None,
        whats_new_seen: None,
    };
    let mut cfg = load_config(data_dir, defaults);
    cfg.behavior.auto_check_updates = enabled;
    save_config(data_dir, &cfg)
}

pub fn load_state(data_dir: &Path) -> PersistedState {
    let path = data_dir.join("state.json");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => return PersistedState::default(),
    };
    match serde_json::from_str(&text) {
        Ok(state) => state,
        Err(_) => {
            let backup = data_dir.join("state.json.bak");
            if backup.exists() {
                let _ = fs::remove_file(&backup);
            }
            let _ = fs::rename(&path, &backup);
            PersistedState::default()
        }
    }
}

pub fn save_state(data_dir: &Path, state: &PersistedState) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(state).context("не удалось сериализовать состояние")?;
    atomic_write(&data_dir.join("state.json"), &bytes)
}

fn valid_hash(info_hash: &str) -> bool {
    !info_hash.is_empty()
        && info_hash.len() <= 128
        && info_hash.chars().all(|c| c.is_ascii_alphanumeric())
}

pub fn cache_torrent(data_dir: &Path, info_hash: &str, bytes: &[u8]) -> Result<String> {
    if !valid_hash(info_hash) {
        bail!("некорректный info hash");
    }
    let relative = format!("torrents/{info_hash}.torrent");
    atomic_write(
        &data_dir
            .join("torrents")
            .join(format!("{info_hash}.torrent")),
        bytes,
    )?;
    Ok(relative)
}

fn cached_torrent_path(data_dir: &Path, record: &TorrentRecord) -> Result<PathBuf> {
    let rel = Path::new(&record.torrent_file);
    if rel.is_absolute() {
        bail!("путь к кэшу торрента должен быть относительным");
    }
    let mut components = rel.components();
    match components.next() {
        Some(Component::Normal(first)) if first == "torrents" => {}
        _ => bail!("некорректный путь к кэшу торрента"),
    }
    let mut normal_count = 1;
    for component in components {
        match component {
            Component::Normal(_) => normal_count += 1,
            _ => bail!("некорректный путь к кэшу торрента"),
        }
    }
    if normal_count != 2 {
        bail!("некорректный путь к кэшу торрента");
    }
    Ok(data_dir.join(rel))
}

pub fn read_cached_torrent(data_dir: &Path, record: &TorrentRecord) -> Result<Vec<u8>> {
    let path = cached_torrent_path(data_dir, record)?;
    fs::read(&path).with_context(|| format!("не удалось прочитать {}", path.display()))
}

pub fn remove_cached_torrent(data_dir: &Path, record: &TorrentRecord) -> Result<()> {
    let path = cached_torrent_path(data_dir, record)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("не удалось удалить {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, write_file};
    use std::fs;
    use std::path::PathBuf;

    fn record(info_hash: &str, name: &str) -> TorrentRecord {
        TorrentRecord {
            info_hash: info_hash.to_owned(),
            name: name.to_owned(),
            output_folder: PathBuf::from(format!("C:/Downloads/{name}")),
            torrent_file: format!("torrents/{info_hash}.torrent"),
            paused: false,
            had_error: false,
            auto_paused: false,
            download_root: None,
            only_files: None,
            finished: false,
        }
    }

    fn config(download_dir: PathBuf, theme: ThemeChoice) -> Config {
        Config {
            download_dir,
            theme,
            language: Language::Russian,
            speed: SpeedSettings::default(),
            behavior: BehaviorSettings::default(),
            network: NetworkSettings::default(),
            security: SecuritySettings::default(),
            window: None,
            whats_new_seen: None,
        }
    }

    #[test]
    fn config_roundtrip() {
        let tmp = TempDir::new("store-config");
        let defaults = config(tmp.join("downloads"), ThemeChoice::Dark);
        let loaded = load_config(tmp.path(), defaults.clone());
        assert_eq!(loaded, defaults);

        let mut cfg = config(tmp.join("other"), ThemeChoice::Light);
        cfg.language = Language::English;
        cfg.speed.download_limit_kbps = 2048;
        cfg.speed.stop_seed_ratio = Some(1.5);
        cfg.speed.pause_on_complete = true;
        cfg.behavior.start_minimized = true;
        cfg.window = Some(WindowPlacement {
            x: 10.0,
            y: 20.0,
            width: 1100.0,
            height: 720.0,
            maximized: false,
        });
        cfg.whats_new_seen = Some("0.1.0".to_owned());
        save_config(tmp.path(), &cfg).unwrap();
        assert_eq!(load_config(tmp.path(), defaults), cfg);
    }

    #[test]
    fn legacy_config_gets_new_defaults() {
        let tmp = TempDir::new("store-config-legacy");
        write_file(
            &tmp.join("config.json"),
            br#"{"download_dir":"C:/Downloads/RustLoad","theme":"Dark"}"#,
        );
        let defaults = config(tmp.join("downloads"), ThemeChoice::Light);
        let loaded = load_config(tmp.path(), defaults);
        assert_eq!(loaded.download_dir, PathBuf::from("C:/Downloads/RustLoad"));
        assert_eq!(loaded.theme, ThemeChoice::Dark);
        assert_eq!(loaded.language, system_language());
        assert_eq!(loaded.speed, SpeedSettings::default());
        assert_eq!(loaded.speed.max_active_downloads, 0);
        assert_eq!(loaded.network, NetworkSettings::default());
        assert!(loaded.network.upnp);
        assert_eq!(loaded.network.listen_port, None);
        assert_eq!(loaded.network.proxy_url, None);
        assert_eq!(loaded.behavior, BehaviorSettings::default());
        assert!(loaded.window.is_none());
    }

    #[test]
    fn network_and_queue_settings_roundtrip_and_sanitize() {
        let tmp = TempDir::new("store-network");
        let defaults = config(tmp.path().join("downloads"), ThemeChoice::Dark);
        let mut cfg = config(tmp.path().join("downloads"), ThemeChoice::Dark);
        cfg.speed.max_active_downloads = 2;
        cfg.network = NetworkSettings {
            listen_port: Some(51413),
            proxy_url: Some("  socks5://user:pass@127.0.0.1:1080  ".to_owned()),
            upnp: false,
        };
        save_config(tmp.path(), &cfg).unwrap();
        let loaded = load_config(tmp.path(), defaults);
        assert_eq!(loaded.speed.max_active_downloads, 2);
        assert_eq!(loaded.network.listen_port, Some(51413));
        let network = loaded.network.clone().sanitized();
        assert_eq!(
            network.proxy_url.as_deref(),
            Some("socks5://user:pass@127.0.0.1:1080")
        );
        assert!(!loaded.network.upnp);

        let clamped = SpeedSettings {
            max_active_downloads: 999,
            ..SpeedSettings::default()
        }
        .sanitized();
        assert_eq!(clamped.max_active_downloads, 100);
        let sanitized = NetworkSettings {
            listen_port: Some(0),
            proxy_url: Some("   ".to_owned()),
            upnp: true,
        }
        .sanitized();
        assert_eq!(sanitized.listen_port, None);
        assert_eq!(sanitized.proxy_url, None);
    }

    #[test]
    fn state_preserves_order_and_recovers_from_corruption() {
        let tmp = TempDir::new("store-state");
        assert_eq!(load_state(tmp.path()), PersistedState::default());

        let state = PersistedState {
            torrents: vec![record("bbbb", "Второй"), record("aaaa", "Первый")],
        };
        save_state(tmp.path(), &state).unwrap();
        let loaded = load_state(tmp.path());
        assert_eq!(loaded, state);
        assert_eq!(loaded.torrents[0].name, "Второй");

        write_file(&tmp.join("state.json"), b"{ broken json");
        let recovered = load_state(tmp.path());
        assert_eq!(recovered, PersistedState::default());
        assert_eq!(
            fs::read(tmp.join("state.json.bak")).unwrap(),
            b"{ broken json"
        );
    }

    #[test]
    fn auto_check_updates_defaults_on_and_can_be_disabled() {
        let tmp = TempDir::new("store-update-setting");
        write_file(
            &tmp.join("config.json"),
            br#"{"download_dir":"C:/Downloads/RustLoad","theme":"Dark","behavior":{"start_with_windows":false,"start_minimized":true}}"#,
        );
        let defaults = Config {
            download_dir: tmp.path().join("fallback"),
            theme: ThemeChoice::Dark,
            language: Language::Russian,
            speed: SpeedSettings::default(),
            behavior: BehaviorSettings::default(),
            network: NetworkSettings::default(),
            security: SecuritySettings::default(),
            window: None,
            whats_new_seen: None,
        };
        let loaded = load_config(tmp.path(), defaults.clone());
        assert!(loaded.behavior.auto_check_updates);
        assert!(loaded.behavior.start_minimized);

        set_auto_check_updates(tmp.path(), &defaults.download_dir, false).unwrap();
        let reloaded = load_config(tmp.path(), defaults.clone());
        assert!(!reloaded.behavior.auto_check_updates);
        assert!(reloaded.behavior.start_minimized);

        let fresh = TempDir::new("store-update-fresh");
        set_auto_check_updates(fresh.path(), &defaults.download_dir, false).unwrap();
        assert!(
            !load_config(fresh.path(), defaults)
                .behavior
                .auto_check_updates
        );
    }

    #[test]
    fn legacy_config_keeps_post_download_checks_off() {
        let tmp = TempDir::new("store-security-legacy");
        write_file(
            &tmp.join("config.json"),
            br#"{"download_dir":"C:/Downloads/RustLoad","theme":"Dark"}"#,
        );
        let defaults = config(tmp.join("downloads"), ThemeChoice::Light);
        let loaded = load_config(tmp.path(), defaults);
        assert!(!loaded.security.check_after_complete);
    }

    #[test]
    fn security_settings_roundtrip() {
        let tmp = TempDir::new("store-security");
        let defaults = config(tmp.path().join("downloads"), ThemeChoice::Dark);
        let mut cfg = config(tmp.path().join("downloads"), ThemeChoice::Dark);
        cfg.security.check_after_complete = true;
        save_config(tmp.path(), &cfg).unwrap();
        let loaded = load_config(tmp.path(), defaults);
        assert!(loaded.security.check_after_complete);
    }

    #[test]
    fn auto_paused_flag_survives_state_roundtrip() {
        let tmp = TempDir::new("store-auto-paused");
        let mut flagged = record("auto", "Auto");
        flagged.paused = true;
        flagged.auto_paused = true;
        save_state(
            tmp.path(),
            &PersistedState {
                torrents: vec![flagged.clone()],
            },
        )
        .unwrap();
        assert!(load_state(tmp.path()).torrents[0].auto_paused);

        write_file(
            &tmp.join("state.json"),
            br#"{"torrents":[{"info_hash":"legacy","name":"Legacy","output_folder":"C:/Downloads/Legacy","torrent_file":"torrents/legacy.torrent","paused":true,"had_error":false}]}"#,
        );
        let legacy = load_state(tmp.path());
        assert!(!legacy.torrents[0].auto_paused);
        assert!(legacy.torrents[0].paused);
    }

    #[test]
    fn torrent_cache_roundtrip_and_path_escape_rejected() {
        let tmp = TempDir::new("store-cache");
        let bytes = b"d4:infod4:name4:testee";
        let rel = cache_torrent(tmp.path(), "abc123", bytes).unwrap();
        let rec = TorrentRecord {
            torrent_file: rel,
            ..record("abc123", "test")
        };
        assert_eq!(read_cached_torrent(tmp.path(), &rec).unwrap(), bytes);

        write_file(&tmp.join("evil"), b"secret");
        let escape = TorrentRecord {
            torrent_file: "../evil".to_owned(),
            ..record("abc123", "test")
        };
        assert!(read_cached_torrent(tmp.path(), &escape).is_err());

        let absolute = TorrentRecord {
            torrent_file: tmp.join("evil").to_string_lossy().into_owned(),
            ..record("abc123", "test")
        };
        assert!(read_cached_torrent(tmp.path(), &absolute).is_err());

        let removable = TorrentRecord {
            torrent_file: "torrents/abc123.torrent".to_owned(),
            ..record("abc123", "test")
        };
        remove_cached_torrent(tmp.path(), &removable).unwrap();
        assert!(!tmp.join("torrents").join("abc123.torrent").exists());

        let evil_cache = TorrentRecord {
            torrent_file: "../evil.torrent".to_owned(),
            ..record("abc123", "test")
        };
        write_file(&tmp.join("evil.torrent"), b"do not delete");
        assert!(remove_cached_torrent(tmp.path(), &evil_cache).is_err());
        assert_eq!(
            fs::read(tmp.join("evil.torrent")).unwrap(),
            b"do not delete"
        );
    }
}
