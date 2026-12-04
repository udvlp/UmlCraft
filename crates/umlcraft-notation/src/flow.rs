//! Flowchart shapes: an action of a flowchart drawn as the symbol of its stereotype
//! ([`FlowShape`]). Sizes and outlines follow Astah's, measured in its SVG.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use umlcraft_model::{FlowShape, Point, Rect, Size};

use crate::draw::{Paint, Primitive};
use crate::scene::LineStyle;

/// The palette key of a shape's tool.
pub fn key(shape: FlowShape) -> &'static str {
    match shape {
        FlowShape::Process => "flowProcess",
        FlowShape::PredefinedProcess => "flowPredefinedProcess",
        FlowShape::ManualOperation => "flowManualOperation",
        FlowShape::Preparation => "flowPreparation",
        FlowShape::Server => "flowServer",
        FlowShape::Machine => "flowMachine",
        FlowShape::Data => "flowData",
        FlowShape::StoredData => "flowStoredData",
        FlowShape::InternalStorage => "flowInternalStorage",
        FlowShape::SequentialStorage => "flowSequentialStorage",
        FlowShape::Disk => "flowDisk",
        FlowShape::Database => "flowDatabase",
        FlowShape::Document => "flowDocument",
        FlowShape::ManualInput => "flowManualInput",
        FlowShape::Card => "flowCard",
        FlowShape::Display => "flowDisplay",
        FlowShape::Decision => "flowDecision",
        FlowShape::LoopStart => "flowLoopStart",
        FlowShape::LoopEnd => "flowLoopEnd",
        FlowShape::OffPageConnector => "flowOffPageConnector",
    }
}

/// Where a shape's name goes: inside, in a part of the shape given as fractions of its size,
/// or below an icon that keeps its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextPlace {
    /// The name in an area `fx` × `fy` of the shape; its left and top at `ax`, `ay` of the
    /// shape's size, or centered where these are `None`.
    Inside { fx: f32, fy: f32, ax: Option<f32>, ay: Option<f32> },
    /// The name centered below the icon, its first baseline [`BELOW_BASELINE`] below it.
    Below,
}

/// How far below an icon Astah puts the baseline of its name.
pub const BELOW_BASELINE: f32 = 15.0;

/// The smallest size of a shape: Astah's size of a new one.
pub fn min_size(shape: FlowShape) -> Size {
    let (w, h) = match shape {
        FlowShape::Process
        | FlowShape::PredefinedProcess
        | FlowShape::ManualOperation
        | FlowShape::Preparation
        | FlowShape::Document => (60.0, 40.0),
        FlowShape::Server => (49.0, 63.0),
        FlowShape::Machine => (50.0, 60.0),
        FlowShape::SequentialStorage => (40.0, 40.0),
        FlowShape::Data
        | FlowShape::InternalStorage
        | FlowShape::LoopStart
        | FlowShape::LoopEnd => (30.0, 30.0),
        FlowShape::StoredData | FlowShape::Database => (40.0, 30.0),
        FlowShape::Disk => (30.0, 40.0),
        FlowShape::ManualInput | FlowShape::Card => (60.0, 30.0),
        FlowShape::Display => (60.0, 45.0),
        FlowShape::Decision => (50.0, 40.0),
        FlowShape::OffPageConnector => (30.0, 30.0),
    };
    Size::new(w, h)
}

/// The size of a new shape: wide enough for a name of a few words, which Astah reaches by
/// fitting the shape to the name it is created with. Icons keep their size.
pub fn default_size(shape: FlowShape) -> Size {
    let min = min_size(shape);
    match text_place(shape) {
        TextPlace::Below => min,
        _ if shape == FlowShape::OffPageConnector => min,
        _ => Size::new(min.width.max(120.0), min.height.max(40.0)),
    }
}

pub fn text_place(shape: FlowShape) -> TextPlace {
    let inside = |fx, fy| TextPlace::Inside { fx, fy, ax: None, ay: None };
    let at = |fx, fy, ax, ay| TextPlace::Inside { fx, fy, ax, ay };
    match shape {
        FlowShape::Process | FlowShape::PredefinedProcess => inside(0.8, 0.75),
        FlowShape::ManualOperation => inside(0.66, 0.80625),
        FlowShape::Preparation => inside(0.68, 0.84375),
        FlowShape::Server | FlowShape::Machine | FlowShape::SequentialStorage => TextPlace::Below,
        FlowShape::Data => inside(0.62, 0.8625),
        FlowShape::StoredData => inside(0.6, 0.825),
        FlowShape::InternalStorage => at(0.74, 0.69375, Some(0.21), Some(0.233)),
        FlowShape::Disk => at(0.64, 0.8625, Some(0.08), None),
        FlowShape::Database => at(0.92, 0.65625, None, Some(0.222)),
        FlowShape::Document => at(0.92, 0.5625, None, Some(0.069)),
        FlowShape::ManualInput => at(0.84, 0.5625, None, Some(0.369)),
        FlowShape::Card => at(0.8, 0.65625, None, Some(0.272)),
        FlowShape::Display => at(0.68, 0.84375, Some(0.2), None),
        FlowShape::Decision => inside(0.56, 0.525),
        FlowShape::LoopStart => at(0.7, 0.75, None, Some(0.175)),
        FlowShape::LoopEnd => at(0.7, 0.75, None, Some(0.075)),
        // A square: the name in the box above the point.
        FlowShape::OffPageConnector => at(0.92, 0.72, None, Some(0.03)),
    }
}

/// The size a shape needs for a name `width` wide whose lines take `height`, Astah's way:
/// the label area must hold the text. Icons keep their size.
pub fn needed(shape: FlowShape, width: f32, height: f32) -> Size {
    let min = min_size(shape);
    match text_place(shape) {
        TextPlace::Below => min,
        TextPlace::Inside { fx, fy, .. } if shape == FlowShape::OffPageConnector => {
            let side = (width / fx).max(height / fy).max(min.width);
            Size::new(side, side)
        }
        TextPlace::Inside { fx, fy, .. } => {
            Size::new((width / fx).max(min.width), (height / fy).max(min.height))
        }
    }
}

/// The part of `r` the name is centered in.
pub fn label_area(shape: FlowShape, r: Rect) -> Rect {
    match text_place(shape) {
        TextPlace::Inside { fx, fy, ax, ay } => {
            let (w, h) = (r.width * fx, r.height * fy);
            let x = ax.map_or(r.center().x - w / 2.0, |a| r.x + a * r.width);
            let y = ay.map_or(r.center().y - h / 2.0, |a| r.y + a * r.height);
            Rect::new(x, y, w, h)
        }
        _ => r,
    }
}

fn at(r: Rect, fx: f32, fy: f32) -> Point {
    Point::new(r.x + fx * r.width, r.y + fy * r.height)
}

fn polygon(points: Vec<Point>) -> Primitive {
    Primitive::Polygon { points, fill: Paint::Fill }
}

fn line(points: Vec<Point>) -> Primitive {
    Primitive::Polyline { points, width: 1.0, style: LineStyle::Solid }
}

/// Points on an elliptic arc around `c` from angle `from` to `to` (radians, y down).
fn arc(c: Point, rx: f32, ry: f32, from: f32, to: f32) -> Vec<Point> {
    const STEPS: usize = 16;
    (0..=STEPS)
        .map(|i| {
            let a = from + (to - from) * i as f32 / STEPS as f32;
            Point::new(c.x + rx * a.cos(), c.y + ry * a.sin())
        })
        .collect()
}

/// An icon drawn in a box of `w` × `h`: its outline and lines, scaled to `r`.
fn icon(
    r: Rect,
    w: f32,
    h: f32,
    outline: &[(f32, f32)],
    lines: &[&[(f32, f32)]],
) -> Vec<Primitive> {
    let p = |&(x, y): &(f32, f32)| Point::new(r.x + x * r.width / w, r.y + y * r.height / h);
    let mut out = vec![polygon(outline.iter().map(p).collect())];
    out.extend(lines.iter().map(|l| line(l.iter().map(p).collect())));
    out
}

/// The outline of `shape` in `r`, filled.
pub fn outline(shape: FlowShape, r: Rect) -> Vec<Primitive> {
    let (x, y, w, h) = (r.x, r.y, r.width, r.height);
    let c = r.center();
    let pts = |list: &[(f32, f32)]| list.iter().map(|&(fx, fy)| at(r, fx, fy)).collect::<Vec<_>>();
    match shape {
        FlowShape::Process => vec![polygon(pts(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]))],
        FlowShape::PredefinedProcess => vec![
            polygon(pts(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)])),
            line(pts(&[(0.05, 0.0), (0.05, 1.0)])),
            line(pts(&[(0.95, 0.0), (0.95, 1.0)])),
        ],
        FlowShape::ManualOperation => {
            vec![polygon(pts(&[(0.0, 0.0), (1.0, 0.0), (0.8, 1.0), (0.2, 1.0)]))]
        }
        FlowShape::Preparation => vec![polygon(pts(&[
            (0.2, 0.0),
            (0.8, 0.0),
            (1.0, 0.5),
            (0.8, 1.0),
            (0.2, 1.0),
            (0.0, 0.5),
        ]))],
        FlowShape::Data => vec![polygon(pts(&[(0.2, 0.0), (1.0, 0.0), (0.8, 1.0), (0.0, 1.0)]))],
        FlowShape::Decision => {
            vec![polygon(pts(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]))]
        }
        FlowShape::ManualInput => {
            vec![polygon(pts(&[(0.0, 0.27), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]))]
        }
        FlowShape::Card => {
            vec![polygon(pts(&[(0.15, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.3)]))]
        }
        FlowShape::LoopStart => vec![polygon(pts(&[
            (0.2, 0.0),
            (0.8, 0.0),
            (1.0, 0.5),
            (1.0, 1.0),
            (0.0, 1.0),
            (0.0, 0.5),
        ]))],
        FlowShape::LoopEnd => vec![polygon(pts(&[
            (0.0, 0.0),
            (1.0, 0.0),
            (1.0, 0.5),
            (0.8, 1.0),
            (0.2, 1.0),
            (0.0, 0.5),
        ]))],
        FlowShape::OffPageConnector => {
            vec![polygon(pts(&[(0.0, 0.0), (1.0, 0.0), (1.0, 0.8), (0.5, 1.0), (0.0, 0.8)]))]
        }
        FlowShape::InternalStorage => vec![
            polygon(pts(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)])),
            line(pts(&[(0.15, 0.0), (0.15, 1.0)])),
            line(pts(&[(0.0, 0.15), (1.0, 0.15)])),
        ],
        FlowShape::SequentialStorage => {
            let rad = w.min(h) / 2.0;
            vec![
                Primitive::Ellipse { center: c, rx: rad, ry: rad, fill: Paint::Fill, width: 1.0 },
                line(vec![Point::new(c.x, c.y + rad), Point::new(x + w, c.y + rad)]),
            ]
        }
        FlowShape::Document => {
            // A wavy bottom: down first, a full sine across the width.
            let mut points = vec![Point::new(x, y)];
            const STEPS: usize = 30;
            points.extend((0..=STEPS).map(|i| {
                let t = i as f32 / STEPS as f32;
                Point::new(x + t * w, y + 0.85 * h + 0.15 * h * (TAU * t).sin())
            }));
            points.push(Point::new(x + w, y));
            vec![polygon(points)]
        }
        FlowShape::StoredData => {
            // A convex arc on the left, a concave one on the right.
            let d = (h / 3.0).min(w / 3.0);
            let mut points = arc(Point::new(x + d, c.y), d, h / 2.0, -FRAC_PI_2, -3.0 * FRAC_PI_2);
            points.extend(arc(Point::new(x + w, c.y), d, h / 2.0, FRAC_PI_2, 3.0 * FRAC_PI_2));
            vec![polygon(points)]
        }
        FlowShape::Disk => {
            // A cylinder lying on its side, its right end seen.
            let rx = 0.11 * w;
            let ry = h / 2.0;
            let mut points = arc(Point::new(x + w - rx, c.y), rx, ry, -FRAC_PI_2, FRAC_PI_2);
            points.extend(arc(Point::new(x + rx, c.y), rx, ry, FRAC_PI_2, 3.0 * FRAC_PI_2));
            vec![
                polygon(points),
                line(arc(Point::new(x + w - rx, c.y), rx, ry, -FRAC_PI_2, -3.0 * FRAC_PI_2)),
            ]
        }
        FlowShape::Database => {
            // A standing cylinder, its top seen.
            let rx = w / 2.0;
            let ry = 0.09 * h;
            let mut points = arc(Point::new(c.x, y + ry), rx, ry, PI, TAU);
            points.extend(arc(Point::new(c.x, y + h - ry), rx, ry, 0.0, PI));
            vec![polygon(points), line(arc(Point::new(c.x, y + ry), rx, ry, PI, 0.0))]
        }
        FlowShape::Display => {
            // A point on the left, a bulging right side.
            let b = 0.1 * w;
            let mut points = vec![at(r, 0.0, 0.5), at(r, 0.25, 0.0)];
            points.extend(arc(Point::new(x + w - b, c.y), b, h / 2.0, -FRAC_PI_2, FRAC_PI_2));
            points.push(at(r, 0.25, 1.0));
            vec![polygon(points)]
        }
        // Astah's icons, as it draws them in boxes of 49 × 63 and 50 × 60.
        FlowShape::Server => icon(
            r,
            49.0,
            63.0,
            &[(0.0, 13.0), (0.0, 57.0), (20.0, 63.0), (49.0, 50.0), (49.0, 6.0), (29.0, 0.0)],
            &[
                &[(2.45, 31.5), (2.45, 53.55), (17.15, 58.28), (17.15, 36.23), (2.45, 31.5)],
                &[(2.45, 25.2), (2.45, 28.35), (9.8, 30.72), (9.8, 27.63), (2.45, 25.2)],
                &[(2.45, 18.9), (2.45, 22.05), (17.15, 26.78), (17.15, 23.63), (2.45, 18.9)],
                &[(19.6, 18.9), (19.6, 63.0)],
                &[(0.0, 12.6), (19.6, 18.9), (49.0, 6.3)],
            ],
        ),
        FlowShape::Machine => icon(
            r,
            50.0,
            60.0,
            &[
                (6.0, 4.0),
                (6.0, 32.0),
                (0.0, 35.0),
                (0.0, 45.0),
                (25.0, 60.0),
                (50.0, 47.0),
                (50.0, 37.0),
                (43.0, 32.0),
                (43.0, 11.0),
                (25.0, 0.0),
                (12.0, 3.0),
                (10.0, 2.0),
            ],
            &[
                &[(6.0, 4.2), (10.0, 2.22), (30.0, 15.0), (26.0, 17.12)],
                &[(30.0, 15.0), (42.5, 10.8)],
                &[(30.0, 15.0), (30.0, 43.8), (26.0, 46.2)],
                &[(30.0, 43.8), (42.5, 34.8), (42.5, 31.8)],
                &[(8.5, 10.2), (8.5, 30.6), (23.0, 39.6), (23.0, 19.2), (8.5, 10.2)],
                &[(6.0, 31.8), (6.0, 33.6), (26.0, 46.2), (26.0, 16.8), (6.0, 4.2)],
                &[(25.0, 49.8), (25.0, 60.0)],
                &[(0.0, 34.8), (25.0, 49.8), (50.0, 36.6)],
            ],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_has_its_own_key() {
        let mut keys: Vec<&str> = FlowShape::ALL.iter().map(|&s| key(s)).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), FlowShape::ALL.len());
    }

    #[test]
    fn shapes_grow_around_their_names_as_astah_sizes_them() {
        // A two-line process 93 wide (Astah's probe): 74 px of text in 80 %.
        let s = needed(FlowShape::Process, 74.0, 29.23);
        assert!((s.width - 92.5).abs() < 0.1, "{s:?}");
        assert_eq!(s.height, 40.0);
        // An off-page connector stays square.
        let s = needed(FlowShape::OffPageConnector, 110.0, 59.4);
        assert_eq!(s.width, s.height);
        // Icons keep their size.
        assert_eq!(needed(FlowShape::Server, 300.0, 50.0), min_size(FlowShape::Server));
    }

    #[test]
    fn outlines_stay_in_their_box() {
        let r = Rect::new(10.0, 20.0, 80.0, 50.0);
        for shape in FlowShape::ALL {
            for p in outline(shape, r) {
                let b = p.bounds().unwrap();
                assert!(
                    b.x >= r.x - 0.01
                        && b.y >= r.y - 0.01
                        && b.right() <= r.right() + 0.01
                        && b.bottom() <= r.bottom() + 0.01,
                    "{shape:?}: {b:?}"
                );
            }
        }
    }
}
