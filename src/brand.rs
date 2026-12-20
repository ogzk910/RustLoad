use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

pub const MARK_INK: Color32 = Color32::from_rgb(0x0D, 0x15, 0x18);
pub const MARK_ICE: Color32 = Color32::from_rgb(0xF2, 0xF7, 0xF6);
pub const MARK_EMBER: Color32 = Color32::from_rgb(0xFF, 0x7A, 0x59);

fn mapper(rect: Rect) -> impl Fn(f32, f32) -> Pos2 {
    let scale = rect.width().min(rect.height()) / 32.0;
    let origin = rect.min + (rect.size() - vec2(32.0 * scale, 32.0 * scale)) / 2.0;
    move |x, y| pos2(origin.x + x * scale, origin.y + y * scale)
}

fn capsule(painter: &Painter, points: &[Pos2], width: f32, color: Color32) {
    let stroke = Stroke::new(width, color);
    for pair in points.windows(2) {
        painter.line_segment([pair[0], pair[1]], stroke);
    }
    for point in points {
        painter.circle_filled(*point, width / 2.0, color);
    }
}

/// Paints the RustLoad mark: an R whose diagonal leg becomes a download arrow.
pub fn paint_mark(painter: &Painter, rect: Rect) {
    let m = mapper(rect);
    let scale = rect.width().min(rect.height()) / 32.0;
    let radius = (7.5 * scale).round().clamp(2.0, 255.0) as u8;
    painter.rect(
        rect,
        CornerRadius::same(radius),
        MARK_INK,
        Stroke::new(
            (0.5 * scale).max(0.5),
            Color32::from_rgba_unmultiplied(255, 255, 255, 24),
        ),
        StrokeKind::Inside,
    );

    let stroke = (2.65 * scale).max(1.2);
    let arc: Vec<Pos2> = (0..=16)
        .map(|i| {
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 16.0;
            m(15.6 + angle.cos() * 3.7, 12.1 + angle.sin() * 3.7)
        })
        .collect();

    capsule(painter, &[m(9.0, 8.4), m(9.0, 24.0)], stroke, MARK_ICE);
    capsule(painter, &[m(9.0, 8.4), m(15.6, 8.4)], stroke, MARK_ICE);
    capsule(painter, &[m(9.0, 15.8), m(15.6, 15.8)], stroke, MARK_ICE);
    capsule(painter, &arc, stroke, MARK_ICE);

    capsule(painter, &[m(14.8, 15.8), m(22.8, 23.8)], stroke, MARK_EMBER);
    capsule(painter, &[m(22.8, 23.8), m(22.8, 19.9)], stroke, MARK_EMBER);
    capsule(painter, &[m(22.8, 23.8), m(18.9, 23.8)], stroke, MARK_EMBER);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_paints_without_panicking() {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("brand-test"),
        ));
        for size in [16.0, 24.0, 44.0] {
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(size, size));
            paint_mark(&painter, rect);
        }
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
    }
}
