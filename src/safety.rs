use std::path::Path;

use crate::model::CheckState;

pub fn interpret_defender_exit(code: Option<i32>) -> CheckState {
    match code {
        Some(0) => CheckState::Clean,
        Some(2) => CheckState::Threats,
        _ => CheckState::Failed,
    }
}

#[cfg(windows)]
fn defender_executable() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;

    if let Ok(program_files) = std::env::var("ProgramFiles") {
        let legacy = PathBuf::from(program_files)
            .join("Windows Defender")
            .join("MpCmdRun.exe");
        if legacy.is_file() {
            return Some(legacy);
        }
    }
    let program_data = std::env::var("ProgramData").ok()?;
    let platform = PathBuf::from(program_data)
        .join("Microsoft")
        .join("Windows Defender")
        .join("Platform");
    let mut candidates: Vec<(String, PathBuf)> = std::fs::read_dir(platform)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let exe = entry.path().join("MpCmdRun.exe");
            exe.is_file()
                .then(|| (entry.file_name().to_string_lossy().into_owned(), exe))
        })
        .collect();
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    candidates.pop().map(|(_, exe)| exe)
}

#[cfg(windows)]
pub fn scan_with_defender(path: &Path) -> CheckState {
    let Some(exe) = defender_executable() else {
        return CheckState::Unavailable;
    };
    let output = std::process::Command::new(exe)
        .arg("-Scan")
        .arg("-ScanType")
        .arg("3")
        .arg("-File")
        .arg(path)
        .arg("-DisableRemediation")
        .output();
    match output {
        Ok(output) => interpret_defender_exit(output.status.code()),
        Err(_) => CheckState::Unavailable,
    }
}

#[cfg(not(windows))]
pub fn scan_with_defender(_path: &Path) -> CheckState {
    CheckState::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defender_exit_codes_map_to_states() {
        assert_eq!(interpret_defender_exit(Some(0)), CheckState::Clean);
        assert_eq!(interpret_defender_exit(Some(2)), CheckState::Threats);
        assert_eq!(interpret_defender_exit(Some(1)), CheckState::Failed);
        assert_eq!(interpret_defender_exit(None), CheckState::Failed);
    }

    #[cfg(not(windows))]
    #[test]
    fn defender_is_unavailable_off_windows() {
        assert_eq!(
            scan_with_defender(Path::new("downloads")),
            CheckState::Unavailable
        );
    }
}
