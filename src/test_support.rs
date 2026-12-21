use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static CLEANED: Once = Once::new();

pub struct TempDir {
    path: PathBuf,
}

fn stale_pid(name: &str) -> Option<u32> {
    let mut parts = name.rsplitn(4, '-');
    let _nanos = parts.next()?;
    let _id = parts.next()?;
    parts.next()?.parse().ok()
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut exit_code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut exit_code) != 0;
        CloseHandle(handle);
        !ok || exit_code == STILL_ACTIVE
    }
}

#[cfg(not(windows))]
fn process_alive(_pid: u32) -> bool {
    true
}

fn cleanup_stale_dirs(root: &Path) {
    CLEANED.call_once(|| {
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        let current = std::process::id();
        for entry in entries.flatten() {
            let Some(pid) = stale_pid(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            if pid != current && !process_alive(pid) && entry.path().is_dir() {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    });
}

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join("rustload-tests");
        cleanup_stale_dirs(&root);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = root.join(format!("{tag}-{}-{id}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.path.join(relative)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        if let Some(root) = self.path.parent() {
            let _ = fs::remove_dir(root);
        }
    }
}

#[cfg(windows)]
pub fn suppress_test_crash_dumps() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
    };
    use windows_sys::Win32::System::ErrorReporting::WerAddExcludedApplication;

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(name) = exe.file_name() else {
        return;
    };
    let wide: Vec<u16> = name.encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        WerAddExcludedApplication(wide.as_ptr(), 0);
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}

#[cfg(not(windows))]
pub fn suppress_test_crash_dumps() {}

pub fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dir");
    }
    fs::write(path, bytes).expect("write test file");
}
