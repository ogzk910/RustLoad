use std::f32::consts::{PI, TAU};

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Folder,
    Download,
    Pause,
    Play,
    Close,
    Sun,
    Moon,
    Check,
    Alert,
    Retry,
    Heart,
    Minimize,
    Maximize,
    Restore,
}

impl Icon {
    pub const ALL: [Icon; 14] = [
        Icon::Folder,
        Icon::Download,
        Icon::Pause,
        Icon::Play,
        Icon::Close,
        Icon::Sun,
        Icon::Moon,
        Icon::Check,
        Icon::Alert,
        Icon::Retry,
        Icon::Heart,
        Icon::Minimize,
        Icon::Maximize,
        Icon::Restore,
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

fn arc_points(center: Pos2, radius: f32, start: f32, sweep: f32, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let angle = start + sweep * i as f32 / steps as f32;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect()
}

/// Picks the arc between two intersection angles whose midpoint satisfies `keep`.
fn pick_arc(center: Pos2, radius: f32, a1: f32, a2: f32, keep: impl Fn(Pos2) -> bool) -> Vec<Pos2> {
    let ccw = norm_angle(a2 - a1);
    let candidates = [(a1, ccw), (a2, -(TAU - ccw))];
    for (start, sweep) in candidates {
        let mid_angle = start + sweep * 0.5;
        let mid = center + vec2(mid_angle.cos(), mid_angle.sin()) * radius;
        if keep(mid) {
            return arc_points(center, radius, start, sweep, 22);
        }
    }
    arc_points(center, radius, a1, ccw, 22)
}

fn crescent_arcs() -> (Vec<Pos2>, Vec<Pos2>) {
    let c1 = pos2(8.1, 8.5);
    let r1 = 5.7;
    let c2 = pos2(11.7, 5.6);
    let r2 = 5.1;
    let Some((p1, p2)) = circle_intersections(c1, r1, c2, r2) else {
        return (arc_points(c1, r1, 0.0, TAU, 32), Vec::new());
    };
    let outer = pick_arc(c1, r1, (p1 - c1).angle(), (p2 - c1).angle(), |p| {
        (p - c2).length() > r2 + 0.05
    });
    let inner = pick_arc(c2, r2, (p1 - c2).angle(), (p2 - c2).angle(), |p| {
        (p - c1).length() < r1 - 0.05
    });
    (outer, inner)
}

fn cubic_points(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let x = u * u * u * p0.x
                + 3.0 * u * u * t * p1.x
                + 3.0 * u * t * t * p2.x
                + t * t * t * p3.x;
            let y = u * u * u * p0.y
                + 3.0 * u * u * t * p1.y
                + 3.0 * u * t * t * p2.y
                + t * t * t * p3.y;
            pos2(x, y)
        })
        .collect()
}

fn heart_points(m: &impl Fn(f32, f32) -> Pos2) -> Vec<Pos2> {
    let left = cubic_points(m(8.0, 13.4), m(6.6, 12.3), m(2.5, 9.2), m(2.5, 5.9), 12);
    let left_top = cubic_points(m(2.5, 5.9), m(2.5, 3.9), m(4.0, 2.5), m(5.8, 2.5), 10);
    let left_lobe = cubic_points(m(5.8, 2.5), m(6.9, 2.5), m(7.7, 3.2), m(8.0, 4.0), 8);
    let right_lobe = cubic_points(m(8.0, 4.0), m(8.3, 3.2), m(9.1, 2.5), m(10.2, 2.5), 8);
    let right_top = cubic_points(m(10.2, 2.5), m(12.0, 2.5), m(13.5, 3.9), m(13.5, 5.9), 10);
    let right = cubic_points(m(13.5, 5.9), m(13.5, 9.2), m(9.4, 12.3), m(8.0, 13.4), 12);
    let mut pts = Vec::new();
    for part in [left, left_top, left_lobe, right_lobe, right_top, right] {
        if pts.is_empty() {
            pts.extend(part);
        } else {
            pts.extend(part.into_iter().skip(1));
        }
    }
    pts
}

fn stroke_width(rect: Rect) -> f32 {
    if rect.width().min(rect.height()) <= 12.0 {
        1.15
    } else {
        1.55
    }
}

fn capsule(painter: &Painter, points: &[Pos2], stroke: Stroke) {
    for pair in points.windows(2) {
        painter.line_segment([pair[0], pair[1]], stroke);
    }
    for point in points {
        painter.circle_filled(*point, stroke.width / 2.0, stroke.color);
    }
}

pub fn paint(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let m = mapper(rect);
    let width = stroke_width(rect);
    let stroke = Stroke::new(width, color);
    let points =
        |list: &[(f32, f32)]| -> Vec<Pos2> { list.iter().map(|&(x, y)| m(x, y)).collect() };
    let unit = rect.width().min(rect.height()) / 16.0;

    match icon {
        Icon::Folder => {
            let pts = points(&[
                (1.6, 12.6),
                (1.6, 3.6),
                (6.0, 3.6),
                (7.5, 5.6),
                (14.4, 5.6),
                (14.4, 12.6),
            ]);
            capsule(
                painter,
                &[pts[0], pts[1], pts[2], pts[3], pts[4], pts[5]],
                stroke,
            );
            capsule(painter, &[pts[5], pts[0]], stroke);
        }
        Icon::Download => {
            capsule(painter, &[m(8.0, 2.6), m(8.0, 9.4)], stroke);
            capsule(painter, &[m(4.9, 6.5), m(8.0, 9.6), m(11.1, 6.5)], stroke);
            capsule(
                painter,
                &[m(3.2, 10.6), m(3.2, 12.8), m(12.8, 12.8), m(12.8, 10.6)],
                stroke,
            );
        }
        Icon::Pause => {
            capsule(painter, &[m(5.4, 3.4), m(5.4, 12.6)], stroke);
            capsule(painter, &[m(10.6, 3.4), m(10.6, 12.6)], stroke);
        }
        Icon::Play => {
            let tri = points(&[(5.2, 3.0), (13.0, 8.0), (5.2, 13.0)]);
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        Icon::Close => {
            capsule(painter, &[m(3.8, 3.8), m(12.2, 12.2)], stroke);
            capsule(painter, &[m(12.2, 3.8), m(3.8, 12.2)], stroke);
        }
        Icon::Sun => {
            let center = m(8.0, 8.0);
            let circle: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = TAU * i as f32 / 20.0;
                    center + vec2(a.cos(), a.sin()) * 2.4 * unit
                })
                .collect();
            capsule(painter, &circle, stroke);
            for i in 0..8 {
                let a = TAU * i as f32 / 8.0;
                let dir = vec2(a.cos(), a.sin());
                capsule(
                    painter,
                    &[center + dir * 4.3 * unit, center + dir * 6.3 * unit],
                    stroke,
                );
            }
        }
        Icon::Moon => {
            let (outer, inner) = crescent_arcs();
            let outer: Vec<Pos2> = outer.into_iter().map(|p| m(p.x, p.y)).collect();
            let mut inner: Vec<Pos2> = inner.into_iter().map(|p| m(p.x, p.y)).collect();
            if inner.len() >= 2
                && (outer[0] - inner[0]).length() > (outer[0] - inner[inner.len() - 1]).length()
            {
                inner.reverse();
            }
            let steps = outer.len().min(inner.len());
            let mut mesh = egui::Mesh::default();
            for i in 0..steps.saturating_sub(1) {
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(outer[i], color);
                mesh.colored_vertex(outer[i + 1], color);
                mesh.colored_vertex(inner[i + 1], color);
                mesh.colored_vertex(inner[i], color);
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            }
            painter.add(Shape::mesh(mesh));
        }
        Icon::Check => {
            capsule(
                painter,
                &points(&[(3.2, 8.4), (6.6, 11.8), (12.8, 4.6)]),
                stroke,
            );
        }
        Icon::Alert => {
            let tri = points(&[(8.0, 2.6), (13.9, 13.0), (2.1, 13.0)]);
            capsule(painter, &[tri[0], tri[1], tri[2], tri[0]], stroke);
            capsule(painter, &[m(8.0, 6.4), m(8.0, 9.5)], stroke);
            painter.circle_filled(m(8.0, 11.3), 0.85 * unit, color);
        }
        Icon::Retry => {
            let center = m(8.0, 8.0);
            let r = 5.0 * unit;
            let start = -50.0_f32.to_radians();
            let end = 235.0_f32.to_radians();
            let arc = arc_points(center, r, start, end - start, 24);
            capsule(painter, &arc, stroke);
            let tangent = Vec2::angled(end + PI / 2.0);
            let tip = center + vec2(end.cos(), end.sin()) * r;
            let back = -tangent;
            let wing = 3.4 * unit;
            capsule(painter, &[tip + rotate(back, 0.62) * wing, tip], stroke);
            capsule(painter, &[tip + rotate(back, -0.62) * wing, tip], stroke);
        }
        Icon::Heart => {
            let pts = heart_points(&m);
            capsule(painter, &pts, stroke);
        }
        Icon::Minimize => {
            capsule(painter, &[m(3.6, 8.0), m(12.4, 8.0)], stroke);
        }
        Icon::Maximize => {
            let rect_pts = points(&[
                (4.0, 4.0),
                (12.0, 4.0),
                (12.0, 12.0),
                (4.0, 12.0),
                (4.0, 4.0),
            ]);
            capsule(painter, &rect_pts, stroke);
        }
        Icon::Restore => {
            let back = points(&[
                (5.2, 5.2),
                (5.2, 3.6),
                (12.4, 3.6),
                (12.4, 10.8),
                (10.8, 10.8),
            ]);
            capsule(painter, &back, stroke);
            let front = points(&[
                (3.6, 5.2),
                (10.8, 5.2),
                (10.8, 12.4),
                (3.6, 12.4),
                (3.6, 5.2),
            ]);
            capsule(painter, &front, stroke);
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
        for size in [12.0, 16.0, 20.0] {
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size, size));
            for icon in Icon::ALL {
                paint(&painter, icon, rect, egui::Color32::WHITE);
            }
        }
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
    }

    #[test]
    fn crescent_has_two_clean_arcs() {
        let (outer, inner) = crescent_arcs();
        assert!(outer.len() >= 10);
        assert!(inner.len() >= 10);
        let outer_len: f32 = outer.windows(2).map(|p| (p[1] - p[0]).length()).sum();
        let inner_len: f32 = inner.windows(2).map(|p| (p[1] - p[0]).length()).sum();
        assert!(outer_len > 10.0, "{outer_len}");
        assert!(inner_len > 10.0, "{inner_len}");
        let gap = (outer[0] - inner[0])
            .length()
            .min((outer[0] - inner[inner.len() - 1]).length())
            .min((outer[outer.len() - 1] - inner[0]).length())
            .min((outer[outer.len() - 1] - inner[inner.len() - 1]).length());
        assert!(
            gap < 0.2,
            "arc endpoints should meet at the tips, gap={gap}"
        );
    }
}
