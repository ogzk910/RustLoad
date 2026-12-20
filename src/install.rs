use std::fs::{self, File};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::paths::validate_writable_dir;

const CREATE_NO_WINDOW: u32 = 0x08000000;
const UNINSTALL_SCRIPT: &str = include_str!("../assets/uninstall.ps1");
const BUSY_EXE: &str = "RustLoad запущен. Закройте его и нажмите «Повторить»";

#[derive(Clone, Debug)]
pub struct InstallRequest {
    pub install_dir: PathBuf,
    pub app_version: String,
    pub associate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallStep {
    Files,
    Shortcut,
    Association,
    UninstallEntry,
}

#[derive(Clone, Debug)]
pub struct InstallLayout {
    pub install_dir: PathBuf,
    pub shortcut_path: PathBuf,
    pub classes_root: String,
    pub uninstall_key: String,
}

impl InstallLayout {
    pub fn system(install_dir: &Path) -> Self {
        Self {
            install_dir: install_dir.to_path_buf(),
            shortcut_path: start_menu_dir().join("RustLoad.lnk"),
            classes_root: "Software\\Classes".to_owned(),
            uninstall_key: "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\RustLoad"
                .to_owned(),
        }
    }

    pub fn for_tests(install_dir: &Path, shortcut_path: &Path, registry_prefix: &str) -> Self {
        Self {
            install_dir: install_dir.to_path_buf(),
            shortcut_path: shortcut_path.to_path_buf(),
            classes_root: format!("{registry_prefix}\\Classes"),
            uninstall_key: format!("{registry_prefix}\\Uninstall"),
        }
    }
}

pub fn start_menu_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(appdata) => PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs"),
        None => PathBuf::from("."),
    }
}

pub fn default_install_dir() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(local) => PathBuf::from(local).join("Programs").join("RustLoad"),
        None => std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("RustLoad"),
    }
}

fn create_shortcut(shortcut_path: &Path, target_exe: &Path) -> Result<()> {
    if let Some(parent) = shortcut_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("не удалось создать {}", parent.display()))?;
    }
    let script = "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:RUSTLOAD_LNK_PATH); $s.TargetPath=$env:RUSTLOAD_LNK_TARGET; $s.WorkingDirectory=Split-Path -Path $env:RUSTLOAD_LNK_TARGET; $s.Description='RustLoad'; $s.Save()";
    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .env("RUSTLOAD_LNK_PATH", shortcut_path)
        .env("RUSTLOAD_LNK_TARGET", target_exe)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("не удалось запустить PowerShell для создания ярлыка")?;
    if !status.success() {
        bail!("не удалось создать ярлык в меню Пуск");
    }
    if !shortcut_path.is_file() {
        bail!("ярлык не был создан");
    }
    Ok(())
}

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn set_default(reg: &RegKey, subkey: &str, value: &str) -> Result<()> {
    let (key, _) = reg
        .create_subkey(subkey)
        .with_context(|| format!("не удалось открыть ключ реестра {subkey}"))?;
    key.set_value("", &value)
        .with_context(|| format!("не удалось записать значение в {subkey}"))?;
    Ok(())
}

fn set_string(reg: &RegKey, subkey: &str, name: &str, value: &str) -> Result<()> {
    let (key, _) = reg
        .create_subkey(subkey)
        .with_context(|| format!("не удалось открыть ключ реестра {subkey}"))?;
    key.set_value(name, &value)
        .with_context(|| format!("не удалось записать {name} в {subkey}"))?;
    Ok(())
}

fn previous_torrent_default(classes_root: &str) -> Option<String> {
    let key = hkcu()
        .open_subkey(format!("{classes_root}\\.torrent"))
        .ok()?;
    key.get_value::<String, _>("").ok()
}

fn rollback(
    layout: &InstallLayout,
    shortcut_created: bool,
    progid_created: bool,
    torrent_touched: bool,
    previous_torrent: Option<&str>,
    uninstall_touched: bool,
) {
    if shortcut_created {
        let _ = fs::remove_file(&layout.shortcut_path);
    }
    let reg = hkcu();
    if progid_created {
        let _ = reg.delete_subkey_all(format!("{}\\RustLoad.Torrent", layout.classes_root));
    }
    if torrent_touched {
        match previous_torrent {
            Some(value) => {
                let _ = set_default(&reg, &format!("{}\\.torrent", layout.classes_root), value);
            }
            None => {
                let _ = reg.delete_subkey_all(format!("{}\\.torrent", layout.classes_root));
            }
        }
    }
    if uninstall_touched {
        let _ = reg.delete_subkey_all(&layout.uninstall_key);
    }
}

struct RollbackFlags {
    shortcut_created: bool,
    progid_created: bool,
    torrent_touched: bool,
    uninstall_touched: bool,
    previous_torrent: Option<String>,
}

pub fn install_app(
    payload: &[u8],
    request: &InstallRequest,
    layout: &InstallLayout,
    progress: &mut dyn FnMut(f32, InstallStep),
) -> Result<()> {
    let install_dir = &request.install_dir;
    if install_dir.exists() && !install_dir.is_dir() {
        bail!("папка установки занята файлом");
    }
    validate_writable_dir(install_dir)
        .with_context(|| format!("папка установки недоступна: {}", install_dir.display()))?;

    let tmp_exe = install_dir.join("rustload.exe.new");
    let target_exe = install_dir.join("rustload.exe");

    let write_result = (|| -> Result<()> {
        let mut file = File::create(&tmp_exe)
            .with_context(|| format!("не удалось создать {}", tmp_exe.display()))?;
        progress(0.0, InstallStep::Files);
        let mut written = 0usize;
        while written < payload.len() {
            let end = (written + 1024 * 1024).min(payload.len());
            file.write_all(&payload[written..end])
                .context("не удалось записать rustload.exe")?;
            written = end;
            progress(
                0.7 * (written as f32 / payload.len() as f32),
                InstallStep::Files,
            );
        }
        if payload.is_empty() {
            progress(0.7, InstallStep::Files);
        }
        file.flush().context("не удалось записать rustload.exe")?;
        drop(file);
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_exe);
        return Err(err);
    }

    if target_exe.exists() {
        if fs::remove_file(&target_exe).is_err() {
            let _ = fs::remove_file(&tmp_exe);
            bail!(BUSY_EXE);
        }
    }
    if fs::rename(&tmp_exe, &target_exe).is_err() {
        let _ = fs::remove_file(&tmp_exe);
        bail!(BUSY_EXE);
    }

    if let Err(err) = fs::write(install_dir.join("uninstall.ps1"), UNINSTALL_SCRIPT) {
        return Err(err).context("не удалось записать uninstall.ps1");
    }

    let mut flags = RollbackFlags {
        shortcut_created: false,
        progid_created: false,
        torrent_touched: false,
        uninstall_touched: false,
        previous_torrent: None,
    };

    let result = (|| -> Result<()> {
        create_shortcut(&layout.shortcut_path, &target_exe)?;
        flags.shortcut_created = true;
        progress(0.8, InstallStep::Shortcut);

        let reg = hkcu();
        if request.associate {
            flags.previous_torrent = previous_torrent_default(&layout.classes_root);
            flags.torrent_touched = true;
            set_default(
                &reg,
                &format!("{}\\.torrent", layout.classes_root),
                "RustLoad.Torrent",
            )?;
            let progid = format!("{}\\RustLoad.Torrent", layout.classes_root);
            flags.progid_created = true;
            set_default(&reg, &progid, "Торрент-файл RustLoad")?;
            let exe_str = target_exe.to_string_lossy();
            set_default(
                &reg,
                &format!("{progid}\\DefaultIcon"),
                &format!("\"{exe_str}\",0"),
            )?;
            set_default(
                &reg,
                &format!("{progid}\\shell\\open\\command"),
                &format!("\"{exe_str}\" \"%1\""),
            )?;
            progress(0.9, InstallStep::Association);
        }

        flags.uninstall_touched = true;
        let uninstall_key = &layout.uninstall_key;
        let exe_str = target_exe.to_string_lossy();
        let install_str = install_dir.to_string_lossy();
        let script_path = install_dir.join("uninstall.ps1");
        set_string(&reg, uninstall_key, "DisplayName", "RustLoad")?;
        set_string(&reg, uninstall_key, "DisplayVersion", &request.app_version)?;
        set_string(&reg, uninstall_key, "InstallLocation", &install_str)?;
        set_string(
            &reg,
            uninstall_key,
            "DisplayIcon",
            &format!("\"{exe_str}\",0"),
        )?;
        set_string(
            &reg,
            uninstall_key,
            "UninstallString",
            &format!(
                "powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\"",
                script_path.display()
            ),
        )?;
        let (key, _) = reg
            .create_subkey(uninstall_key)
            .with_context(|| format!("не удалось открыть ключ реестра {uninstall_key}"))?;
        key.set_value("NoModify", &1u32)?;
        key.set_value("NoRepair", &1u32)?;
        let estimated_kb =
            ((payload.len() as u64 + UNINSTALL_SCRIPT.len() as u64 + 1023) / 1024).max(1) as u32;
        key.set_value("EstimatedSize", &estimated_kb)?;
        progress(1.0, InstallStep::UninstallEntry);
        Ok(())
    })();

    if let Err(err) = result {
        rollback(
            layout,
            flags.shortcut_created,
            flags.progid_created,
            flags.torrent_touched,
            flags.previous_torrent.as_deref(),
            flags.uninstall_touched,
        );
        return Err(err);
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, write_file};
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    static NEXT_REG: AtomicU64 = AtomicU64::new(1);

    struct TestRegistry {
        prefix: String,
    }

    impl TestRegistry {
        fn new() -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let id = NEXT_REG.fetch_add(1, Ordering::Relaxed);
            Self {
                prefix: format!("Software\\RustLoadTest\\rl-{}-{id}-{nanos}", std::process::id()),
            }
        }

        fn layout(&self, install_dir: &Path, shortcut: &Path) -> InstallLayout {
            InstallLayout::for_tests(install_dir, shortcut, &self.prefix)
        }
    }

    impl Drop for TestRegistry {
        fn drop(&mut self) {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let _ = hkcu.delete_subkey_all(&self.prefix);
        }
    }

    fn request(install_dir: &Path, associate: bool) -> InstallRequest {
        InstallRequest {
            install_dir: install_dir.to_path_buf(),
            app_version: "0.1.0".to_owned(),
            associate,
        }
    }

    #[test]
    fn install_writes_exe_script_registry_and_shortcut() {
        let tmp = TempDir::new("install-full");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("Programs").join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        let payload = b"MZ test payload";

        let mut events: Vec<(f32, InstallStep)> = Vec::new();
        install_app(payload, &request(&install_dir, true), &layout, &mut |fraction, step| {
            events.push((fraction, step));
        })
        .unwrap();

        assert_eq!(fs::read(install_dir.join("rustload.exe")).unwrap(), payload);
        assert!(install_dir.join("uninstall.ps1").is_file());
        assert!(shortcut.is_file());
        assert!(fs::metadata(&shortcut).unwrap().len() > 0);

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let torrent = hkcu
            .open_subkey(format!("{}\\Classes\\.torrent", reg.prefix))
            .unwrap();
        assert_eq!(
            torrent.get_value::<String, _>("").unwrap(),
            "RustLoad.Torrent"
        );
        let command = hkcu
            .open_subkey(format!(
                "{}\\Classes\\RustLoad.Torrent\\shell\\open\\command",
                reg.prefix
            ))
            .unwrap();
        let command: String = command.get_value("").unwrap();
        assert!(command.contains("rustload.exe"), "{command}");
        assert!(command.contains("\"%1\""), "{command}");
        let uninstall = hkcu
            .open_subkey(format!("{}\\Uninstall", reg.prefix))
            .unwrap();
        assert_eq!(
            uninstall.get_value::<String, _>("DisplayName").unwrap(),
            "RustLoad"
        );
        let uninstall_string: String = uninstall.get_value("UninstallString").unwrap();
        assert!(uninstall_string.contains("uninstall.ps1"), "{uninstall_string}");

        assert!(!events.is_empty());
        assert_eq!(events.first().unwrap().0, 0.0);
        assert_eq!(events.last().unwrap().0, 1.0);
        assert_eq!(events.last().unwrap().1, InstallStep::UninstallEntry);
        let order = |s: InstallStep| match s {
            InstallStep::Files => 0,
            InstallStep::Shortcut => 1,
            InstallStep::Association => 2,
            InstallStep::UninstallEntry => 3,
        };
        for pair in events.windows(2) {
            assert!(pair[1].0 >= pair[0].0, "progress went backwards: {events:?}");
            assert!(
                order(pair[1].1) >= order(pair[0].1),
                "steps out of order: {events:?}"
            );
        }
        for step in [
            InstallStep::Files,
            InstallStep::Shortcut,
            InstallStep::Association,
            InstallStep::UninstallEntry,
        ] {
            assert!(events.iter().any(|(_, s)| *s == step), "missing {step:?}: {events:?}");
        }
    }

    #[test]
    fn install_without_association_skips_classes() {
        let tmp = TempDir::new("install-noassoc");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        let mut steps = Vec::new();
        install_app(b"payload", &request(&install_dir, false), &layout, &mut |_, step| {
            steps.push(step);
        })
        .unwrap();

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(
            hkcu.open_subkey(format!("{}\\Classes\\.torrent", reg.prefix))
                .is_err()
        );
        assert!(install_dir.join("rustload.exe").is_file());
        assert!(shortcut.is_file());
        assert!(steps.contains(&InstallStep::Shortcut));
        assert!(!steps.contains(&InstallStep::Association));
        assert_eq!(steps.last(), Some(&InstallStep::UninstallEntry));
    }

    #[test]
    fn install_fails_cleanly_when_target_is_file() {
        let tmp = TempDir::new("install-target-file");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        write_file(&install_dir, b"i am a file");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        let mut steps = Vec::new();
        let err = install_app(b"payload", &request(&install_dir, true), &layout, &mut |_, step| {
            steps.push(step);
        })
        .unwrap_err();
        assert!(!err.to_string().is_empty());
        assert!(!steps.iter().any(|s| matches!(
            s,
            InstallStep::Association | InstallStep::UninstallEntry | InstallStep::Shortcut
        )));
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(hkcu.open_subkey(format!("{}\\Classes", reg.prefix)).is_err());
        assert!(!shortcut.exists());

        fs::remove_file(&install_dir).unwrap();
        install_app(b"payload", &request(&install_dir, true), &layout, &mut |_, _| {}).unwrap();
        assert!(install_dir.join("rustload.exe").is_file());
    }

    #[test]
    #[ignore = "installs into the real user profile and runs uninstall.ps1"]
    fn real_install_and_uninstall_roundtrip() {
        use crate::payload::read_embedded_payload;
        use std::process::Command as ProcessCommand;
        use std::thread;
        use std::time::{Duration, Instant};

        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let setup_exe = repo_root.join("dist").join("RustLoad-Setup.exe");
        let payload = read_embedded_payload(&setup_exe).expect("setup payload");
        assert!(payload.len() > 1_000_000, "payload looks too small");

        let install_dir = default_install_dir();
        let shortcut = start_menu_dir().join("RustLoad.lnk");
        let layout = InstallLayout::system(&install_dir);
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let classes = r"Software\Classes";

        let previous_assoc = hkcu
            .open_subkey(format!("{classes}\\.torrent"))
            .ok()
            .and_then(|key| key.get_value::<String, _>("").ok());

        let data_dir = Path::new(&std::env::var_os("LOCALAPPDATA").unwrap()).join("RustLoad");
        let config_before = fs::read(data_dir.join("config.json")).ok();
        let data_existed = data_dir.exists();
        let downloads_before = std::env::var_os("USERPROFILE")
            .map(|p| PathBuf::from(p).join("Downloads").join("RustLoad").exists());

        let mut steps = Vec::new();
        install_app(
            &payload,
            &InstallRequest {
                install_dir: install_dir.clone(),
                app_version: env!("CARGO_PKG_VERSION").to_owned(),
                associate: true,
            },
            &layout,
            &mut |_, step| steps.push(step),
        )
        .expect("install into real profile");

        assert!(install_dir.join("rustload.exe").is_file());
        assert!(install_dir.join("uninstall.ps1").is_file());
        assert!(shortcut.is_file(), "shortcut missing at {}", shortcut.display());
        assert_eq!(
            hkcu.open_subkey(format!("{classes}\\.torrent"))
                .unwrap()
                .get_value::<String, _>("")
                .unwrap(),
            "RustLoad.Torrent"
        );
        assert!(
            hkcu.open_subkey(format!("{classes}\\RustLoad.Torrent\\shell\\open\\command"))
                .is_ok()
        );
        assert!(
            hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustLoad")
                .is_ok()
        );
        assert_eq!(steps.last(), Some(&InstallStep::UninstallEntry));

        let script = install_dir.join("uninstall.ps1");
        let status = ProcessCommand::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script)
            .status()
            .expect("run uninstall.ps1");
        assert!(status.success(), "uninstall.ps1 failed: {status}");

        let deadline = Instant::now() + Duration::from_secs(10);
        while install_dir.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(200));
        }
        assert!(!install_dir.exists(), "install dir still exists: {}", install_dir.display());
        assert!(!shortcut.exists(), "shortcut still exists");
        assert!(
            hkcu.open_subkey(format!("{classes}\\RustLoad.Torrent"))
                .is_err()
        );
        assert!(
            hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustLoad")
                .is_err()
        );
        assert!(
            hkcu.open_subkey(format!("{classes}\\.torrent")).is_err()
                || hkcu
                    .open_subkey(format!("{classes}\\.torrent"))
                    .unwrap()
                    .get_value::<String, _>("")
                    .ok()
                    .as_deref()
                    != Some("RustLoad.Torrent")
        );

        if let Some(previous) = previous_assoc {
            let (key, _) = hkcu.create_subkey(format!("{classes}\\.torrent")).unwrap();
            key.set_value("", &previous).unwrap();
        }

        assert_eq!(data_dir.exists(), data_existed);
        assert_eq!(fs::read(data_dir.join("config.json")).ok(), config_before);
        if let Some(before) = downloads_before {
            assert_eq!(
                PathBuf::from(std::env::var_os("USERPROFILE").unwrap())
                    .join("Downloads")
                    .join("RustLoad")
                    .exists(),
                before
            );
        }
    }

    #[test]
    fn install_fails_when_exe_locked() {
        let tmp = TempDir::new("install-locked");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        fs::create_dir_all(&install_dir).unwrap();
        let exe = install_dir.join("rustload.exe");
        write_file(&exe, b"old exe");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);

        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&exe)
            .unwrap();
        let mut steps = Vec::new();
        let err = install_app(b"new exe payload", &request(&install_dir, true), &layout, &mut |_, step| {
            steps.push(step);
        })
        .unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("RustLoad") || message.contains("занят"),
            "{message}"
        );
        assert!(!install_dir.join("rustload.exe.new").exists());
        assert!(!shortcut.exists());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(hkcu.open_subkey(format!("{}\\Classes", reg.prefix)).is_err());
        assert!(!steps.iter().any(|s| matches!(
            s,
            InstallStep::Association | InstallStep::UninstallEntry | InstallStep::Shortcut
        )));

        drop(lock);
        assert_eq!(fs::read(&exe).unwrap(), b"old exe");
        install_app(b"new exe payload", &request(&install_dir, true), &layout, &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new exe payload");
        assert!(shortcut.is_file());
    }
}
