use std::ffi::c_void;

use windows_sys::Win32::Graphics::GdiPlus::*;
// GdiPlus exports a status constant named Ok; keep Result::Ok visible in tests.
#[cfg(test)]
use std::result::Result::Ok;

use crate::format::format_speed_lang;
use crate::i18n::{Language, pick};
use crate::theme::{self, ThemeMode};

// Layout is defined in logical pixels on a 4px grid.
pub const CARD_W: f32 = 276.0;
const ITEM_X: f32 = 8.0;
const ITEM_W: f32 = CARD_W - ITEM_X * 2.0;
const ITEM_H: f32 = 40.0;
const ITEM_GAP: f32 = 2.0;
const PAD_Y: f32 = 8.0;
const HEADER_TOP: f32 = 8.0;
const HEADER_H: f32 = 54.0;
const HEADER_DIVIDER_Y: f32 = 70.0;
const ITEMS_WITH_HEADER_Y: f32 = 78.0;
const RADIUS: f32 = 14.0;
pub const SHADOW_L: f32 = 10.0;
pub const SHADOW_T: f32 = 8.0;
pub const SHADOW_R: f32 = 10.0;
pub const SHADOW_B: f32 = 14.0;

const ONEST_REGULAR: &[u8] = include_bytes!("../assets/fonts/Onest-Regular.ttf");
const ONEST_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Onest-Medium.ttf");
const MONO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf");

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E200B;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    PauseAll,
    ResumeAll,
    Open,
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuModel {
    pub lang: Language,
    pub dark: bool,
    pub has_active: bool,
    pub can_resume: bool,
    pub speed_bps: u64,
}

impl MenuModel {
    pub fn show_speed(&self) -> bool {
        self.has_active
    }

    pub fn pause_enabled(&self) -> bool {
        self.has_active || self.can_resume
    }

    pub fn pause_action(&self) -> Option<MenuAction> {
        if self.has_active {
            Some(MenuAction::PauseAll)
        } else if self.can_resume {
            Some(MenuAction::ResumeAll)
        } else {
            None
        }
    }

    pub fn pause_label(&self) -> &'static str {
        if self.has_active {
            pick(self.lang, "Пауза загрузок", "Pause downloads")
        } else if self.can_resume {
            pick(self.lang, "Продолжить загрузки", "Resume downloads")
        } else {
            pick(self.lang, "Пауза загрузок", "Pause downloads")
        }
    }

    pub fn open_label(&self) -> &'static str {
        pick(self.lang, "Открыть приложение", "Open app")
    }

    pub fn exit_label(&self) -> &'static str {
        pick(self.lang, "Выход", "Exit")
    }

    pub fn speed_label(&self) -> &'static str {
        pick(self.lang, "Скорость загрузки", "Download speed")
    }

    pub fn speed_text(&self) -> String {
        format_speed_lang(self.speed_bps, self.lang)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MenuLayout {
    pub menu_w: f32,
    pub menu_h: f32,
    pub header: Option<[f32; 4]>,
    pub items: [[f32; 4]; 3],
}

pub fn layout(model: &MenuModel) -> MenuLayout {
    let show = model.show_speed();
    let mut y = if show { ITEMS_WITH_HEADER_Y } else { PAD_Y };
    let mut items = [[0.0; 4]; 3];
    for (idx, item) in items.iter_mut().enumerate() {
        *item = [ITEM_X, y, ITEM_W, ITEM_H];
        y += ITEM_H;
        if idx < 2 {
            y += ITEM_GAP;
        }
    }
    let menu_h = y + PAD_Y;
    MenuLayout {
        menu_w: CARD_W,
        menu_h,
        header: show.then_some([ITEM_X, HEADER_TOP, ITEM_W, HEADER_H]),
        items,
    }
}

pub fn window_logical_size(model: &MenuModel) -> (f32, f32) {
    let layout = layout(model);
    (
        layout.menu_w + SHADOW_L + SHADOW_R,
        layout.menu_h + SHADOW_T + SHADOW_B,
    )
}

/// Returns the clicked item index (0 pause, 1 open, 2 exit) for a point in
/// window-local physical pixels.
pub fn hit_test(model: &MenuModel, x_phys: f32, y_phys: f32, scale: f32) -> Option<usize> {
    let lx = x_phys / scale - SHADOW_L;
    let ly = y_phys / scale - SHADOW_T;
    let layout = layout(model);
    layout.items.iter().position(|item| {
        lx >= item[0] && lx <= item[0] + item[2] && ly >= item[1] && ly <= item[1] + item[3]
    })
}

fn argb(color: egui::Color32) -> u32 {
    ((color.a() as u32) << 24)
        | ((color.r() as u32) << 16)
        | ((color.g() as u32) << 8)
        | color.b() as u32
}

fn argb_with_alpha(color: egui::Color32, alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    (a << 24) | ((color.r() as u32) << 16) | ((color.g() as u32) << 8) | color.b() as u32
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

struct FontFace {
    family: *mut GpFontFamily,
    collection: *mut GpFontCollection,
}

impl Drop for FontFace {
    fn drop(&mut self) {
        unsafe {
            if !self.family.is_null() {
                GdipDeleteFontFamily(self.family);
            }
            if !self.collection.is_null() {
                GdipDeletePrivateFontCollection(&mut self.collection);
            }
        }
    }
}

fn load_font_face(bytes: &[u8], family_name: &str, fallback: &str) -> Option<FontFace> {
    unsafe {
        let mut collection: *mut GpFontCollection = std::ptr::null_mut();
        let mut family: *mut GpFontFamily = std::ptr::null_mut();
        if GdipNewPrivateFontCollection(&mut collection) == 0
            && GdipPrivateAddMemoryFont(
                collection,
                bytes.as_ptr() as *const c_void,
                bytes.len() as i32,
            ) == 0
        {
            let name = wide(family_name);
            if GdipCreateFontFamilyFromName(name.as_ptr(), collection, &mut family) == 0
                && !family.is_null()
            {
                return Some(FontFace { family, collection });
            }
        }
        if !collection.is_null() {
            GdipDeletePrivateFontCollection(&mut collection);
        }
        let name = wide(fallback);
        let mut fallback_family: *mut GpFontFamily = std::ptr::null_mut();
        if GdipCreateFontFamilyFromName(name.as_ptr(), std::ptr::null_mut(), &mut fallback_family)
            == 0
            && !fallback_family.is_null()
        {
            Some(FontFace {
                family: fallback_family,
                collection: std::ptr::null_mut(),
            })
        } else {
            None
        }
    }
}

struct Fonts {
    body: Option<FontFace>,
    medium: Option<FontFace>,
    mono: Option<FontFace>,
}

impl Fonts {
    fn load() -> Self {
        // The bundled faces report the family name "Onest" for each weight,
        // so every weight gets its own private collection.
        Self {
            body: load_font_face(ONEST_REGULAR, "Onest", "Segoe UI"),
            medium: load_font_face(ONEST_MEDIUM, "Onest", "Segoe UI"),
            mono: load_font_face(MONO_MEDIUM, "IBM Plex Mono Medium", "Consolas"),
        }
    }
}

pub struct TrayMenuRenderer {
    token: usize,
    fonts: Fonts,
    pixels: Vec<u8>,
}

impl TrayMenuRenderer {
    pub fn new() -> Option<Self> {
        unsafe {
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                DebugEventCallback: 0,
                SuppressBackgroundThread: 0,
                SuppressExternalCodecs: 0,
            };
            let mut token = 0usize;
            if GdiplusStartup(&mut token, &input, std::ptr::null_mut()) != 0 {
                return None;
            }
            Some(Self {
                token,
                fonts: Fonts::load(),
                pixels: Vec::new(),
            })
        }
    }

    /// Renders the menu into a premultiplied BGRA buffer and returns it with
    /// the physical pixel dimensions.
    pub fn render(
        &mut self,
        model: &MenuModel,
        hover: Option<usize>,
        pressed: Option<usize>,
        selected: Option<usize>,
        scale: f32,
    ) -> (&[u8], i32, i32) {
        let (logical_w, logical_h) = window_logical_size(model);
        let width = (logical_w * scale).ceil() as i32;
        let height = (logical_h * scale).ceil() as i32;
        let byte_len = width.max(1) as usize * height.max(1) as usize * 4;
        self.pixels.clear();
        self.pixels.resize(byte_len, 0);
        unsafe {
            self.paint(model, hover, pressed, selected, scale, width, height);
        }
        (&self.pixels, width, height)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn paint(
        &mut self,
        model: &MenuModel,
        hover: Option<usize>,
        pressed: Option<usize>,
        selected: Option<usize>,
        scale: f32,
        width: i32,
        height: i32,
    ) {
        unsafe {
            let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
            if GdipCreateBitmapFromScan0(
                width,
                height,
                width * 4,
                PIXEL_FORMAT_32BPP_PARGB,
                self.pixels.as_mut_ptr(),
                &mut bitmap,
            ) != 0
                || bitmap.is_null()
            {
                return;
            }
            let mut graphics: *mut GpGraphics = std::ptr::null_mut();
            if GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut graphics) != 0
                || graphics.is_null()
            {
                GdipDisposeImage(bitmap as *mut GpImage);
                return;
            }
            GdipGraphicsClear(graphics, 0);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAlias);
            GdipSetCompositingQuality(graphics, CompositingQualityHighQuality);

            let theme_mode = if model.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let pal = theme::palette(theme_mode);
            let layout = layout(model);
            let card_x = SHADOW_L * scale;
            let card_y = SHADOW_T * scale;
            let card_w = layout.menu_w * scale;
            let card_h = layout.menu_h * scale;
            let radius = RADIUS * scale;

            // Soft neutral shadow.
            for step in (1..=8).rev() {
                let grow = step as f32 * 1.25 * scale;
                let alpha = (22.0 - step as f32 * 1.6) / 255.0;
                fill_round_rect(
                    graphics,
                    card_x - grow,
                    card_y - grow + 2.0 * scale,
                    card_w + grow * 2.0,
                    card_h + grow * 2.0,
                    radius + grow,
                    argb_with_alpha(egui::Color32::BLACK, alpha),
                );
            }
            fill_round_rect(
                graphics,
                card_x,
                card_y,
                card_w,
                card_h,
                radius,
                argb(pal.surface),
            );
            stroke_round_rect(
                graphics,
                card_x + 0.5 * scale,
                card_y + 0.5 * scale,
                card_w - 1.0 * scale,
                card_h - 1.0 * scale,
                radius - 0.5 * scale,
                argb(pal.border),
                1.0 * scale,
            );

            if layout.header.is_some() {
                let label = model.speed_label();
                let label_rect = RectF {
                    X: card_x + 20.0 * scale,
                    Y: card_y + 8.0 * scale,
                    Width: (layout.menu_w - 40.0) * scale,
                    Height: 18.0 * scale,
                };
                draw_text(
                    graphics,
                    &self.fonts.body,
                    label,
                    12.0 * scale,
                    argb(pal.text_muted),
                    label_rect,
                    StringAlignmentNear,
                    StringAlignmentCenter,
                );
                let speed = model.speed_text();
                let speed_rect = RectF {
                    X: card_x + 20.0 * scale,
                    Y: card_y + 26.0 * scale,
                    Width: (layout.menu_w - 40.0) * scale,
                    Height: 34.0 * scale,
                };
                draw_text(
                    graphics,
                    &self.fonts.mono,
                    &speed,
                    24.0 * scale,
                    argb(pal.accent),
                    speed_rect,
                    StringAlignmentNear,
                    StringAlignmentCenter,
                );
                draw_line(
                    graphics,
                    card_x + 18.0 * scale,
                    card_y + HEADER_DIVIDER_Y * scale,
                    card_x + (CARD_W - 18.0) * scale,
                    card_y + HEADER_DIVIDER_Y * scale,
                    argb_with_alpha(pal.text, 0.08),
                    1.0 * scale,
                );
            }

            let pause_enabled = model.pause_enabled();
            for (idx, item) in layout.items.iter().enumerate() {
                let enabled = idx != 0 || pause_enabled;
                let is_hover = hover == Some(idx) && enabled;
                let is_selected = selected == Some(idx) && enabled;
                let is_pressed = pressed == Some(idx) && enabled;
                let x = card_x + item[0] * scale;
                let y = card_y + item[1] * scale;
                let w = item[2] * scale;
                let h = item[3] * scale;
                if is_pressed || is_hover || is_selected {
                    let fill = if is_pressed {
                        pal.rail_track
                    } else {
                        pal.surface_hover
                    };
                    fill_round_rect(graphics, x, y, w, h, 9.0 * scale, argb(fill));
                }
                let center_x = x + 22.0 * scale;
                let center_y = y + h / 2.0;
                let icon_color = if enabled {
                    pal.text_secondary
                } else {
                    pal.text_muted
                };
                let text_color = if enabled { pal.text } else { pal.text_muted };
                let (icon, label) = match idx {
                    0 => {
                        let icon = if !model.has_active && model.can_resume {
                            MenuIcon::Play
                        } else {
                            MenuIcon::Pause
                        };
                        (icon, model.pause_label())
                    }
                    1 => (MenuIcon::Window, model.open_label()),
                    _ => (MenuIcon::Exit, model.exit_label()),
                };
                draw_icon(graphics, icon, center_x, center_y, scale, argb(icon_color));
                let text_rect = RectF {
                    X: x + 44.0 * scale,
                    Y: y,
                    Width: w - 52.0 * scale,
                    Height: h,
                };
                draw_text(
                    graphics,
                    &self.fonts.medium,
                    label,
                    14.0 * scale,
                    argb(text_color),
                    text_rect,
                    StringAlignmentNear,
                    StringAlignmentCenter,
                );
            }

            GdipDeleteGraphics(graphics);
            GdipDisposeImage(bitmap as *mut GpImage);
        }
    }
}

impl Drop for TrayMenuRenderer {
    fn drop(&mut self) {
        // Font collections must be released before GDI+ shuts down.
        self.fonts.body = None;
        self.fonts.medium = None;
        self.fonts.mono = None;
        unsafe {
            if self.token != 0 {
                GdiplusShutdown(self.token);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum MenuIcon {
    Pause,
    Play,
    Window,
    Exit,
}

unsafe fn fill_round_rect(
    graphics: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: u32,
) {
    unsafe {
        let path = round_rect_path(x, y, w, h, radius);
        if path.is_null() {
            return;
        }
        let mut brush: *mut GpSolidFill = std::ptr::null_mut();
        if GdipCreateSolidFill(color, &mut brush) == 0 {
            GdipFillPath(graphics, brush as *mut GpBrush, path);
            GdipDeleteBrush(brush as *mut GpBrush);
        }
        GdipDeletePath(path);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn stroke_round_rect(
    graphics: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: u32,
    width: f32,
) {
    unsafe {
        let path = round_rect_path(x, y, w, h, radius);
        if path.is_null() {
            return;
        }
        let mut pen: *mut GpPen = std::ptr::null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen) == 0 {
            GdipDrawPath(graphics, pen, path);
            GdipDeletePen(pen);
        }
        GdipDeletePath(path);
    }
}

unsafe fn round_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    unsafe {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        let d = r * 2.0;
        let mut path: *mut GpPath = std::ptr::null_mut();
        if GdipCreatePath(FillModeWinding, &mut path) != 0 || path.is_null() {
            return std::ptr::null_mut();
        }
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        path
    }
}

unsafe fn draw_line(
    graphics: *mut GpGraphics,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: u32,
    width: f32,
) {
    unsafe {
        let mut pen: *mut GpPen = std::ptr::null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen) == 0 {
            GdipDrawLine(graphics, pen, x1, y1, x2, y2);
            GdipDeletePen(pen);
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text(
    graphics: *mut GpGraphics,
    face: &Option<FontFace>,
    text: &str,
    size_px: f32,
    color: u32,
    rect: RectF,
    h_align: StringAlignment,
    v_align: StringAlignment,
) {
    unsafe {
        let Some(face) = face else {
            return;
        };
        let mut font: *mut GpFont = std::ptr::null_mut();
        if GdipCreateFont(face.family, size_px, FontStyleRegular, UnitPixel, &mut font) != 0
            || font.is_null()
        {
            return;
        }
        let mut format: *mut GpStringFormat = std::ptr::null_mut();
        if GdipCreateStringFormat(0, 0, &mut format) == 0 && !format.is_null() {
            GdipSetStringFormatFlags(format, StringFormatFlagsNoWrap);
            GdipSetStringFormatAlign(format, h_align);
            GdipSetStringFormatLineAlign(format, v_align);
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color, &mut brush) == 0 {
                GdipDrawString(
                    graphics,
                    utf16.as_ptr(),
                    utf16.len() as i32,
                    font,
                    &rect,
                    format,
                    brush as *const GpBrush,
                );
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeleteStringFormat(format);
        }
        GdipDeleteFont(font);
    }
}

unsafe fn draw_icon(
    graphics: *mut GpGraphics,
    icon: MenuIcon,
    cx: f32,
    cy: f32,
    scale: f32,
    color: u32,
) {
    let stroke = 1.6 * scale;
    let rounded_pen = |color: u32, width: f32| -> *mut GpPen {
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color, width, UnitPixel, &mut pen) == 0 {
                GdipSetPenStartCap(pen, LineCapRound);
                GdipSetPenEndCap(pen, LineCapRound);
                GdipSetPenLineJoin(pen, LineJoinRound);
            }
            pen
        }
    };
    unsafe {
        let pen = rounded_pen(color, stroke);
        if pen.is_null() {
            return;
        }
        match icon {
            MenuIcon::Pause => {
                GdipDrawLine(
                    graphics,
                    pen,
                    cx - 3.2 * scale,
                    cy - 5.0 * scale,
                    cx - 3.2 * scale,
                    cy + 5.0 * scale,
                );
                GdipDrawLine(
                    graphics,
                    pen,
                    cx + 3.2 * scale,
                    cy - 5.0 * scale,
                    cx + 3.2 * scale,
                    cy + 5.0 * scale,
                );
            }
            MenuIcon::Play => {
                let mut path: *mut GpPath = std::ptr::null_mut();
                if GdipCreatePath(FillModeWinding, &mut path) == 0 {
                    GdipAddPathLine(
                        path,
                        cx - 3.4 * scale,
                        cy - 5.4 * scale,
                        cx + 5.2 * scale,
                        cy,
                    );
                    GdipAddPathLine(
                        path,
                        cx + 5.2 * scale,
                        cy,
                        cx - 3.4 * scale,
                        cy + 5.4 * scale,
                    );
                    GdipAddPathLine(
                        path,
                        cx - 3.4 * scale,
                        cy + 5.4 * scale,
                        cx - 3.4 * scale,
                        cy - 5.4 * scale,
                    );
                    GdipClosePathFigure(path);
                    GdipDrawPath(graphics, pen, path);
                    GdipDeletePath(path);
                }
            }
            MenuIcon::Window => {
                let x = cx - 6.2 * scale;
                let y = cy - 5.0 * scale;
                let w = 12.4 * scale;
                let h = 10.0 * scale;
                let path = round_rect_path(x, y, w, h, 2.2 * scale);
                if !path.is_null() {
                    GdipDrawPath(graphics, pen, path);
                    GdipDeletePath(path);
                }
                let mut small_pen: *mut GpPen = std::ptr::null_mut();
                if GdipCreatePen1(color, stroke * 0.85, UnitPixel, &mut small_pen) == 0 {
                    GdipSetPenStartCap(small_pen, LineCapRound);
                    GdipSetPenEndCap(small_pen, LineCapRound);
                    GdipDrawLine(
                        graphics,
                        small_pen,
                        x + 1.0 * scale,
                        y + 3.4 * scale,
                        x + w - 1.0 * scale,
                        y + 3.4 * scale,
                    );
                    GdipDeletePen(small_pen);
                }
            }
            MenuIcon::Exit => {
                let left = cx - 5.6 * scale;
                let right = cx + 1.6 * scale;
                let top = cy - 6.0 * scale;
                let bottom = cy + 6.0 * scale;
                GdipDrawLine(graphics, pen, right, top, left, top);
                GdipDrawLine(graphics, pen, left, top, left, bottom);
                GdipDrawLine(graphics, pen, left, bottom, right, bottom);
                GdipDrawLine(graphics, pen, cx - 1.8 * scale, cy, cx + 6.0 * scale, cy);
                GdipDrawLine(
                    graphics,
                    pen,
                    cx + 3.0 * scale,
                    cy - 3.0 * scale,
                    cx + 6.0 * scale,
                    cy,
                );
                GdipDrawLine(
                    graphics,
                    pen,
                    cx + 6.0 * scale,
                    cy,
                    cx + 3.0 * scale,
                    cy + 3.0 * scale,
                );
            }
        }
        GdipDeletePen(pen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_model(dark: bool, active: bool) -> MenuModel {
        MenuModel {
            lang: Language::Russian,
            dark,
            has_active: active,
            can_resume: active,
            speed_bps: if active { 24 * 1024 * 1024 } else { 0 },
        }
    }

    #[test]
    fn layout_and_hit_testing_match_items() {
        let active = sample_model(true, true);
        let lay = layout(&active);
        assert!(lay.header.is_some());
        assert_eq!(lay.menu_h, 210.0);
        let pause = lay.items[0];
        let scale = 1.0;
        let x = (SHADOW_L + pause[0] + 10.0) * scale;
        let y = (SHADOW_T + pause[1] + 10.0) * scale;
        assert_eq!(hit_test(&active, x, y, scale), Some(0));
        assert_eq!(hit_test(&active, 1.0, 1.0, scale), None);

        let idle = sample_model(false, false);
        let idle_layout = layout(&idle);
        assert!(idle_layout.header.is_none());
        assert_eq!(idle_layout.menu_h, 140.0);
        assert!(!idle.pause_enabled());
        assert_eq!(idle.pause_action(), None);
        assert_eq!(
            sample_model(true, true).pause_action(),
            Some(MenuAction::PauseAll)
        );
        let paused = MenuModel {
            can_resume: true,
            ..sample_model(false, false)
        };
        assert_eq!(paused.pause_action(), Some(MenuAction::ResumeAll));
        assert_eq!(paused.pause_label(), "Продолжить загрузки");
    }

    #[test]
    fn renders_opaque_card_with_transparent_corners() {
        let Some(mut renderer) = TrayMenuRenderer::new() else {
            // GDI+ is present on supported Windows versions.
            return;
        };
        let model = sample_model(true, true);
        let (pixels, w, h) = renderer.render(&model, Some(0), None, None, 1.0);
        assert!(w > 200 && h > 180);
        assert_eq!(pixels.len(), (w * h * 4) as usize);
        let alpha_at = |x: i32, y: i32| pixels[(y * w + x) as usize * 4 + 3];
        assert_eq!(alpha_at(0, 0), 0, "outer shadow corner must be transparent");
        let cx = w / 2;
        let cy = h / 2;
        assert_eq!(alpha_at(cx, cy), 255, "card surface must be opaque");
        let has_accent = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] > 200 && px[2] > 120 && px[1] < 140);
        assert!(has_accent, "speed value or hover accent must be drawn");

        if let Ok(dir) = std::env::var("RUSTLOAD_TRAY_PREVIEW_DIR") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            for (name, dark, active, hover, selected) in [
                ("tray-menu-dark-active.ppm", true, true, Some(1), None),
                ("tray-menu-light-active.ppm", false, true, Some(1), None),
                ("tray-menu-dark-idle.ppm", true, false, None, Some(1)),
            ] {
                let m = sample_model(dark, active);
                let (pixels, w, h) = renderer.render(&m, hover, None, selected, 2.0);
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                for px in pixels.as_chunks::<4>().0 {
                    let a = px[3] as u32;
                    let over = |c: u8| -> u8 {
                        let premul = c as u32 + (128 * (255 - a)) / 255;
                        premul.min(255) as u8
                    };
                    out.extend_from_slice(&[over(px[2]), over(px[1]), over(px[0])]);
                }
                let _ = std::fs::write(dir.join(name), out);
            }
        }
    }
}
