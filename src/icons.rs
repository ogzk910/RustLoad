use std::f32::consts::{PI, TAU};

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Folder,
    Pause,
    Play,
    Close,
    Sun,
    Moon,
    Check,
    Alert,
    Retry,
}

impl Icon {
    pub const ALL: [Icon; 9] = [
        Icon::Folder,
        Icon::Pause,
        Icon::Play,
        Icon::Close,
        Icon::Sun,
        Icon::Moon,
        Icon::Check,
        Icon::Alert,
        Icon::Retry,
    ];
}

fn mapper(rect: Rect) -> impl Fn(f32, f32) -> Pos2 {
    let scale = rect.width().min(rect.height()) / 16.0;
    let origin = rect.center() - vec2(8.0 * scale, 8.0 * scale);
    move |x, y| pos2(origin.x + x * scale, origin.y + y * scale)
}

fn norm_angle(a: f32) -> f32 {
    a.rem_euclid(TAU)
}

fn rotate(v: Vec2, angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

fn circle_intersections(c1: Pos2, r1: f32, c2: Pos2, r2: f32) -> Option<(Pos2, Pos2)> {
    let d_vec = c2 - c1;
    let d = d_vec.length();
    if d <= f32::EPSILON || d > r1 + r2 || d < (r1 - r2).abs() {
        return None;
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let dir = d_vec / d;
    let base = c1 + dir * a;
    let perp = vec2(-dir.y, dir.x);
    Some((base + perp * h, base - perp * h))
}

fn crescent_points() -> Vec<Pos2> {
    let c1 = pos2(8.0, 8.4);
    let r1 = 5.2;
    let c2 = pos2(11.5, 5.8);
    let r2 = 4.9;
    let Some((p1, p2)) = circle_intersections(c1, r1, c2, r2) else {
        return (0..=32)
            .map(|i| {
                let a = TAU * i as f32 / 32.0;
                c1 + vec2(a.cos(), a.sin()) * r1
            })
            .collect();
    };

    let base_outer = norm_angle((c2 - c1).angle());
    let a1 = norm_angle((p1 - c1).angle());
    let a2 = norm_angle((p2 - c1).angle());
    let target = norm_angle(base_outer + PI);
    let span12 = norm_angle(a2 - a1);
    let ccw_has_target = norm_angle(target - a1) <= span12;
    let (start, sweep) = if ccw_has_target {
        (a1, span12)
    } else {
        (a2, norm_angle(a1 - a2))
    };
    let end = start + sweep;

    let mut pts = Vec::new();
    for i in 0..=24 {
        let a = start + sweep * i as f32 / 24.0;
        pts.push(c1 + vec2(a.cos(), a.sin()) * r1);
    }

    let inner_start_angle = end;
    let inner_end_angle = start;
    let target_inner = norm_angle((c1 - c2).angle());
    let span_inner_ccw = norm_angle(inner_end_angle - inner_start_angle);
    let inner_signed_sweep = if norm_angle(target_inner - inner_start_angle) <= span_inner_ccw {
        span_inner_ccw
    } else {
        -(TAU - span_inner_ccw)
    };
    for i in 1..=18 {
        let a = inner_start_angle + inner_signed_sweep * i as f32 / 18.0;
        pts.push(c2 + vec2(a.cos(), a.sin()) * r2);
    }
    pts
}

pub fn paint(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let m = mapper(rect);
    let stroke = Stroke::new(1.5, color);
    let points =
        |list: &[(f32, f32)]| -> Vec<Pos2> { list.iter().map(|&(x, y)| m(x, y)).collect() };

    match icon {
        Icon::Folder => {
            let pts = points(&[
                (1.5, 12.5),
                (1.5, 3.5),
                (6.0, 3.5),
                (7.5, 5.5),
                (14.5, 5.5),
                (14.5, 12.5),
            ]);
            painter.add(Shape::closed_line(pts, stroke));
        }
        Icon::Pause => {
            painter.line_segment([m(5.5, 3.5), m(5.5, 12.5)], stroke);
            painter.line_segment([m(10.5, 3.5), m(10.5, 12.5)], stroke);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                points(&[(5.4, 3.2), (12.8, 8.0), (5.4, 12.8)]),
                color,
                Stroke::NONE,
            ));
        }
        Icon::Close => {
            painter.line_segment([m(4.0, 4.0), m(12.0, 12.0)], stroke);
            painter.line_segment([m(12.0, 4.0), m(4.0, 12.0)], stroke);
        }
        Icon::Sun => {
            let center = m(8.0, 8.0);
            let unit = rect.width().min(rect.height()) / 16.0;
            painter.circle_stroke(center, 2.5 * unit, stroke);
            for i in 0..8 {
                let a = TAU * i as f32 / 8.0;
                let dir = vec2(a.cos(), a.sin());
                painter.line_segment(
                    [center + dir * 4.0 * unit, center + dir * 6.3 * unit],
                    stroke,
                );
            }
        }
        Icon::Moon => {
            let pts: Vec<Pos2> = crescent_points().into_iter().map(|p| m(p.x, p.y)).collect();
            painter.add(Shape::closed_line(pts, stroke));
        }
        Icon::Check => {
            painter.add(Shape::line(
                points(&[(3.0, 8.5), (6.6, 12.0), (13.0, 4.5)]),
                stroke,
            ));
        }
        Icon::Alert => {
            painter.add(Shape::closed_line(
                points(&[(8.0, 2.5), (14.0, 13.0), (2.0, 13.0)]),
                stroke,
            ));
            painter.line_segment([m(8.0, 6.6), m(8.0, 9.6)], stroke);
            let unit = rect.width().min(rect.height()) / 16.0;
            painter.circle_filled(m(8.0, 11.3), 0.85 * unit, color);
        }
        Icon::Retry => {
            let center = m(8.0, 8.0);
            let r = 5.0 * rect.width().min(rect.height()) / 16.0;
            let start = -50.0_f32.to_radians();
            let end = 235.0_f32.to_radians();
            let mut arc = Vec::new();
            for i in 0..=24 {
                let a = start + (end - start) * i as f32 / 24.0;
                arc.push(center + vec2(a.cos(), a.sin()) * r);
            }
            painter.add(Shape::line(arc, stroke));
            let tangent = Vec2::angled(end + PI / 2.0);
            let tip = center + vec2(end.cos(), end.sin()) * r;
            let back = -tangent;
            let wing = 3.4 * rect.width().min(rect.height()) / 16.0;
            painter.line_segment([tip, tip + rotate(back, 0.62) * wing], stroke);
            painter.line_segment([tip, tip + rotate(back, -0.62) * wing], stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_paint_without_panicking() {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput::default());
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("icons-test"),
        ));
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(16.0, 16.0));
        for icon in Icon::ALL {
            paint(&painter, icon, rect, egui::Color32::WHITE);
        }
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
    }
}
