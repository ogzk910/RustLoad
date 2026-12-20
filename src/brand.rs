use egui::{
    Color32, ColorImage, Context, Id, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
    TextureOptions, pos2, vec2,
};

use crate::theme::{Palette, ThemeMode};

const LOCKUP_W: usize = 832;
const LOCKUP_H: usize = 192;
const LOCKUP_DARK_RGBA: &[u8] = include_bytes!("../assets/lockup-dark.rgba");
const LOCKUP_LIGHT_RGBA: &[u8] = include_bytes!("../assets/lockup-light.rgba");

fn mapper(rect: Rect) -> impl Fn(f32, f32) -> Pos2 {
    let scale = rect.width().min(rect.height()) / 32.0;
    let origin = rect.min + (rect.size() - vec2(32.0 * scale, 32.0 * scale)) / 2.0;
    move |x, y| pos2(origin.x + x * scale, origin.y + y * scale)
}

/// Paints the RustLoad "Flow" mark on a 32-unit grid.
/// The geometry matches `assets/brand/mark-*.svg`.
pub fn paint_mark(painter: &Painter, rect: Rect, pal: &Palette) {
    let m = mapper(rect);
    let poly = |points: &[(f32, f32)], color: Color32| {
        let pts: Vec<Pos2> = points.iter().map(|&(x, y)| m(x, y)).collect();
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    };
    poly(
        &[(12.0, 4.0), (19.0, 4.0), (9.0, 28.0), (2.0, 28.0)],
        pal.text,
    );
    poly(
        &[(23.0, 4.0), (30.0, 4.0), (22.0, 22.0), (13.0, 28.0)],
        pal.accent,
    );
    poly(
        &[(22.0, 22.0), (30.0, 22.0), (30.0, 28.0), (13.0, 28.0)],
        pal.accent,
    );
    // Cover the anti-aliased seam between the two accent polygons.
    let unit = rect.width().min(rect.height()) / 32.0;
    painter.line_segment(
        [m(13.0, 28.0), m(22.0, 22.0)],
        Stroke::new((0.6 * unit).max(0.6), pal.accent),
    );
}

fn lockup_texture(ctx: &Context, mode: ThemeMode) -> TextureHandle {
    let id = match mode {
        ThemeMode::Dark => Id::unique("rustload-lockup-dark"),
        ThemeMode::Light => Id::unique("rustload-lockup-light"),
    };
    if let Some(handle) = ctx.data_mut(|data| data.get_temp::<TextureHandle>(id)) {
        return handle;
    }
    let (bytes, name) = match mode {
        ThemeMode::Dark => (LOCKUP_DARK_RGBA, "rustload-lockup-dark"),
        ThemeMode::Light => (LOCKUP_LIGHT_RGBA, "rustload-lockup-light"),
    };
    let image = ColorImage::from_rgba_unmultiplied([LOCKUP_W, LOCKUP_H], bytes);
    let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    handle
}

pub fn lockup_width(height: f32) -> f32 {
    height * LOCKUP_W as f32 / LOCKUP_H as f32
}

/// Paints the official horizontal lockup (mark + RustLoad wordmark).
pub fn paint_lockup(
    ctx: &Context,
    painter: &Painter,
    pos: Pos2,
    height: f32,
    mode: ThemeMode,
) -> Rect {
    let handle = lockup_texture(ctx, mode);
    let rect = Rect::from_min_size(pos, vec2(lockup_width(height), height));
    painter.image(
        handle.id(),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;

    #[test]
    fn mark_paints_without_panicking() {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("brand-test"),
        ));
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let pal = theme::palette(mode);
            for size in [16.0, 24.0, 44.0] {
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(size, size));
                paint_mark(&painter, rect, &pal);
            }
        }
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
    }

    #[test]
    fn lockup_texture_loads_once_and_keeps_aspect() {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("lockup-test"),
        ));
        assert!((lockup_width(30.0) - 130.0).abs() < 0.01);
        let dark = lockup_texture(&ctx, ThemeMode::Dark);
        let dark_again = lockup_texture(&ctx, ThemeMode::Dark);
        assert_eq!(dark.id(), dark_again.id());
        let rect = paint_lockup(&ctx, &painter, pos2(0.0, 0.0), 30.0, ThemeMode::Dark);
        assert_eq!(rect.width(), lockup_width(30.0));
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
    }
}
