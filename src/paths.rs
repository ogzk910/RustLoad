use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::i18n::{Language, pick};

static PROBE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub default_download_dir: PathBuf,
}

impl Paths {
    pub fn system() -> Result<Self> {
        system_paths()
    }

    pub fn custom(data_dir: PathBuf, default_download_dir: PathBuf) -> Self {
        Self {
            data_dir,
            default_download_dir,
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.data_dir.join("config.json")
    }

    pub fn state_file(&self) -> PathBuf {
        self.data_dir.join("state.json")
    }

    pub fn session_dir(&self) -> PathBuf {
        self.data_dir.join("session")
    }

    pub fn torrents_dir(&self) -> PathBuf {
        self.data_dir.join("torrents")
    }

    pub fn ipc_port_file(&self) -> PathBuf {
        self.data_dir.join("ipc.port")
    }

    pub fn dht_file(&self) -> PathBuf {
        self.data_dir.join("dht.json")
    }

    pub fn log_file(&self) -> PathBuf {
        self.data_dir.join("rustload.log")
    }
}

#[cfg(target_os = "windows")]
fn system_paths() -> Result<Paths> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Local"))
        })
        .or_else(|| std::env::current_dir().ok())
        .context("не удалось определить папку локальных данных")?;
    let profile = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .context("не удалось определить папку пользователя")?;
    Ok(Paths::custom(
        local.join("RustLoad"),
        profile.join("Downloads").join("RustLoad"),
    ))
}

#[cfg(target_os = "macos")]
fn system_paths() -> Result<Paths> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .context("could not determine the user home folder")?;
    Ok(Paths::custom(
        home.join("Library")
            .join("Application Support")
            .join("RustLoad"),
        home.join("Downloads").join("RustLoad"),
    ))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn system_paths() -> Result<Paths> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .context("could not determine the user home folder")?;
    let data_base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local").join("share"));
    Ok(Paths::custom(
        data_base.join("RustLoad"),
        home.join("Downloads").join("RustLoad"),
    ))
}

fn probe_file(dir: &Path) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let id = PROBE_ID.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(
        ".rustload-write-test-{}-{id}-{nanos}",
        std::process::id()
    ))
}

pub fn validate_writable_dir(dir: &Path) -> Result<()> {
    validate_writable_dir_lang(dir, Language::Russian)
}

pub fn validate_writable_dir_lang(dir: &Path, lang: Language) -> Result<()> {
    if dir.exists() && !dir.is_dir() {
        bail!(
            "{}",
            pick(
                lang,
                "путь занят файлом, а не папкой",
                "the path is occupied by a file, not a folder"
            )
        );
    }
    fs::create_dir_all(dir).with_context(|| match lang {
        Language::Russian => format!("не удалось создать папку {}", dir.display()),
        Language::English => format!("could not create folder {}", dir.display()),
    })?;
    if !dir.is_dir() {
        bail!(
            "{}",
            pick(lang, "путь не является папкой", "the path is not a folder")
        );
    }
    let probe = probe_file(dir);
    fs::write(&probe, b"ok").with_context(|| match lang {
        Language::Russian => format!("нет доступа на запись в {}", dir.display()),
        Language::English => format!("no write access to {}", dir.display()),
    })?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

/// Checks the saved download folder without creating it: if it is missing,
/// the nearest existing parent is checked instead.
pub fn check_download_dir_ready(dir: &Path) -> Result<()> {
    if dir.exists() {
        return validate_writable_dir(dir);
    }
    let mut ancestor = dir.parent();
    while let Some(candidate) = ancestor {
        if candidate.exists() {
            return validate_writable_dir(candidate);
        }
        ancestor = candidate.parent();
    }
    bail!("не найдена существующая родительская папка для загрузок");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, write_file};
    use std::fs;

    #[test]
    fn custom_paths_lay_out_app_files() {
        let tmp = TempDir::new("paths");
        let data = tmp.join("data");
        let downloads = tmp.join("downloads");
        let paths = Paths::custom(data.clone(), downloads.clone());
        assert_eq!(paths.config_file(), data.join("config.json"));
        assert_eq!(paths.state_file(), data.join("state.json"));
        assert_eq!(paths.session_dir(), data.join("session"));
        assert_eq!(paths.torrents_dir(), data.join("torrents"));
        assert_eq!(paths.ipc_port_file(), data.join("ipc.port"));
        assert_eq!(paths.default_download_dir, downloads);
    }

    #[test]
    fn writable_dir_creates_missing_folder() {
        let tmp = TempDir::new("writable");
        let dir = tmp.join("a").join("b");
        validate_writable_dir(&dir).unwrap();
        assert!(dir.is_dir());
    }

    #[test]
    fn writable_dir_rejects_file_path() {
        let tmp = TempDir::new("writable-file");
        let file = tmp.join("not-a-dir");
        write_file(&file, b"x");
        assert!(validate_writable_dir(&file).is_err());
    }

    #[test]
    fn ready_check_does_not_create_missing_download_dir() {
        let tmp = TempDir::new("ready");
        let dir = tmp.join("fresh").join("nested");
        check_download_dir_ready(&dir).unwrap();
        assert!(!dir.exists());
        let file = tmp.join("blocker");
        write_file(&file, b"x");
        assert!(check_download_dir_ready(&file.join("child")).is_err());
        let _ = fs::remove_dir_all(tmp.path());
    }
}
