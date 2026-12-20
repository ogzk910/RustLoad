use std::path::Path;

use anyhow::Result;

pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE: &str = "RustLoad";

pub fn autostart_command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

fn normalized_command(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .to_lowercase()
}

#[cfg(windows)]
mod imp {
    use super::*;
    use anyhow::Context;
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    pub fn apply_autostart(enabled: bool, exe: &Path) -> Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        apply_autostart_in(&hkcu, RUN_SUBKEY, RUN_VALUE, enabled, exe)
    }

    pub fn apply_autostart_in(
        reg: &RegKey,
        subkey: &str,
        value_name: &str,
        enabled: bool,
        exe: &Path,
    ) -> Result<()> {
        if enabled {
            let (key, _) = reg
                .create_subkey(subkey)
                .with_context(|| format!("не удалось открыть ключ реестра {subkey}"))?;
            key.set_value(value_name, &autostart_command(exe))
                .with_context(|| format!("не удалось записать автозапуск в {subkey}"))?;
        } else if let Ok(key) = reg.open_subkey_with_flags(subkey, winreg::enums::KEY_SET_VALUE) {
            let _ = key.delete_value(value_name);
        }
        Ok(())
    }

    pub fn autostart_points_to(exe: &Path) -> bool {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let Ok(key) = hkcu.open_subkey(RUN_SUBKEY) else {
            return false;
        };
        let Ok(value) = key.get_value::<String, _>(RUN_VALUE) else {
            return false;
        };
        normalized_command(&value) == normalized_command(&autostart_command(exe))
    }
}

#[cfg(windows)]
pub use imp::{apply_autostart, apply_autostart_in, autostart_points_to};

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn apply_autostart(_enabled: bool, _exe: &Path) -> Result<()> {
        Ok(())
    }

    pub fn autostart_points_to(_exe: &Path) -> bool {
        false
    }
}

#[cfg(not(windows))]
pub use imp::{apply_autostart, autostart_points_to};

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    #[test]
    fn autostart_entry_roundtrip() {
        let prefix = format!(r"Software\RustLoadTest\Run-{}", std::process::id());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let exe = Path::new(r"C:\Apps\RustLoad\rustload.exe");
        apply_autostart_in(&hkcu, &prefix, RUN_VALUE, true, exe).unwrap();
        let key = hkcu.open_subkey(&prefix).unwrap();
        let value: String = key.get_value(RUN_VALUE).unwrap();
        assert_eq!(value, "\"C:\\Apps\\RustLoad\\rustload.exe\"");
        apply_autostart_in(&hkcu, &prefix, RUN_VALUE, false, exe).unwrap();
        assert!(
            hkcu.open_subkey(&prefix)
                .unwrap()
                .get_value::<String, _>(RUN_VALUE)
                .is_err()
        );
        let _ = hkcu.delete_subkey_all(&prefix);
    }

    #[test]
    fn command_comparison_ignores_quotes_and_case() {
        assert_eq!(
            normalized_command("\"C:\\Apps\\RustLoad\\rustload.exe\""),
            normalized_command("c:/apps/rustload/RUSTLOAD.EXE")
        );
    }
}
