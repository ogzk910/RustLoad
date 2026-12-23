use crate::engine::EngineHandle;
use crate::format::format_speed_lang;
use crate::i18n::Language;
#[cfg(windows)]
use crate::i18n::pick;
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

#[cfg(any(windows, test))]
fn is_finished_status(status: &crate::model::TorrentStatus) -> bool {
    matches!(
        status,
        crate::model::TorrentStatus::Completed | crate::model::TorrentStatus::Seeding
    )
}

#[cfg(any(windows, test))]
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
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use crate::model::TorrentStatus;
    use crate::tray_menu::{self, MenuAction, MenuModel, TrayMenuRenderer};
    use eframe::egui::{self, ViewportCommand};
    use windows_sys::Win32::Foundation::{
        HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
        GetDeviceCaps, LOGPIXELSX, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
    };
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
        DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
        GetSystemMetrics, GetWindowLongPtrW, HICON, HMENU, IDC_ARROW, IDI_APPLICATION, IMAGE_ICON,
        LR_DEFAULTCOLOR, LoadCursorW, LoadIconW, LoadImageW, MF_DEFAULT, MF_STRING, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, SM_CXSMICON, SM_CYSMICON, SPI_GETWORKAREA,
        SW_HIDE, SW_SHOW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, ShowWindow,
        SystemParametersInfoW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
        TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WA_INACTIVE, WM_ACTIVATE, WM_APP,
        WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPED, WS_POPUP,
    };

    const WM_TRAY: u32 = WM_APP + 1;
    const WM_BALLOON: u32 = WM_APP + 2;
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const TRAY_ID: u32 = 1;
    const TIMER_ID: usize = 1;
    const CMD_SHOW: usize = 1;
    const CMD_EXIT: usize = 2;
    const CLASS_NAME: &str = "RustLoadTrayWindow";
    const MENU_CLASS_NAME: &str = "RustLoadTrayMenu";
    const MENU_WIDTH: i32 = 296;
    const MENU_HEIGHT: i32 = 230;
    const ICON_RESOURCE_ID: usize = 1;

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
        dark_theme: Arc<AtomicBool>,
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
                        let done = is_finished_status(&view.status);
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

        fn menu_model(&self) -> MenuModel {
            let dark = self.dark_theme.load(Ordering::Relaxed);
            self.engine.observe(|snapshot| {
                let has_active = snapshot.torrents.iter().any(|view| view.status.is_active());
                let can_resume = snapshot
                    .torrents
                    .iter()
                    .any(|view| view.status == TorrentStatus::Paused);
                MenuModel {
                    lang: snapshot.lang,
                    dark,
                    has_active,
                    can_resume,
                    speed_bps: snapshot.total_speed_bps(),
                }
            })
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

    fn app_tray_icon(hinstance: HINSTANCE, w: i32, h: i32) -> (HICON, bool) {
        let icon = unsafe {
            LoadImageW(
                hinstance,
                ICON_RESOURCE_ID as *const u16,
                IMAGE_ICON,
                w,
                h,
                LR_DEFAULTCOLOR,
            )
        } as HICON;
        if !icon.is_null() {
            return (icon, true);
        }
        let fallback = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        (fallback, false)
    }

    fn dpi_scale() -> f32 {
        unsafe {
            let dc = GetDC(std::ptr::null_mut());
            if dc.is_null() {
                return 1.0;
            }
            let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
            ReleaseDC(std::ptr::null_mut(), dc);
            if dpi > 0 {
                (dpi as f32 / 96.0).clamp(1.0, 4.0)
            } else {
                1.0
            }
        }
    }

    fn update_layered(hwnd: HWND, x: i32, y: i32, width: i32, height: i32, pixels: &[u8]) -> bool {
        if width <= 0 || height <= 0 || pixels.len() < (width * height * 4) as usize {
            return false;
        }
        unsafe {
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return false;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return false;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: Default::default(),
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return false;
            }
            std::ptr::copy_nonoverlapping(
                pixels.as_ptr(),
                bits as *mut u8,
                (width * height * 4) as usize,
            );
            let old = SelectObject(mem_dc, bitmap);
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let dst = POINT { x, y };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                hwnd, screen_dc, &dst, &size, mem_dc, &src, 0, &blend, ULW_ALPHA,
            ) != 0;
            SelectObject(mem_dc, old);
            DeleteObject(bitmap);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            ok
        }
    }

    fn place_menu(model: &MenuModel, anchor: POINT, scale: f32) -> (i32, i32, i32, i32) {
        let (lw, lh) = tray_menu::window_logical_size(model);
        let width = (lw * scale).ceil() as i32;
        let height = (lh * scale).ceil() as i32;
        let mut work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut c_void, 0);
        }
        let shadow_top = (tray_menu::SHADOW_T * scale).round() as i32;
        let shadow_bottom = (tray_menu::SHADOW_B * scale).round() as i32;
        let min_x = work.left + 4;
        let max_x = (work.right - width - 4).max(min_x);
        let x = (anchor.x - width / 2).clamp(min_x, max_x);
        let mut y = anchor.y - height + shadow_bottom - 8;
        if y < work.top + 4 {
            y = anchor.y + 8 - shadow_top;
        }
        let min_y = work.top + 4;
        let max_y = (work.bottom - height - 4).max(min_y);
        let y = y.clamp(min_y, max_y);
        (x, y, width, height)
    }

    struct TrayMenu {
        hwnd: HWND,
        renderer: Option<TrayMenuRenderer>,
        model: Option<MenuModel>,
        hover: Option<usize>,
        pressed: Option<usize>,
        selected: Option<usize>,
        scale: f32,
        anchor: Option<POINT>,
        visible: bool,
        tracking: bool,
    }

    impl TrayMenu {
        fn new(hinstance: HINSTANCE) -> Option<Self> {
            let renderer = TrayMenuRenderer::new();
            renderer.as_ref()?;
            unsafe {
                let class_name = wide(MENU_CLASS_NAME);
                let wndclass = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(host_wnd_proc),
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
                let _ = RegisterClassExW(&wndclass);
                let title = wide("RustLoad");
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    MENU_WIDTH,
                    MENU_HEIGHT,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinstance,
                    std::ptr::null(),
                );
                if hwnd.is_null() {
                    return None;
                }
                Some(Self {
                    hwnd,
                    renderer,
                    model: None,
                    hover: None,
                    pressed: None,
                    selected: None,
                    scale: 1.0,
                    anchor: None,
                    visible: false,
                    tracking: false,
                })
            }
        }

        fn hide(&mut self) {
            if self.visible {
                unsafe {
                    ShowWindow(self.hwnd, SW_HIDE);
                }
            }
            self.visible = false;
            self.model = None;
            self.hover = None;
            self.pressed = None;
            self.selected = None;
            self.anchor = None;
            self.tracking = false;
        }
    }

    struct TrayHost {
        shared: Arc<TrayShared>,
        hwnd: HWND,
        menu: Option<TrayMenu>,
    }

    impl TrayHost {
        fn repaint_menu(&mut self) {
            let Some(menu) = &mut self.menu else {
                return;
            };
            if !menu.visible {
                return;
            }
            let Some(model) = menu.model.clone() else {
                return;
            };
            let Some(anchor) = menu.anchor else {
                return;
            };
            let (x, y, _, _) = place_menu(&model, anchor, menu.scale);
            let hover = menu.hover;
            let pressed = menu.pressed;
            let selected = menu.selected;
            let scale = menu.scale;
            let hwnd = menu.hwnd;
            let Some(renderer) = menu.renderer.as_mut() else {
                return;
            };
            let (pixels, w, h) = renderer.render(&model, hover, pressed, selected, scale);
            update_layered(hwnd, x, y, w, h, pixels);
        }

        fn show_menu(&mut self, anchor: POINT) {
            let Some(menu) = &mut self.menu else {
                show_native_menu(self.hwnd, &self.shared);
                return;
            };
            let model = self.shared.menu_model();
            let scale = dpi_scale();
            let (x, y, _, _) = place_menu(&model, anchor, scale);
            let hwnd = menu.hwnd;
            let drawn = {
                let Some(renderer) = menu.renderer.as_mut() else {
                    return;
                };
                let (pixels, w, h) = renderer.render(&model, None, None, None, scale);
                update_layered(hwnd, x, y, w, h, pixels)
            };
            if !drawn {
                return;
            }
            menu.scale = scale;
            menu.anchor = Some(anchor);
            menu.model = Some(model);
            menu.hover = None;
            menu.pressed = None;
            menu.selected = None;
            menu.visible = true;
            menu.tracking = false;
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                SetFocus(hwnd);
                SetTimer(self.hwnd, TIMER_ID, 250, None);
            }
        }

        fn hide_menu(&mut self) {
            if let Some(menu) = &mut self.menu {
                menu.hide();
            }
            unsafe {
                SetTimer(self.hwnd, TIMER_ID, 1000, None);
            }
        }

        fn refresh_menu(&mut self) {
            let visible = self.menu.as_ref().is_some_and(|menu| menu.visible);
            if !visible {
                return;
            }
            let model = self.shared.menu_model();
            let changed = self
                .menu
                .as_ref()
                .and_then(|menu| menu.model.as_ref())
                .is_some_and(|current| *current != model);
            if changed {
                if let Some(menu) = &mut self.menu {
                    menu.model = Some(model);
                }
                self.repaint_menu();
            }
        }

        fn activate(&mut self, index: usize) {
            let Some(menu) = &self.menu else {
                return;
            };
            let Some(model) = menu.model.clone() else {
                return;
            };
            self.hide_menu();
            match index {
                0 => match model.pause_action() {
                    Some(MenuAction::PauseAll) => {
                        self.shared
                            .engine
                            .send(crate::engine::EngineCommand::PauseAll);
                    }
                    Some(MenuAction::ResumeAll) => {
                        self.shared
                            .engine
                            .send(crate::engine::EngineCommand::ResumeAll);
                    }
                    _ => {}
                },
                1 => self.shared.show_window(),
                2 => self.shared.request_exit(),
                _ => {}
            }
        }

        fn menu_hit(&self, lparam: LPARAM) -> Option<usize> {
            let menu = self.menu.as_ref()?;
            let model = menu.model.as_ref()?;
            let x = (lparam & 0xFFFF) as u16 as i16 as f32;
            let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as f32;
            tray_menu::hit_test(model, x, y, menu.scale)
        }
    }

    fn show_native_menu(hwnd: HWND, shared: &TrayShared) {
        unsafe {
            let menu: HMENU = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let lang = shared.engine.observe(|snapshot| snapshot.lang);
            let open = wide(pick(lang, "Открыть приложение", "Open app"));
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

    unsafe extern "system" fn host_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayHost;
        if raw.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let host = unsafe { &mut *raw };
        let is_menu = host.menu.as_ref().is_some_and(|menu| menu.hwnd == hwnd);
        if is_menu {
            match msg {
                WM_MOUSEMOVE => {
                    let track_now = host
                        .menu
                        .as_ref()
                        .is_some_and(|menu| menu.visible && !menu.tracking);
                    if track_now {
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe {
                            TrackMouseEvent(&mut track);
                        }
                        if let Some(menu) = &mut host.menu {
                            menu.tracking = true;
                        }
                    }
                    let Some(menu_state) = host.menu.as_ref() else {
                        return 0;
                    };
                    if !menu_state.visible {
                        return 0;
                    }
                    let mut next = host.menu_hit(lparam);
                    if next == Some(0)
                        && menu_state
                            .model
                            .as_ref()
                            .is_some_and(|model| !model.pause_enabled())
                    {
                        next = None;
                    }
                    if menu_state.hover != next {
                        if let Some(menu) = &mut host.menu {
                            menu.hover = next;
                        }
                        host.repaint_menu();
                    }
                    0
                }
                WM_MOUSELEAVE => {
                    if let Some(menu) = &mut host.menu {
                        menu.tracking = false;
                        menu.hover = None;
                        menu.pressed = None;
                    }
                    host.repaint_menu();
                    0
                }
                WM_LBUTTONDOWN => {
                    let hit = host.menu_hit(lparam);
                    if let Some(menu) = &mut host.menu {
                        menu.pressed = hit;
                        menu.hover = hit;
                    }
                    host.repaint_menu();
                    0
                }
                WM_LBUTTONUP => {
                    let hit = host.menu_hit(lparam);
                    let enabled = match hit {
                        Some(0) => host
                            .menu
                            .as_ref()
                            .and_then(|menu| menu.model.as_ref())
                            .is_some_and(|model| model.pause_enabled()),
                        Some(_) => true,
                        None => false,
                    };
                    if let Some(menu) = &mut host.menu {
                        menu.pressed = None;
                    }
                    if enabled {
                        if let Some(index) = hit {
                            host.activate(index);
                        }
                    } else {
                        host.repaint_menu();
                    }
                    0
                }
                WM_KEYDOWN => {
                    let key = wparam as u16;
                    match key {
                        VK_ESCAPE => host.hide_menu(),
                        VK_DOWN | VK_UP => {
                            if let Some(menu) = &mut host.menu {
                                let enabled: Vec<usize> = menu
                                    .model
                                    .as_ref()
                                    .map(|model| {
                                        let mut items = Vec::new();
                                        if model.pause_enabled() {
                                            items.push(0);
                                        }
                                        items.push(1);
                                        items.push(2);
                                        items
                                    })
                                    .unwrap_or_default();
                                if !enabled.is_empty() {
                                    let pos = menu
                                        .selected
                                        .and_then(|s| enabled.iter().position(|i| *i == s));
                                    let next = match (pos, key) {
                                        (Some(p), VK_DOWN) => (p + 1) % enabled.len(),
                                        (Some(p), _) => (p + enabled.len() - 1) % enabled.len(),
                                        (None, VK_DOWN) => 0,
                                        (None, _) => enabled.len() - 1,
                                    };
                                    menu.selected = Some(enabled[next]);
                                    menu.hover = menu.selected;
                                }
                            }
                            host.repaint_menu();
                        }
                        VK_RETURN => {
                            let selected = host.menu.as_ref().and_then(|menu| menu.selected);
                            if let Some(index) = selected {
                                host.activate(index);
                            }
                        }
                        _ => {}
                    }
                    0
                }
                WM_ACTIVATE => {
                    if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                        host.hide_menu();
                    }
                    0
                }
                WM_CLOSE => {
                    host.hide_menu();
                    0
                }
                _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        } else {
            match msg {
                WM_TRAY => {
                    let event = (lparam as u32) & 0xFFFF;
                    match event {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                            host.hide_menu();
                            host.shared.show_window();
                        }
                        WM_RBUTTONUP => {
                            let mut point = POINT { x: 0, y: 0 };
                            unsafe {
                                GetCursorPos(&mut point);
                            }
                            host.show_menu(point);
                        }
                        _ => {}
                    }
                    0
                }
                WM_COMMAND => {
                    match wparam & 0xFFFF {
                        CMD_SHOW => host.shared.show_window(),
                        CMD_EXIT => host.shared.request_exit(),
                        _ => {}
                    }
                    0
                }
                WM_TIMER => {
                    host.shared.refresh_tooltip(hwnd);
                    host.refresh_menu();
                    0
                }
                WM_BALLOON => {
                    host.shared.show_balloon(hwnd);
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
    }

    /// Runs on the tray thread; reports the window handle through `ready`
    /// once the icon is visible, then pumps messages until WM_CLOSE.
    unsafe fn tray_thread(shared: Arc<TrayShared>, ready: mpsc::SyncSender<Option<isize>>) {
        unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let icon_w = GetSystemMetrics(SM_CXSMICON).max(16);
            let icon_h = GetSystemMetrics(SM_CYSMICON).max(16);
            let (icon, owns_icon) = app_tray_icon(hinstance, icon_w, icon_h);

            let class_name = wide(CLASS_NAME);
            let window_name = wide("RustLoad");
            let wndclass = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(host_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: icon,
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: icon,
            };
            if RegisterClassExW(&wndclass) == 0 {
                tracing::warn!("failed to register tray window class");
                if owns_icon && !icon.is_null() {
                    DestroyIcon(icon);
                }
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
                if owns_icon && !icon.is_null() {
                    DestroyIcon(icon);
                }
                let _ = ready.send(None);
                return;
            }

            let menu = TrayMenu::new(hinstance);
            let mut host = Box::new(TrayHost {
                shared: shared.clone(),
                hwnd,
                menu,
            });
            let host_ptr = &mut *host as *mut TrayHost as isize;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, host_ptr);
            if let Some(menu) = &host.menu {
                SetWindowLongPtrW(menu.hwnd, GWLP_USERDATA, host_ptr);
            }

            let mut data = base_nid(hwnd, NIF_MESSAGE | NIF_ICON | NIF_TIP);
            data.uCallbackMessage = WM_TRAY;
            data.hIcon = icon;
            fill_wide(&mut data.szTip, "RustLoad");
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                tracing::warn!("failed to add tray icon");
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if let Some(menu) = &host.menu {
                    SetWindowLongPtrW(menu.hwnd, GWLP_USERDATA, 0);
                    DestroyWindow(menu.hwnd);
                }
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
            if let Some(menu) = &host.menu {
                DestroyWindow(menu.hwnd);
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if owns_icon && !icon.is_null() {
                DestroyIcon(icon);
            }
            drop(host);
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
            dark_theme: Arc<AtomicBool>,
        ) -> Option<Self> {
            let initial = engine.snapshot();
            let initial_wake = initial.wake_seq;
            let completed = initial
                .torrents
                .iter()
                .map(|view| (view.info_hash.clone(), is_finished_status(&view.status)))
                .collect();
            let shared = Arc::new(TrayShared {
                ctx,
                engine,
                ui_hidden,
                quit_requested,
                dark_theme,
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

    pub fn open_path(path: &std::path::Path) {
        use std::process::Command;
        if let Err(err) = Command::new("explorer.exe").arg(path).spawn() {
            tracing::warn!(error = %err, "failed to open folder");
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
            _dark_theme: Arc<AtomicBool>,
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

    fn launch_command(program: &str, argument: &std::ffi::OsStr) {
        use std::process::Command;
        if let Err(err) = Command::new(program).arg(argument).spawn() {
            tracing::warn!(error = %err, program, "failed to launch system opener");
        }
    }

    pub fn open_url(url: &str) {
        #[cfg(target_os = "macos")]
        launch_command("open", url.as_ref());
        #[cfg(not(target_os = "macos"))]
        launch_command("xdg-open", url.as_ref());
    }

    pub fn open_path(path: &std::path::Path) {
        #[cfg(target_os = "macos")]
        launch_command("open", path.as_os_str());
        #[cfg(not(target_os = "macos"))]
        launch_command("xdg-open", path.as_os_str());
    }
}

pub use imp::{Tray, open_path, open_url};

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
            upload_speed_bps: 0,
            uploaded_bytes: 0,
            peers: 1,
            eta_secs: None,
            status,
            output_folder: PathBuf::from("C:/Downloads/a"),
            folder_exists: true,
            safety: Default::default(),
        }
    }

    #[test]
    fn tooltip_shows_speed_or_state() {
        let snapshot = EngineSnapshot {
            load: LoadState::Ready,
            torrents: vec![view(TorrentStatus::Downloading, 2 * 1024 * 1024)],
            pending_add: None,
            pending_magnet: None,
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

    #[test]
    fn completion_detection_includes_seeding() {
        assert!(is_finished_status(&TorrentStatus::Completed));
        assert!(is_finished_status(&TorrentStatus::Seeding));
        assert!(!is_finished_status(&TorrentStatus::Downloading));
        assert!(!is_finished_status(&TorrentStatus::Paused));
    }

    #[test]
    fn completion_balloon_is_localized() {
        let one = vec!["file.iso".to_owned()];
        assert_eq!(
            completion_balloon(Language::Russian, &one),
            (
                "Загрузка завершена".to_owned(),
                "Загрузка «file.iso» завершена".to_owned()
            )
        );
        let en = completion_balloon(Language::English, &one);
        assert_eq!(en.0, "Download complete");
        let many = completion_balloon(Language::English, &["a".into(), "b".into()]);
        assert_eq!(many.0, "Downloads complete");
        assert!(many.1.contains("a, b"));
    }
}
