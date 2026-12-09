//! The outlines of a scene as simple drawing primitives, so the canvas and image export draw
//! the same figures. Texts stay in [`Row`](crate::scene::Row) and
//! [`EdgeLabel`](crate::scene::EdgeLabel); this module only says where their baselines go.

use std::f32::consts::FRAC_1_SQRT_2;

use umlcraft_model::{Point, Rect};

use crate::route;
use crate::scene::{
    ER_INSET, EdgeLabel, EdgeShape, EndMarker, Figure, HeadIcon, LABEL_HEIGHT, LabelAlign,
    LineStyle, NodeShape,
};
use crate::sequence::SequenceLayout;

/// How far below the top of its line Astah puts the baseline of "Dialog" at `size`: Java's
/// whole-pixel ascent, one more than the size (13 at 12 px, 15 at 14 px).
pub fn baseline(size: f32) -> f32 {
    size * 12.06 / 12.0
}
/// Astah underlines 2.3 px below the baseline (at 12 px), relative to the font size.
pub const UNDERLINE: f32 = 14.34 / 12.0;
/// Edge labels sit about 1 px lower than rows: Astah puts their baseline 13 px below the
/// label's top.
const LABEL_SHIFT: f32 = 0.94;

/// A color role; the canvas maps it to its theme, export to black on white.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// Inside of figures.
    Fill,
    /// Lines, borders and filled arrow heads.
    Line,
    /// The diagram background, e.g. inside a hollow diamond.
    Background,
    /// See-through fill of activity partitions.
    Translucent,
    /// Border of figures UmlCraft has no notation for.
    Muted,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Primitive {
    /// An open line in [`Paint::Line`].
    Polyline { points: Vec<Point>, width: f32, style: LineStyle },
    /// A cubic Bézier curve in [`Paint::Line`]: start, two control points, end.
    Curve { points: [Point; 4], width: f32, style: LineStyle },
    /// A closed polygon with a 1 px [`Paint::Line`] border.
    Polygon { points: Vec<Point>, fill: Paint },
    /// An ellipse with a [`Paint::Line`] border of `width`.
    Ellipse { center: Point, rx: f32, ry: f32, fill: Paint, width: f32 },
    /// A rectangle whose border of `width` is centered on its outline, like a Java stroke.
    /// `radius` rounds its corners.
    Frame { rect: Rect, width: f32, radius: f32, fill: Paint, border: Paint, style: LineStyle },
}

impl Primitive {
    /// The area the primitive covers, its line widths left aside.
    pub fn bounds(&self) -> Option<Rect> {
        let around = |points: &[Point]| {
            points.iter().map(|&p| Rect::from_corners(p, p)).reduce(|a, b| a.union(&b))
        };
        match self {
            Primitive::Polyline { points, .. } | Primitive::Polygon { points, .. } => {
                around(points)
            }
            Primitive::Curve { points, .. } => around(points),
            Primitive::Ellipse { center, rx, ry, .. } => {
                Some(Rect::new(center.x - rx, center.y - ry, 2.0 * rx, 2.0 * ry))
            }
            Primitive::Frame { rect, .. } => Some(*rect),
        }
    }
}

/// The triangle Astah marks exception pins and object nodes with: filled, outlined 1 px.
fn exception_mark(points: Option<[Point; 3]>) -> Option<Primitive> {
    points.map(|p| Primitive::Polygon { points: p.to_vec(), fill: Paint::Fill })
}

fn line(points: Vec<Point>, style: LineStyle) -> Primitive {
    Primitive::Polyline { points, width: 1.0, style }
}

fn frame(rect: Rect, fill: Paint) -> Primitive {
    Primitive::Frame {
        rect,
        width: 1.0,
        radius: 0.0,
        fill,
        border: Paint::Line,
        style: LineStyle::Solid,
    }
}

/// Astah draws components and artifacts with 2 px lines.
fn thick_frame(rect: Rect) -> Primitive {
    Primitive::Frame {
        rect,
        width: 2.0,
        radius: 0.0,
        fill: Paint::Fill,
        border: Paint::Line,
        style: LineStyle::Solid,
    }
}

/// A filled box with a solid border of `width` and corners of `radius`, as far as the box's
/// size allows.
fn rounded(rect: Rect, width: f32, radius: f32) -> Primitive {
    Primitive::Frame {
        rect,
        width,
        radius: radius.min(rect.height / 2.0).min(rect.width / 2.0),
        fill: Paint::Fill,
        border: Paint::Line,
        style: LineStyle::Solid,
    }
}

/// The circle that marks a folded mind map topic, in its branch's color.
fn fold_mark(center: Point) -> Primitive {
    let radius = crate::mindmap::FOLD_MARK;
    Primitive::Ellipse { center, rx: radius, ry: radius, fill: Paint::Background, width: 1.5 }
}

fn ellipse(center: Point, rx: f32, ry: f32) -> Primitive {
    Primitive::Ellipse { center, rx, ry, fill: Paint::Fill, width: 1.0 }
}

/// A filled ellipse outlined 2 px wide.
fn thick_ellipse(center: Point, rx: f32, ry: f32) -> Primitive {
    Primitive::Ellipse { center, rx, ry, fill: Paint::Fill, width: 2.0 }
}

/// Astah draws lifeline heads and their icons with 2 px lines.
fn thick(points: Vec<Point>) -> Primitive {
    Primitive::Polyline { points, width: 2.0, style: LineStyle::Solid }
}

/// The tab of a frame: down from the top at `tab.right()`, a cut corner of 10, along the
/// bottom to the left edge. Diagram frames start the line 1 below the top.
fn tab_line(tab: Rect, top: f32) -> Primitive {
    line(
        vec![
            Point::new(tab.right(), tab.y + top),
            Point::new(tab.right(), tab.bottom() - TAB_CUT),
            Point::new(tab.right() - TAB_CUT, tab.bottom()),
            Point::new(tab.x, tab.bottom()),
        ],
        LineStyle::Solid,
    )
}

const TAB_CUT: f32 = 10.0;

/// A lifeline's head: a box with 2 px border or one of the robustness icons.
fn head(head: Rect, icon: HeadIcon) -> Vec<Primitive> {
    let (x, y, cy) = (head.x, head.y, head.center().y);
    match icon {
        HeadIcon::Box => vec![thick_frame(head)],
        HeadIcon::Boundary => {
            // A T on its side left of an ellipse two thirds of the width.
            let r = head.height / 2.0;
            let left = x + 5.0;
            let circle_left = x + head.width / 3.0;
            vec![
                thick(vec![Point::new(left, cy), Point::new(circle_left, cy)]),
                thick(vec![Point::new(left, y + 5.0), Point::new(left, head.bottom() - 5.0)]),
                thick_ellipse(
                    Point::new((circle_left + head.right()) / 2.0, cy),
                    (head.right() - circle_left) / 2.0,
                    r,
                ),
            ]
        }
        HeadIcon::Control => {
            // A circle with an arrow head on top, pointing left.
            let c = head.center();
            let r = head.height / 2.0;
            let arm = 3.12;
            vec![
                thick_ellipse(c, r, r),
                thick(vec![Point::new(c.x + arm, y - arm), Point::new(c.x, y)]),
                thick(vec![Point::new(c.x, y), Point::new(c.x + arm, y + arm)]),
            ]
        }
        HeadIcon::Entity => {
            // A circle standing on a line.
            let c = head.center();
            let r = head.height / 2.0;
            vec![
                thick_ellipse(c, r, r),
                thick(vec![Point::new(c.x - r, head.bottom()), Point::new(c.x + r, head.bottom())]),
            ]
        }
        HeadIcon::Actor => {
            let cx = head.center().x;
            let r = head.height * 0.18;
            let neck = y + 2.0 * r;
            let hip = y + head.height * 0.62;
            let arms = y + head.height * 0.38;
            vec![
                thick_ellipse(Point::new(cx, y + r), r, r),
                line(vec![Point::new(cx, neck), Point::new(cx, hip)], LineStyle::Solid),
                line(
                    vec![Point::new(cx - r * 1.5, arms), Point::new(cx + r * 1.5, arms)],
                    LineStyle::Solid,
                ),
                line(
                    vec![
                        Point::new(cx - r * 1.5, head.bottom()),
                        Point::new(cx, hip),
                        Point::new(cx + r * 1.5, head.bottom()),
                    ],
                    LineStyle::Solid,
                ),
            ]
        }
    }
}

/// The outline of a node, in drawing order.
/// A class drawn as its robustness icon, as Astah draws it on class diagrams (2 px lines,
/// filled circles of radius 20) in the middle of the box: a boundary's T on its side 7.5 from
/// its left, 24 high, reaching to the circle; a control's arrow head of 5 on top, pointing
/// left; an entity's line under the circle, as wide as it.
fn robustness(r: Rect, icon: HeadIcon) -> Vec<Primitive> {
    const RADIUS: f32 = 20.0;
    let size = crate::scene::robustness_size(icon);
    let c = r.center();
    let circle = |center: Point| thick_ellipse(center, RADIUS, RADIUS);
    match icon {
        HeadIcon::Boundary => {
            let left = c.x - size.width / 2.0;
            let bar = left + 7.5;
            vec![
                thick(vec![Point::new(bar, c.y), Point::new(left + 20.0, c.y)]),
                thick(vec![Point::new(bar, c.y - 12.0), Point::new(bar, c.y + 12.0)]),
                circle(Point::new(left + 40.0, c.y)),
            ]
        }
        HeadIcon::Control => {
            let top = c.y - RADIUS;
            vec![
                circle(c),
                thick(vec![Point::new(c.x + 5.0, top - 5.0), Point::new(c.x, top)]),
                thick(vec![Point::new(c.x, top), Point::new(c.x + 5.0, top + 5.0)]),
            ]
        }
        _ => {
            let bottom = c.y + RADIUS;
            vec![
                circle(c),
                thick(vec![Point::new(c.x - RADIUS, bottom), Point::new(c.x + RADIUS, bottom)]),
            ]
        }
    }
}

pub fn figure(node: &NodeShape) -> Vec<Primitive> {
    let r = node.rect;
    let solid = LineStyle::Solid;
    match &node.figure {
        Figure::Classifier { separators, template, .. } => {
            // Astah draws classifier boxes with a 2 px border, compartment lines with 1 px.
            let mut result = vec![thick_frame(r)];
            result.extend(
                separators
                    .iter()
                    .map(|&y| line(vec![Point::new(r.x, y), Point::new(r.right(), y)], solid)),
            );
            // The template box lies over the corner, filled like the box, with a 1 px dotted
            // border.
            result.extend(template.map(|rect| Primitive::Frame {
                rect,
                width: 1.0,
                radius: 0.0,
                fill: Paint::Fill,
                border: Paint::Line,
                style: LineStyle::Dotted,
            }));
            result
        }
        // Like a classifier: a 2 px border, the line below the name 1 px.
        Figure::Requirement { separator } => vec![
            thick_frame(r),
            line(vec![Point::new(r.x, *separator), Point::new(r.right(), *separator)], solid),
        ],
        Figure::Lollipop => {
            let radius = crate::scene::LOLLIPOP_RADIUS;
            vec![thick_ellipse(r.center(), radius, radius)]
        }
        Figure::Socket { open } => {
            // Like Astah, a 150° arc behind the center, as two 75° pieces.
            use std::f32::consts::PI;
            let (c, radius) = (r.center(), crate::scene::LOLLIPOP_RADIUS);
            let at =
                |angle: f32| Point::new(c.x + radius * angle.cos(), c.y + radius * angle.sin());
            let tangent = |angle: f32| Point::new(-angle.sin(), angle.cos());
            let span = PI * 5.0 / 12.0;
            let k = 4.0 / 3.0 * (span / 4.0).tan() * radius;
            let start = open.y.atan2(open.x) + PI - span;
            (0..2)
                .map(|i| {
                    let a = start + i as f32 * span;
                    let b = a + span;
                    let (p0, p3, t0, t3) = (at(a), at(b), tangent(a), tangent(b));
                    Primitive::Curve {
                        points: [
                            p0,
                            Point::new(p0.x + k * t0.x, p0.y + k * t0.y),
                            Point::new(p3.x - k * t3.x, p3.y - k * t3.y),
                            p3,
                        ],
                        width: 2.0,
                        style: LineStyle::Solid,
                    }
                })
                .collect()
        }
        Figure::Package { tab, subsystem } => {
            // Astah draws packages with 2 px lines.
            let body = Rect::new(r.x, r.y + tab.height, r.width, r.height - tab.height);
            let mut result = vec![thick_frame(*tab), thick_frame(body)];
            if *subsystem {
                // A fork 7 wide ending 5 left of the tab's right edge, 4 to 11 below its top.
                let (right, top) = (tab.right() - 5.0, tab.y);
                let (left, mid) = (right - 7.0, right - 3.5);
                result.extend([
                    line(vec![Point::new(mid, top + 4.0), Point::new(mid, top + 7.5)], solid),
                    line(
                        vec![
                            Point::new(left, top + 11.0),
                            Point::new(left, top + 7.5),
                            Point::new(right, top + 7.5),
                            Point::new(right, top + 11.0),
                        ],
                        solid,
                    ),
                ]);
            }
            result
        }
        Figure::Actor => {
            // Astah's figure in the middle of the box, with 2 px lines: a head of radius 9
            // (placed on a whole pixel across, as Java rounds it), a body of 18, arms 28 wide
            // 6.75 below the neck and legs reaching 14 to each side.
            let (half, head) = (crate::scene::ACTOR_FIGURE.width / 2.0, 9.0);
            let cx = r.center().x;
            let top = r.center().y - crate::scene::ACTOR_FIGURE.height / 2.0;
            let neck = top + 2.0 * head;
            let hip = neck + 18.0;
            let arms = neck + 6.75;
            let feet = top + crate::scene::ACTOR_FIGURE.height;
            vec![
                thick_ellipse(Point::new((cx - head + 0.5).floor() + head, top + head), head, head),
                thick(vec![Point::new(cx, neck), Point::new(cx, hip)]),
                thick(vec![Point::new(cx - half, arms), Point::new(cx + half, arms)]),
                thick(vec![Point::new(cx, hip), Point::new(cx - half, feet)]),
                thick(vec![Point::new(cx, hip), Point::new(cx + half, feet)]),
            ]
        }
        Figure::Robustness(icon) => robustness(r, *icon),
        Figure::UseCase { separator } => {
            // Astah: a 2 px ellipse; the line below the name spans the rectangle inscribed in
            // the ellipse.
            let center = r.center();
            let mut result = vec![thick_ellipse(center, r.width / 2.0, r.height / 2.0)];
            if let Some(y) = *separator {
                let half = r.width / (2.0 * std::f32::consts::SQRT_2);
                result.push(line(
                    vec![Point::new(center.x - half, y), Point::new(center.x + half, y)],
                    solid,
                ));
            }
            result
        }
        Figure::Boundary => vec![frame(r, Paint::None)],
        Figure::Lifeline { head: h, icon, line: (top, bottom) } => {
            let x = h.center().x;
            let mut result = vec![line(
                vec![Point::new(x, *top), Point::new(x, *bottom)],
                LineStyle::LongDashed,
            )];
            result.extend(head(*h, *icon));
            result
        }
        // Astah draws a bar of width 0 as a line.
        Figure::Activation if r.width < 0.5 => {
            vec![line(vec![Point::new(r.x, r.y), Point::new(r.x, r.bottom())], solid)]
        }
        Figure::Activation => vec![frame(r, Paint::Fill)],
        // Astah's rounded rectangle with arcs of 20 × 40, a 2 px border: corners 10 wide and up
        // to 20 high, which shows once the box holds more than one line.
        Figure::StateInvariant => {
            let outline = elliptic_corners(r, 10.0, 20.0);
            vec![
                Primitive::Polygon { points: outline.clone(), fill: Paint::Fill },
                Primitive::Polyline { points: outline, width: 2.0, style: solid },
            ]
        }
        Figure::Termination => cross(r.center()),
        Figure::Duration { x, top, bottom } => {
            let (x, top, bottom) = (*x, *top, *bottom);
            let half = crate::sequence_edit::CROSS / 2.0;
            let mut result = vec![line(vec![Point::new(x, top), Point::new(x, bottom)], solid)];
            // Open arrows pointing at both messages, bars along them.
            for (tip, from) in [(top, bottom), (bottom, top)] {
                result.extend(marker(
                    Point::new(x, tip),
                    Point::new(x, from),
                    EndMarker::OpenArrow,
                ));
                result
                    .push(line(vec![Point::new(x + half, tip), Point::new(x - half, tip)], solid));
            }
            result
        }
        Figure::TimeTick { from, to } => vec![line(vec![*from, *to], solid)],
        Figure::Frame { tab } => vec![frame(r, Paint::None), tab_line(*tab, 1.0)],
        // Astah: a 2 px frame and lines between the lanes, ticks of 1 px across the bottom.
        Figure::TimingFrame { tab, lanes, ticks } => {
            let half = crate::timing::TICK_HALF;
            let mut result = vec![
                Primitive::Frame {
                    rect: r,
                    width: 2.0,
                    radius: 0.0,
                    fill: Paint::None,
                    border: Paint::Line,
                    style: solid,
                },
                tab_line(*tab, 1.0),
            ];
            result.extend(
                lanes.iter().map(|&y| {
                    thick(vec![Point::new(r.x + 1.0, y), Point::new(r.right() - 1.0, y)])
                }),
            );
            result.extend(ticks.iter().map(|&x| {
                line(
                    vec![Point::new(x, r.bottom() - half), Point::new(x, r.bottom() + half)],
                    solid,
                )
            }));
            result
        }
        Figure::TimingLane { name, line: points } => {
            let mut result = vec![frame(*name, Paint::Fill)];
            if points.len() > 1 {
                result.push(line(points.clone(), solid));
            }
            result
        }
        Figure::TimingSpan { y, left, right } => {
            let (y, left, right) = (*y, *left, *right);
            let half = crate::timing::SPAN_BAR / 2.0;
            let mut result = vec![line(vec![Point::new(left, y), Point::new(right, y)], solid)];
            for (tip, from) in [(left, right), (right, left)] {
                result.extend(marker(
                    Point::new(tip, y),
                    Point::new(from, y),
                    EndMarker::OpenArrow,
                ));
                result
                    .push(line(vec![Point::new(tip, y - half), Point::new(tip, y + half)], solid));
            }
            result
        }
        Figure::Fragment { tab, separators, filled } => {
            let fill = if *filled { Paint::Fill } else { Paint::None };
            let mut result = vec![frame(r, fill), tab_line(*tab, 0.0)];
            result.extend(separators.iter().map(|&y| {
                line(vec![Point::new(r.x, y), Point::new(r.right(), y)], LineStyle::ShortDashed)
            }));
            result
        }
        Figure::Note => {
            let fold = 10.0;
            vec![
                Primitive::Polygon {
                    points: vec![
                        r.origin(),
                        Point::new(r.right() - fold, r.y),
                        Point::new(r.right(), r.y + fold),
                        Point::new(r.right(), r.bottom()),
                        Point::new(r.x, r.bottom()),
                    ],
                    fill: Paint::Fill,
                },
                // The folded corner.
                line(
                    vec![
                        Point::new(r.right(), r.y + fold),
                        Point::new(r.right() - fold, r.y + fold),
                        Point::new(r.right() - fold, r.y),
                    ],
                    solid,
                ),
            ]
        }
        // Astah outlines actions, object nodes and call behavior actions 2 px wide.
        Figure::Action => vec![rounded(r, 2.0, ACTION_RADIUS)],
        Figure::Flow(shape) => crate::flow::outline(*shape, r),
        Figure::Dfd(figure, notation, copy) => crate::dfd::outline(*figure, *notation, *copy, r),
        Figure::Initial => {
            vec![Primitive::Ellipse {
                center: r.center(),
                rx: r.width / 2.0,
                ry: r.height / 2.0,
                fill: Paint::Line,
                width: 1.0,
            }]
        }
        Figure::ActivityFinal => {
            // A ring around a filled circle.
            let (rx, ry) = (r.width / 2.0, r.height / 2.0);
            vec![
                ellipse(r.center(), rx, ry),
                Primitive::Ellipse {
                    center: r.center(),
                    rx: rx * 0.6,
                    ry: ry * 0.6,
                    fill: Paint::Line,
                    width: 1.0,
                },
            ]
        }
        Figure::FlowFinal => {
            // A circle crossed out at 45°.
            let c = r.center();
            let (dx, dy) = (r.width / 2.0 * FRAC_1_SQRT_2, r.height / 2.0 * FRAC_1_SQRT_2);
            vec![
                ellipse(c, r.width / 2.0, r.height / 2.0),
                line(vec![c.offset(-dx, -dy), c.offset(dx, dy)], solid),
                line(vec![c.offset(-dx, dy), c.offset(dx, -dy)], solid),
            ]
        }
        Figure::Diamond => {
            let c = r.center();
            vec![Primitive::Polygon {
                points: vec![
                    Point::new(c.x, r.y),
                    Point::new(r.right(), c.y),
                    Point::new(c.x, r.bottom()),
                    Point::new(r.x, c.y),
                ],
                fill: Paint::Fill,
            }]
        }
        Figure::Bar => vec![Primitive::Frame {
            rect: r,
            width: 1.0,
            radius: 0.0,
            fill: Paint::Line,
            border: Paint::Line,
            style: solid,
        }],
        Figure::Rectangle => vec![frame(r, Paint::Fill)],
        // The central and floating topics: a box with rounded corners, filled, its border
        // 2 px. Other topics: a line under the text, 2 px for main topics, and their branch.
        Figure::Topic { level: 0, fold, .. } => {
            let mut result = vec![rounded(r, 2.0, crate::mindmap::CORNER)];
            result.extend(fold.map(fold_mark));
            result
        }
        Figure::Topic { level, branch, fold } => {
            let bottom = vec![Point::new(r.x, r.bottom()), Point::new(r.right(), r.bottom())];
            let width = if *level == 1 { 2.0 } else { 1.0 };
            let mut result = Vec::new();
            match branch {
                Some(curve) if *level == 1 => result.push(Primitive::Polygon {
                    points: crate::mindmap::band(curve),
                    fill: Paint::Line,
                }),
                Some(curve) => result.push(Primitive::Curve {
                    points: *curve,
                    width: 1.0,
                    style: LineStyle::Solid,
                }),
                None => {}
            }
            result.push(Primitive::Polyline { points: bottom, width, style: LineStyle::Solid });
            result.extend(fold.map(fold_mark));
            result
        }
        Figure::Cloud(outline) => {
            vec![Primitive::Polygon { points: outline.clone(), fill: Paint::Fill }]
        }
        Figure::TableRow { separators, see_through } => {
            let mut result = vec![frame(r, if *see_through { Paint::None } else { Paint::Fill })];
            result.extend(
                separators
                    .iter()
                    .map(|&x| line(vec![Point::new(x, r.y), Point::new(x, r.bottom())], solid)),
            );
            result
        }
        Figure::ObjectNode { exception } => {
            let mut result = vec![thick_frame(r)];
            result.extend(exception_mark(*exception));
            result
        }
        // Astah: a pentagon pointing 18 to the right, outlined 2 px wide.
        Figure::SendSignal => {
            let tip = SIGNAL_POINT.min(r.width / 2.0);
            outlined(vec![
                r.origin(),
                Point::new(r.x, r.bottom()),
                Point::new(r.right() - tip, r.bottom()),
                Point::new(r.right(), r.center().y),
                Point::new(r.right() - tip, r.y),
            ])
        }
        // Astah: a box with a notch of 17 on its left, outlined 2 px wide.
        Figure::AcceptEvent => {
            let notch = SIGNAL_NOTCH.min(r.width / 2.0);
            outlined(vec![
                r.origin(),
                Point::new(r.x + notch, r.center().y),
                Point::new(r.x, r.bottom()),
                Point::new(r.right(), r.bottom()),
                Point::new(r.right(), r.y),
            ])
        }
        // Astah: two triangles meeting in the middle, 1 px.
        Figure::Hourglass => vec![Primitive::Polygon {
            points: vec![
                r.origin(),
                Point::new(r.right(), r.bottom()),
                Point::new(r.x, r.bottom()),
                Point::new(r.right(), r.y),
            ],
            fill: Paint::Fill,
        }],
        // An action with Astah's rake, 2 px, in its bottom right corner: a stem and two prongs
        // 11 apart, 3 above the bottom.
        Figure::CallBehavior => {
            let (right, bottom) = (r.right(), r.bottom());
            let (stem, bar, foot) = (bottom - 12.0, bottom - 7.5, bottom - 3.0);
            let mid = right - 17.5;
            vec![
                rounded(r, 2.0, ACTION_RADIUS),
                thick(vec![Point::new(mid, foot), Point::new(mid, stem)]),
                thick(vec![
                    Point::new(right - 12.0, foot),
                    Point::new(right - 12.0, bar),
                    Point::new(right - 23.0, bar),
                    Point::new(right - 23.0, foot),
                ]),
            ]
        }
        // Astah outlines pins 2 px wide; the arrow of a pin without flows is 1 px with a head
        // 5.2 long and 6 wide.
        Figure::Pin { arrow, exception } => {
            let mut result = vec![thick_frame(r)];
            if let Some([from, to]) = *arrow {
                let length = from.distance(to).max(0.01);
                let (ux, uy) = ((to.x - from.x) / length, (to.y - from.y) / length);
                let back = to.offset(-ux * 5.2, -uy * 5.2);
                result.push(line(vec![from, to], solid));
                result.push(line(vec![back.offset(-uy * 3.0, ux * 3.0), to], solid));
                result.push(line(vec![back.offset(uy * 3.0, -ux * 3.0), to], solid));
            }
            result.extend(exception_mark(*exception));
            result
        }
        // Astah outlines ports 2 px wide, like parts.
        Figure::Part | Figure::Port { .. } => vec![thick_frame(r)],
        // Drawn like a class box: 2 px around, 1 px below the name.
        Figure::Structured { separator } => vec![
            thick_frame(r),
            line(vec![Point::new(r.x, *separator), Point::new(r.right(), *separator)], solid),
        ],
        Figure::State { separator, regions, vertical, submachine } => {
            // Astah outlines states 2 px wide.
            let mut result = vec![rounded(r, 2.0, state_radius(r))];
            result.extend(
                separator
                    .iter()
                    .chain(submachine)
                    .map(|&y| line(vec![Point::new(r.x, y), Point::new(r.right(), y)], solid)),
            );
            // Astah's submachine icon: two rounded boxes joined by a line, 2 px, 5 from the
            // bottom right corner.
            if submachine.is_some() {
                let (right, bottom) = (r.right(), r.bottom());
                let link = |x: f32| Primitive::Frame {
                    rect: Rect::new(x, bottom - 13.0, 15.0, 8.0),
                    width: 2.0,
                    radius: 4.0,
                    fill: Paint::None,
                    border: Paint::Line,
                    style: solid,
                };
                result.push(link(right - 45.0));
                result.push(link(right - 20.0));
                result.push(thick(vec![
                    Point::new(right - 30.0, bottom - 9.0),
                    Point::new(right - 20.0, bottom - 9.0),
                ]));
            }
            // Dashed lines between the regions.
            result.extend(regions.iter().skip(1).map(|region| {
                let a = region.rect;
                let points = if *vertical {
                    vec![Point::new(a.x, a.y), Point::new(a.x, r.bottom())]
                } else {
                    vec![Point::new(r.x, a.y), Point::new(r.right(), a.y)]
                };
                line(points, LineStyle::ShortDashed)
            }));
            result
        }
        Figure::Circle => vec![ellipse(r.center(), r.width / 2.0, r.height / 2.0)],
        // Astah: circles outlined 2 px; an exit point is crossed out at 45°, 0.9 of the way to
        // the outline.
        Figure::EntryPoint | Figure::ExitPoint => {
            let c = r.center();
            let (rx, ry) = (r.width / 2.0, r.height / 2.0);
            let mut result = vec![thick_ellipse(c, rx, ry)];
            if matches!(node.figure, Figure::ExitPoint) {
                let (dx, dy) = (rx * FRAC_1_SQRT_2 * 0.9, ry * FRAC_1_SQRT_2 * 0.9);
                result.push(thick(vec![c.offset(-dx, dy), c.offset(dx, -dy)]));
                result.push(thick(vec![c.offset(dx, dy), c.offset(-dx, -dy)]));
            }
            result
        }
        // Astah: a bar 3 high across the top, filled and outlined 2 px; the name is below it.
        Figure::Stub => vec![Primitive::Frame {
            rect: Rect::new(r.x, r.y, r.width, 3.0),
            width: 2.0,
            radius: 0.0,
            fill: Paint::Line,
            border: Paint::Line,
            style: solid,
        }],
        Figure::Component { icon } => {
            // UML's component icon: a box with two small tabs sticking out 2 on its left.
            let body = Rect::new(icon.x + 2.0, icon.y, icon.width - 2.0, icon.height);
            let tab = |y: f32| Rect::new(icon.x, y, 6.0, 3.0);
            vec![
                thick_frame(r),
                frame(body, Paint::Fill),
                frame(tab(icon.y + 3.0), Paint::Fill),
                frame(tab(icon.y + 8.0), Paint::Fill),
            ]
        }
        Figure::Artifact { icon } => {
            // A sheet of paper with a folded corner.
            let fold = 4.0;
            let (x, y, right, bottom) = (icon.x, icon.y, icon.right(), icon.bottom());
            vec![
                thick_frame(r),
                Primitive::Polygon {
                    points: vec![
                        Point::new(x, y),
                        Point::new(right - fold, y),
                        Point::new(right, y + fold),
                        Point::new(right, bottom),
                        Point::new(x, bottom),
                    ],
                    fill: Paint::Fill,
                },
                line(
                    vec![
                        Point::new(right - fold, y),
                        Point::new(right - fold, y + fold),
                        Point::new(right, y + fold),
                    ],
                    solid,
                ),
            ]
        }
        Figure::Cube { depth } => {
            // Astah: the outline and the front face's top and right edges, all 2 px. The node's
            // rectangle is the front face; top and side stick out of it.
            let d = *depth;
            let front = r;
            let r = Rect::new(r.x, r.y - d, r.width + d, r.height + d);
            let outline = vec![
                Point::new(r.x, front.y),
                Point::new(r.x + d, r.y),
                Point::new(r.right(), r.y),
                Point::new(r.right(), r.bottom() - d),
                Point::new(front.right(), r.bottom()),
                Point::new(r.x, r.bottom()),
            ];
            let mut closed = outline.clone();
            closed.extend(outline.iter().take(2).copied());
            vec![
                Primitive::Polygon { points: outline, fill: Paint::Fill },
                thick(closed),
                thick(vec![
                    Point::new(r.x, front.y),
                    Point::new(front.right(), front.y),
                    Point::new(front.right(), front.bottom()),
                ]),
                thick(vec![Point::new(front.right(), front.y), Point::new(r.right(), r.y)]),
            ]
        }
        Figure::Partition { header } => vec![
            frame(r, Paint::Translucent),
            line(vec![Point::new(r.x, *header), Point::new(r.right(), *header)], solid),
        ],
        // A free text has no outline; one given a fill color stands on it.
        Figure::Text if node.fill.is_some() => vec![Primitive::Frame {
            rect: r,
            width: 0.0,
            radius: 0.0,
            fill: Paint::Fill,
            border: Paint::None,
            style: solid,
        }],
        // A picture is drawn by the canvas and the SVG export themselves.
        Figure::Text | Figure::Image { .. } => Vec::new(),
        Figure::ErEntity { weak, associative } => {
            let mut result = vec![frame(r, Paint::Fill)];
            if *weak {
                result.push(frame(inset(r, ER_INSET), Paint::None));
            }
            if *associative {
                result.push(Primitive::Polygon { points: rhombus(r), fill: Paint::None });
            }
            result
        }
        Figure::ErAttribute { derived, multivalued, underlines, dotted } => {
            let (c, rx, ry) = (r.center(), r.width / 2.0, r.height / 2.0);
            let mut result = if *derived {
                // A dashed outline over a borderless fill.
                vec![
                    Primitive::Ellipse { center: c, rx, ry, fill: Paint::Fill, width: 0.0 },
                    line(ellipse_points(c, rx, ry), LineStyle::ShortDashed),
                ]
            } else {
                vec![ellipse(c, rx, ry)]
            };
            if *multivalued {
                let (ix, iy) = ((rx - ER_INSET).max(0.0), (ry - ER_INSET).max(0.0));
                result.push(Primitive::Ellipse {
                    center: c,
                    rx: ix,
                    ry: iy,
                    fill: Paint::None,
                    width: 1.0,
                });
            }
            let style = if *dotted { LineStyle::Dotted } else { solid };
            result.extend(underlines.iter().map(|u| line(u.to_vec(), style)));
            result
        }
        Figure::ErRelationship { identifying } => {
            let mut result = vec![Primitive::Polygon { points: rhombus(r), fill: Paint::Fill }];
            if *identifying {
                // The inner rhombus keeps the outer one's proportions.
                let (dx, dy) = (ER_INSET * 2.0, ER_INSET * 2.0 * r.height / r.width.max(1.0));
                let inner = Rect::new(r.x + dx, r.y + dy, r.width - 2.0 * dx, r.height - 2.0 * dy);
                result.push(Primitive::Polygon { points: rhombus(inner), fill: Paint::None });
            }
            result
        }
        Figure::ErIsA => vec![Primitive::Polygon {
            points: vec![
                Point::new(r.center().x, r.y),
                Point::new(r.right(), r.bottom()),
                Point::new(r.x, r.bottom()),
            ],
            fill: Paint::Fill,
        }],
        Figure::ErTable { separators, rounded: round, .. } => {
            // The radius also stays within half the width, as for every rounded box.
            let mut result = vec![rounded(r, 2.0, if *round { ER_ROUNDED } else { 0.0 })];
            // The first separator is the box's top.
            result.extend(
                separators
                    .iter()
                    .skip(1)
                    .map(|&y| line(vec![Point::new(r.x, y), Point::new(r.right(), y)], solid)),
            );
            result
        }
        Figure::ErSubtype { complete, idef1x: false } => {
            // The half circle stands on the bar, its radius most of the bar's half.
            let radius = r.width / 2.0 - 3.0;
            let (c, base) = (r.center().x, r.bottom());
            let arc: Vec<Point> = (0..=24)
                .map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 24.0;
                    Point::new(c - radius * a.cos(), base - radius * a.sin())
                })
                .collect();
            let mut result = vec![
                Primitive::Polygon { points: arc, fill: Paint::Fill },
                line(vec![Point::new(r.x, base), Point::new(r.right(), base)], solid),
            ];
            if *complete {
                let d = radius * FRAC_1_SQRT_2;
                result
                    .push(line(vec![Point::new(c - d, base), Point::new(c + d, base - d)], solid));
                result
                    .push(line(vec![Point::new(c + d, base), Point::new(c - d, base - d)], solid));
            }
            result
        }
        Figure::ErSubtype { complete, idef1x: true } => {
            let radius = r.width / 2.0 - 3.0;
            let center = Point::new(r.center().x, r.y + radius);
            let bar = |y: f32| line(vec![Point::new(r.x, y), Point::new(r.right(), y)], solid);
            let mut result = vec![Primitive::Ellipse {
                center,
                rx: radius,
                ry: radius,
                fill: Paint::Fill,
                width: 1.0,
            }];
            result.push(bar(r.bottom() - 4.0));
            if *complete {
                result.push(bar(r.bottom()));
            }
            result
        }
        Figure::Other => vec![Primitive::Frame {
            rect: r,
            width: 1.0,
            radius: 0.0,
            fill: Paint::Fill,
            border: Paint::Muted,
            style: LineStyle::Dashed,
        }],
    }
}

/// The rhombus through the middles of a box's sides: top, right, bottom, left.
fn rhombus(r: Rect) -> Vec<Point> {
    let c = r.center();
    vec![
        Point::new(c.x, r.y),
        Point::new(r.right(), c.y),
        Point::new(c.x, r.bottom()),
        Point::new(r.x, c.y),
    ]
}

/// An ellipse as a closed polyline, for a dashed outline.
fn ellipse_points(c: Point, rx: f32, ry: f32) -> Vec<Point> {
    const STEPS: usize = 72;
    (0..=STEPS)
        .map(|i| {
            let a = i as f32 / STEPS as f32 * std::f32::consts::TAU;
            Point::new(c.x + rx * a.cos(), c.y + ry * a.sin())
        })
        .collect()
}

/// Half the distance between the two lines of a double line.
const DOUBLE_GAP: f32 = 2.0;
/// How far, in gaps, the corner of a double line may lie from its path's corner.
const MITER_LIMIT: f32 = 3.0;

/// The two lines of an edge drawn double: its path moved [`DOUBLE_GAP`] to each side; at
/// corners the moved segments meet where they cross.
pub fn double_line(points: &[Point]) -> [Vec<Point>; 2] {
    [beside(points, DOUBLE_GAP), beside(points, -DOUBLE_GAP)]
}

/// `points` moved `by` to the left of their direction.
fn beside(points: &[Point], by: f32) -> Vec<Point> {
    let shift = |a: Point, b: Point| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = dx.hypot(dy);
        if len == 0.0 { (0.0, 0.0) } else { (dy / len * by, -dx / len * by) }
    };
    let moved = |p: Point, (x, y): (f32, f32)| Point::new(p.x + x, p.y + y);
    let n = points.len();
    (0..n)
        .map(|i| {
            let p = points[i];
            let before = (i > 0).then(|| shift(points[i - 1], p));
            let after = (i + 1 < n).then(|| shift(p, points[i + 1]));
            match (before, after) {
                // Where the two moved segments, taken as lines, cross; parallel ones just move.
                (Some(a), Some(b)) => {
                    let (p0, d0) =
                        (moved(points[i - 1], a), (p.x - points[i - 1].x, p.y - points[i - 1].y));
                    let (p1, d1) = (moved(p, b), (points[i + 1].x - p.x, points[i + 1].y - p.y));
                    let cross = d0.0 * d1.1 - d0.1 * d1.0;
                    if cross.abs() < 1e-6 {
                        moved(p, a)
                    } else {
                        let t = ((p1.x - p0.x) * d1.1 - (p1.y - p0.y) * d1.0) / cross;
                        let corner = Point::new(p0.x + t * d0.0, p0.y + t * d0.1);
                        // At a sharp turn the lines meet far out: no further than a few gaps.
                        let (dx, dy) = (corner.x - p.x, corner.y - p.y);
                        let (far, limit) = (dx.hypot(dy), MITER_LIMIT * by.abs());
                        if far > limit {
                            Point::new(p.x + dx * limit / far, p.y + dy * limit / far)
                        } else {
                            corner
                        }
                    }
                }
                (Some(v), None) | (None, Some(v)) => moved(p, v),
                (None, None) => p,
            }
        })
        .collect()
}

/// Corner radius of actions, as far as their size allows.
const ACTION_RADIUS: f32 = 12.0;
/// How far a send signal action's point and an accept event action's notch reach, measured
/// in Astah.
const SIGNAL_POINT: f32 = 18.0;
const SIGNAL_NOTCH: f32 = 17.0;

/// A filled polygon outlined 2 px wide, as Astah draws signal actions.
fn outlined(points: Vec<Point>) -> Vec<Primitive> {
    let mut closed = points.clone();
    closed.extend(points.iter().take(2).copied());
    vec![Primitive::Polygon { points, fill: Paint::Fill }, thick(closed)]
}
/// Corner radius of states, measured in Astah: 4 plus a twentieth of the height.
fn state_radius(r: Rect) -> f32 {
    4.0 + r.height / 20.0
}

/// The line of an edge, `width` wide: a polyline, or one curve.
pub fn edge_line(edge: &EdgeShape, width: f32) -> Primitive {
    if edge.shape.is_curve() {
        Primitive::Curve { points: route::bezier(&edge.points), width, style: edge.line }
    } else {
        Primitive::Polyline { points: edge.points.clone(), width, style: edge.line }
    }
}

/// The box of an association end's qualifiers: filled, with a 1 px border.
pub fn qualifier_box(rect: Rect) -> Primitive {
    frame(rect, Paint::Fill)
}

/// The end markers of an edge and the arrow next to its name ([`end_markers`] and
/// [`name_arrow`]).
pub fn markers(edge: &EdgeShape) -> Vec<Primitive> {
    let mut result = end_markers(edge);
    result.extend(name_arrow(edge));
    result
}

/// The markers at the ends of an edge, drawn in its line color. On curves they point along the
/// curve's end, which runs toward the neighboring control point.
pub fn end_markers(edge: &EdgeShape) -> Vec<Primitive> {
    let pts = &edge.points;
    let n = pts.len();
    let mut result = marker(pts[n - 1], pts[n - 2], edge.target_marker);
    result.extend(marker(pts[0], pts[1], edge.source_marker));
    result
}

/// What the markers at the ends of an edge cover, one rectangle for each end that has one.
pub(crate) fn end_marker_bounds(edge: &EdgeShape) -> Vec<Rect> {
    let pts = &edge.points;
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    [(pts[n - 1], pts[n - 2], edge.target_marker), (pts[0], pts[1], edge.source_marker)]
        .into_iter()
        .filter_map(|(tip, from, m)| {
            marker(tip, from, m).iter().filter_map(Primitive::bounds).reduce(|a, b| a.union(&b))
        })
        .collect()
}

/// The triangle that shows which way an association's name reads. Astah draws it black
/// whatever the line's color.
pub fn name_arrow(edge: &EdgeShape) -> Option<Primitive> {
    edge.name_arrow.map(|points| Primitive::Polygon { points: points.to_vec(), fill: Paint::Line })
}

fn marker(tip: Point, from: Point, marker: EndMarker) -> Vec<Primitive> {
    let (dx, dy) = (tip.x - from.x, tip.y - from.y);
    let len = (dx * dx + dy * dy).sqrt();
    if len == 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (dx / len, dy / len);
    let at = |back: f32, side: f32| {
        Point::new(tip.x - ux * back - uy * side, tip.y - uy * back + ux * side)
    };
    let solid = LineStyle::Solid;
    // Astah's arrow heads: 12 px sides at 30° to the line.
    let (back, side) = (12.0 * 0.866_025_4, 6.0);
    match marker {
        EndMarker::None => Vec::new(),
        EndMarker::OpenArrow => vec![line(vec![at(back, side), tip, at(back, -side)], solid)],
        EndMarker::FilledArrow => {
            // Synchronous messages: a solid triangle 11 deep and 13 wide.
            vec![Primitive::Polygon {
                points: vec![tip, at(11.0, 6.5), at(11.0, -6.5)],
                fill: Paint::Line,
            }]
        }
        EndMarker::HollowTriangle => {
            vec![Primitive::Polygon {
                points: vec![tip, at(11.0, 6.5), at(11.0, -6.5)],
                fill: Paint::Fill,
            }]
        }
        EndMarker::Cross => {
            // 19 px from the end, arms of 5 px at 45° to the line.
            let arm = 5.0 * FRAC_1_SQRT_2;
            vec![
                line(vec![at(19.0 - arm, arm), at(19.0 + arm, -arm)], solid),
                line(vec![at(19.0 - arm, -arm), at(19.0 + arm, arm)], solid),
            ]
        }
        EndMarker::HollowDiamond | EndMarker::FilledDiamond => {
            // Astah's diamonds: 14 long, 10 wide.
            let fill =
                if marker == EndMarker::FilledDiamond { Paint::Line } else { Paint::Background };
            vec![Primitive::Polygon {
                points: vec![tip, at(7.0, 5.0), at(14.0, 0.0), at(7.0, -5.0)],
                fill,
            }]
        }
        // The cross 19 from the end lies just behind the diamond, as in Astah.
        EndMarker::DiamondCross { filled } => {
            let mut result = self::marker(tip, from, diamond(filled));
            result.extend(self::marker(tip, from, EndMarker::Cross));
            result
        }
        // The arrow points at the diamond's far corner.
        EndMarker::DiamondArrow { filled } => {
            let mut result = self::marker(tip, from, diamond(filled));
            let corner = at(14.0, 0.0);
            result.push(line(vec![at(14.0 + back, side), corner, at(14.0 + back, -side)], solid));
            result
        }
        EndMarker::Containment => {
            // A circle of radius 5 touching the node, crossed along and across the line.
            let r = 5.0;
            let center = at(r, 0.0);
            vec![
                Primitive::Ellipse { center, rx: r, ry: r, fill: Paint::Background, width: 1.0 },
                line(vec![tip, at(2.0 * r, 0.0)], solid),
                line(vec![at(r, r), at(r, -r)], solid),
            ]
        }
        EndMarker::ErOne
        | EndMarker::ErZeroOne
        | EndMarker::ErOneMany
        | EndMarker::ErZeroMany
        | EndMarker::ErDot
        | EndMarker::ErOptional => er_marker(tip, &at, marker),
    }
}

/// Corner radius of dependent entities in IE and IDEF1X.
const ER_ROUNDED: f32 = 8.0;

/// The marks of IE's ends, `back` from the tip: a bar across the line, a circle on it, and
/// the crow's foot whose toes spread 6 to each side at the node.
fn er_marker(tip: Point, at: &dyn Fn(f32, f32) -> Point, marker: EndMarker) -> Vec<Primitive> {
    const CIRCLE: f32 = 4.0;
    let solid = LineStyle::Solid;
    let bar = |back: f32| line(vec![at(back, 6.0), at(back, -6.0)], solid);
    let circle = |back: f32| Primitive::Ellipse {
        center: at(back, 0.0),
        rx: CIRCLE,
        ry: CIRCLE,
        fill: Paint::Background,
        width: 1.0,
    };
    let crow = || line(vec![at(0.0, 6.0), at(12.0, 0.0), at(0.0, -6.0)], solid);
    match marker {
        EndMarker::ErOne => vec![bar(10.0)],
        EndMarker::ErZeroOne => vec![bar(8.0), circle(16.0)],
        EndMarker::ErOneMany => vec![crow(), bar(16.0)],
        EndMarker::ErZeroMany => vec![crow(), circle(12.0 + CIRCLE)],
        EndMarker::ErDot => vec![Primitive::Ellipse {
            center: at(CIRCLE, 0.0),
            rx: CIRCLE,
            ry: CIRCLE,
            fill: Paint::Line,
            width: 1.0,
        }],
        EndMarker::ErOptional => vec![Primitive::Polygon {
            points: vec![tip, at(6.0, 4.0), at(12.0, 0.0), at(6.0, -4.0)],
            fill: Paint::Background,
        }],
        _ => Vec::new(),
    }
}

fn diamond(filled: bool) -> EndMarker {
    if filled { EndMarker::FilledDiamond } else { EndMarker::HollowDiamond }
}

/// The dots of found and lost messages and the crosses of destroyed lifelines, 20 px wide.
pub fn sequence(layout: &SequenceLayout) -> Vec<Primitive> {
    let r = crate::sequence::GATE_DOT;
    let mut result: Vec<Primitive> = layout
        .gates
        .iter()
        .map(|&center| Primitive::Ellipse { center, rx: r, ry: r, fill: Paint::Line, width: 1.0 })
        .collect();
    for &p in &layout.destructions {
        result.extend(cross(p));
    }
    result
}

/// The cross that ends a lifeline at `p`, 20 px wide with 2 px lines.
/// The closed outline of `r` with elliptic corners `rx` wide and `ry` high (at most half the
/// box), clockwise from the top edge, the first point repeated at the end.
fn elliptic_corners(r: Rect, rx: f32, ry: f32) -> Vec<Point> {
    const STEPS: usize = 8;
    let (rx, ry) = (rx.min(r.width / 2.0), ry.min(r.height / 2.0));
    // Each corner's center and the angle its arc starts at, going clockwise on screen.
    let corners = [
        (Point::new(r.right() - rx, r.y + ry), -std::f32::consts::FRAC_PI_2),
        (Point::new(r.right() - rx, r.bottom() - ry), 0.0),
        (Point::new(r.x + rx, r.bottom() - ry), std::f32::consts::FRAC_PI_2),
        (Point::new(r.x + rx, r.y + ry), std::f32::consts::PI),
    ];
    let mut points: Vec<Point> = corners
        .iter()
        .flat_map(|&(c, start)| {
            (0..=STEPS).map(move |i| {
                let a = start + std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32;
                Point::new(c.x + rx * a.cos(), c.y + ry * a.sin())
            })
        })
        .collect();
    points.push(points[0]);
    points
}

fn cross(p: Point) -> Vec<Primitive> {
    let d = crate::sequence_edit::CROSS / 2.0;
    vec![
        thick(vec![p.offset(d, -d), p.offset(-d, d)]),
        thick(vec![p.offset(-d, -d), p.offset(d, d)]),
    ]
}

/// The line box an edge label is drawn in; its alignment does the actual placement.
pub fn label_area(label: &EdgeLabel) -> Rect {
    // Wide enough for any role name.
    const BOX: f32 = 200.0;
    let Point { x, y } = label.anchor;
    let y = y + LABEL_SHIFT;
    match label.align {
        LabelAlign::Left => Rect::new(x, y, BOX, LABEL_HEIGHT),
        LabelAlign::Center => Rect::new(x - BOX / 2.0, y, BOX, LABEL_HEIGHT),
        LabelAlign::Right => Rect::new(x - BOX, y, BOX, LABEL_HEIGHT),
    }
}

/// Left edge of a text of `width` aligned in `area`.
pub fn text_left(area: Rect, width: f32, align: LabelAlign) -> f32 {
    match align {
        LabelAlign::Left => area.x,
        LabelAlign::Center => area.x + (area.width - width) / 2.0,
        LabelAlign::Right => area.right() - width,
    }
}

/// The background behind a text of `width` at `size` in the line box `area`, aligned by
/// `align`: from just above its letters to just below them, so that lifelines and bars passing
/// beneath stay out of it while the message line below it stays in sight.
pub fn backdrop(area: Rect, width: f32, size: f32, align: LabelAlign) -> Primitive {
    let x = text_left(area, width, align);
    let base = area.y + baseline(size);
    let top = base - 0.8 * size;
    let rect = Rect::new(x - 1.0, top, width + 2.0, base + 0.25 * size - top);
    Primitive::Frame {
        rect,
        width: 0.0,
        radius: 0.0,
        fill: Paint::Background,
        border: Paint::None,
        style: LineStyle::Solid,
    }
}

/// Whether `node` is drawn after the lines and their labels: a state invariant, which Astah
/// draws in front of the messages' labels (and which covers its lifeline and bar).
pub fn in_front_of_lines(node: &NodeShape) -> bool {
    matches!(node.figure, Figure::StateInvariant)
}

/// Whether the rows of `node` stand on a [`backdrop`], drawn after all nodes: the operator and
/// guards of a combined fragment, which lifelines and bars run beneath.
pub fn rows_on_backdrop(node: &NodeShape) -> bool {
    matches!(node.figure, Figure::Fragment { filled: false, .. })
}

/// The tab of a combined fragment filled with the background and outlined, to be drawn over
/// the lifelines and bars that pass beneath it, before its rows.
pub fn tab_backdrop(node: &NodeShape) -> Option<Primitive> {
    let Figure::Fragment { tab, filled: false, .. } = node.figure else { return None };
    Some(Primitive::Polygon {
        points: vec![
            tab.origin(),
            Point::new(tab.right(), tab.y),
            Point::new(tab.right(), tab.bottom() - TAB_CUT),
            Point::new(tab.right() - TAB_CUT, tab.bottom()),
            Point::new(tab.x, tab.bottom()),
        ],
        fill: Paint::Background,
    })
}

/// `r` made smaller by `by` on each side.
fn inset(r: Rect, by: f32) -> Rect {
    Rect::new(r.x + by, r.y + by, (r.width - 2.0 * by).max(0.0), (r.height - 2.0 * by).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_lines_keep_their_corners_close_at_sharp_turns() {
        // Nearly back on itself: the moved segments would cross about 130 away.
        let points = [Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(0.0, 3.0)];
        for line in double_line(&points) {
            let corner = line[1];
            let far = (corner.x - 100.0).hypot(corner.y);
            assert!(far <= MITER_LIMIT * DOUBLE_GAP + 0.01, "{corner:?}");
        }
        // A right angle keeps its exact corner.
        let points = [Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(100.0, 100.0)];
        let [left, right] = double_line(&points);
        assert_eq!(left[1], Point::new(102.0, -2.0));
        assert_eq!(right[1], Point::new(98.0, 2.0));
    }
}
