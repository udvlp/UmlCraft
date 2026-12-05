//! How good a laid-out diagram looks, in numbers: a [`Score`] of the drawn scene (overlapping
//! nodes, crossing lines, bends, lines through nodes, labels covering something, straight
//! lines, spread of line lengths, size), and how far a layout moved nodes from another one
//! ([`displacement`]). Used by the layout report (`cargo run --example layout-report`) and by
//! tests that check a layout.

use std::collections::HashMap;

use umlcraft_model::{ElementKind, Id, Model, Point, Rect, Shape};

use crate::draw::end_markers;
use crate::scene::{
    self, EdgeShape, Figure, LABEL_HEIGHT, NodeShape, Preview, Scene, TextMeasure, label_width,
};

/// Weights of [`Score::total`], per unit of what they weigh.
pub mod weights {
    /// Per pair of overlapping nodes: a layout must not have any.
    pub const NODE_OVERLAP: f32 = 100.0;
    /// Per node a line runs through.
    pub const LINE_THROUGH_NODE: f32 = 30.0;
    /// Per crossing of two lines.
    pub const CROSSING: f32 = 10.0;
    /// Per label that covers another label, a line, a node or an end marker.
    pub const LABEL_COVERING: f32 = 5.0;
    /// Per bend.
    pub const BEND: f32 = 2.0;
    /// Per line that is not a single horizontal or vertical segment (in straight-line
    /// diagrams: not within 20° of an axis).
    pub const OFF_AXIS_LINE: f32 = 3.0;
    /// Times the coefficient of variation of the line lengths.
    pub const LENGTH_SPREAD: f32 = 10.0;
    /// Times how far the aspect ratio's logarithm lies beyond that of 2:1 (either way).
    pub const ASPECT: f32 = 10.0;
    /// Per [`AREA_UNIT`] of bounding box area per node.
    pub const AREA: f32 = 2.0;
    /// The area per node that costs [`AREA`]: about a class box with room around it.
    pub const AREA_UNIT: f32 = 50_000.0;
}

/// How far apart two nodes' centers must lie, across, for one to count as left of (or above)
/// the other in [`displacement`].
pub const ORDER_TOLERANCE: f32 = 5.0;

/// Lines within this angle of an axis count as near it ([`Score::near_axis_share`]).
pub const NEAR_AXIS_DEGREES: f32 = 20.0;

/// The quality of a laid-out diagram, from [`score`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    /// Nodes drawn (diagram frames left out).
    pub nodes: usize,
    /// Lines drawn.
    pub lines: usize,
    /// Pairs of nodes that overlap. A container and what lies in it do not count, nor a port,
    /// pin or entry or exit point and the node whose border it sits on, nor an ER attribute and
    /// the node it is joined to.
    pub node_overlaps: usize,
    /// Points where two different lines cross, not counting where they meet at their ends.
    /// Generalizations or realizations drawn as a tree to one general element do not cross
    /// each other.
    pub crossings: usize,
    /// Bends of all lines (corners where the direction changes; curves have none, nor lines of
    /// a shared tree, whose corners are its notation).
    pub bends: usize,
    /// Bends per line.
    pub bends_per_line: f32,
    /// Bends of the line with the most.
    pub max_bends: usize,
    /// Pairs of a line and a node it runs through: a node that is neither one of its ends,
    /// nor holds one, nor lies in one. Containers and hollow frames (system boundaries,
    /// swimlanes, fragments) do not count.
    pub lines_through_nodes: usize,
    /// Labels on lines that have text.
    pub labels: usize,
    /// Of those, the labels that cover something (as [`label_cover`] measures).
    pub labels_covering: usize,
    /// Share of lines whose every segment is horizontal or vertical (1 without lines).
    pub orthogonal_share: f32,
    /// Share of lines that are one straight horizontal or vertical segment (1 without lines).
    pub straight_axis_share: f32,
    /// For diagrams whose lines are all straight (no right-angled ones): the share of lines
    /// whose every segment lies within [`NEAR_AXIS_DEGREES`] of an axis.
    pub near_axis_share: Option<f32>,
    /// Mean length of the lines as drawn.
    pub mean_length: f32,
    /// Standard deviation of the line lengths over their mean.
    pub length_cv: f32,
    /// The drawing's bounding box.
    pub width: f32,
    pub height: f32,
    /// Width over height.
    pub aspect: f32,
    /// Bounding box area per node.
    pub area_per_node: f32,
}

impl Score {
    /// A weighted penalty, lower is better; see [`weights`]. Overlaps weigh most, then lines
    /// through nodes, crossings, labels covering something, bends and lines off the axes; the
    /// spread of line lengths, an aspect ratio beyond 2:1 and the area per node add a little.
    pub fn total(&self) -> f32 {
        use weights::*;
        let axis = self.near_axis_share.unwrap_or(self.straight_axis_share);
        let aspect =
            if self.aspect > 0.0 { (self.aspect.ln().abs() - 2f32.ln()).max(0.0) } else { 0.0 };
        self.node_overlaps as f32 * NODE_OVERLAP
            + self.lines_through_nodes as f32 * LINE_THROUGH_NODE
            + self.crossings as f32 * CROSSING
            + self.labels_covering as f32 * LABEL_COVERING
            + self.bends as f32 * BEND
            + self.lines as f32 * (1.0 - axis) * OFF_AXIS_LINE
            + self.length_cv * LENGTH_SPREAD
            + aspect * ASPECT
            + self.area_per_node / AREA_UNIT * AREA
    }
}

/// Scores `diagram` as drawn (labels placed as on the canvas), its texts measured with
/// `measure`.
pub fn score(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Score {
    let scene = scene::build(model, diagram, &Preview::default(), measure);
    let view = model.view(diagram);
    let element_kind = |presentation: Id| {
        let element = view.and_then(|v| v.get(presentation)).and_then(|p| p.element);
        element.and_then(|e| model.get(e)).map(|e| e.kind())
    };
    let general = |p: Id| {
        matches!(
            element_kind(p),
            Some(ElementKind::Generalization(_) | ElementKind::Realization(_))
        )
    };
    let ends = |p: Id| match view.and_then(|v| v.get(p)).map(|p| &p.shape) {
        Some(Shape::Edge { source, target, .. }) => Some((*source, *target)),
        _ => None,
    };
    let tree = |p: Id| {
        general(p) && view.and_then(|v| v.get(p)).is_some_and(|p| !p.style.shared.is_separate())
    };
    score_scene(&scene, &general, &tree, &ends, measure)
}

/// [`score`] of a scene: `general` tells the generalization and realization lines, `tree`
/// those drawn as a shared tree, `ends` the presentations an edge joins.
fn score_scene(
    scene: &Scene,
    general: &dyn Fn(Id) -> bool,
    tree: &dyn Fn(Id) -> bool,
    ends: &dyn Fn(Id) -> Option<(Id, Id)>,
    measure: &dyn TextMeasure,
) -> Score {
    let nodes: Vec<&NodeShape> =
        scene.nodes.iter().filter(|n| !matches!(n.figure, Figure::Frame { .. })).collect();
    let edges: Vec<&EdgeShape> = scene.edges.iter().filter(|e| e.points.len() >= 2).collect();
    let lines: Vec<Vec<Point>> = edges.iter().map(|e| simplified(&e.path())).collect();
    let mut s = Score { nodes: nodes.len(), lines: edges.len(), ..Score::default() };

    s.node_overlaps = node_overlaps(&nodes, &edges, ends);
    s.crossings = crossings(&edges, &lines, general, ends);
    s.lines_through_nodes = lines_through_nodes(&nodes, &edges, &lines);

    // The corners of a shared tree (drops to its common line) are its notation, not bends.
    let bends: Vec<usize> = edges
        .iter()
        .zip(&lines)
        .map(|(e, l)| if e.shape.is_curve() || tree(e.id) { 0 } else { l.len().saturating_sub(2) })
        .collect();
    s.bends = bends.iter().sum();
    s.max_bends = bends.iter().copied().max().unwrap_or(0);

    let cover = label_cover(scene, general, measure);
    s.labels = cover.count;
    s.labels_covering = cover.hit;

    let share = |f: &dyn Fn(&[Point]) -> bool| {
        if lines.is_empty() {
            1.0
        } else {
            lines.iter().filter(|l| f(l)).count() as f32 / lines.len() as f32
        }
    };
    let axis = |a: Point, b: Point| (a.x - b.x).abs() < 0.5 || (a.y - b.y).abs() < 0.5;
    s.orthogonal_share = share(&|l| l.windows(2).all(|w| axis(w[0], w[1])));
    s.straight_axis_share = share(&|l| l.len() == 2 && axis(l[0], l[1]));
    let straight = edges.iter().all(|e| matches!(e.shape, umlcraft_model::LineShape::Line));
    if straight && !edges.is_empty() {
        let near = |a: Point, b: Point| {
            let angle = (b.y - a.y).abs().atan2((b.x - a.x).abs()).to_degrees();
            angle <= NEAR_AXIS_DEGREES || angle >= 90.0 - NEAR_AXIS_DEGREES
        };
        s.near_axis_share = Some(share(&|l| l.windows(2).all(|w| near(w[0], w[1]))));
    }
    if !lines.is_empty() {
        s.bends_per_line = s.bends as f32 / lines.len() as f32;
        let lengths: Vec<f32> = lines.iter().map(|l| length(l)).collect();
        let n = lengths.len() as f32;
        s.mean_length = lengths.iter().sum::<f32>() / n;
        if s.mean_length > 0.0 {
            let variance = lengths.iter().map(|l| (l - s.mean_length).powi(2)).sum::<f32>() / n;
            s.length_cv = variance.sqrt() / s.mean_length;
        }
    }
    if let Some(bounds) = scene.bounds() {
        s.width = bounds.width;
        s.height = bounds.height;
        s.aspect = if bounds.height > 0.0 { bounds.width / bounds.height } else { 0.0 };
        s.area_per_node = bounds.width * bounds.height / nodes.len().max(1) as f32;
    }
    s
}

/// The polyline without repeated points and without points where it goes on straight.
fn simplified(points: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        if out.last().is_some_and(|&q| q.distance(p) < 0.5) {
            continue;
        }
        if out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let (u, v) = (sub(b, a), sub(p, b));
            let sine = cross(u, v) / (len(u) * len(v));
            // Straight on (not back), less than about half a degree off.
            if sine.abs() < 0.01 && dot(u, v) > 0.0 {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

fn sub(a: Point, b: Point) -> Point {
    Point::new(a.x - b.x, a.y - b.y)
}

fn cross(a: Point, b: Point) -> f32 {
    a.x * b.y - a.y * b.x
}

fn dot(a: Point, b: Point) -> f32 {
    a.x * b.x + a.y * b.y
}

fn len(a: Point) -> f32 {
    a.x.hypot(a.y)
}

fn length(line: &[Point]) -> f32 {
    line.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Figures that sit on the border of another node.
fn on_border(figure: &Figure) -> bool {
    matches!(
        figure,
        Figure::Port { .. } | Figure::Pin { .. } | Figure::EntryPoint | Figure::ExitPoint
    )
}

/// Figures that are frames around others, not obstacles for lines.
fn hollow(figure: &Figure) -> bool {
    matches!(
        figure,
        Figure::Boundary
            | Figure::Fragment { .. }
            | Figure::Partition { .. }
            | Figure::Frame { .. }
            | Figure::TimingFrame { .. }
            | Figure::Cloud(_)
            | Figure::Text
    )
}

/// Whether `outer` holds `inner` (and is not the same box).
fn holds(outer: Rect, inner: Rect) -> bool {
    outer != inner && outer.contains_rect(&inner)
}

fn node_overlaps(
    nodes: &[&NodeShape],
    edges: &[&EdgeShape],
    ends: &dyn Fn(Id) -> Option<(Id, Id)>,
) -> usize {
    let joined: Vec<(Id, Id)> = edges.iter().filter_map(|e| ends(e.id)).collect();
    let is_joined =
        |a: Id, b: Id| joined.iter().any(|&(s, t)| (s, t) == (a, b) || (s, t) == (b, a));
    let mut count = 0;
    for (i, a) in nodes.iter().enumerate() {
        for b in &nodes[i + 1..] {
            if holds(a.rect, b.rect) || holds(b.rect, a.rect) {
                continue;
            }
            let attached = |small: &NodeShape, big: &NodeShape| {
                on_border(&small.figure)
                    && big
                        .rect
                        .inflate(small.rect.width.max(small.rect.height))
                        .contains(small.rect.center())
            };
            if attached(a, b) || attached(b, a) {
                continue;
            }
            let attribute = |n: &NodeShape| matches!(n.figure, Figure::ErAttribute { .. });
            if (attribute(a) || attribute(b)) && is_joined(a.id, b.id) {
                continue;
            }
            // A mind map's cloud is drawn around topics; a fork or join bar may reach across
            // swimlanes and frames.
            let cloud = |n: &NodeShape| matches!(n.figure, Figure::Cloud(_));
            let across = |bar: &NodeShape, frame: &NodeShape| {
                matches!(bar.figure, Figure::Bar) && hollow(&frame.figure)
            };
            if cloud(a) || cloud(b) || across(a, b) || across(b, a) {
                continue;
            }
            let (ra, rb) = (a.extent().inflate(-0.5), b.extent().inflate(-0.5));
            if ra.width > 0.0
                && ra.height > 0.0
                && rb.width > 0.0
                && rb.height > 0.0
                && ra.intersects(&rb)
            {
                count += 1;
            }
        }
    }
    count
}

/// Where segments `p`–`q` and `r`–`s` cross or touch, if they are not parallel.
fn intersection(p: Point, q: Point, r: Point, s: Point) -> Option<Point> {
    let (d1, d2) = (sub(q, p), sub(s, r));
    let denominator = cross(d1, d2);
    if denominator.abs() < 1e-6 {
        return None;
    }
    let w = sub(r, p);
    let t = cross(w, d2) / denominator;
    let u = cross(w, d1) / denominator;
    let eps = 1e-4;
    ((-eps..=1.0 + eps).contains(&t) && (-eps..=1.0 + eps).contains(&u))
        .then(|| Point::new(p.x + t * d1.x, p.y + t * d1.y))
}

fn crossings(
    edges: &[&EdgeShape],
    lines: &[Vec<Point>],
    general: &dyn Fn(Id) -> bool,
    ends: &dyn Fn(Id) -> Option<(Id, Id)>,
) -> usize {
    let mut count = 0;
    for i in 0..edges.len() {
        for j in i + 1..edges.len() {
            let (a, b) = (&lines[i], &lines[j]);
            if a.len() < 2 || b.len() < 2 {
                continue;
            }
            // Lines of a generalization tree share their trunk.
            if general(edges[i].id) && general(edges[j].id) {
                let (ea, eb) = (ends(edges[i].id), ends(edges[j].id));
                if let (Some((sa, ta)), Some((sb, tb))) = (ea, eb)
                    && (ta == tb || sa == sb)
                {
                    continue;
                }
            }
            let tips = [a[0], a[a.len() - 1], b[0], b[b.len() - 1]];
            let mut found: Vec<Point> = Vec::new();
            for p in a.windows(2) {
                for q in b.windows(2) {
                    let Some(x) = intersection(p[0], p[1], q[0], q[1]) else { continue };
                    if tips.iter().any(|t| t.distance(x) < 2.0)
                        || found.iter().any(|f| f.distance(x) < 1.0)
                    {
                        continue;
                    }
                    found.push(x);
                }
            }
            count += found.len();
        }
    }
    count
}

fn lines_through_nodes(nodes: &[&NodeShape], edges: &[&EdgeShape], lines: &[Vec<Point>]) -> usize {
    let obstacles: Vec<&NodeShape> = nodes
        .iter()
        .copied()
        .filter(|n| !hollow(&n.figure))
        .filter(|n| !nodes.iter().any(|o| holds(n.rect, o.rect)))
        .collect();
    let mut count = 0;
    for (edge, line) in edges.iter().zip(lines) {
        for node in &obstacles {
            let r = node.rect;
            let end = edge.ends.iter().any(|&e| e == r || holds(e, r) || holds(r, e));
            // A port or pin on an end's border.
            let attached = on_border(&node.figure)
                && edge.ends.iter().any(|e| e.inflate(r.width.max(r.height)).contains(r.center()));
            if end || attached {
                continue;
            }
            let inner = r.inflate(-2.0);
            if inner.width <= 0.0 || inner.height <= 0.0 {
                continue;
            }
            let inside: f32 = line.windows(2).map(|w| inside_length(inner, w[0], w[1])).sum();
            if inside > 1.0 {
                count += 1;
            }
        }
    }
    count
}

/// What the labels of a scene cover, in pixels: of each other (area over a row's height),
/// of lines (length inside) and of nodes (area over a row's height); and how many labels
/// cover anything.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct LabelCover {
    pub labels: f32,
    pub lines: f32,
    pub nodes: f32,
    /// Of arrowheads, diamonds and crosses at the ends of lines.
    pub markers: f32,
    /// Labels that cover anything.
    pub hit: usize,
    /// Labels with text.
    pub count: usize,
    /// Length of lines on top of other lines (closer than 3 along the same stretch), but for
    /// generalizations and realizations, which may share their line.
    pub stacked: f32,
}

impl LabelCover {
    pub fn add(&mut self, o: LabelCover) {
        self.labels += o.labels;
        self.lines += o.lines;
        self.nodes += o.nodes;
        self.markers += o.markers;
        self.hit += o.hit;
        self.count += o.count;
        self.stacked += o.stacked;
    }

    /// Covered labels weigh twice, nodes and markers one and a half times, lines once.
    pub fn total(&self) -> f32 {
        self.labels * 2.0 + self.lines + (self.nodes + self.markers) * 1.5
    }
}

/// A label that covers something, from [`label_cover_detailed`].
#[derive(Clone, Debug, PartialEq)]
pub struct LabelHit {
    /// The index of its edge in the scene.
    pub edge: usize,
    pub text: String,
    pub rect: Rect,
    /// What it covers of other labels, lines (of those its own line), nodes and markers.
    pub labels: f32,
    pub lines: f32,
    pub own_line: f32,
    pub nodes: f32,
    pub markers: f32,
}

/// What the labels of `scene` cover; `general` tells the generalization lines (by
/// presentation).
pub fn label_cover(
    scene: &Scene,
    general: &dyn Fn(Id) -> bool,
    measure: &dyn TextMeasure,
) -> LabelCover {
    label_cover_detailed(scene, general, measure).0
}

/// [`label_cover`] and the labels that cover something.
pub fn label_cover_detailed(
    scene: &Scene,
    general: &dyn Fn(Id) -> bool,
    measure: &dyn TextMeasure,
) -> (LabelCover, Vec<LabelHit>) {
    let labels: Vec<(usize, &str, Rect)> = scene
        .edges
        .iter()
        .enumerate()
        .flat_map(|(e, edge)| {
            edge.labels.iter().filter(|l| !l.text.trim().is_empty()).map(move |l| {
                let w = label_width(&l.text, measure);
                (
                    e,
                    l.text.as_str(),
                    Rect::new(l.anchor.x, l.anchor.y, w, LABEL_HEIGHT).inflate(-1.0),
                )
            })
        })
        .collect();
    let per_edge: Vec<(bool, Vec<(Point, Point)>)> = scene
        .edges
        .iter()
        .map(|e| (general(e.id), e.path().windows(2).map(|w| (w[0], w[1])).collect()))
        .collect();
    let segments: Vec<(Point, Point)> =
        per_edge.iter().flat_map(|(_, s)| s.iter().copied()).collect();
    let boxes: Vec<Rect> = scene
        .nodes
        .iter()
        .filter(|n| !scene.nodes.iter().any(|o| o.rect != n.rect && n.rect.contains_rect(&o.rect)))
        .map(NodeShape::extent)
        .collect();
    let markers: Vec<Rect> = scene
        .edges
        .iter()
        .filter(|e| e.points.len() >= 2)
        .flat_map(end_markers)
        .filter_map(|p| p.bounds())
        .collect();
    let mut out = LabelCover { count: labels.len(), ..LabelCover::default() };
    for (i, (ga, a)) in per_edge.iter().enumerate() {
        for (gb, b) in &per_edge[i + 1..] {
            if *ga && *gb {
                continue;
            }
            for &(p, q) in a {
                for &(r, s) in b {
                    out.stacked += stacked(p, q, r, s);
                }
            }
        }
    }
    let mut hits = Vec::new();
    for (k, &(e, text, r)) in labels.iter().enumerate() {
        let l: f32 = labels
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != k)
            .map(|(_, &(_, _, o))| area(r, o))
            .sum();
        let s: f32 = segments.iter().map(|&(a, b)| inside_length(r, a, b)).sum();
        let n: f32 = boxes.iter().map(|&b| area(r, b)).sum();
        let m: f32 = markers.iter().map(|&b| area(r, b)).sum();
        out.labels += l / 2.0;
        out.lines += s;
        out.nodes += n;
        out.markers += m;
        if l + s + n + m > 1.0 {
            out.hit += 1;
            let own_line = per_edge[e].1.iter().map(|&(a, b)| inside_length(r, a, b)).sum();
            hits.push(LabelHit {
                edge: e,
                text: text.to_owned(),
                rect: r,
                labels: l,
                lines: s,
                own_line,
                nodes: n,
                markers: m,
            });
        }
    }
    (out, hits)
}

/// How long two axis-parallel segments run closer than 3 to each other along the same axis.
fn stacked(p: Point, q: Point, r: Point, s: Point) -> f32 {
    let horizontal = |a: Point, b: Point| (a.y - b.y).abs() < 0.5 && (a.x - b.x).abs() >= 0.5;
    let vertical = |a: Point, b: Point| (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() >= 0.5;
    let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| {
        (a0.max(a1).min(b0.max(b1)) - a0.min(a1).max(b0.min(b1))).max(0.0)
    };
    if horizontal(p, q) && horizontal(r, s) && (p.y - r.y).abs() < 3.0 {
        overlap(p.x, q.x, r.x, s.x)
    } else if vertical(p, q) && vertical(r, s) && (p.x - r.x).abs() < 3.0 {
        overlap(p.y, q.y, r.y, s.y)
    } else {
        0.0
    }
}

/// The area two rectangles share, over a label row's height.
fn area(a: Rect, b: Rect) -> f32 {
    let w = a.right().min(b.right()) - a.x.max(b.x);
    let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
    w.max(0.0) * h.max(0.0) / LABEL_HEIGHT
}

/// How long segment `a`–`b` runs inside `r`.
fn inside_length(r: Rect, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in
        [(-dx, a.x - r.x), (dx, r.right() - a.x), (-dy, a.y - r.y), (dy, r.bottom() - a.y)]
    {
        if p == 0.0 {
            if q < 0.0 {
                return 0.0;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    if t1 > t0 { (t1 - t0) * dx.hypot(dy) } else { 0.0 }
}

/// The bounds of the nodes of `diagram` (as stored), by presentation: what [`displacement`]
/// compares.
pub fn node_rects(model: &Model, diagram: Id) -> HashMap<Id, Rect> {
    model
        .view(diagram)
        .map(|v| v.presentations().iter().filter_map(|p| Some((p.id, p.bounds()?))).collect())
        .unwrap_or_default()
}

/// How far the nodes in both `before` and `after` moved (their centers): the mean and the
/// largest distance, and how many pairs of them changed their order, one left of the other
/// becoming right of it or one above the other below it (by more than [`ORDER_TOLERANCE`]
/// either time).
pub fn displacement(before: &HashMap<Id, Rect>, after: &HashMap<Id, Rect>) -> (f32, f32, usize) {
    let mut ids: Vec<Id> = before.keys().filter(|id| after.contains_key(id)).copied().collect();
    ids.sort();
    if ids.is_empty() {
        return (0.0, 0.0, 0);
    }
    let centers: Vec<(Point, Point)> =
        ids.iter().map(|id| (before[id].center(), after[id].center())).collect();
    let moves: Vec<f32> = centers.iter().map(|(b, a)| b.distance(*a)).collect();
    let mean = moves.iter().sum::<f32>() / moves.len() as f32;
    let max = moves.iter().copied().fold(0.0, f32::max);
    let order = |a: f32, b: f32| {
        if a + ORDER_TOLERANCE < b {
            -1
        } else if a > b + ORDER_TOLERANCE {
            1
        } else {
            0
        }
    };
    let flipped = |x: i32, y: i32| x != 0 && y != 0 && x != y;
    let mut changes = 0;
    for i in 0..centers.len() {
        for j in i + 1..centers.len() {
            let ((b1, a1), (b2, a2)) = (centers[i], centers[j]);
            let horizontal = flipped(order(b1.x, b2.x), order(a1.x, a2.x));
            let vertical = flipped(order(b1.y, b2.y), order(a1.y, a2.y));
            if horizontal || vertical {
                changes += 1;
            }
        }
    }
    (mean, max, changes)
}

#[cfg(test)]
mod tests {
    use umlcraft_model::{
        ClassifierProps, DiagramKind, Document, ElementData, LineShape, Model, Result, Tx,
    };

    use super::*;
    use crate::palette::{self, EdgeTool};
    use crate::scene::ApproxMeasure;

    /// A class diagram to draw on.
    struct Diagram {
        doc: Document,
        package: Id,
        diagram: Id,
    }

    impl Diagram {
        fn new() -> Self {
            let mut doc = Document::new(Model::new("m"));
            let root = doc.model().root();
            let (mut package, mut diagram) = (root, root);
            doc.edit("setup", |tx| {
                package = tx.create(root, ElementData::new("p", ElementKind::Package))?;
                let kind = ElementKind::diagram(DiagramKind::Class);
                diagram = tx.create(package, ElementData::new("d", kind))?;
                Ok(())
            })
            .unwrap();
            Self { doc, package, diagram }
        }

        fn edit<T>(&mut self, f: impl FnOnce(&mut Tx<'_>, Id, Id) -> Result<T>) -> T {
            let (package, diagram) = (self.package, self.diagram);
            let mut out = None;
            self.doc
                .edit("edit", |tx| {
                    out = Some(f(tx, package, diagram)?);
                    Ok(())
                })
                .unwrap();
            out.unwrap()
        }

        /// A class `name` shown at `x`, `y`, 100 by 60.
        fn class(&mut self, name: &str, x: f32, y: f32) -> Id {
            let name = name.to_owned();
            self.edit(|tx, package, diagram| {
                let kind = ElementKind::Class(ClassifierProps::default());
                let e = tx.create(package, ElementData::new(name, kind))?;
                tx.add_node(diagram, Some(e), Rect::new(x, y, 100.0, 60.0))
            })
        }

        /// An association from `a` to `b` through `waypoints`, drawn in `shape`.
        fn line(&mut self, a: Id, b: Id, waypoints: &[Point], shape: LineShape) -> Id {
            let waypoints = waypoints.to_vec();
            self.edit(|tx, _, diagram| {
                let edge = palette::connect(tx, diagram, EdgeTool::Association, a, b)?;
                tx.update_presentation(diagram, edge, |p| {
                    p.style.line_shape = shape;
                    p.style.auto_route = false;
                    if let Shape::Edge { waypoints: w, .. } = &mut p.shape {
                        *w = waypoints;
                    }
                })?;
                Ok(edge)
            })
        }

        fn score(&self) -> Score {
            score(self.doc.model(), self.diagram, &ApproxMeasure)
        }
    }

    #[test]
    fn a_clean_row_scores_without_penalties_but_size() {
        let mut d = Diagram::new();
        let a = d.class("A", 0.0, 0.0);
        let b = d.class("B", 200.0, 0.0);
        d.line(a, b, &[], LineShape::Line);
        let s = d.score();
        assert_eq!((s.nodes, s.lines), (2, 1));
        assert_eq!((s.node_overlaps, s.crossings, s.bends, s.lines_through_nodes), (0, 0, 0, 0));
        assert_eq!((s.orthogonal_share, s.straight_axis_share), (1.0, 1.0));
        assert_eq!(s.near_axis_share, Some(1.0));
        assert_eq!(s.length_cv, 0.0);
        assert!((s.mean_length - 100.0).abs() < 1.0, "{s:?}");
        assert!((s.width - 300.0).abs() < 2.0 && (s.height - 60.0).abs() < 2.0, "{s:?}");
        assert!((s.aspect - 5.0).abs() < 0.2, "{s:?}");
        // Only the aspect ratio beyond 2:1 and the area cost something.
        let expected = (s.aspect.ln() - 2f32.ln()) * weights::ASPECT
            + s.area_per_node / weights::AREA_UNIT * weights::AREA;
        assert!((s.total() - expected).abs() < 0.01, "{s:?}");
    }

    #[test]
    fn overlapping_nodes_count_but_contents_of_a_container_do_not() {
        let mut d = Diagram::new();
        d.class("A", 0.0, 0.0);
        d.class("B", 50.0, 30.0);
        d.class("C", 400.0, 0.0);
        assert_eq!(d.score().node_overlaps, 1);
        // A package around C holds it.
        d.edit(|tx, package, diagram| {
            let p = tx.create(package, ElementData::new("q", ElementKind::Package))?;
            tx.add_node(diagram, Some(p), Rect::new(380.0, -40.0, 200.0, 150.0))
        });
        assert_eq!(d.score().node_overlaps, 1);
    }

    #[test]
    fn crossings_bends_and_lines_through_nodes() {
        let mut d = Diagram::new();
        // A square of four classes with both diagonals: they cross once in the middle.
        let a = d.class("A", 0.0, 0.0);
        let b = d.class("B", 300.0, 0.0);
        let c = d.class("C", 0.0, 300.0);
        let e = d.class("D", 300.0, 300.0);
        d.line(a, e, &[], LineShape::Line);
        d.line(b, c, &[], LineShape::Line);
        let s = d.score();
        assert_eq!(s.crossings, 1);
        assert_eq!(s.near_axis_share, Some(0.0));
        assert_eq!(s.straight_axis_share, 0.0);
        // Two lines into the same node meet there; that is no crossing.
        d.line(a, b, &[], LineShape::Line);
        assert_eq!(d.score().crossings, 1);
        // A right-angled line from A to C around the left, with two bends.
        d.line(a, c, &[Point::new(-50.0, 30.0), Point::new(-50.0, 330.0)], LineShape::RightAngle);
        let s = d.score();
        assert_eq!((s.bends, s.max_bends), (2, 2));
        assert_eq!(s.near_axis_share, None);
        assert_eq!(s.orthogonal_share, 2.0 / 4.0);
        // A class in the middle of the square: both diagonals run through it.
        d.class("M", 150.0, 150.0);
        assert_eq!(d.score().lines_through_nodes, 2);
    }

    #[test]
    fn displacement_measures_moves_and_order_changes() {
        let id = |n: u128| Id::from_u128(n);
        let before: HashMap<Id, Rect> = [
            (id(1), Rect::new(0.0, 0.0, 10.0, 10.0)),
            (id(2), Rect::new(100.0, 0.0, 10.0, 10.0)),
            (id(3), Rect::new(0.0, 100.0, 10.0, 10.0)),
        ]
        .into();
        let mut after = before.clone();
        assert_eq!(displacement(&before, &after), (0.0, 0.0, 0));
        // 1 and 2 swap places: they changed order; 3 is still below both.
        after.insert(id(1), Rect::new(100.0, 0.0, 10.0, 10.0));
        after.insert(id(2), Rect::new(0.0, 0.0, 10.0, 10.0));
        let (mean, max, changes) = displacement(&before, &after);
        assert_eq!((max, changes), (100.0, 1));
        assert!((mean - 200.0 / 3.0).abs() < 0.01);
        // Moving within the tolerance changes no order.
        let mut nudged = before.clone();
        nudged.insert(id(3), Rect::new(0.0, 100.0, 10.0, 10.0).translate(2.0, 0.0));
        assert_eq!(displacement(&before, &nudged).2, 0);
    }
}
