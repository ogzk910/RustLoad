#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, TaskbarList};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows_sys::core::{GUID, HRESULT};

    const IID_ITASKBARLIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);

    #[repr(C)]
    struct ITaskbarList3Vtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        hr_init: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        add_taskbar_tab: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
        delete_tab: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
        activate_tab: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
        set_active_alt: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
        mark_fullscreen_window: unsafe extern "system" fn(*mut c_void, HWND, i32) -> HRESULT,
        set_progress_value: unsafe extern "system" fn(*mut c_void, HWND, u64, u64) -> HRESULT,
        set_progress_state: unsafe extern "system" fn(*mut c_void, HWND, i32) -> HRESULT,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: isize) -> i32 {
        let target = lparam as *mut (u32, HWND);
        let (pid, found) = unsafe { &mut *target };
        let mut window_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut window_pid);
        }
        if window_pid != *pid || unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let mut class_buf = [0u16; 64];
        let class_len =
            unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
        let class_name = String::from_utf16_lossy(&class_buf[..class_len.max(0) as usize]);
        if class_name != "Window Class" {
            return 1;
        }
        let mut title_buf = [0u16; 64];
        let title_len =
            unsafe { GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
        let title = String::from_utf16_lossy(&title_buf[..title_len.max(0) as usize]);
        if title == "RustLoad" {
            *found = hwnd;
            return 0;
        }
        1
    }

    fn main_window() -> Option<HWND> {
        let mut state: (u32, HWND) = (std::process::id(), std::ptr::null_mut());
        unsafe {
            EnumWindows(Some(enum_proc), &mut state as *mut _ as isize);
        }
        if state.1.is_null() {
            None
        } else {
            Some(state.1)
        }
    }

    struct ComPtr(*mut c_void);

    impl ComPtr {
        fn vtbl(&self) -> &ITaskbarList3Vtbl {
            unsafe { &**(self.0 as *mut *const ITaskbarList3Vtbl) }
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    (self.vtbl().release)(self.0);
                }
            }
        }
    }

    pub struct TaskbarProgress {
        list: Option<ComPtr>,
        hwnd: Option<HWND>,
        com_initialized: bool,
        state: i32,
        last_permille: u64,
    }

    impl TaskbarProgress {
        pub fn new() -> Self {
            let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            let com_initialized = hr >= 0;
            let mut raw: *mut c_void = std::ptr::null_mut();
            let create_hr = unsafe {
                CoCreateInstance(
                    &TaskbarList,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_ITASKBARLIST3,
                    &mut raw,
                )
            };
            let list = if create_hr >= 0 && !raw.is_null() {
                let ptr = ComPtr(raw);
                let init_hr = unsafe { (ptr.vtbl().hr_init)(ptr.0) };
                if init_hr >= 0 { Some(ptr) } else { None }
            } else {
                None
            };
            Self {
                list,
                hwnd: main_window(),
                com_initialized,
                state: TBPF_NOPROGRESS,
                last_permille: u64::MAX,
            }
        }

        fn hwnd(&mut self) -> Option<HWND> {
            if self.hwnd.is_none()
                || !self
                    .hwnd
                    .is_some_and(|h| unsafe { IsWindowVisible(h) } != 0)
            {
                self.hwnd = main_window();
            }
            self.hwnd
        }

        /// Shows overall download progress; `None` clears it.
        pub fn update(&mut self, progress: Option<(u64, u64)>, paused: bool) {
            let Some(hwnd) = self.hwnd() else {
                return;
            };
            let Some(list) = &self.list else {
                return;
            };
            let vtbl = list.vtbl();
            match progress {
                Some((done, total)) if total > 0 => {
                    let state = if paused { TBPF_PAUSED } else { TBPF_NORMAL };
                    if self.state != state {
                        unsafe {
                            (vtbl.set_progress_state)(list.0, hwnd, state);
                        }
                        self.state = state;
                    }
                    let permille = ((done as u128 * 1000) / total as u128).min(1000) as u64;
                    if permille != self.last_permille {
                        unsafe {
                            (vtbl.set_progress_value)(list.0, hwnd, done, total);
                        }
                        self.last_permille = permille;
                    }
                }
                _ => {
                    if self.state != TBPF_NOPROGRESS {
                        unsafe {
                            (vtbl.set_progress_state)(list.0, hwnd, TBPF_NOPROGRESS);
                        }
                        self.state = TBPF_NOPROGRESS;
                        self.last_permille = u64::MAX;
                    }
                }
            }
        }
    }

    impl Default for TaskbarProgress {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Drop for TaskbarProgress {
        fn drop(&mut self) {
            if let Some(list) = &self.list
                && let Some(hwnd) = self.hwnd
            {
                unsafe {
                    (list.vtbl().set_progress_state)(list.0, hwnd, TBPF_NOPROGRESS);
                }
            }
            self.list.take();
            if self.com_initialized {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    // The COM pointer is only used from the UI thread that created it.
    unsafe impl Send for TaskbarProgress {}
}

#[cfg(not(windows))]
mod imp {
    pub struct TaskbarProgress;

    impl TaskbarProgress {
        pub fn new() -> Self {
            Self
        }

        pub fn update(&mut self, _progress: Option<(u64, u64)>, _paused: bool) {}
    }

    impl Default for TaskbarProgress {
        fn default() -> Self {
            Self::new()
        }
    }
}

pub use imp::TaskbarProgress;
