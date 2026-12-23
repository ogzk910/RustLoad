use egui::{Color32, Painter, Pos2, Rect, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Folder,
    Download,
    Upload,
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
    Settings,
    Copy,
}

impl Icon {
    pub const ALL: [Icon; 17] = [
        Icon::Folder,
        Icon::Download,
        Icon::Upload,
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
        Icon::Settings,
        Icon::Copy,
    ];
}

/// Maps a 24x24 icon grid onto the destination square.
fn mapper(rect: Rect) -> impl Fn(f32, f32) -> Pos2 {
    let scale = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - vec2(12.0 * scale, 12.0 * scale);
    move |x, y| pos2(origin.x + x * scale, origin.y + y * scale)
}

fn stroke_width(rect: Rect) -> f32 {
    // The source SVG set uses stroke-width 2 on a 24px grid.
    (rect.width().min(rect.height()) / 12.0).max(1.0)
}

fn arc_points(
    center: Pos2,
    radius: f32,
    start_deg: f32,
    sweep_deg: f32,
    steps: usize,
) -> Vec<Pos2> {
    let start = start_deg.to_radians();
    let sweep = sweep_deg.to_radians();
    (0..=steps)
        .map(|i| {
            let angle = start + sweep * i as f32 / steps as f32;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect()
}

#[cfg(test)]
fn circle_points(center: Pos2, radius: f32) -> Vec<Pos2> {
    arc_points(center, radius, 0.0, 360.0, 28)
}

fn rounded_rect_points(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Pos2> {
    let mut pts = Vec::new();
    pts.push(pos2(x + r, y));
    pts.push(pos2(x + w - r, y));
    pts.extend(arc_points(pos2(x + w - r, y + r), r, -90.0, 90.0, 8));
    pts.push(pos2(x + w, y + h - r));
    pts.extend(arc_points(pos2(x + w - r, y + h - r), r, 0.0, 90.0, 8));
    pts.push(pos2(x + r, y + h));
    pts.extend(arc_points(pos2(x + r, y + h - r), r, 90.0, 90.0, 8));
    pts.push(pos2(x, y + r));
    pts.extend(arc_points(pos2(x + r, y + r), r, 180.0, 90.0, 8));
    pts.push(pos2(x + r, y));
    pts
}

fn paint_path(
    painter: &Painter,
    m: &impl Fn(f32, f32) -> Pos2,
    pts: &[Pos2],
    width: f32,
    color: Color32,
) {
    if pts.is_empty() {
        return;
    }
    let stroke = Stroke::new(width, color);
    let mut screen: Vec<Pos2> = pts.iter().map(|p| m(p.x, p.y)).collect();
    let closed = screen.len() > 2 && (screen[0] - screen[screen.len() - 1]).length() < 0.01;
    if closed {
        screen.pop();
        painter.add(egui::Shape::closed_line(screen.clone(), stroke));
    } else if screen.len() >= 2 {
        painter.add(egui::Shape::line(screen.clone(), stroke));
    }
    // SVG uses round caps and joins; egui stroked paths have square ends.
    painter.circle_filled(screen[0], width / 2.0, color);
    if screen.len() >= 2 && !closed {
        painter.circle_filled(screen[screen.len() - 1], width / 2.0, color);
    }
}

fn paint_line(
    painter: &Painter,
    m: &impl Fn(f32, f32) -> Pos2,
    a: (f32, f32),
    b: (f32, f32),
    width: f32,
    color: Color32,
) {
    paint_path(painter, m, &[pos2(a.0, a.1), pos2(b.0, b.1)], width, color);
}

pub fn paint(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let m = mapper(rect);
    let width = stroke_width(rect);
    let unit = rect.width().min(rect.height()) / 24.0;
    let stroke = Stroke::new(width, color);

    match icon {
        Icon::Folder => {
            let mut pts = Vec::new();
            pts.extend(arc_points(pos2(5.0, 7.0), 2.0, 180.0, 90.0, 8));
            pts.push(pos2(10.0, 5.0));
            pts.push(pos2(12.0, 7.0));
            pts.push(pos2(19.0, 7.0));
            pts.extend(arc_points(pos2(19.0, 9.0), 2.0, -90.0, 90.0, 8));
            pts.push(pos2(21.0, 17.0));
            pts.extend(arc_points(pos2(19.0, 17.0), 2.0, 0.0, 90.0, 8));
            pts.push(pos2(5.0, 19.0));
            pts.extend(arc_points(pos2(5.0, 17.0), 2.0, 90.0, 90.0, 8));
            pts.push(pos2(3.0, 7.0));
            paint_path(painter, &m, &pts, width, color);
        }
        Icon::Download => {
            paint_line(painter, &m, (12.0, 3.0), (12.0, 15.0), width, color);
            paint_path(
                painter,
                &m,
                &[pos2(7.0, 10.0), pos2(12.0, 15.0), pos2(17.0, 10.0)],
                width,
                color,
            );
            let mut tray = vec![pos2(4.0, 16.0), pos2(4.0, 18.0)];
            tray.extend(arc_points(pos2(6.0, 18.0), 2.0, 180.0, -90.0, 8));
            tray.push(pos2(18.0, 20.0));
            tray.extend(arc_points(pos2(18.0, 18.0), 2.0, 90.0, -90.0, 8));
            tray.push(pos2(20.0, 16.0));
            paint_path(painter, &m, &tray, width, color);
        }
        Icon::Upload => {
            let mut tray = vec![pos2(21.0, 15.0), pos2(21.0, 19.0)];
            tray.extend(arc_points(pos2(19.0, 19.0), 2.0, 0.0, 90.0, 8));
            tray.push(pos2(5.0, 21.0));
            tray.extend(arc_points(pos2(5.0, 19.0), 2.0, 90.0, 90.0, 8));
            tray.push(pos2(3.0, 15.0));
            paint_path(painter, &m, &tray, width, color);
            paint_path(
                painter,
                &m,
                &[pos2(17.0, 8.0), pos2(12.0, 3.0), pos2(7.0, 8.0)],
                width,
                color,
            );
            paint_line(painter, &m, (12.0, 3.0), (12.0, 15.0), width, color);
        }
        Icon::Pause => {
            paint_line(painter, &m, (8.0, 5.0), (8.0, 19.0), width, color);
            paint_line(painter, &m, (16.0, 5.0), (16.0, 19.0), width, color);
        }
        Icon::Play => {
            let mut pts = arc_points(pos2(9.0, 6.0), 2.0, 180.0, 135.0, 10);
            pts.push(pos2(17.828, 12.0));
            pts.push(pos2(10.414, 19.414));
            pts.extend(arc_points(pos2(9.0, 18.0), 2.0, 45.0, 135.0, 10));
            pts.push(pos2(7.0, 6.0));
            paint_path(painter, &m, &pts, width, color);
        }
        Icon::Close => {
            paint_line(painter, &m, (5.0, 5.0), (19.0, 19.0), width, color);
            paint_line(painter, &m, (19.0, 5.0), (5.0, 19.0), width, color);
        }
        Icon::Sun => {
            // egui draws a circle stroke outside its radius; SVG strokes are centered.
            painter.circle_stroke(m(12.0, 12.0), 4.0 * unit - width / 2.0, stroke);
            for (a, b) in [
                ((12.0, 3.0), (12.0, 5.0)),
                ((12.0, 19.0), (12.0, 21.0)),
                ((3.0, 12.0), (5.0, 12.0)),
                ((19.0, 12.0), (21.0, 12.0)),
                ((6.0, 6.0), (7.0, 7.0)),
                ((17.0, 17.0), (18.0, 18.0)),
                ((6.0, 18.0), (7.0, 17.0)),
                ((17.0, 7.0), (18.0, 6.0)),
            ] {
                paint_line(painter, &m, a, b, width, color);
            }
        }
        Icon::Moon => {
            let mut pts = arc_points(pos2(12.063, 11.937), 9.0, -96.78, -256.43, 28);
            pts.extend(arc_points(pos2(18.6458, 5.3542), 8.0, 72.89, 124.23, 16));
            paint_path(painter, &m, &pts, width, color);
        }
        Icon::Check => {
            paint_path(
                painter,
                &m,
                &[pos2(4.0, 13.0), pos2(9.0, 18.0), pos2(20.0, 7.0)],
                width,
                color,
            );
        }
        Icon::Alert => {
            painter.circle_stroke(m(12.0, 12.0), 8.15 * unit - width / 2.0, stroke);
            paint_line(painter, &m, (12.0, 8.0), (12.0, 12.0), width, color);
            painter.circle_filled(m(12.0, 16.0), width / 2.0, color);
        }
        Icon::Retry => {
            paint_path(
                painter,
                &m,
                &[pos2(4.0, 5.0), pos2(4.0, 10.0), pos2(9.0, 10.0)],
                width,
                color,
            );
            let arc = arc_points(pos2(11.8202, 12.2949), 8.15, -163.64, 299.22, 36);
            paint_path(painter, &m, &arc, width, color);
        }
        Icon::Heart => {
            let mut pts = vec![pos2(12.0, 20.0), pos2(5.0, 13.0)];
            pts.extend(arc_points(pos2(8.5354, 9.5354), 4.95, 135.58, 178.84, 16));
            pts.extend(arc_points(pos2(15.4646, 9.5354), 4.95, -134.42, 178.84, 16));
            pts.push(pos2(12.0, 20.0));
            paint_path(painter, &m, &pts, width, color);
        }
        Icon::Minimize => {
            paint_line(painter, &m, (4.0, 12.0), (20.0, 12.0), width, color);
        }
        Icon::Maximize => {
            paint_path(
                painter,
                &m,
                &rounded_rect_points(4.0, 4.0, 16.0, 16.0, 2.0),
                width,
                color,
            );
        }
        Icon::Restore => {
            paint_path(
                painter,
                &m,
                &rounded_rect_points(4.0, 8.0, 12.0, 12.0, 2.0),
                width,
                color,
            );
            let mut pts = vec![pos2(8.0, 4.0), pos2(18.0, 4.0)];
            pts.extend(arc_points(pos2(18.0, 6.0), 2.0, -90.0, 90.0, 8));
            pts.push(pos2(20.0, 16.0));
            paint_path(painter, &m, &pts, width, color);
        }
        Icon::Settings => {
            // Eight-tooth gear with a round center hole, drawn as one closed
            // outline so the stroke stays even at 16px.
            let mut gear = Vec::with_capacity(129);
            let tau = std::f32::consts::TAU;
            for i in 0..128 {
                let angle = tau * i as f32 / 128.0;
                let phase = (angle * 8.0 / tau).fract();
                let d = (phase - 0.5).abs();
                let radius = if d <= 0.16 {
                    9.1
                } else if d < 0.24 {
                    9.1 - (d - 0.16) / 0.08 * (9.1 - 6.7)
                } else {
                    6.7
                };
                gear.push(pos2(
                    12.0 + angle.cos() * radius,
                    12.0 + angle.sin() * radius,
                ));
            }
            gear.push(gear[0]);
            paint_path(painter, &m, &gear, width, color);
            painter.circle_stroke(m(12.0, 12.0), 2.6 * unit - width / 2.0, stroke);
        }
        Icon::Copy => {
            let front = rounded_rect_points(4.0, 4.0, 12.0, 12.0, 2.0);
            paint_path(painter, &m, &front, width, color);
            let mut back = vec![pos2(8.0, 8.0), pos2(18.0, 8.0)];
            back.extend(arc_points(pos2(18.0, 10.0), 2.0, -90.0, 90.0, 8));
            back.push(pos2(20.0, 18.0));
            back.extend(arc_points(pos2(18.0, 18.0), 2.0, 0.0, 90.0, 8));
            back.push(pos2(10.0, 20.0));
            back.extend(arc_points(pos2(10.0, 18.0), 2.0, 90.0, 90.0, 8));
            back.push(pos2(8.0, 16.0));
            paint_path(painter, &m, &back, width, color);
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
        for size in [12.0, 16.0, 20.0, 24.0, 48.0] {
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size, size));
            for icon in Icon::ALL {
                paint(&painter, icon, rect, egui::Color32::WHITE);
            }
        }
        let mut output = ctx.end_pass();
        output.textures_delta.clear();
    }

    #[test]
    fn arcs_stay_on_their_radius() {
        let center = pos2(12.0, 12.0);
        let points = circle_points(center, 7.5);
        assert_eq!(points.len(), 29);
        for point in &points {
            assert!(((*point - center).length() - 7.5).abs() < 0.001);
        }
        assert!((points[0].x - points[28].x).abs() < 0.001);
    }
}
