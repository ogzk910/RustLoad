//! Minimal clipboard reader for magnet links pasted with Ctrl+V.

#[cfg(windows)]
pub fn read_text() -> Option<String> {
    use std::ptr;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return None;
        }
        let _guard = ClipboardGuard;
        let handle = GetClipboardData(u32::from(CF_UNICODETEXT));
        if handle.is_null() {
            return None;
        }
        let raw = GlobalLock(handle);
        if raw.is_null() {
            return None;
        }
        let byte_len = GlobalSize(handle);
        let units = byte_len / 2;
        let text = if units == 0 {
            None
        } else {
            let slice = std::slice::from_raw_parts(raw as *const u16, units);
            let len = slice.iter().position(|&unit| unit == 0).unwrap_or(units);
            Some(String::from_utf16_lossy(&slice[..len]))
        };
        GlobalUnlock(handle);
        let text = text?;
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    }
}

#[cfg(not(windows))]
pub fn read_text() -> Option<String> {
    use std::process::Command;

    fn output(command: &str, args: &[&str]) -> Option<String> {
        let output = Command::new(command).args(args).output().ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8(output.stdout).ok()?;
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    #[cfg(target_os = "macos")]
    {
        output("pbpaste", &[])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        output("wl-paste", &["--no-newline"])
            .or_else(|| output("xclip", &["-selection", "clipboard", "-o"]))
            .or_else(|| output("xsel", &["--clipboard", "--output"]))
    }
    #[cfg(not(any(target_os = "macos", unix)))]
    {
        None
    }
}
