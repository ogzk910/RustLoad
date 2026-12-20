use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug)]
pub struct RailStyle {
    pub track: Color32,
    pub fill: Color32,
    pub readhead: Option<Color32>,
    pub tick: Color32,
}

fn clamp_fraction(fraction: f32) -> f32 {
    if fraction.is_nan() {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    }
}

pub fn geometry(track: Rect, fraction: f32) -> (Rect, Pos2) {
    let fraction = clamp_fraction(fraction);
    let x = track.left() + track.width() * fraction;
    let fill = Rect::from_min_max(track.left_top(), pos2(x, track.bottom()));
    let head = pos2(x, track.center().y);
    (fill, head)
}

pub fn paint(painter: &Painter, track: Rect, fraction: f32, style: RailStyle) {
    painter.rect_filled(track, CornerRadius::same(2), style.track);

    let (fill, head) = geometry(track, fraction);
    if fill.width() > 0.0 {
        painter.rect_filled(fill, CornerRadius::same(2), style.fill);
    }

    let tick_stroke = Stroke::new(1.0, style.tick);
    for quarter in [0.25_f32, 0.5, 0.75] {
        let x = track.left() + track.width() * quarter;
        painter.line_segment(
            [
                pos2(x, track.center().y - 4.0),
                pos2(x, track.center().y + 4.0),
            ],
            tick_stroke,
        );
    }

    if let Some(readhead) = style.readhead {
        let rect = Rect::from_center_size(head, vec2(2.0, 10.0));
        painter.rect_filled(rect, CornerRadius::same(1), readhead);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Rect};

    #[test]
    fn readhead_and_fill_clamp() {
        let track = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 4.0));

        let (fill, head) = geometry(track, -1.0);
        assert_eq!(fill.min.x, 0.0);
        assert_eq!(fill.width(), 0.0);
        assert_eq!(head.x, 0.0);
        assert_eq!(head.y, 2.0);

        let (fill, head) = geometry(track, 2.0);
        assert_eq!(fill.width(), 200.0);
        assert_eq!(head.x, 200.0);

        let (fill, head) = geometry(track, f32::NAN);
        assert_eq!(fill.width(), 0.0);
        assert_eq!(head.x, 0.0);
    }
}
