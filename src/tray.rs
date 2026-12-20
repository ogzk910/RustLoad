use crate::engine::EngineHandle;
use crate::format::format_speed_lang;
use crate::i18n::{Language, pick};
use crate::model::EngineSnapshot;

pub fn tooltip_for_snapshot(snapshot: &EngineSnapshot) -> String {
    let speed = snapshot.total_speed_bps();
    let active = snapshot
        .torrents
        .iter()
        .filter(|t| t.status.is_active())
        .count();
    if speed > 0 {
        format!("RustLoad · {}", format_speed_lang(speed, snapshot.lang))
    } else if active > 0 {
        match snapshot.lang {
            Language::Russian => "RustLoad · идёт загрузка".to_owned(),
            Language::English => "RustLoad · downloading".to_owned(),
        }
    } else {
        match snapshot.lang {
            Language::Russian => "RustLoad · нет активных загрузок".to_owned(),
            Language::English => "RustLoad · no active downloads".to_owned(),
        }
    }
}

fn completion_balloon(lang: Language, names: &[String]) -> (String, String) {
    if names.len() == 1 {
        let name = &names[0];
        match lang {
            Language::Russian => (
                "Загрузка завершена".to_owned(),
                format!("Загрузка «{name}» завершена"),
            ),
            Language::English => (
                "Download complete".to_owned(),
                format!("{name} has finished downloading"),
            ),
        }
    } else {
        let shown: Vec<String> = names.iter().take(3).cloned().collect();
        let mut list = shown.join(", ");
        if names.len() > 3 {
            match lang {
                Language::Russian => list.push_str(&format!(" и ещё {}", names.len() - 3)),
                Language::English => list.push_str(&format!(" and {} more", names.len() - 3)),
            }
        }
        match lang {
            Language::Russian => ("Загрузки завершены".to_owned(), format!("Готово: {list}")),
            Language::English => ("Downloads complete".to_owned(), format!("Finished: {list}")),
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use crate::model::TorrentStatus;
    use eframe::egui::{self, ViewportCommand};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIM_ADD,
        NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
        DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
        GetSystemMetrics, GetWindowLongPtrW, HICON, HMENU, IDC_ARROW, IDI_APPLICATION, IMAGE_ICON,
        LR_DEFAULTCOLOR, LoadCursorW, LoadIconW, LoadImageW, MF_DEFAULT, MF_STRING, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, SM_CXSMICON, SM_CYSMICON, SW_SHOW,
        SetForegroundWindow, SetTimer, SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_COMMAND,
        WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER,
        WNDCLASSEXW, WS_OVERLAPPED,
    };

    const WM_TRAY: u32 = WM_APP + 1;
    const WM_BALLOON: u32 = WM_APP + 2;
    const TRAY_ID: u32 = 1;
    const TIMER_ID: usize = 1;
    const CMD_SHOW: usize = 1;
    const CMD_EXIT: usize = 2;
    const CLASS_NAME: &str = "RustLoadTrayWindow";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn fill_wide(dst: &mut [u16], text: &str) {
        dst.fill(0);
        for (slot, code) in dst.iter_mut().zip(text.encode_utf16()) {
            *slot = code;
        }
    }

    struct TrayShared {
        ctx: egui::Context,
        engine: EngineHandle,
        ui_hidden: Arc<AtomicBool>,
        quit_requested: Arc<AtomicBool>,
        balloon: Mutex<Option<(String, String)>>,
        last_tip: Mutex<String>,
        last_wake: Mutex<u64>,
        completed: Mutex<HashMap<String, bool>>,
    }

    impl TrayShared {
        fn show_window(&self) {
            self.ui_hidden.store(false, Ordering::Relaxed);
            self.engine
                .send(crate::engine::EngineCommand::SetUiHidden(false));
            self.ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            self.ctx
                .send_viewport_cmd(ViewportCommand::Minimized(false));
            self.ctx.send_viewport_cmd(ViewportCommand::Focus);
            self.ctx.request_repaint();
        }

        fn request_exit(&self) {
            self.quit_requested.store(true, Ordering::Relaxed);
            self.ctx.send_viewport_cmd(ViewportCommand::Close);
            self.ctx.request_repaint();
        }

        fn refresh_tooltip(&self, hwnd: HWND) {
            let (wake_seq, tip, lang, newly_done) = self.engine.observe(|snapshot| {
                let mut newly = Vec::new();
                {
                    let mut map = self.completed.lock().unwrap();
                    for view in &snapshot.torrents {
                        let done = view.status == TorrentStatus::Completed;
                        match map.get(&view.info_hash).copied() {
                            Some(false) if done => newly.push(view.name.clone()),
                            None if done => newly.push(view.name.clone()),
                            _ => {}
                        }
                        map.insert(view.info_hash.clone(), done);
                    }
                    let known: std::collections::HashSet<&str> = snapshot
                        .torrents
                        .iter()
                        .map(|view| view.info_hash.as_str())
                        .collect();
                    map.retain(|hash, _| known.contains(hash.as_str()));
                }
                (
                    snapshot.wake_seq,
                    tooltip_for_snapshot(snapshot),
                    snapshot.lang,
                    newly,
                )
            });
            if !newly_done.is_empty()
                && let Ok(mut slot) = self.balloon.lock()
            {
                *slot = Some(completion_balloon(lang, &newly_done));
                drop(slot);
                self.show_balloon(hwnd);
            }
            {
                let mut wake = self.last_wake.lock().unwrap();
                if self.ui_hidden.load(Ordering::Relaxed) && wake_seq != *wake {
                    *wake = wake_seq;
                    drop(wake);
                    self.show_window();
                    return;
                }
                *wake = wake_seq;
            }
            let mut last = self.last_tip.lock().unwrap();
            if *last == tip {
                return;
            }
            *last = tip.clone();
            let mut data = base_nid(hwnd, NIF_TIP);
            fill_wide(&mut data.szTip, &tip);
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }

        fn show_balloon(&self, hwnd: HWND) {
            let Some((title, body)) = self.balloon.lock().unwrap().take() else {
                return;
            };
            let mut data = base_nid(hwnd, NIF_INFO);
            fill_wide(&mut data.szInfoTitle, &title);
            fill_wide(&mut data.szInfo, &body);
            data.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
    }

    fn base_nid(hwnd: HWND, flags: u32) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = TRAY_ID;
        data.uFlags = flags;
        data
    }

    fn show_menu(hwnd: HWND, shared: &TrayShared) {
        unsafe {
            let menu: HMENU = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let lang = shared.engine.observe(|snapshot| snapshot.lang);
            let open = wide(pick(lang, "Открыть RustLoad", "Open RustLoad"));
            let exit = wide(pick(lang, "Выход", "Exit"));
            AppendMenuW(menu, MF_STRING | MF_DEFAULT, CMD_SHOW, open.as_ptr());
            AppendMenuW(menu, MF_STRING, CMD_EXIT, exit.as_ptr());
            let mut point = POINT { x: 0, y: 0 };
            GetCursorPos(&mut point);
            SetForegroundWindow(hwnd);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            let _ = PostMessageW(hwnd, 0, 0, 0);
            DestroyMenu(menu);
            match command as usize {
                CMD_SHOW => shared.show_window(),
                CMD_EXIT => shared.request_exit(),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const TrayShared;
        if raw.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let shared = unsafe { &*raw };
        match msg {
            WM_TRAY => {
                let event = (lparam as u32) & 0xFFFF;
                match event {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => shared.show_window(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd, shared),
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                match wparam & 0xFFFF {
                    CMD_SHOW => shared.show_window(),
                    CMD_EXIT => shared.request_exit(),
                    _ => {}
                }
                0
            }
            WM_TIMER => {
                shared.refresh_tooltip(hwnd);
                0
            }
            WM_BALLOON => {
                shared.show_balloon(hwnd);
                0
            }
            WM_CLOSE => {
                unsafe {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    /// Runs on the tray thread; reports the window handle through `ready`
    /// once the icon is visible, then pumps messages until WM_CLOSE.
    unsafe fn tray_thread(shared: Arc<TrayShared>, ready: mpsc::SyncSender<Option<isize>>) {
        unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let class_name = wide(CLASS_NAME);
            let window_name = wide("RustLoad");
            let wndclass = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            if RegisterClassExW(&wndclass) == 0 {
                tracing::warn!("failed to register tray window class");
                let _ = ready.send(None);
                return;
            }
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                tracing::warn!("failed to create tray window");
                let _ = ready.send(None);
                return;
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Arc::as_ptr(&shared) as isize);

            let icon_w = GetSystemMetrics(SM_CXSMICON).max(16);
            let icon_h = GetSystemMetrics(SM_CYSMICON).max(16);
            let mut icon = LoadImageW(
                hinstance,
                std::ptr::dangling::<u16>(),
                IMAGE_ICON,
                icon_w,
                icon_h,
                LR_DEFAULTCOLOR,
            ) as HICON;
            let owns_icon = !icon.is_null();
            if icon.is_null() {
                icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
            }

            let mut data = base_nid(hwnd, NIF_MESSAGE | NIF_TIP);
            data.uCallbackMessage = WM_TRAY;
            data.hIcon = icon;
            fill_wide(&mut data.szTip, "RustLoad");
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                tracing::warn!("failed to add tray icon");
                DestroyWindow(hwnd);
                if owns_icon && !icon.is_null() {
                    DestroyIcon(icon);
                }
                let _ = ready.send(None);
                return;
            }
            let _ = ready.send(Some(hwnd as isize));
            SetTimer(hwnd, TIMER_ID, 1000, None);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            Shell_NotifyIconW(NIM_DELETE, &data);
            if owns_icon && !icon.is_null() {
                DestroyIcon(icon);
            }
        }
    }

    pub struct Tray {
        hwnd: isize,
        shared: Arc<TrayShared>,
        join: Option<JoinHandle<()>>,
    }

    impl Tray {
        pub fn start(
            ctx: egui::Context,
            engine: EngineHandle,
            ui_hidden: Arc<AtomicBool>,
            quit_requested: Arc<AtomicBool>,
        ) -> Option<Self> {
            let initial = engine.snapshot();
            let initial_wake = initial.wake_seq;
            let completed = initial
                .torrents
                .iter()
                .map(|view| {
                    (
                        view.info_hash.clone(),
                        view.status == TorrentStatus::Completed,
                    )
                })
                .collect();
            let shared = Arc::new(TrayShared {
                ctx,
                engine,
                ui_hidden,
                quit_requested,
                balloon: Mutex::new(None),
                last_tip: Mutex::new(String::new()),
                last_wake: Mutex::new(initial_wake),
                completed: Mutex::new(completed),
            });
            let (tx, rx) = mpsc::sync_channel::<Option<isize>>(1);
            let thread_shared = shared.clone();
            let join = thread::Builder::new()
                .name("rustload-tray".to_owned())
                .spawn(move || unsafe {
                    tray_thread(thread_shared, tx);
                })
                .ok()?;
            let hwnd = rx.recv_timeout(Duration::from_secs(3)).ok()??;
            Some(Self {
                hwnd,
                shared,
                join: Some(join),
            })
        }

        pub fn notify(&self, title: &str, body: &str) {
            *self.shared.balloon.lock().unwrap() = Some((title.to_owned(), body.to_owned()));
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_BALLOON, 0, 0);
            }
        }

        pub fn show_window(&self) {
            self.shared.show_window();
        }

        pub fn request_exit(&self) {
            self.shared.request_exit();
        }

        pub fn window_handle(&self) -> isize {
            self.hwnd
        }

        fn stop(&mut self) {
            if let Some(join) = self.join.take() {
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
                }
                let _ = join.join();
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            self.stop();
        }
    }

    pub fn open_url(url: &str) {
        let operation = wide("open");
        let target = wide(url);
        unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOW,
            );
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    pub struct Tray;

    impl Tray {
        pub fn start(
            _ctx: eframe::egui::Context,
            _engine: EngineHandle,
            _ui_hidden: Arc<AtomicBool>,
            _quit_requested: Arc<AtomicBool>,
        ) -> Option<Self> {
            None
        }

        pub fn notify(&self, _title: &str, _body: &str) {}
        pub fn show_window(&self) {}
        pub fn request_exit(&self) {}
        pub fn window_handle(&self) -> isize {
            0
        }
    }

    pub fn open_url(_url: &str) {}
}

pub use imp::{Tray, open_url};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LoadState, TorrentStatus, TorrentView};
    use std::path::PathBuf;

    fn view(status: TorrentStatus, speed: u64) -> TorrentView {
        TorrentView {
            info_hash: "a".to_owned(),
            name: "a".to_owned(),
            total_bytes: 100,
            progress_bytes: 10,
            speed_bps: speed,
            peers: 1,
            eta_secs: None,
            status,
            output_folder: PathBuf::from("C:/Downloads/a"),
            folder_exists: true,
        }
    }

    #[test]
    fn tooltip_shows_speed_or_state() {
        let snapshot = EngineSnapshot {
            load: LoadState::Ready,
            torrents: vec![view(TorrentStatus::Downloading, 2 * 1024 * 1024)],
            pending_add: None,
            banner: None,
            fatal: None,
            download_dir: PathBuf::new(),
            tuning_line: String::new(),
            wake_seq: 0,
            lang: Language::Russian,
        };
        assert_eq!(tooltip_for_snapshot(&snapshot), "RustLoad · 2,0 МБ/с");

        let searching = EngineSnapshot {
            torrents: vec![view(TorrentStatus::SearchingPeers, 0)],
            ..snapshot.clone()
        };
        assert_eq!(tooltip_for_snapshot(&searching), "RustLoad · идёт загрузка");

        let idle = EngineSnapshot {
            torrents: vec![view(TorrentStatus::Completed, 0)],
            ..snapshot
        };
        assert_eq!(
            tooltip_for_snapshot(&idle),
            "RustLoad · нет активных загрузок"
        );
    }
}
