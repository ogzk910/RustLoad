use std::sync::Arc;

use egui::style::WidgetVisuals;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke,
    Style, TextStyle, Theme, ThemePreference, Visuals, vec2,
};

pub const FAMILY_REGULAR: &str = "onest";
pub const FAMILY_MEDIUM: &str = "onest-medium";
pub const FAMILY_SEMIBOLD: &str = "onest-semibold";
pub const FAMILY_MONO: &str = "plex-mono";
pub const FAMILY_MONO_MEDIUM: &str = "plex-mono-medium";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontWeight {
    Regular,
    Medium,
    SemiBold,
    Mono,
    MonoMedium,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub rail_track: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_fill: Color32,
    pub primary_bg: Color32,
    pub primary_fg: Color32,
    pub success: Color32,
    pub danger: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => Palette {
            bg: rgb(0x0B0B0C),
            surface: rgb(0x151516),
            surface_hover: rgb(0x1F1F21),
            rail_track: rgb(0x2E2E31),
            border: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            text: rgb(0xF5F5F5),
            text_secondary: rgb(0xBDBDC0),
            text_muted: rgb(0x939396),
            accent: rgb(0xFF5C36),
            accent_fill: rgb(0xE8431F),
            primary_bg: rgb(0xF5F5F5),
            primary_fg: rgb(0x0B0B0C),
            success: rgb(0x5BD69B),
            danger: rgb(0xFF7B7B),
        },
        ThemeMode::Light => Palette {
            bg: rgb(0xF4F4F5),
            surface: rgb(0xFFFFFF),
            surface_hover: rgb(0xE8E8EB),
            rail_track: rgb(0xD6D6DA),
            border: Color32::from_rgba_unmultiplied(17, 17, 18, 28),
            text: rgb(0x111112),
            text_secondary: rgb(0x3F3F44),
            text_muted: rgb(0x5C5C62),
            accent: rgb(0xBF3512),
            accent_fill: rgb(0xD33D1A),
            primary_bg: rgb(0x141415),
            primary_fg: rgb(0xFAFAFA),
            success: rgb(0x1B6E4A),
            danger: rgb(0xB3261E),
        },
    }
}

pub fn font(weight: FontWeight, size: f32) -> FontId {
    let family = match weight {
        FontWeight::Regular => FAMILY_REGULAR,
        FontWeight::Medium => FAMILY_MEDIUM,
        FontWeight::SemiBold => FAMILY_SEMIBOLD,
        FontWeight::Mono => FAMILY_MONO,
        FontWeight::MonoMedium => FAMILY_MONO_MEDIUM,
    };
    FontId::new(size, FontFamily::Name(Arc::from(family)))
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    let files: [(&str, &[u8]); 5] = [
        (
            "onest-regular",
            include_bytes!("../assets/fonts/Onest-Regular.ttf"),
        ),
        (
            "onest-medium",
            include_bytes!("../assets/fonts/Onest-Medium.ttf"),
        ),
        (
            "onest-semibold",
            include_bytes!("../assets/fonts/Onest-SemiBold.ttf"),
        ),
        (
            "plex-mono-regular",
            include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
        ),
        (
            "plex-mono-medium",
            include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
        ),
    ];
    for (name, bytes) in files {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }

    let proportional_fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let monospace_fallback = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let make_chain = |primary: &str, fallback: &[String]| -> Vec<String> {
        let mut chain = Vec::with_capacity(fallback.len() + 1);
        chain.push(primary.to_owned());
        chain.extend(fallback.iter().cloned());
        chain
    };

    fonts.families.insert(
        FontFamily::Proportional,
        make_chain("onest-regular", &proportional_fallback),
    );
    fonts.families.insert(
        FontFamily::Monospace,
        make_chain("plex-mono-regular", &monospace_fallback),
    );
    fonts.families.insert(
        FontFamily::Name(Arc::from(FAMILY_REGULAR)),
        make_chain("onest-regular", &proportional_fallback),
    );
    fonts.families.insert(
        FontFamily::Name(Arc::from(FAMILY_MEDIUM)),
        make_chain("onest-medium", &proportional_fallback),
    );
    fonts.families.insert(
        FontFamily::Name(Arc::from(FAMILY_SEMIBOLD)),
        make_chain("onest-semibold", &proportional_fallback),
    );
    fonts.families.insert(
        FontFamily::Name(Arc::from(FAMILY_MONO)),
        make_chain("plex-mono-regular", &monospace_fallback),
    );
    fonts.families.insert(
        FontFamily::Name(Arc::from(FAMILY_MONO_MEDIUM)),
        make_chain("plex-mono-medium", &monospace_fallback),
    );

    ctx.set_fonts(fonts);
}

fn widget_visuals(
    bg_fill: Color32,
    weak_bg_fill: Color32,
    bg_stroke: Stroke,
    fg_stroke: Stroke,
    corner_radius: u8,
) -> WidgetVisuals {
    WidgetVisuals {
        bg_fill,
        weak_bg_fill,
        bg_stroke,
        corner_radius: CornerRadius::same(corner_radius),
        fg_stroke,
        expansion: 0.0,
    }
}

pub fn apply(ctx: &Context, mode: ThemeMode) {
    let p = palette(mode);
    let (theme, preference) = match mode {
        ThemeMode::Dark => (Theme::Dark, ThemePreference::Dark),
        ThemeMode::Light => (Theme::Light, ThemePreference::Light),
    };

    let mut style: Style = (*ctx.style_of(theme)).clone();
    let mut visuals = match mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };

    visuals.dark_mode = matches!(mode, ThemeMode::Dark);
    visuals.override_text_color = None;
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.surface;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.menu_corner_radius = CornerRadius::same(12);
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;
    visuals.faint_bg_color = p.surface;
    visuals.extreme_bg_color = p.bg;
    visuals.hyperlink_color = p.accent;
    visuals.selection = egui::style::Selection {
        bg_fill: p.accent,
        stroke: Stroke::new(1.0, p.bg),
    };
    visuals.widgets.noninteractive = widget_visuals(
        p.bg,
        p.surface,
        Stroke::new(1.0, p.border),
        Stroke::new(1.0, p.text_secondary),
        8,
    );
    visuals.widgets.inactive = widget_visuals(
        p.surface,
        p.surface,
        Stroke::new(1.0, p.border),
        Stroke::new(1.0, p.text),
        8,
    );
    visuals.widgets.hovered = widget_visuals(
        p.surface_hover,
        p.surface_hover,
        Stroke::new(1.0, p.border),
        Stroke::new(1.0, p.text),
        8,
    );
    visuals.widgets.active = widget_visuals(
        p.surface_hover,
        p.surface_hover,
        Stroke::new(1.0, p.accent),
        Stroke::new(1.0, p.text),
        8,
    );
    visuals.widgets.open = widget_visuals(
        p.surface_hover,
        p.surface_hover,
        Stroke::new(1.0, p.border),
        Stroke::new(1.0, p.text),
        8,
    );
    style.visuals = visuals;

    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(16.0, 10.0);
    style.spacing.interact_size = vec2(40.0, 40.0);
    style.spacing.scroll.floating = true;
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.floating_width = 3.0;
    style.animation_time = 0.12;

    style
        .text_styles
        .insert(TextStyle::Body, font(FontWeight::Regular, 14.0));
    style
        .text_styles
        .insert(TextStyle::Button, font(FontWeight::Medium, 16.0));
    style
        .text_styles
        .insert(TextStyle::Small, font(FontWeight::Regular, 13.0));
    style
        .text_styles
        .insert(TextStyle::Monospace, font(FontWeight::Mono, 13.0));
    style
        .text_styles
        .insert(TextStyle::Heading, font(FontWeight::SemiBold, 24.0));

    ctx.set_style_of(theme, style);
    ctx.set_theme(preference);
}

fn channel(value: u8) -> f32 {
    value as f32 / 255.0
}

fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = channel(v);
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

fn over(fg: Color32, bg: Color32) -> Color32 {
    let a = fg.a() as u32;
    if a == 255 {
        return Color32::from_rgb(fg.r(), fg.g(), fg.b());
    }
    if a == 0 {
        return bg;
    }
    let blend = |f: u8, b: u8| -> u8 { ((f as u32 * a + b as u32 * (255 - a)) / 255) as u8 };
    Color32::from_rgb(
        blend(fg.r(), bg.r()),
        blend(fg.g(), bg.g()),
        blend(fg.b(), bg.b()),
    )
}

pub fn contrast_ratio(fg: Color32, bg: Color32) -> f32 {
    let fg = over(fg, bg);
    let bg = over(bg, Color32::BLACK);
    let l1 = luminance(fg).max(luminance(bg));
    let l2 = luminance(fg).min(luminance(bg));
    (l1 + 0.05) / (l2 + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_meets_aa() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let p = palette(mode);
            for bg in [p.bg, p.surface, p.surface_hover] {
                for fg in [
                    p.text,
                    p.text_secondary,
                    p.text_muted,
                    p.accent,
                    p.success,
                    p.danger,
                ] {
                    let ratio = contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{mode:?}: contrast {ratio:.2} for {fg:?} on {bg:?}"
                    );
                }
            }
            assert!(contrast_ratio(p.primary_fg, p.primary_bg) >= 4.5);
            assert!(contrast_ratio(p.accent_fill, p.rail_track) >= 3.0);
            assert!(contrast_ratio(p.accent, p.bg) >= 3.0);
        }
    }
}
