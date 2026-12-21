use std::borrow::Cow;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use winreg::enums::{HKEY_CURRENT_USER, RegType};
use winreg::{RegKey, RegValue};

use crate::i18n::{Language, pick};
use crate::paths::validate_writable_dir_lang;

const CREATE_NO_WINDOW: u32 = 0x08000000;
const UNINSTALL_SCRIPT: &str = include_str!("../assets/uninstall.ps1");
fn busy_exe(lang: Language) -> &'static str {
    pick(
        lang,
        "RustLoad запущен. Закройте его и нажмите «Повторить»",
        "RustLoad is running. Close it and click Retry",
    )
}

fn choose(lang: Language, ru: String, en: String) -> String {
    match lang {
        Language::Russian => ru,
        Language::English => en,
    }
}

/// Google Form opened after the uninstaller finishes. Paste the short link here
/// once the survey questions are ready; an empty value disables opening it.
pub const UNINSTALL_SURVEY_URL: &str = "";

pub fn non_empty_url(raw: &str) -> Option<&str> {
    let url = raw.trim();
    if url.is_empty() { None } else { Some(url) }
}

pub fn uninstall_survey_url() -> Option<&'static str> {
    non_empty_url(UNINSTALL_SURVEY_URL)
}

#[derive(Clone, Debug)]
pub struct InstallRequest {
    pub install_dir: PathBuf,
    pub app_version: String,
    pub associate: bool,
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub language: Language,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    pub install_dir: PathBuf,
    pub version: Option<String>,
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
    pub desktop_shortcut_path: PathBuf,
    pub classes_root: String,
    pub uninstall_key: String,
    pub app_paths_key: String,
}

impl InstallLayout {
    pub fn system(install_dir: &Path) -> Self {
        Self {
            install_dir: install_dir.to_path_buf(),
            shortcut_path: start_menu_dir().join("RustLoad.lnk"),
            desktop_shortcut_path: desktop_dir().join("RustLoad.lnk"),
            classes_root: "Software\\Classes".to_owned(),
            uninstall_key: "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\RustLoad"
                .to_owned(),
            app_paths_key: "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\rustload.exe"
                .to_owned(),
        }
    }

    pub fn for_tests(
        install_dir: &Path,
        shortcut_path: &Path,
        desktop_shortcut_path: &Path,
        registry_prefix: &str,
    ) -> Self {
        Self {
            install_dir: install_dir.to_path_buf(),
            shortcut_path: shortcut_path.to_path_buf(),
            desktop_shortcut_path: desktop_shortcut_path.to_path_buf(),
            classes_root: format!("{registry_prefix}\\Classes"),
            uninstall_key: format!("{registry_prefix}\\Uninstall"),
            app_paths_key: format!("{registry_prefix}\\AppPaths\\rustload.exe"),
        }
    }
}

fn known_folder(folder: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    let mut ptr: *mut u16 = std::ptr::null_mut();
    let hr = unsafe {
        SHGetKnownFolderPath(
            folder,
            KF_FLAG_DEFAULT as u32,
            std::ptr::null_mut(),
            &mut ptr,
        )
    };
    if hr < 0 || ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let os = std::ffi::OsString::from_wide(std::slice::from_raw_parts(ptr, len));
        CoTaskMemFree(ptr as *const std::ffi::c_void);
        Some(PathBuf::from(os))
    }
}

pub fn start_menu_dir() -> PathBuf {
    use windows_sys::Win32::UI::Shell::FOLDERID_Programs;
    if let Some(dir) = known_folder(&FOLDERID_Programs) {
        return dir;
    }
    match std::env::var_os("APPDATA") {
        Some(appdata) => PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs"),
        None => PathBuf::from("."),
    }
}

pub fn desktop_dir() -> PathBuf {
    use windows_sys::Win32::UI::Shell::FOLDERID_Desktop;
    if let Some(dir) = known_folder(&FOLDERID_Desktop) {
        return dir;
    }
    match std::env::var_os("USERPROFILE") {
        Some(profile) => PathBuf::from(profile).join("Desktop"),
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

fn create_shortcut(shortcut_path: &Path, target_exe: &Path, lang: Language) -> Result<()> {
    if let Some(parent) = shortcut_path.parent() {
        fs::create_dir_all(parent).with_context(|| {
            choose(
                lang,
                format!("не удалось создать {}", parent.display()),
                format!("could not create {}", parent.display()),
            )
        })?;
    }
    let script = "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:RUSTLOAD_LNK_PATH); $s.TargetPath=$env:RUSTLOAD_LNK_TARGET; $s.WorkingDirectory=Split-Path -Path $env:RUSTLOAD_LNK_TARGET; $s.Description='RustLoad'; $s.IconLocation=\"$env:RUSTLOAD_LNK_TARGET,0\"; $s.Save()";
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
        .context(pick(
            lang,
            "не удалось запустить PowerShell для создания ярлыка",
            "could not start PowerShell to create the shortcut",
        ))?;
    if !status.success() {
        bail!(
            "{}",
            pick(
                lang,
                "не удалось создать ярлык",
                "could not create the shortcut"
            )
        );
    }
    if !shortcut_path.is_file() {
        bail!(
            "{}",
            pick(lang, "ярлык не был создан", "the shortcut was not created")
        );
    }
    Ok(())
}

fn restore_shortcut(path: &Path, backup: &Option<Vec<u8>>) {
    match backup {
        Some(bytes) => {
            let _ = fs::write(path, bytes);
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn detect_installed(layout: &InstallLayout) -> Option<InstalledApp> {
    let reg = hkcu();
    if let Ok(key) = reg.open_subkey(&layout.uninstall_key) {
        let location = key
            .get_value::<String, _>("InstallLocation")
            .ok()
            .map(PathBuf::from)
            .unwrap_or_else(|| layout.install_dir.clone());
        let version = key.get_value::<String, _>("DisplayVersion").ok();
        if location.join("rustload.exe").is_file() && location.join("uninstall.ps1").is_file() {
            return Some(InstalledApp {
                install_dir: location,
                version,
            });
        }
    }
    if layout.install_dir.join("rustload.exe").is_file()
        && layout.install_dir.join("uninstall.ps1").is_file()
    {
        return Some(InstalledApp {
            install_dir: layout.install_dir.clone(),
            version: None,
        });
    }
    None
}

pub fn run_uninstall_script(install_dir: &Path, lang: Language) -> Result<()> {
    let script = install_dir.join("uninstall.ps1");
    if !script.is_file() {
        bail!(
            "{}",
            pick(
                lang,
                "не найден uninstall.ps1. Удаление невозможно",
                "uninstall.ps1 was not found. Cannot uninstall"
            )
        );
    }
    let mut command = Command::new("powershell.exe");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ]);
    command.arg(&script);
    if cfg!(test) {
        command.env("RUSTLOAD_TEST_SKIP_FIREWALL", "1");
    }
    let status = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context(pick(
            lang,
            "не удалось запустить uninstall.ps1",
            "could not start uninstall.ps1",
        ))?;
    if !status.success() {
        bail!(
            "{}",
            pick(
                lang,
                "не удалось удалить RustLoad. Закройте приложение и повторите",
                "could not uninstall RustLoad. Close the app and try again"
            )
        );
    }
    Ok(())
}

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn set_default(reg: &RegKey, subkey: &str, value: &str, lang: Language) -> Result<()> {
    let (key, _) = reg.create_subkey(subkey).with_context(|| {
        choose(
            lang,
            format!("не удалось открыть ключ реестра {subkey}"),
            format!("could not open registry key {subkey}"),
        )
    })?;
    key.set_value("", &value).with_context(|| {
        choose(
            lang,
            format!("не удалось записать значение в {subkey}"),
            format!("could not write a value to {subkey}"),
        )
    })?;
    Ok(())
}

fn set_string(reg: &RegKey, subkey: &str, name: &str, value: &str, lang: Language) -> Result<()> {
    let (key, _) = reg.create_subkey(subkey).with_context(|| {
        choose(
            lang,
            format!("не удалось открыть ключ реестра {subkey}"),
            format!("could not open registry key {subkey}"),
        )
    })?;
    key.set_value(name, &value).with_context(|| {
        choose(
            lang,
            format!("не удалось записать {name} в {subkey}"),
            format!("could not write {name} to {subkey}"),
        )
    })?;
    Ok(())
}

fn normalized_path(path: &Path) -> Option<String> {
    let absolute = std::path::absolute(path).ok()?;
    let mut text = absolute.to_string_lossy().replace('/', "\\").to_lowercase();
    while text.len() > 3 && text.ends_with('\\') {
        text.pop();
    }
    Some(text)
}

fn protected_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for var in [
        "WINDIR",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
    ] {
        if let Some(value) = std::env::var_os(var) {
            dirs.push(PathBuf::from(value));
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let profile = PathBuf::from(profile);
        for child in ["Desktop", "Documents", "Downloads", "AppData"] {
            dirs.push(profile.join(child));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        for child in ["Programs", "Temp"] {
            dirs.push(local.join(child));
        }
    }
    dirs
}

pub fn validate_install_dir(dir: &Path, lang: Language) -> Result<()> {
    if dir.as_os_str().is_empty() {
        bail!(
            "{}",
            pick(
                lang,
                "укажите папку установки",
                "choose an installation folder"
            )
        );
    }
    if dir.exists() && !dir.is_dir() {
        bail!(
            "{}",
            pick(
                lang,
                "папка установки занята файлом",
                "the installation folder path is occupied by a file"
            )
        );
    }
    let Some(norm) = normalized_path(dir) else {
        bail!(
            "{}",
            pick(
                lang,
                "некорректный путь установки",
                "invalid installation path"
            )
        );
    };
    if dir.parent().is_none() || norm.len() <= 3 {
        bail!(
            "{}",
            pick(
                lang,
                "выберите папку, а не корень диска",
                "choose a folder, not a drive root"
            )
        );
    }
    for protected in protected_dirs() {
        if normalized_path(&protected).as_deref() == Some(norm.as_str()) {
            bail!(
                "{}",
                pick(
                    lang,
                    "эта папка защищена. Выберите пустую папку или папку с установленным RustLoad",
                    "this folder is protected. Choose an empty folder or a folder with RustLoad installed"
                )
            );
        }
    }
    if dir.is_dir() {
        for entry in fs::read_dir(dir).with_context(|| {
            choose(
                lang,
                format!("не удалось прочитать {}", dir.display()),
                format!("could not read {}", dir.display()),
            )
        })? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let owned = matches!(
                name.as_str(),
                "rustload.exe" | "rustload.exe.new" | "uninstall.ps1"
            ) && entry.path().is_file();
            if !owned {
                bail!(
                    "{}",
                    pick(
                        lang,
                        "папка установки должна быть пустой или содержать только RustLoad",
                        "the installation folder must be empty or contain only RustLoad"
                    )
                );
            }
        }
    }
    Ok(())
}

fn user_choice_conflict(progid: Option<&str>) -> Option<String> {
    progid
        .filter(|value| *value != "RustLoad.Torrent")
        .map(str::to_owned)
}

pub fn association_user_choice_conflict() -> Option<String> {
    let progid = hkcu()
        .open_subkey(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.torrent\UserChoice",
        )
        .ok()
        .and_then(|key| key.get_value::<String, _>("ProgId").ok());
    user_choice_conflict(progid.as_deref())
}

fn notify_shell_association_changed() {
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

#[derive(Clone, Debug)]
struct SavedValue {
    name: String,
    bytes: Vec<u8>,
    vtype: RegType,
}

#[derive(Clone, Debug, Default)]
struct RegBackup {
    existed: bool,
    values: Vec<SavedValue>,
    subkeys: Vec<(String, RegBackup)>,
}

fn backup_existing(key: &RegKey) -> RegBackup {
    let mut values = Vec::new();
    for (name, value) in key.enum_values().flatten() {
        values.push(SavedValue {
            name,
            bytes: value.bytes.into_owned(),
            vtype: value.vtype.clone(),
        });
    }
    let mut subkeys = Vec::new();
    for name in key.enum_keys().flatten() {
        if let Ok(sub) = key.open_subkey(&name) {
            subkeys.push((name, backup_existing(&sub)));
        }
    }
    RegBackup {
        existed: true,
        values,
        subkeys,
    }
}

fn backup_key(root: &RegKey, path: &str) -> RegBackup {
    match root.open_subkey(path) {
        Ok(key) => backup_existing(&key),
        Err(_) => RegBackup::default(),
    }
}

fn recreate_backup(root: &RegKey, path: &str, backup: &RegBackup) {
    let Ok((key, _)) = root.create_subkey(path) else {
        return;
    };
    for value in &backup.values {
        let raw = RegValue {
            bytes: Cow::Owned(value.bytes.clone()),
            vtype: value.vtype.clone(),
        };
        let _ = key.set_raw_value(&value.name, &raw);
    }
    for (name, sub) in &backup.subkeys {
        recreate_backup(root, &format!("{path}\\{name}"), sub);
    }
}

fn restore_key(root: &RegKey, path: &str, backup: &RegBackup) {
    let _ = root.delete_subkey_all(path);
    if backup.existed {
        recreate_backup(root, path, backup);
    }
}

fn set_open_with_progid(reg: &RegKey, torrent_key: &str, lang: Language) -> Result<()> {
    let path = format!("{torrent_key}\\OpenWithProgids");
    let (key, _) = reg.create_subkey(&path).with_context(|| {
        choose(
            lang,
            format!("не удалось открыть ключ реестра {path}"),
            format!("could not open registry key {path}"),
        )
    })?;
    let raw = RegValue {
        bytes: Cow::Borrowed(&[]),
        vtype: RegType::REG_NONE,
    };
    key.set_raw_value("RustLoad.Torrent", &raw)
        .with_context(|| {
            choose(
                lang,
                format!("не удалось записать значение в {path}"),
                format!("could not write a value to {path}"),
            )
        })?;
    Ok(())
}

pub fn install_app(
    payload: &[u8],
    request: &InstallRequest,
    layout: &InstallLayout,
    progress: &mut dyn FnMut(f32, InstallStep),
) -> Result<()> {
    install_app_inner(payload, request, layout, progress, None)
}

fn install_app_inner(
    payload: &[u8],
    request: &InstallRequest,
    layout: &InstallLayout,
    progress: &mut dyn FnMut(f32, InstallStep),
    fail_after: Option<InstallStep>,
) -> Result<()> {
    let install_dir = &request.install_dir;
    let lang = request.language;
    validate_install_dir(install_dir, lang)?;
    validate_writable_dir_lang(install_dir, lang).with_context(|| {
        choose(
            lang,
            format!("папка установки недоступна: {}", install_dir.display()),
            format!(
                "installation folder is unavailable: {}",
                install_dir.display()
            ),
        )
    })?;

    let tmp_exe = install_dir.join("rustload.exe.new");
    let target_exe = install_dir.join("rustload.exe");

    let write_result = (|| -> Result<()> {
        let mut file = File::create(&tmp_exe).with_context(|| {
            choose(
                lang,
                format!("не удалось создать {}", tmp_exe.display()),
                format!("could not create {}", tmp_exe.display()),
            )
        })?;
        progress(0.0, InstallStep::Files);
        let mut written = 0usize;
        while written < payload.len() {
            let end = (written + 1024 * 1024).min(payload.len());
            file.write_all(&payload[written..end]).context(pick(
                lang,
                "не удалось записать rustload.exe",
                "could not write rustload.exe",
            ))?;
            written = end;
            progress(
                0.7 * (written as f32 / payload.len() as f32),
                InstallStep::Files,
            );
        }
        if payload.is_empty() {
            progress(0.7, InstallStep::Files);
        }
        file.flush().context(pick(
            lang,
            "не удалось записать rustload.exe",
            "could not write rustload.exe",
        ))?;
        drop(file);
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_exe);
        return Err(err);
    }

    if target_exe.exists() && fs::remove_file(&target_exe).is_err() {
        let _ = fs::remove_file(&tmp_exe);
        bail!("{}", busy_exe(lang));
    }
    if fs::rename(&tmp_exe, &target_exe).is_err() {
        let _ = fs::remove_file(&tmp_exe);
        bail!("{}", busy_exe(lang));
    }

    if let Err(err) = fs::write(install_dir.join("uninstall.ps1"), UNINSTALL_SCRIPT) {
        return Err(err).context(pick(
            lang,
            "не удалось записать uninstall.ps1",
            "could not write uninstall.ps1",
        ));
    }

    let reg = hkcu();
    let torrent_path = format!("{}\\.torrent", layout.classes_root);
    let progid_path = format!("{}\\RustLoad.Torrent", layout.classes_root);
    let magnet_path = format!("{}\\magnet", layout.classes_root);
    let application_key = format!("{}\\Applications\\rustload.exe", layout.classes_root);
    let torrent_backup = backup_key(&reg, &torrent_path);
    let progid_backup = backup_key(&reg, &progid_path);
    let magnet_backup = backup_key(&reg, &magnet_path);
    let uninstall_backup = backup_key(&reg, &layout.uninstall_key);
    let app_paths_backup = backup_key(&reg, &layout.app_paths_key);
    let application_backup = backup_key(&reg, &application_key);
    let start_shortcut_backup = fs::read(&layout.shortcut_path).ok();
    let desktop_shortcut_backup = fs::read(&layout.desktop_shortcut_path).ok();
    let mut start_shortcut_attempted = false;
    let mut desktop_shortcut_attempted = false;
    let mut association_attempted = false;
    let mut uninstall_attempted = false;
    let mut registration_attempted = false;

    let result = (|| -> Result<()> {
        if request.start_menu_shortcut || request.desktop_shortcut {
            progress(0.7, InstallStep::Shortcut);
        }
        if request.start_menu_shortcut {
            start_shortcut_attempted = true;
            create_shortcut(&layout.shortcut_path, &target_exe, lang)?;
        }
        if request.desktop_shortcut {
            desktop_shortcut_attempted = true;
            create_shortcut(&layout.desktop_shortcut_path, &target_exe, lang)?;
        }
        if request.start_menu_shortcut || request.desktop_shortcut {
            progress(0.8, InstallStep::Shortcut);
            if fail_after == Some(InstallStep::Shortcut) {
                bail!("injected failure after shortcut");
            }
        }

        if request.associate {
            association_attempted = true;
            progress(0.8, InstallStep::Association);
            set_default(&reg, &torrent_path, "RustLoad.Torrent", lang)?;
            set_open_with_progid(&reg, &torrent_path, lang)?;
            let exe_str = target_exe.to_string_lossy();
            set_default(
                &reg,
                &progid_path,
                pick(lang, "Торрент-файл RustLoad", "RustLoad torrent file"),
                lang,
            )?;
            set_string(&reg, &progid_path, "FriendlyAppName", "RustLoad", lang)?;
            set_default(
                &reg,
                &format!("{progid_path}\\DefaultIcon"),
                &format!("\"{exe_str}\",0"),
                lang,
            )?;
            set_default(
                &reg,
                &format!("{progid_path}\\shell\\open\\command"),
                &format!("\"{exe_str}\" \"%1\""),
                lang,
            )?;
            set_default(&reg, &magnet_path, "URL:BitTorrent Magnet Link", lang)?;
            set_string(&reg, &magnet_path, "URL Protocol", "", lang)?;
            set_default(
                &reg,
                &format!("{magnet_path}\\DefaultIcon"),
                &format!("\"{exe_str}\",0"),
                lang,
            )?;
            set_default(
                &reg,
                &format!("{magnet_path}\\shell\\open\\command"),
                &format!("\"{exe_str}\" \"%1\""),
                lang,
            )?;
            notify_shell_association_changed();
            progress(0.9, InstallStep::Association);
            if fail_after == Some(InstallStep::Association) {
                bail!("injected failure after association");
            }
        }

        uninstall_attempted = true;
        progress(0.9, InstallStep::UninstallEntry);
        let uninstall_key = &layout.uninstall_key;
        let exe_str = target_exe.to_string_lossy();
        let install_str = install_dir.to_string_lossy();
        let script_path = install_dir.join("uninstall.ps1");
        set_string(&reg, uninstall_key, "DisplayName", "RustLoad", lang)?;
        set_string(
            &reg,
            uninstall_key,
            "DisplayVersion",
            &request.app_version,
            lang,
        )?;
        set_string(&reg, uninstall_key, "InstallLocation", &install_str, lang)?;
        set_string(
            &reg,
            uninstall_key,
            "DisplayIcon",
            &format!("\"{exe_str}\",0"),
            lang,
        )?;
        set_string(
            &reg,
            uninstall_key,
            "UninstallString",
            &format!(
                "powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\"",
                script_path.display()
            ),
            lang,
        )?;
        let (key, _) = reg.create_subkey(uninstall_key).with_context(|| {
            choose(
                lang,
                format!("не удалось открыть ключ реестра {uninstall_key}"),
                format!("could not open registry key {uninstall_key}"),
            )
        })?;
        key.set_value("NoModify", &1u32)?;
        key.set_value("NoRepair", &1u32)?;
        let estimated_kb = (payload.len() as u64 + UNINSTALL_SCRIPT.len() as u64)
            .div_ceil(1024)
            .max(1) as u32;
        key.set_value("EstimatedSize", &estimated_kb)?;

        // Register the app as a real Win32 application so Windows Search,
        // Run and Open With can find it, not only the .torrent ProgID.
        registration_attempted = true;
        set_default(&reg, &layout.app_paths_key, &exe_str, lang)?;
        set_string(&reg, &layout.app_paths_key, "Path", &install_str, lang)?;
        set_string(&reg, &application_key, "FriendlyAppName", "RustLoad", lang)?;
        set_default(
            &reg,
            &format!("{application_key}\\shell\\open\\command"),
            &format!("\"{exe_str}\" \"%1\""),
            lang,
        )?;
        set_default(
            &reg,
            &format!("{application_key}\\DefaultIcon"),
            &format!("\"{exe_str}\",0"),
            lang,
        )?;
        if request.associate {
            set_string(
                &reg,
                &application_key,
                "ApplicationCompany",
                "RustLoad",
                lang,
            )?;
            set_string(&reg, &application_key, "ApplicationName", "RustLoad", lang)?;
            let (supported, _) = reg
                .create_subkey(format!("{application_key}\\SupportedTypes"))
                .with_context(|| {
                    choose(
                        lang,
                        format!("не удалось открыть ключ реестра {application_key}"),
                        format!("could not open registry key {application_key}"),
                    )
                })?;
            supported.set_value(".torrent", &"")?;
        }

        progress(1.0, InstallStep::UninstallEntry);
        if fail_after == Some(InstallStep::UninstallEntry) {
            bail!("injected failure after uninstall entry");
        }
        if !target_exe.is_file() {
            bail!(
                "{}",
                pick(
                    lang,
                    "антивирус удалил rustload.exe во время установки. Разрешите файл в Защитнике Windows и нажмите «Повторить»",
                    "antivirus removed rustload.exe during installation. Allow the file in Windows Security and click Retry"
                )
            );
        }
        Ok(())
    })();

    if let Err(err) = result {
        if start_shortcut_attempted {
            restore_shortcut(&layout.shortcut_path, &start_shortcut_backup);
        }
        if desktop_shortcut_attempted {
            restore_shortcut(&layout.desktop_shortcut_path, &desktop_shortcut_backup);
        }
        if association_attempted {
            restore_key(&reg, &torrent_path, &torrent_backup);
            restore_key(&reg, &progid_path, &progid_backup);
            restore_key(&reg, &magnet_path, &magnet_backup);
            notify_shell_association_changed();
        }
        if uninstall_attempted {
            restore_key(&reg, &layout.uninstall_key, &uninstall_backup);
        }
        if registration_attempted {
            restore_key(&reg, &layout.app_paths_key, &app_paths_backup);
            restore_key(&reg, &application_key, &application_backup);
        }
        return Err(err);
    }
    Ok(())
}

/// Waits for the process that started the updater to exit so its executable
/// can be replaced. Returns after the timeout even if the process is still up.
pub fn wait_for_process_exit(pid: u32, timeout_ms: u32) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            WaitForSingleObject(handle, timeout_ms);
            CloseHandle(handle);
        }
    }
    #[cfg(not(windows))]
    let _ = (pid, timeout_ms);
}

fn replace_file_with_retry(
    tmp: &Path,
    target: &Path,
    timeout: std::time::Duration,
    lang: Language,
) -> Result<()> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let remove_ok = match fs::remove_file(target) {
            Ok(()) => true,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
            Err(_) => false,
        };
        if remove_ok && fs::rename(tmp, target).is_ok() {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            bail!("{}", busy_exe(lang));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Replaces the running executable (and the uninstall metadata for an
/// installed copy) with the payload embedded in the downloaded setup file.
/// Shortcuts and torrent associations stay as the user configured them.
pub fn update_installed_app(
    payload: &[u8],
    target_exe: &Path,
    app_version: &str,
    layout: &InstallLayout,
) -> Result<()> {
    let lang = crate::i18n::system_language();
    let install_dir = target_exe.parent().context(pick(
        lang,
        "не удалось определить папку обновления",
        "could not determine the update folder",
    ))?;
    validate_writable_dir_lang(install_dir, lang).with_context(|| {
        choose(
            lang,
            format!("папка установки недоступна: {}", install_dir.display()),
            format!(
                "installation folder is unavailable: {}",
                install_dir.display()
            ),
        )
    })?;
    let tmp_exe = target_exe.with_extension("exe.new");
    {
        let mut file = File::create(&tmp_exe).with_context(|| {
            choose(
                lang,
                format!("не удалось создать {}", tmp_exe.display()),
                format!("could not create {}", tmp_exe.display()),
            )
        })?;
        file.write_all(payload).context(pick(
            lang,
            "не удалось записать rustload.exe",
            "could not write rustload.exe",
        ))?;
        file.flush().context(pick(
            lang,
            "не удалось записать rustload.exe",
            "could not write rustload.exe",
        ))?;
    }
    if let Err(err) = replace_file_with_retry(
        &tmp_exe,
        target_exe,
        std::time::Duration::from_secs(25),
        lang,
    ) {
        let _ = fs::remove_file(&tmp_exe);
        return Err(err);
    }
    if !target_exe.is_file() {
        bail!(
            "{}",
            pick(
                lang,
                "антивирус удалил rustload.exe во время обновления",
                "antivirus removed rustload.exe during the update"
            )
        );
    }

    let reg = hkcu();
    let script_path = install_dir.join("uninstall.ps1");
    let installed = reg
        .open_subkey(&layout.uninstall_key)
        .ok()
        .and_then(|key| key.get_value::<String, _>("InstallLocation").ok())
        .is_some_and(|loc| normalized_path(Path::new(&loc)) == normalized_path(install_dir));
    if installed {
        fs::write(&script_path, UNINSTALL_SCRIPT).context(pick(
            lang,
            "не удалось записать uninstall.ps1",
            "could not write uninstall.ps1",
        ))?;
        let exe_str = target_exe.to_string_lossy();
        let install_str = install_dir.to_string_lossy();
        set_string(
            &reg,
            &layout.uninstall_key,
            "DisplayVersion",
            app_version,
            lang,
        )?;
        set_string(
            &reg,
            &layout.uninstall_key,
            "InstallLocation",
            &install_str,
            lang,
        )?;
        set_string(
            &reg,
            &layout.uninstall_key,
            "DisplayIcon",
            &format!("\"{exe_str}\",0"),
            lang,
        )?;
        set_string(
            &reg,
            &layout.uninstall_key,
            "UninstallString",
            &format!(
                "powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"{}\"",
                script_path.display()
            ),
            lang,
        )?;
        if let Ok(key) =
            reg.open_subkey_with_flags(&layout.uninstall_key, winreg::enums::KEY_SET_VALUE)
        {
            let estimated_kb = (payload.len() as u64 + UNINSTALL_SCRIPT.len() as u64)
                .div_ceil(1024)
                .max(1) as u32;
            let _ = key.set_value("EstimatedSize", &estimated_kb);
        }
        let _ = set_default(&reg, &layout.app_paths_key, &exe_str, lang);
        let _ = set_string(&reg, &layout.app_paths_key, "Path", &install_str, lang);
        let application_key = format!("{}\\Applications\\rustload.exe", layout.classes_root);
        let exe_quoted = format!("\"{exe_str}\" \"%1\"");
        let _ = set_default(
            &reg,
            &format!("{application_key}\\shell\\open\\command"),
            &exe_quoted,
            lang,
        );
        let _ = set_default(
            &reg,
            &format!("{application_key}\\DefaultIcon"),
            &format!("\"{exe_str}\",0"),
            lang,
        );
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
                prefix: format!(
                    "Software\\RustLoadTest\\rl-{}-{id}-{nanos}",
                    std::process::id()
                ),
            }
        }

        fn layout(&self, install_dir: &Path, shortcut: &Path) -> InstallLayout {
            let desktop = shortcut
                .parent()
                .and_then(Path::parent)
                .map(|root| root.join("Desktop").join("RustLoad.lnk"))
                .unwrap_or_else(|| PathBuf::from("Desktop").join("RustLoad.lnk"));
            InstallLayout::for_tests(install_dir, shortcut, &desktop, &self.prefix)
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
            desktop_shortcut: true,
            start_menu_shortcut: true,
            language: Language::Russian,
        }
    }

    #[test]
    fn install_writes_exe_script_registry_and_shortcut() {
        let tmp = TempDir::new("install-full");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("Programs").join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        let desktop_shortcut = layout.desktop_shortcut_path.clone();
        let payload = b"MZ test payload";

        let mut events: Vec<(f32, InstallStep)> = Vec::new();
        install_app(
            payload,
            &request(&install_dir, true),
            &layout,
            &mut |fraction, step| {
                events.push((fraction, step));
            },
        )
        .unwrap();

        assert_eq!(fs::read(install_dir.join("rustload.exe")).unwrap(), payload);
        assert!(install_dir.join("uninstall.ps1").is_file());
        assert!(shortcut.is_file());
        assert!(fs::metadata(&shortcut).unwrap().len() > 0);
        assert!(desktop_shortcut.is_file());
        assert!(fs::metadata(&desktop_shortcut).unwrap().len() > 0);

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
        let magnet = hkcu
            .open_subkey(format!("{}\\Classes\\magnet", reg.prefix))
            .unwrap();
        assert_eq!(
            magnet.get_value::<String, _>("").unwrap(),
            "URL:BitTorrent Magnet Link"
        );
        assert_eq!(magnet.get_value::<String, _>("URL Protocol").unwrap(), "");
        let magnet_command: String = hkcu
            .open_subkey(format!(
                "{}\\Classes\\magnet\\shell\\open\\command",
                reg.prefix
            ))
            .unwrap()
            .get_value("")
            .unwrap();
        assert!(magnet_command.contains("rustload.exe"), "{magnet_command}");
        assert!(magnet_command.contains("\"%1\""), "{magnet_command}");
        let uninstall = hkcu
            .open_subkey(format!("{}\\Uninstall", reg.prefix))
            .unwrap();
        assert_eq!(
            uninstall.get_value::<String, _>("DisplayName").unwrap(),
            "RustLoad"
        );
        let uninstall_string: String = uninstall.get_value("UninstallString").unwrap();
        assert!(
            uninstall_string.contains("uninstall.ps1"),
            "{uninstall_string}"
        );

        let app_paths = hkcu.open_subkey(&layout.app_paths_key).unwrap();
        assert_eq!(
            app_paths.get_value::<String, _>("").unwrap(),
            install_dir.join("rustload.exe").to_string_lossy()
        );
        assert_eq!(
            app_paths.get_value::<String, _>("Path").unwrap(),
            install_dir.to_string_lossy()
        );
        let application = hkcu
            .open_subkey(format!(
                "{}\\Classes\\Applications\\rustload.exe",
                reg.prefix
            ))
            .unwrap();
        assert_eq!(
            application
                .get_value::<String, _>("FriendlyAppName")
                .unwrap(),
            "RustLoad"
        );
        let app_command: String = hkcu
            .open_subkey(format!(
                "{}\\Classes\\Applications\\rustload.exe\\shell\\open\\command",
                reg.prefix
            ))
            .unwrap()
            .get_value("")
            .unwrap();
        assert!(app_command.contains("rustload.exe"), "{app_command}");
        assert!(app_command.contains("\"%1\""), "{app_command}");
        assert!(
            hkcu.open_subkey(format!(
                "{}\\Classes\\Applications\\rustload.exe\\SupportedTypes",
                reg.prefix
            ))
            .unwrap()
            .get_raw_value(".torrent")
            .is_ok()
        );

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
            assert!(
                pair[1].0 >= pair[0].0,
                "progress went backwards: {events:?}"
            );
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
            assert!(
                events.iter().any(|(_, s)| *s == step),
                "missing {step:?}: {events:?}"
            );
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
        install_app(
            b"payload",
            &request(&install_dir, false),
            &layout,
            &mut |_, step| {
                steps.push(step);
            },
        )
        .unwrap();

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(
            hkcu.open_subkey(format!("{}\\Classes\\.torrent", reg.prefix))
                .is_err()
        );
        assert!(
            hkcu.open_subkey(format!("{}\\Classes\\RustLoad.Torrent", reg.prefix))
                .is_err()
        );
        let application = hkcu
            .open_subkey(format!(
                "{}\\Classes\\Applications\\rustload.exe",
                reg.prefix
            ))
            .unwrap();
        assert_eq!(
            application
                .get_value::<String, _>("FriendlyAppName")
                .unwrap(),
            "RustLoad"
        );
        assert!(
            hkcu.open_subkey(format!(
                "{}\\Classes\\Applications\\rustload.exe\\SupportedTypes",
                reg.prefix
            ))
            .is_err()
        );
        let app_paths = hkcu.open_subkey(&layout.app_paths_key).unwrap();
        assert_eq!(
            app_paths.get_value::<String, _>("").unwrap(),
            install_dir.join("rustload.exe").to_string_lossy()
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
        let err = install_app(
            b"payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, step| {
                steps.push(step);
            },
        )
        .unwrap_err();
        assert!(!err.to_string().is_empty());
        assert!(!steps.iter().any(|s| matches!(
            s,
            InstallStep::Association | InstallStep::UninstallEntry | InstallStep::Shortcut
        )));
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(
            hkcu.open_subkey(format!("{}\\Classes", reg.prefix))
                .is_err()
        );
        assert!(!shortcut.exists());

        fs::remove_file(&install_dir).unwrap();
        install_app(
            b"payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, _| {},
        )
        .unwrap();
        assert!(install_dir.join("rustload.exe").is_file());
    }

    fn seed_foreign_torrent_entries(prefix: &str, old_default: &str) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let torrent_path = format!("{prefix}\\Classes\\.torrent");
        let (torrent, _) = hkcu.create_subkey(&torrent_path).unwrap();
        torrent.set_value("", &old_default).unwrap();
        torrent
            .set_value("Content Type", &"application/x-bittorrent")
            .unwrap();
        let (open_with, _) = hkcu
            .create_subkey(format!("{torrent_path}\\OpenWithProgids"))
            .unwrap();
        open_with.set_value(old_default, &"").unwrap();
        open_with.set_value("SomeOther.Torrent", &"").unwrap();
        let (old_progid, _) = hkcu
            .create_subkey(format!("{prefix}\\Classes\\{old_default}"))
            .unwrap();
        old_progid.set_value("", &"Old torrent handler").unwrap();
    }

    #[test]
    fn rejects_foreign_files_and_protected_install_dirs() {
        let tmp = TempDir::new("install-foreign");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("CustomTools");
        fs::create_dir_all(&install_dir).unwrap();
        write_file(&install_dir.join("notes.txt"), b"keep my notes");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);

        let err = install_app(
            b"payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, _| {},
        )
        .unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("пуст") || message.contains("RustLoad"),
            "{message}"
        );
        assert_eq!(
            fs::read(install_dir.join("notes.txt")).unwrap(),
            b"keep my notes"
        );
        assert!(!install_dir.join("rustload.exe").exists());
        assert!(!install_dir.join("uninstall.ps1").exists());
        assert!(!shortcut.exists());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(
            hkcu.open_subkey(format!("{}\\Classes", reg.prefix))
                .is_err()
        );

        assert!(validate_install_dir(Path::new(r"C:\"), Language::Russian).is_err());
        if let Some(windir) = std::env::var_os("WINDIR") {
            assert!(validate_install_dir(Path::new(&windir), Language::Russian).is_err());
        }
    }

    #[test]
    fn uninstall_script_removes_only_owned_files_and_registry() {
        let tmp = TempDir::new("uninstall-sentinel");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("CustomInstall");
        fs::create_dir_all(&install_dir).unwrap();
        write_file(&install_dir.join("rustload.exe"), b"exe");
        write_file(
            &install_dir.join("uninstall.ps1"),
            UNINSTALL_SCRIPT.as_bytes(),
        );
        write_file(&install_dir.join("rustload.exe.new"), b"temp");
        write_file(&install_dir.join("user-note.txt"), b"keep me");

        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        write_file(&shortcut, b"shortcut");
        let desktop_shortcut = tmp.join("Desktop").join("RustLoad.lnk");
        write_file(&desktop_shortcut, b"desktop shortcut");

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let classes = format!("{}\\Classes", reg.prefix);
        seed_foreign_torrent_entries(&reg.prefix, "RustLoad.Torrent");
        let (old_open_with, _) = hkcu
            .create_subkey(format!("{classes}\\.torrent\\OpenWithProgids"))
            .unwrap();
        old_open_with.set_value("RustLoad.Torrent", &"").unwrap();
        let (progid, _) = hkcu
            .create_subkey(format!("{classes}\\RustLoad.Torrent"))
            .unwrap();
        progid.set_value("", &"RustLoad torrent").unwrap();
        let (uninstall, _) = hkcu
            .create_subkey(format!("{}\\Uninstall", reg.prefix))
            .unwrap();
        uninstall.set_value("DisplayName", &"RustLoad").unwrap();
        let app_paths_key = format!("{}\\AppPaths\\rustload.exe", reg.prefix);
        let (app_paths, _) = hkcu.create_subkey(&app_paths_key).unwrap();
        app_paths.set_value("", &"C:\\old\\rustload.exe").unwrap();
        let (application, _) = hkcu
            .create_subkey(format!("{classes}\\Applications\\rustload.exe"))
            .unwrap();
        application
            .set_value("FriendlyAppName", &"RustLoad")
            .unwrap();
        let run_key = format!("{}\\Run", reg.prefix);
        let (run, _) = hkcu.create_subkey(&run_key).unwrap();
        run.set_value("RustLoad", &"\"C:\\old\\rustload.exe\"")
            .unwrap();
        run.set_value("OtherApp", &"other.exe").unwrap();

        let status = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(install_dir.join("uninstall.ps1"))
            .env("RUSTLOAD_TEST_SKIP_STOP_PROCESS", "1")
            .env("RUSTLOAD_TEST_SKIP_FIREWALL", "1")
            .env("RUSTLOAD_TEST_CLASSES_ROOT", format!(r"HKCU:\{classes}"))
            .env(
                "RUSTLOAD_TEST_UNINSTALL_KEY",
                format!(r"HKCU:\{}\Uninstall", reg.prefix),
            )
            .env("RUSTLOAD_TEST_SHORTCUT", &shortcut)
            .env("RUSTLOAD_TEST_DESKTOP_SHORTCUT", &desktop_shortcut)
            .env(
                "RUSTLOAD_TEST_APP_PATHS",
                format!(r"HKCU:\{}\AppPaths\rustload.exe", reg.prefix),
            )
            .env("RUSTLOAD_TEST_RUN_KEY", format!(r"HKCU:\{}", run_key))
            .status()
            .unwrap();
        assert!(status.success());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while (install_dir.join("rustload.exe").exists()
            || shortcut.exists()
            || desktop_shortcut.exists())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!install_dir.join("rustload.exe").exists());
        assert!(!install_dir.join("uninstall.ps1").exists());
        assert!(!install_dir.join("rustload.exe.new").exists());
        assert!(!shortcut.exists());
        assert!(!desktop_shortcut.exists());
        assert!(
            install_dir.is_dir(),
            "folder with a foreign file must survive"
        );
        assert_eq!(
            fs::read(install_dir.join("user-note.txt")).unwrap(),
            b"keep me"
        );

        assert!(
            hkcu.open_subkey(format!("{classes}\\RustLoad.Torrent"))
                .is_err()
        );
        assert!(
            hkcu.open_subkey(format!("{}\\Uninstall", reg.prefix))
                .is_err()
        );
        let torrent = hkcu.open_subkey(format!("{classes}\\.torrent")).unwrap();
        assert!(torrent.get_value::<String, _>("").is_err());
        assert_eq!(
            torrent.get_value::<String, _>("Content Type").unwrap(),
            "application/x-bittorrent"
        );
        let open_with = torrent.open_subkey("OpenWithProgids").unwrap();
        assert!(
            open_with
                .get_value::<String, _>("RustLoad.Torrent")
                .is_err()
        );
        assert!(
            open_with
                .get_value::<String, _>("SomeOther.Torrent")
                .is_ok()
        );
        assert!(
            hkcu.open_subkey(format!("{classes}\\Applications\\rustload.exe"))
                .is_err()
        );
        assert!(hkcu.open_subkey(&app_paths_key).is_err());
        let run = hkcu.open_subkey(&run_key).unwrap();
        assert!(run.get_value::<String, _>("RustLoad").is_err());
        assert_eq!(run.get_value::<String, _>("OtherApp").unwrap(), "other.exe");
    }

    #[test]
    fn update_replaces_exe_and_updates_install_registry() {
        let tmp = TempDir::new("update-installed");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("Programs").join("RustLoad");
        fs::create_dir_all(&install_dir).unwrap();
        let target = install_dir.join("rustload.exe");
        write_file(&target, b"old exe");
        write_file(&install_dir.join("uninstall.ps1"), b"old script");
        write_file(&install_dir.join("user-note.txt"), b"keep");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (uninstall, _) = hkcu.create_subkey(&layout.uninstall_key).unwrap();
        uninstall.set_value("DisplayName", &"RustLoad").unwrap();
        uninstall.set_value("DisplayVersion", &"0.1.0").unwrap();
        uninstall
            .set_value(
                "InstallLocation",
                &install_dir.to_string_lossy().to_string(),
            )
            .unwrap();

        let payload = b"new exe payload";
        update_installed_app(payload, &target, "0.2.0", &layout).unwrap();
        assert_eq!(fs::read(&target).unwrap(), payload);
        assert_eq!(
            fs::read(install_dir.join("uninstall.ps1")).unwrap(),
            UNINSTALL_SCRIPT.as_bytes()
        );
        assert_eq!(
            fs::read(install_dir.join("user-note.txt")).unwrap(),
            b"keep"
        );
        assert_eq!(
            hkcu.open_subkey(&layout.uninstall_key)
                .unwrap()
                .get_value::<String, _>("DisplayVersion")
                .unwrap(),
            "0.2.0"
        );
        let app_paths = hkcu.open_subkey(&layout.app_paths_key).unwrap();
        assert_eq!(
            app_paths.get_value::<String, _>("").unwrap(),
            target.to_string_lossy()
        );
    }

    #[test]
    fn update_portable_replaces_exe_without_installing_metadata() {
        let tmp = TempDir::new("update-portable");
        let reg = TestRegistry::new();
        let dir = tmp.join("Portable");
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("RustLoad.exe");
        write_file(&target, b"old portable");
        let layout = reg.layout(&dir, &tmp.join("StartMenu").join("RustLoad.lnk"));
        update_installed_app(b"new portable", &target, "0.2.0", &layout).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new portable");
        assert!(!dir.join("uninstall.ps1").exists());
        assert!(
            RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(&layout.uninstall_key)
                .is_err()
        );
    }

    #[test]
    fn failure_after_all_steps_restores_previous_state() {
        let tmp = TempDir::new("install-rollback");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        write_file(&shortcut, b"old shortcut bytes");
        let layout = reg.layout(&install_dir, &shortcut);
        write_file(&layout.desktop_shortcut_path, b"old desktop bytes");
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        let classes = format!("{}\\Classes", reg.prefix);
        seed_foreign_torrent_entries(&reg.prefix, "Old.Torrent");
        let (old_magnet, _) = hkcu
            .create_subkey(format!("{classes}\\magnet\\shell\\open\\command"))
            .unwrap();
        old_magnet
            .set_value("", &"\"C:\\old\\oldclient.exe\" \"%1\"")
            .unwrap();
        let (old_progid, _) = hkcu
            .create_subkey(format!("{classes}\\RustLoad.Torrent"))
            .unwrap();
        old_progid.set_value("", &"Previous RustLoad").unwrap();
        old_progid.set_value("DefaultIcon", &"old-icon").unwrap();
        let (old_uninstall, _) = hkcu
            .create_subkey(format!("{}\\Uninstall", reg.prefix))
            .unwrap();
        old_uninstall
            .set_value("DisplayName", &"Old RustLoad")
            .unwrap();
        old_uninstall.set_value("OldValue", &"keep").unwrap();
        let old_paths_key = format!("{}\\AppPaths\\rustload.exe", reg.prefix);
        let (old_paths, _) = hkcu.create_subkey(&old_paths_key).unwrap();
        old_paths.set_value("", &"C:\\old\\rustload.exe").unwrap();
        let old_app_key = format!("{}\\Applications\\rustload.exe", classes);
        let (old_app, _) = hkcu.create_subkey(old_app_key.as_str()).unwrap();
        old_app
            .set_value("FriendlyAppName", &"Old RustLoad")
            .unwrap();

        let err = install_app_inner(
            b"new payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, _| {},
            Some(InstallStep::UninstallEntry),
        )
        .unwrap_err();
        assert!(err.to_string().contains("injected"), "{err}");

        assert_eq!(fs::read(&shortcut).unwrap(), b"old shortcut bytes");
        assert_eq!(
            fs::read(&layout.desktop_shortcut_path).unwrap(),
            b"old desktop bytes"
        );
        let torrent = hkcu.open_subkey(format!("{classes}\\.torrent")).unwrap();
        assert_eq!(torrent.get_value::<String, _>("").unwrap(), "Old.Torrent");
        assert_eq!(
            torrent.get_value::<String, _>("Content Type").unwrap(),
            "application/x-bittorrent"
        );
        assert!(
            torrent
                .open_subkey("OpenWithProgids")
                .unwrap()
                .get_value::<String, _>("Old.Torrent")
                .is_ok()
        );
        let progid = hkcu
            .open_subkey(format!("{classes}\\RustLoad.Torrent"))
            .unwrap();
        assert_eq!(
            progid.get_value::<String, _>("").unwrap(),
            "Previous RustLoad"
        );
        assert_eq!(
            progid.get_value::<String, _>("DefaultIcon").unwrap(),
            "old-icon"
        );
        let magnet_command: String = hkcu
            .open_subkey(format!("{classes}\\magnet\\shell\\open\\command"))
            .unwrap()
            .get_value("")
            .unwrap();
        assert_eq!(magnet_command, "\"C:\\old\\oldclient.exe\" \"%1\"");
        let uninstall = hkcu
            .open_subkey(format!("{}\\Uninstall", reg.prefix))
            .unwrap();
        assert_eq!(
            uninstall.get_value::<String, _>("DisplayName").unwrap(),
            "Old RustLoad"
        );
        assert_eq!(
            uninstall.get_value::<String, _>("OldValue").unwrap(),
            "keep"
        );
        assert_eq!(
            hkcu.open_subkey(&old_paths_key)
                .unwrap()
                .get_value::<String, _>("")
                .unwrap(),
            "C:\\old\\rustload.exe"
        );
        assert_eq!(
            hkcu.open_subkey(old_app_key.as_str())
                .unwrap()
                .get_value::<String, _>("FriendlyAppName")
                .unwrap(),
            "Old RustLoad"
        );
    }

    #[test]
    fn failure_after_shortcut_removes_new_shortcut_and_writes_no_registry() {
        let tmp = TempDir::new("install-fail-shortcut");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        let err = install_app_inner(
            b"payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, _| {},
            Some(InstallStep::Shortcut),
        )
        .unwrap_err();
        assert!(err.to_string().contains("injected"), "{err}");
        assert!(!shortcut.exists());
        assert!(!layout.desktop_shortcut_path.exists());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(
            hkcu.open_subkey(format!("{}\\Classes", reg.prefix))
                .is_err()
        );
        assert!(
            hkcu.open_subkey(format!("{}\\Uninstall", reg.prefix))
                .is_err()
        );
    }

    #[test]
    fn association_registers_open_with_progid() {
        let tmp = TempDir::new("install-openwith");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        install_app(
            b"payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, _| {},
        )
        .unwrap();
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let open_with = hkcu
            .open_subkey(format!(
                "{}\\Classes\\.torrent\\OpenWithProgids",
                reg.prefix
            ))
            .unwrap();
        assert!(open_with.get_raw_value("RustLoad.Torrent").is_ok());
    }

    #[test]
    fn user_choice_conflict_detects_other_default() {
        assert_eq!(user_choice_conflict(Some("RustLoad.Torrent")), None);
        assert_eq!(user_choice_conflict(None), None);
        assert_eq!(
            user_choice_conflict(Some("qBittorrent.torrent")),
            Some("qBittorrent.torrent".to_owned())
        );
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
                desktop_shortcut: true,
                start_menu_shortcut: true,
                language: Language::Russian,
            },
            &layout,
            &mut |_, step| steps.push(step),
        )
        .expect("install into real profile");

        assert!(install_dir.join("rustload.exe").is_file());
        assert!(install_dir.join("uninstall.ps1").is_file());
        assert!(
            shortcut.is_file(),
            "shortcut missing at {}",
            shortcut.display()
        );
        let desktop_shortcut = layout.desktop_shortcut_path.clone();
        assert!(
            desktop_shortcut.is_file(),
            "desktop shortcut missing at {}",
            desktop_shortcut.display()
        );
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
        assert_eq!(
            hkcu.open_subkey(&layout.app_paths_key)
                .unwrap()
                .get_value::<String, _>("")
                .unwrap(),
            install_dir.join("rustload.exe").to_string_lossy()
        );
        assert!(
            hkcu.open_subkey(format!("{classes}\\Applications\\rustload.exe"))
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
        assert!(
            !install_dir.exists(),
            "install dir still exists: {}",
            install_dir.display()
        );
        assert!(!shortcut.exists(), "shortcut still exists");
        assert!(
            !desktop_shortcut.exists(),
            "desktop shortcut still exists at {}",
            desktop_shortcut.display()
        );
        assert!(
            hkcu.open_subkey(format!("{classes}\\RustLoad.Torrent"))
                .is_err()
        );
        assert!(
            hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustLoad")
                .is_err()
        );
        assert!(hkcu.open_subkey(&layout.app_paths_key).is_err());
        assert!(
            hkcu.open_subkey(format!("{classes}\\Applications\\rustload.exe"))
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
        let err = install_app(
            b"new exe payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, step| {
                steps.push(step);
            },
        )
        .unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("RustLoad") || message.contains("занят"),
            "{message}"
        );
        assert!(!install_dir.join("rustload.exe.new").exists());
        assert!(!shortcut.exists());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        assert!(
            hkcu.open_subkey(format!("{}\\Classes", reg.prefix))
                .is_err()
        );
        assert!(!steps.iter().any(|s| matches!(
            s,
            InstallStep::Association | InstallStep::UninstallEntry | InstallStep::Shortcut
        )));

        drop(lock);
        assert_eq!(fs::read(&exe).unwrap(), b"old exe");
        install_app(
            b"new exe payload",
            &request(&install_dir, true),
            &layout,
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new exe payload");
        assert!(shortcut.is_file());
    }

    #[test]
    fn install_can_skip_both_shortcuts() {
        let tmp = TempDir::new("install-no-shortcuts");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        let mut req = request(&install_dir, false);
        req.desktop_shortcut = false;
        req.start_menu_shortcut = false;
        let mut steps = Vec::new();
        install_app(b"payload", &req, &layout, &mut |_, step| {
            steps.push(step);
        })
        .unwrap();
        assert!(install_dir.join("rustload.exe").is_file());
        assert!(install_dir.join("uninstall.ps1").is_file());
        assert!(!shortcut.exists());
        assert!(!layout.desktop_shortcut_path.exists());
        assert!(!steps.contains(&InstallStep::Shortcut));
        assert_eq!(steps.last(), Some(&InstallStep::UninstallEntry));
    }

    #[test]
    fn detect_installed_uses_registry_and_uninstall_script() {
        let tmp = TempDir::new("install-detect");
        let reg = TestRegistry::new();
        let install_dir = tmp.join("RustLoad");
        let shortcut = tmp.join("StartMenu").join("RustLoad.lnk");
        let layout = reg.layout(&install_dir, &shortcut);
        assert_eq!(detect_installed(&layout), None);

        install_app(
            b"payload",
            &request(&install_dir, false),
            &layout,
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(
            detect_installed(&layout),
            Some(InstalledApp {
                install_dir: install_dir.clone(),
                version: Some("0.1.0".to_owned()),
            })
        );

        // A partial installation without rustload.exe (for example after an
        // antivirus quarantine) must offer install again, not uninstall.
        fs::remove_file(install_dir.join("rustload.exe")).unwrap();
        assert_eq!(detect_installed(&layout), None);
        write_file(&install_dir.join("rustload.exe"), b"payload");

        fs::remove_file(install_dir.join("uninstall.ps1")).unwrap();
        assert_eq!(detect_installed(&layout), None);

        write_file(&install_dir.join("uninstall.ps1"), b"# uninstall");
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        hkcu.delete_subkey_all(format!("{}\\Uninstall", reg.prefix))
            .unwrap();
        assert_eq!(
            detect_installed(&layout),
            Some(InstalledApp {
                install_dir: install_dir.clone(),
                version: None,
            })
        );
    }

    #[test]
    fn install_errors_are_localized() {
        let english = validate_install_dir(Path::new(""), Language::English)
            .unwrap_err()
            .to_string();
        assert!(
            english.contains("choose an installation folder"),
            "{english}"
        );
        let russian = validate_install_dir(Path::new(""), Language::Russian)
            .unwrap_err()
            .to_string();
        assert!(russian.contains("укажите папку установки"), "{russian}");

        let tmp = TempDir::new("install-err-lang");
        let file_path = tmp.join("occupied");
        write_file(&file_path, b"x");
        let error = validate_writable_dir_lang(&file_path, Language::English)
            .unwrap_err()
            .to_string();
        assert!(error.contains("occupied by a file"), "{error}");
        assert!(
            !error
                .chars()
                .any(|ch| ('\u{0400}'..='\u{04ff}').contains(&ch)),
            "{error}"
        );
    }

    #[test]
    fn survey_url_is_used_only_when_not_empty() {
        assert_eq!(non_empty_url(""), None);
        assert_eq!(non_empty_url("   "), None);
        assert_eq!(
            non_empty_url(" https://forms.gle/example "),
            Some("https://forms.gle/example")
        );
        assert_eq!(uninstall_survey_url(), non_empty_url(UNINSTALL_SURVEY_URL));
    }

    #[test]
    fn run_uninstall_script_reports_success_and_failure() {
        let tmp = TempDir::new("uninstall-runner");
        write_file(
            &tmp.join("uninstall.ps1"),
            b"Set-Content -LiteralPath (Join-Path $PSScriptRoot 'ran.txt') -Value 'ok'\r\nexit 0\r\n",
        );
        run_uninstall_script(tmp.path(), Language::Russian).unwrap();
        assert_eq!(fs::read(tmp.join("ran.txt")).unwrap(), b"ok\r\n");

        write_file(&tmp.join("uninstall.ps1"), b"exit 7\r\n");
        assert!(run_uninstall_script(tmp.path(), Language::Russian).is_err());

        let empty = TempDir::new("uninstall-runner-empty");
        assert!(run_uninstall_script(empty.path(), Language::Russian).is_err());
    }
}
