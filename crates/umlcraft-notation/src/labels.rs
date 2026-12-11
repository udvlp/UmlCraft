//! Places the labels of lines that were not placed by hand. Each label starts where Astah puts
//! it ([`scene`](crate::scene)); where that covers a node, a line or another label, it moves to
//! the spot nearby that covers least: the other side of its line, further along it, or far
//! enough from it not to cross it. Labels placed by hand, such as all labels in Astah's files,
//! stay where they are and only count as obstacles.

use umlcraft_model::{Point, Rect};

use crate::draw::{end_marker_bounds, label_area, text_left};
use crate::route;
use crate::scene::{
    EdgeLabel, EdgeShape, FONT_SIZE, LABEL_HEIGHT, NodeShape, Outline, TextMeasure, label_width,
    name_arrow,
};

/// Which label of a line a free label is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelKind {
    /// The name, stereotypes, a flow's guard or a transition's `trigger [guard] / effect`.
    Name,
    /// «include», «extend», «bind» or a requirement relation's stereotype.
    Keyword,
    Role {
        source: bool,
    },
    Multiplicity {
        source: bool,
    },
}

/// A label of a line that was not placed by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreeLabel {
    pub kind: LabelKind,
    /// Where it is in [`EdgeShape::labels`]; the `lines - 1` labels after it move along with
    /// it (a transition's guard on the line below its trigger).
    pub index: usize,
    pub lines: usize,
    /// Whether it moved away from where Astah puts it.
    pub moved: bool,
}

/// Room between a label and the line it moves away from.
pub(crate) const GAP: f32 = 4.0;
/// Room a label keeps from nodes where it can.
const NODE_ROOM: f32 = 3.0;
/// Half the size of the square around each tip of a rhombus that labels keep out of.
const TIP: f32 = 4.0;
/// How far from its line a name may go, closest first: further off where nodes crowd it.
const OFF: [f32; 3] = [GAP, 20.0, 36.0];
/// Where along its line a name may go, as a share of the line's length, the middle first.
const ALONG: [f32; 7] = [0.5, 0.38, 0.62, 0.26, 0.74, 0.14, 0.86];
/// How much further from its end than Astah a role or multiplicity may go: up to where lines
/// that meet a node close together have run apart.
const FURTHER: [f32; 6] = [0.0, 14.0, 28.0, 44.0, 64.0, 88.0];
/// How much further from its line a role or multiplicity may go, after the spots beside it:
/// beside a short line between crowded nodes, the spots along it lie on the nodes.
const WIDER: [f32; 3] = [0.0, 16.0, 32.0];
/// What covering costs, per pixel of line crossed or per row-high pixel of area covered.
const LINE_COST: f32 = 1.0;
const NODE_COST: f32 = 1.5;
const LABEL_COST: f32 = 2.0;
/// How far around a role or multiplicity the labelled lines that meet the node at its end and
/// fixed labels crowd it, and what that costs at most and as a share of covering them: it
/// takes the free spot, on the side of its line away from the lines of its neighbours, so
/// that the labels of lines that meet a node side by side do not run into one another.
const CLEAR: f32 = 6.0;
const CROWD_SHARE: f32 = 0.5;
const CROWD_MAX: f32 = 10.0;
/// The edge of the borders of nodes with others inside, among [`Obstacles`]' segments.
const NO_EDGE: usize = usize::MAX;
/// What moving costs: per spot further down the list, and per pixel away from Astah's spot.
const RANK_COST: f32 = 0.6;
const DISTANCE_COST: f32 = 0.03;
/// What a label pays for standing between its line and another line between the same two
/// nodes, where it would read as that line's.
const BETWEEN_COST: f32 = 30.0;
/// How close to the end of a line another line from elsewhere meets the same side of the node
/// for the room between them to count as between, for a role or multiplicity.
const NEAR_END: f32 = 50.0;
/// What a label pays for standing on the far side of another line from its own, where it would
/// read as that line's.
const ACROSS_OTHER_COST: f32 = 30.0;
/// What a name pays for standing closer to another line than to its own, where it would read
/// as that line's.
const NEARER_OTHER_COST: f32 = 30.0;

/// Moves the free labels of `edges` to where they cover least of `nodes`, the lines and the
/// other labels.
pub fn place(nodes: &[NodeShape], edges: &mut [EdgeShape], measure: &dyn TextMeasure) {
    if edges.iter().all(|e| e.free_labels.is_empty()) {
        return;
    }
    let lines = Lines::new(edges);
    let mut blocks = Vec::new();
    for (e, edge) in edges.iter().enumerate() {
        for (f, free) in edge.free_labels.iter().enumerate() {
            let mut block = Block::new(edge, e, f, free, measure);
            block.keep_outside(edge, free, edges);
            if free.kind == LabelKind::Name {
                block.keep_near_own(e, edges, &lines);
            }
            block.keep_this_side(e, edges, &lines);
            blocks.push(block);
        }
    }
    if blocks.is_empty() {
        return;
    }
    let obstacles = Obstacles::new(nodes, edges, measure);
    let index = obstacles.index();
    let hulls: Vec<Rect> = blocks.iter().map(Block::hull).collect();
    let nearby: Vec<Obstacles> = hulls.iter().map(|&h| obstacles.near(&index, h)).collect();
    // The first round places each label among those placed before it, the second among all.
    for round in 0..2 {
        for k in 0..blocks.len() {
            let hull = hulls[k];
            let others: Vec<Rect> = blocks
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != k && (round > 0 || j < k))
                .map(|(_, b)| b.rect(b.chosen))
                .filter(|r| r.intersects(&hull))
                .collect();
            let block = &blocks[k];
            let end = matches!(block.kind, LabelKind::Role { .. } | LabelKind::Multiplicity { .. });
            // The node the label's end is at: only labelled lines that meet it crowd the
            // label, since it is their labels it could run into. A line that merely passes (a
            // constraint's between two associations) or one without labels (an attribute's in
            // an ER diagram) would send it along its line toward the other end.
            let node = match block.kind {
                LabelKind::Role { source } | LabelKind::Multiplicity { source } => {
                    Some(edges[block.edge].ends[usize::from(!source)])
                }
                LabelKind::Name | LabelKind::Keyword => None,
            };
            let neighbour = |e: usize| {
                e == NO_EDGE
                    || node.is_some_and(|node| {
                        edges[e].ends.contains(&node) && !edges[e].labels.is_empty()
                    })
            };
            let crowd = |i: usize| {
                let crowd = nearby[k].crowd(block.rect(i), block.edge, &neighbour);
                (crowd * CROWD_SHARE).min(CROWD_MAX)
            };
            // A spot that covers something is crowded like any other: Astah's spot often
            // covers a little (the room around an arrowhead), and a charge for that alone
            // would send the label far along its line.
            let score = |i: usize| {
                let r = block.rect(i);
                let moved = block.spots[i].distance(block.spots[0]);
                let crowd = if end { crowd(i) } else { 0.0 };
                nearby[k].cost(r)
                    + overlaps(spaced(r), &others) * LABEL_COST
                    + crowd
                    + i as f32 * RANK_COST
                    + moved * DISTANCE_COST
                    + block.penalty.get(i).copied().unwrap_or(0.0)
            };
            let best = (0..block.spots.len())
                .map(|i| (i, score(i)))
                .fold((0, f32::INFINITY), |best, (i, s)| if s < best.1 { (i, s) } else { best });
            blocks[k].chosen = best.0;
        }
    }
    for block in blocks.iter().filter(|b| b.chosen != 0) {
        let edge = &mut edges[block.edge];
        let free = &mut edge.free_labels[block.free];
        free.moved = true;
        let (from, to) = (block.spots[0], block.spots[block.chosen]);
        let (index, lines, kind) = (free.index, free.lines, free.kind);
        for label in &mut edge.labels[index..index + lines] {
            label.anchor = label.anchor.offset(to.x - from.x, to.y - from.y);
        }
        if kind == LabelKind::Name && edge.name_arrow.is_some() {
            let width = label_width(&edge.labels[index].text, measure);
            let segment = route::middle_segment(&edge.points, edge.shape.is_curve());
            edge.name_arrow = Some(name_arrow(edge.labels[index].anchor, width, segment));
        }
    }
}

/// A free label with the lines that move along, and the spots it may go to.
struct Block {
    edge: usize,
    /// Which of the edge's free labels, and which label of the line it is.
    free: usize,
    kind: LabelKind,
    width: f32,
    height: f32,
    /// Where the lines' bounding box starts relative to the first line's top left corner:
    /// constraints below a name are centered on their own.
    offset: Point,
    /// Top left corners to choose from; the first is where Astah puts the label.
    spots: Vec<Point>,
    /// What each spot costs besides what it covers; none if empty.
    penalty: Vec<f32>,
    chosen: usize,
}

impl Block {
    fn new(
        edge: &EdgeShape,
        index: usize,
        free_index: usize,
        free: &FreeLabel,
        measure: &dyn TextMeasure,
    ) -> Self {
        let lines = &edge.labels[free.index..free.index + free.lines];
        let first = lines[0].anchor;
        let bounds = lines
            .iter()
            .map(|l| Rect::new(l.anchor.x, l.anchor.y, label_width(&l.text, measure), LABEL_HEIGHT))
            .reduce(|a, b| a.union(&b))
            .unwrap_or_default();
        let (width, height) = (bounds.width, bounds.height);
        let offset = Point::new(bounds.x - first.x, bounds.y - first.y);
        let size = (width, height);
        let mut spots = vec![lines[0].anchor];
        match free.kind {
            LabelKind::Name | LabelKind::Keyword => {
                let path = edge.path();
                let total: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
                for off in OFF {
                    for share in ALONG {
                        let Some((p, dir)) = at_length(&path, share * total) else { continue };
                        let up = up_or_right(dir);
                        for side in [1.0, -1.0] {
                            spots.push(beside(p, (up.0 * side, up.1 * side), off, size));
                        }
                    }
                }
            }
            LabelKind::Role { source } | LabelKind::Multiplicity { source } => {
                let role = matches!(free.kind, LabelKind::Role { .. });
                // A mirrored loop keeps its labels beside it, on the other sides.
                let flip = crate::scene::mirrored_loop(&edge.points, edge.ends);
                // On a loop, the inside first after Astah's spot.
                let [a, b] = edge.ends;
                let inside = (a == b && edge.points.len() > 2).then(|| {
                    let n = edge.points.len() as f32;
                    let x = edge.points.iter().map(|p| p.x).sum::<f32>() / n;
                    let y = edge.points.iter().map(|p| p.y).sum::<f32>() / n;
                    Point::new(x, y)
                });
                spots.extend(end_spots(&edge.points, source, role, flip, inside, size));
            }
        }
        Self {
            edge: index,
            free: free_index,
            kind: free.kind,
            width,
            height,
            offset,
            spots,
            penalty: Vec::new(),
            chosen: 0,
        }
    }

    /// For a label of a line beside another line between the same two nodes: makes the spots
    /// between the two cost more, so that the label goes to the outer side, where it reads as
    /// its own line's. A role or multiplicity looks at its end segment, a name or keyword at the
    /// middle segment. At an end, a labelled line from elsewhere that meets the same side of the
    /// node close by and from about the same direction counts as well.
    fn keep_outside(&mut self, edge: &EdgeShape, free: &FreeLabel, edges: &[EdgeShape]) {
        let ends = |e: &EdgeShape| {
            let [a, b] = e.ends;
            if a == b { None } else { Some([a, b]) }
        };
        let Some([a, b]) = ends(edge) else { return };
        let n = edge.points.len();
        if n < 2 {
            return;
        }
        let middle_segment = |e: &EdgeShape| route::middle_segment(&e.points, e.shape.is_curve());
        // The segment the label belongs to and, for a role or multiplicity, the node its end
        // is at.
        let (tip, next, end) = match free.kind {
            LabelKind::Role { source } | LabelKind::Multiplicity { source } if source => {
                (edge.points[0], edge.points[1], Some(a))
            }
            LabelKind::Role { .. } | LabelKind::Multiplicity { .. } => {
                (edge.points[n - 1], edge.points[n - 2], Some(b))
            }
            LabelKind::Name | LabelKind::Keyword => {
                let (p, q) = middle_segment(edge);
                (p, q, None)
            }
        };
        let len = tip.distance(next);
        if len < 1e-3 {
            return;
        }
        // Across the end segment.
        let normal = ((next.y - tip.y) / len, -(next.x - tip.x) / len);
        let side = |p: Point| (p.x - tip.x) * normal.0 + (p.y - tip.y) * normal.1;
        let middle = |e: &EdgeShape| {
            let k = e.points.len();
            let (p, q) = (e.points[0], e.points[k - 1]);
            Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0)
        };
        // Which side of the segment another line lies on. At an end: where it meets the node
        // this end is at, as drawn (a shared generalization runs over its common line), or its
        // middle where both meet the node at one point. For a name: its middle segment.
        let at_node = |e: &EdgeShape| match end {
            Some(node) => {
                let k = e.points.len();
                let p = if e.ends[0] == node { e.points[0] } else { e.points[k - 1] };
                if side(p).abs() > 0.5 { side(p) } else { side(middle(e)) }
            }
            None => {
                let (p, q) = middle_segment(e);
                side(Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0))
            }
        };
        // At an end, only lines that reach the node about as this one does: a line that meets
        // it from another side (a loop over the top) leaves the room beside this line its own.
        // How much another line runs this one's way where it meets the node: 1 alongside it.
        let alongside = |e: &EdgeShape| match end {
            Some(node) => {
                let k = e.points.len();
                let (p, q) = if e.ends[0] == node {
                    (e.points[0], e.points[1])
                } else {
                    (e.points[k - 1], e.points[k - 2])
                };
                let d = q.distance(p);
                if d > 1e-3 {
                    ((q.x - p.x) * (next.x - tip.x) + (q.y - p.y) * (next.y - tip.y)) / (d * len)
                } else {
                    0.0
                }
            }
            None => 1.0,
        };
        let beside = |e: &EdgeShape| alongside(e) > 0.3;
        // A line without labels (an attribute's) leaves no doubt whose a label is, nor does a
        // line at another side of the node.
        let near = |e: &EdgeShape| match end {
            Some(node) if e.ends.contains(&node) && !e.labels.is_empty() => {
                let k = e.points.len();
                let p = if e.ends[0] == node { e.points[0] } else { e.points[k - 1] };
                p.distance(tip) <= NEAR_END && nearest_side(node, p) == nearest_side(node, tip)
            }
            _ => false,
        };
        let same_pair =
            |e: &EdgeShape| ends(e).is_some_and(|[c, d]| (c == a && d == b) || (c == b && d == a));
        let beside_this: Vec<&EdgeShape> = edges
            .iter()
            .filter(|e| !std::ptr::eq(*e, edge) && e.points.len() >= 2)
            .filter(|e| same_pair(e) || near(e))
            .filter(|e| beside(e))
            .filter(|e| at_node(e).abs() > 0.5)
            .collect();
        // A line from elsewhere that runs off at an angle soon leaves room enough between the
        // two: only one that runs about alongside sends the label to the outer side.
        if !beside_this.iter().any(|e| same_pair(e) || alongside(e) > 0.7) {
            return;
        }
        let others: Vec<f32> = beside_this.into_iter().map(at_node).collect();
        // Only a line with others on one side has an outer side.
        let Some(&first) = others.first() else { return };
        if others.iter().any(|d| d.signum() != first.signum()) {
            return;
        }
        let (w, h) = (self.width, self.height);
        self.penalty = (0..self.spots.len())
            .map(|i| {
                let r = self.rect(i);
                let center = Point::new(r.x + w / 2.0, r.y + h / 2.0);
                if side(center).signum() == first.signum() { BETWEEN_COST } else { 0.0 }
            })
            .collect();
    }

    /// For a name: makes the spots closer to another line than to its own line (edge `own`)
    /// cost more, so that the name reads as its own line's. Only the stretches of other lines
    /// within the distance to its own line can be closer.
    fn keep_near_own(&mut self, own: usize, edges: &[EdgeShape], lines: &Lines) {
        let path = edges[own].path();
        if path.len() < 2 || !lines.others_than(own) {
            return;
        }
        self.penalty.resize(self.spots.len(), 0.0);
        for i in 0..self.spots.len() {
            let r = self.rect(i);
            let mine = path
                .windows(2)
                .map(|w| rect_segment_distance(r, w[0], w[1]))
                .fold(f32::INFINITY, f32::min);
            let nearer = lines.any_near(r.inflate(mine.max(0.0)), |(a, b, e)| {
                e != own && rect_segment_distance(r, a, b) < mine - 0.5
            });
            if nearer {
                self.penalty[i] += NEARER_OTHER_COST;
            }
        }
    }

    /// Makes the spots from which the way to their own line (edge `own`) crosses another line
    /// cost more: a multiplicity beyond the neighbouring line reads as that line's. The way from
    /// any corner counts, so that a label another line runs through pays as well.
    fn keep_this_side(&mut self, own: usize, edges: &[EdgeShape], lines: &Lines) {
        let path = edges[own].path();
        if path.len() < 2 || !lines.others_than(own) {
            return;
        }
        self.penalty.resize(self.spots.len(), 0.0);
        for i in 0..self.spots.len() {
            let r = self.rect(i);
            let corners = [
                r.origin(),
                Point::new(r.right(), r.y),
                Point::new(r.x, r.bottom()),
                Point::new(r.right(), r.bottom()),
            ];
            let across = corners.into_iter().any(|corner| {
                let near = path
                    .windows(2)
                    .map(|w| closest_on_segment(corner, w[0], w[1]))
                    .min_by(|a, b| corner.distance(*a).total_cmp(&corner.distance(*b)));
                near.is_some_and(|near| {
                    lines.any_near(Rect::from_corners(corner, near), |(a, b, e)| {
                        e != own && segments_cross(corner, near, a, b)
                    })
                })
            });
            if across {
                self.penalty[i] += ACROSS_OTHER_COST;
            }
        }
    }

    fn rect(&self, spot: usize) -> Rect {
        let p = self.spots[spot];
        Rect::new(p.x + self.offset.x, p.y + self.offset.y, self.width, self.height)
    }

    /// What the label covers or crowds wherever it goes.
    fn hull(&self) -> Rect {
        (1..self.spots.len()).fold(self.rect(0), |r, i| r.union(&self.rect(i))).inflate(CLEAR)
    }
}

/// Spots for a role (`role`) or multiplicity at the source or target end of `points`, on the
/// side Astah puts it first, then on the other: as far along the line as Astah or further, but
/// not past its other end, and as far across as Astah or far enough not to cross the line. Past
/// the end segment the spots follow the line around its bend, beside the segment they reach,
/// and also lie on the end segment's extension, which is clear where the line turns back (a
/// loop). With `inside`, the side of the end segment facing that point comes first: the inside
/// of a loop, where a short text reads as its own.
fn end_spots(
    points: &[Point],
    source: bool,
    role: bool,
    flip: bool,
    inside: Option<Point>,
    (w, h): (f32, f32),
) -> Vec<Point> {
    let n = points.len();
    let (tip, next) = if source { (points[0], points[1]) } else { (points[n - 1], points[n - 2]) };
    let len = tip.distance(next);
    if len < 1e-3 {
        return Vec::new();
    }
    // The line from this end on.
    let path: Vec<Point> =
        if source { points.to_vec() } else { points.iter().rev().copied().collect() };
    let u = ((next.x - tip.x) / len, (next.y - tip.y) / len);
    let (base, first_side) = if role { (27.0, 1.0) } else { (18.0, -1.0) };
    let first_side = if flip { -first_side } else { first_side };
    // Left of the end segment as the line runs, from source to target (as `left` below).
    let first_side = match inside {
        Some(p) => {
            let run = if source { u } else { (-u.0, -u.1) };
            let toward = run.1 * (p.x - tip.x) - run.0 * (p.y - tip.y);
            if toward.abs() > 0.5 { toward.signum() } else { first_side }
        }
        None => first_side,
    };
    let (half_w, half_h) = (w / 2.0, h / 2.0);
    let half_along = half_w * u.0.abs() + half_h * u.1.abs();
    // Far enough from the end not to reach back over its node.
    let clear = half_along + GAP;
    // Where the line bends before the label fits beside its end segment as far along as Astah
    // puts it, right at the end comes first: beside the segment that meets the node, not past
    // the bend.
    let short = n > 2 && base + half_along + 2.0 * GAP > len;
    let nearer = short.then_some(clear + GAP - base);
    // A label further along than the line is long stands beside the node at its other end or
    // beyond it, where it reads as another line's: some of it stays beside the line. Spots
    // further on stop there rather than drop out, so the others keep their rank.
    let total: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let reach = (total + half_along).max(base.max(clear));
    let mut spots = Vec::new();
    for wider in WIDER {
        for side in [first_side, -first_side] {
            for extra in nearer.into_iter().chain(FURTHER) {
                let along = (base + extra).max(clear).min(reach);
                let (p, d, first) = along_from_end(&path, along);
                let extended = Point::new(tip.x + u.0 * along, tip.y + u.1 * along);
                let beyond = (!first).then_some((extended, u, true));
                for (p, d, first) in std::iter::once((p, d, first)).chain(beyond) {
                    // To the left of the direction the line runs in, from source to target.
                    let run = if source { d } else { (-d.0, -d.1) };
                    let left = (run.1, -run.0);
                    let mut across = half_w * left.0.abs() + half_h * left.1.abs() + GAP;
                    if first {
                        across = across.max(18.0);
                    }
                    let across = across + wider;
                    let center =
                        Point::new(p.x + side * across * left.0, p.y + side * across * left.1);
                    spots.push(center.offset(-half_w, -half_h));
                }
            }
        }
    }
    spots
}

/// Which side of `r` the point `p` on its border lies on: left, right, top or bottom, as 0 to 3.
pub(crate) fn nearest_side(r: Rect, p: Point) -> usize {
    let off =
        [(p.x - r.x).abs(), (p.x - r.right()).abs(), (p.y - r.y).abs(), (p.y - r.bottom()).abs()];
    (0..4).min_by(|&a, &b| off[a].total_cmp(&off[b])).unwrap_or(0)
}

/// The point `length` along `path` from its start, the direction of the segment it lies on and
/// whether that is the first; past the end, on the last segment's extension.
fn along_from_end(path: &[Point], length: f32) -> (Point, (f32, f32), bool) {
    let mut rest = length;
    let mut first = true;
    for (k, w) in path.windows(2).enumerate() {
        let d = w[0].distance(w[1]);
        if d < 1e-3 {
            continue;
        }
        let dir = ((w[1].x - w[0].x) / d, (w[1].y - w[0].y) / d);
        if rest <= d || k + 2 == path.len() {
            return (Point::new(w[0].x + dir.0 * rest, w[0].y + dir.1 * rest), dir, first);
        }
        rest -= d;
        first = false;
    }
    (path[0], (1.0, 0.0), true)
}

/// How far the segment `a`–`b` passes from `r`: none where it touches it.
fn rect_segment_distance(r: Rect, a: Point, b: Point) -> f32 {
    let point_rect = |p: Point| {
        let dx = (r.x - p.x).max(p.x - r.right()).max(0.0);
        let dy = (r.y - p.y).max(p.y - r.bottom()).max(0.0);
        (dx * dx + dy * dy).sqrt()
    };
    let point_segment = |p: Point| p.distance(closest_on_segment(p, a, b));
    if inside_length(r, a, b) > 0.0 {
        return 0.0;
    }
    let corners = [
        Point::new(r.x, r.y),
        Point::new(r.right(), r.y),
        Point::new(r.x, r.bottom()),
        Point::new(r.right(), r.bottom()),
    ];
    corners
        .into_iter()
        .map(point_segment)
        .chain([point_rect(a), point_rect(b)])
        .fold(f32::INFINITY, f32::min)
}

/// The point `length` along `path` and the direction of the segment it lies on.
fn at_length(path: &[Point], length: f32) -> Option<(Point, (f32, f32))> {
    let mut rest = length;
    let mut last = None;
    for w in path.windows(2) {
        let d = w[0].distance(w[1]);
        if d < 1e-3 {
            continue;
        }
        let dir = ((w[1].x - w[0].x) / d, (w[1].y - w[0].y) / d);
        if rest <= d {
            return Some((Point::new(w[0].x + dir.0 * rest, w[0].y + dir.1 * rest), dir));
        }
        rest -= d;
        last = Some((w[1], dir));
    }
    last
}

/// The normal of direction `dir` that points up or to the right.
pub(crate) fn up_or_right((dx, dy): (f32, f32)) -> (f32, f32) {
    let (nx, ny) = (dy, -dx);
    if nx - ny > 0.0 || (nx - ny == 0.0 && ny < 0.0) { (nx, ny) } else { (-nx, -ny) }
}

/// The top left corner of a box of `size` beside `p`, `gap` away from it toward `normal`.
pub(crate) fn beside(p: Point, (nx, ny): (f32, f32), gap: f32, (w, h): (f32, f32)) -> Point {
    let (half_w, half_h) = (w / 2.0, h / 2.0);
    let distance = gap + half_w * nx.abs() + half_h * ny.abs();
    Point::new(p.x + nx * distance - half_w, p.y + ny * distance - half_h)
}

/// What labels may not cover.
#[derive(Default)]
struct Obstacles {
    /// Nodes (whose area counts).
    boxes: Vec<Rect>,
    /// Lines and the borders of nodes with others inside (whose length inside counts), each
    /// with the edge it belongs to ([`NO_EDGE`] for a border).
    segments: Vec<(Point, Point, usize)>,
    /// Labels placed by hand and labels of sequence diagrams.
    labels: Vec<Rect>,
}

impl Obstacles {
    fn new(nodes: &[NodeShape], edges: &[EdgeShape], measure: &dyn TextMeasure) -> Self {
        let mut obstacles = Self::default();
        for node in nodes {
            let r = node.rect;
            let container = nodes.iter().any(|o| o.rect != r && r.contains_rect(&o.rect));
            if container {
                // A label may lie inside a package, a composite state or a lane, but not across
                // its border or on its name.
                let corners = [
                    Point::new(r.x, r.y),
                    Point::new(r.right(), r.y),
                    Point::new(r.right(), r.bottom()),
                    Point::new(r.x, r.bottom()),
                ];
                obstacles
                    .segments
                    .extend((0..4).map(|i| (corners[i], corners[(i + 1) % 4], NO_EDGE)));
                obstacles.boxes.extend(node.rows.iter().map(|row| row.rect));
            } else {
                match node.figure.outline() {
                    // A rhombus or an ellipse covers less than its box: a label may stand at
                    // its tip, beside a short line ending there.
                    outline @ (Outline::Diamond | Outline::Ellipse) => {
                        obstacles.boxes.extend(strips(r, outline));
                        obstacles.boxes.extend(node.outside());
                        // Nor on a tip, where a text reads as running into it.
                        if outline == Outline::Diamond {
                            let c = r.center();
                            let tips =
                                [(c.x, r.y), (r.right(), c.y), (c.x, r.bottom()), (r.x, c.y)];
                            obstacles.boxes.extend(
                                tips.into_iter().map(|(x, y)| {
                                    Rect::new(x - TIP, y - TIP, 2.0 * TIP, 2.0 * TIP)
                                }),
                            );
                        }
                    }
                    _ => obstacles.boxes.push(node.extent()),
                }
            }
        }
        for (e, edge) in edges.iter().enumerate() {
            let path = edge.path();
            obstacles.segments.extend(path.windows(2).map(|w| (w[0], w[1], e)));
            obstacles.boxes.extend(edge.qualifiers.iter().map(|(rect, _)| *rect));
            // Arrowheads, diamonds and crosses, with room so that a label does not touch them.
            obstacles.boxes.extend(end_marker_bounds(edge).into_iter().map(|r| r.inflate(2.0)));
            let free = |i: usize| {
                edge.free_labels.iter().any(|f| (f.index..f.index + f.lines).contains(&i))
            };
            obstacles.labels.extend(
                edge.labels
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| !free(i))
                    .map(|(_, label)| label_rect(label, measure)),
            );
        }
        obstacles
    }

    /// Buckets of the boxes, segments and labels, for [`Obstacles::near`].
    fn index(&self) -> [Buckets; 3] {
        let segments: Vec<Rect> =
            self.segments.iter().map(|&(a, b, _)| Rect::from_corners(a, b)).collect();
        [Buckets::new(&self.boxes), Buckets::new(&segments), Buckets::new(&self.labels)]
    }

    /// The obstacles that reach into `area`, in their order here; `index` is from
    /// [`Obstacles::index`].
    fn near(&self, index: &[Buckets; 3], area: Rect) -> Self {
        let [boxes, segments, labels] = index;
        Self {
            boxes: boxes
                .query(area)
                .map(|i| self.boxes[i])
                .filter(|b| b.intersects(&area))
                .collect(),
            segments: segments
                .query(area)
                .map(|i| self.segments[i])
                .filter(|(a, b, _)| Rect::from_corners(*a, *b).intersects(&area))
                .collect(),
            labels: labels
                .query(area)
                .map(|i| self.labels[i])
                .filter(|l| l.intersects(&area))
                .collect(),
        }
    }

    /// What a label at `r` covers, weighed.
    fn cost(&self, r: Rect) -> f32 {
        let labels = overlaps(spaced(r), &self.labels);
        // A label keeps a little room from the nodes, so that it does not touch their outline.
        let boxes = overlaps(r.inflate(NODE_ROOM), &self.boxes);
        let r = r.inflate(1.0);
        let lines: f32 = self.segments.iter().map(|&(a, b, _)| inside_length(r, a, b)).sum();
        boxes * NODE_COST + labels * LABEL_COST + lines * LINE_COST
    }

    /// How much the lines of edges other than `own` that are a `neighbour` and the fixed
    /// labels crowd a label at `r` without covering it: what of them lies within [`CLEAR`]
    /// around it, weighed as [`Obstacles::cost`] weighs covering.
    fn crowd(&self, r: Rect, own: usize, neighbour: &dyn Fn(usize) -> bool) -> f32 {
        let (near, on) = (r.inflate(CLEAR), r.inflate(1.0));
        let lines: f32 = self
            .segments
            .iter()
            .filter(|s| s.2 != own && neighbour(s.2))
            .map(|&(a, b, _)| inside_length(near, a, b) - inside_length(on, a, b))
            .sum();
        let labels = overlaps(near, &self.labels) - overlaps(spaced(r), &self.labels);
        lines.max(0.0) * LINE_COST + labels.max(0.0) * LABEL_COST
    }
}

/// The smallest cell of [`Buckets`], and how many cells run either way at most: a long line
/// then lies in few cells.
const BUCKET_SIZE: f32 = 64.0;
const MAX_BUCKETS: f32 = 128.0;

/// Rectangles sorted into the cells of a coarse grid, to find those that may reach into an
/// area without looking at all of them.
struct Buckets {
    origin: Point,
    cell: f32,
    columns: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
}

impl Buckets {
    fn new(rects: &[Rect]) -> Self {
        let bounds = rects.iter().copied().reduce(|a, b| a.union(&b)).unwrap_or_default();
        let cell = (bounds.width.max(bounds.height) / MAX_BUCKETS).max(BUCKET_SIZE);
        let count = |size: f32| (size / cell).clamp(0.0, MAX_BUCKETS) as usize + 1;
        let (columns, rows) = (count(bounds.width), count(bounds.height));
        let mut buckets = Self {
            origin: bounds.origin(),
            cell,
            columns,
            rows,
            cells: vec![Vec::new(); columns * rows],
        };
        for (i, r) in rects.iter().enumerate() {
            let ([x0, x1], [y0, y1]) = buckets.span(r);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    buckets.cells[y * columns + x].push(i as u32);
                }
            }
        }
        buckets
    }

    /// The first and last column and row that `r` reaches into; what lies outside the grid
    /// counts as in its border cells.
    fn span(&self, r: &Rect) -> ([usize; 2], [usize; 2]) {
        let at = |v: f32, start: f32, count: usize| {
            (((v - start) / self.cell).floor().max(0.0) as usize).min(count - 1)
        };
        let (x, y) = (self.origin.x, self.origin.y);
        (
            [at(r.x, x, self.columns), at(r.right(), x, self.columns)],
            [at(r.y, y, self.rows), at(r.bottom(), y, self.rows)],
        )
    }

    /// Whether `f` holds for one of the rectangles in the cells that `area` reaches into: all
    /// that intersect it and some more, some of them more than once.
    fn any(&self, area: Rect, mut f: impl FnMut(usize) -> bool) -> bool {
        let ([x0, x1], [y0, y1]) = self.span(&area);
        (y0..=y1).any(|y| {
            (x0..=x1).any(|x| self.cells[y * self.columns + x].iter().any(|&i| f(i as usize)))
        })
    }

    /// The rectangles in the cells that `area` reaches into, ascending and each once.
    fn query(&self, area: Rect) -> std::vec::IntoIter<usize> {
        let mut found = Vec::new();
        self.any(area, |i| {
            found.push(i);
            false
        });
        found.sort_unstable();
        found.dedup();
        found.into_iter()
    }
}

/// The stretches of all lines with the line each belongs to, in [`Buckets`].
struct Lines {
    segments: Vec<(Point, Point, usize)>,
    /// How many stretches each line has.
    counts: Vec<usize>,
    buckets: Buckets,
}

impl Lines {
    fn new(edges: &[EdgeShape]) -> Self {
        let mut segments = Vec::new();
        let mut counts = Vec::with_capacity(edges.len());
        for (e, edge) in edges.iter().enumerate() {
            let path = edge.path();
            counts.push(path.len().saturating_sub(1));
            segments.extend(path.windows(2).map(|w| (w[0], w[1], e)));
        }
        let rects: Vec<Rect> = segments.iter().map(|&(a, b, _)| Rect::from_corners(a, b)).collect();
        Self { segments, counts, buckets: Buckets::new(&rects) }
    }

    /// Whether lines other than `own` have stretches.
    fn others_than(&self, own: usize) -> bool {
        self.segments.len() > self.counts[own]
    }

    /// Whether `f` holds for a stretch (from, to, line) that may reach into `area`: every
    /// stretch whose bounding box intersects it comes.
    fn any_near(&self, area: Rect, mut f: impl FnMut((Point, Point, usize)) -> bool) -> bool {
        self.buckets.any(area, |i| f(self.segments[i]))
    }
}

/// The point of the segment `a`–`b` closest to `p`.
fn closest_on_segment(p: Point, a: Point, b: Point) -> Point {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Point::new(a.x + t * dx, a.y + t * dy)
}

/// Whether the segments `p`–`q` and `a`–`b` cross, each strictly between its ends.
pub(crate) fn segments_cross(p: Point, q: Point, a: Point, b: Point) -> bool {
    let cross =
        |o: Point, u: Point, v: Point| (u.x - o.x) * (v.y - o.y) - (u.y - o.y) * (v.x - o.x);
    let (d1, d2) = (cross(a, b, p), cross(a, b, q));
    let (d3, d4) = (cross(p, q, a), cross(p, q, b));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// A rhombus or ellipse filling `r` as horizontal strips, each as wide as the shape is at its
/// widest within it.
fn strips(r: Rect, outline: Outline) -> Vec<Rect> {
    const STRIPS: usize = 8;
    let (c, half_h) = (r.center(), r.height / 2.0);
    let h = r.height / STRIPS as f32;
    (0..STRIPS)
        .map(|k| {
            let (top, bottom) = (r.y + k as f32 * h, r.y + (k + 1) as f32 * h);
            // How far from the middle the strip comes closest to it, as a share of half the
            // height.
            let near = if top <= c.y && c.y <= bottom {
                0.0
            } else {
                (top - c.y).abs().min((bottom - c.y).abs()) / half_h.max(1e-3)
            };
            let share = match outline {
                Outline::Ellipse => (1.0 - near * near).max(0.0).sqrt(),
                _ => (1.0 - near).max(0.0),
            };
            let half_w = r.width / 2.0 * share;
            Rect::new(c.x - half_w, top, 2.0 * half_w, h)
        })
        .collect()
}

/// The room a label keeps from other labels: [`GAP`] to either side, so that two texts on one
/// row do not run into one (`- gatter- eingaenge`), and 1 above and below.
fn spaced(r: Rect) -> Rect {
    Rect::new(r.x - GAP, r.y - 1.0, r.width + 2.0 * GAP, r.height + 2.0)
}

/// Where a label is drawn.
pub fn label_rect(label: &EdgeLabel, measure: &dyn TextMeasure) -> Rect {
    let width = measure.width(&label.text, FONT_SIZE, false);
    let left = text_left(label_area(label), width, label.align);
    Rect::new(left, label.anchor.y, width, LABEL_HEIGHT)
}

/// How much of `rects` `r` covers, in pixels of a row's height.
fn overlaps(r: Rect, rects: &[Rect]) -> f32 {
    let area: f32 = rects.iter().map(|&o| overlap_area(r, o)).sum();
    area / LABEL_HEIGHT
}

/// The area `a` and `b` have in common.
pub(crate) fn overlap_area(a: Rect, b: Rect) -> f32 {
    let w = a.right().min(b.right()) - a.x.max(b.x);
    let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
    w.max(0.0) * h.max(0.0)
}

/// How long the part of the segment `a`–`b` inside `r` is.
pub(crate) fn inside_length(r: Rect, a: Point, b: Point) -> f32 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_count_with_their_length_inside() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let across = inside_length(r, Point::new(-5.0, 5.0), Point::new(15.0, 5.0));
        let outside = inside_length(r, Point::new(-5.0, 20.0), Point::new(15.0, 20.0));
        let diagonal = inside_length(r, Point::new(-10.0, -10.0), Point::new(20.0, 20.0));
        assert_eq!((across, outside), (10.0, 0.0));
        assert!((diagonal - 200f32.sqrt()).abs() < 1e-3);
    }

    #[test]
    fn end_spots_follow_the_line_around_its_bend() {
        // Down 20 from the source, then right: a role 27 along lies beside the second segment,
        // above it (to the left of the way the line runs), not on it; others lie further down
        // the first segment's extension, below the bend.
        let points = [Point::new(0.0, 0.0), Point::new(0.0, 20.0), Point::new(200.0, 20.0)];
        let (p, d, first) = along_from_end(&points, 27.0);
        assert_eq!((p, d, first), (Point::new(7.0, 20.0), (1.0, 0.0), false));
        let (w, h) = (40.0, 15.0);
        let (mut above, mut below) = (0, 0);
        for spot in end_spots(&points, true, true, false, None, (w, h)) {
            let r = Rect::new(spot.x, spot.y, w, h);
            let crossed: f32 = points.windows(2).map(|s| inside_length(r, s[0], s[1])).sum();
            if spot.x > 0.0 && r.bottom() <= 20.0 {
                assert_eq!(crossed, 0.0, "{spot:?}");
                above += 1;
            }
            below += usize::from(spot.x > 0.0 && r.y > 20.0 && crossed == 0.0);
        }
        assert!(above > 0 && below > 0, "{above} {below}");
    }

    #[test]
    fn buckets_find_every_rectangle_an_area_meets() {
        // Small and long ones, lines (no height), spread over 20,000 across.
        let rects: Vec<Rect> = (0..400)
            .map(|k| {
                let (x, y) = ((k * 7919 % 20000) as f32, (k * 104_729 % 9000) as f32);
                match k % 3 {
                    0 => Rect::new(x, y, 30.0, 15.0),
                    1 => Rect::new(x, y, 3000.0, 0.0),
                    _ => Rect::new(x, y - 2000.0, 0.0, 2000.0),
                }
            })
            .collect();
        let buckets = Buckets::new(&rects);
        let areas = [
            Rect::new(5000.0, 3000.0, 100.0, 40.0),
            Rect::new(-500.0, -500.0, 600.0, 600.0),
            Rect::new(19_990.0, 8990.0, 5000.0, 5000.0),
            Rect::new(0.0, 0.0, 20_000.0, 9000.0),
            Rect::new(12_000.0, 4000.0, 0.0, 0.0),
        ];
        for area in areas {
            let found: Vec<usize> = buckets.query(area).collect();
            assert!(found.windows(2).all(|w| w[0] < w[1]), "ascending and once each");
            for (i, r) in rects.iter().enumerate() {
                if r.intersects(&area) {
                    assert!(found.contains(&i), "{r:?} in {area:?}");
                }
            }
        }
    }

    #[test]
    fn a_role_goes_to_the_side_of_its_line_away_from_a_line_close_by() {
        let measure = crate::scene::ApproxMeasure;
        let (top, bottom) =
            (Rect::new(-60.0, -60.0, 200.0, 60.0), Rect::new(-60.0, 100.0, 200.0, 60.0));
        // A line down from `top` to `bottom`, its role where Astah puts it: 27 above the end
        // and 18 to the right.
        let text = "- abc";
        let width = label_width(text, &measure);
        let mut edge = EdgeShape::new(
            umlcraft_model::Id::generate(),
            vec![Point::new(0.0, 0.0), Point::new(0.0, 100.0)],
            [top, bottom],
        );
        let astah = Point::new(18.0 - width / 2.0, 73.0 - LABEL_HEIGHT / 2.0);
        edge.labels.push(EdgeLabel::new(text.into(), astah, crate::scene::LabelAlign::Left));
        let kind = LabelKind::Role { source: false };
        edge.free_labels.push(FreeLabel { kind, index: 0, lines: 1, moved: false });
        let mut alone = vec![edge.clone()];
        place(&[], &mut alone, &measure);
        assert_eq!(alone[0].labels[0].anchor, astah);
        // Another line with a label of its own meets the same node close by on the right
        // without touching the role: the role goes to the free side, on the left.
        let x = astah.x + width + GAP + 1.0;
        let mut other = EdgeShape::new(
            umlcraft_model::Id::generate(),
            vec![Point::new(x, 0.0), Point::new(x, 100.0)],
            [top, bottom],
        );
        let far = Point::new(x + 10.0, 5.0);
        other.labels.push(EdgeLabel::new("1".into(), far, crate::scene::LabelAlign::Left));
        let mut both = vec![edge.clone(), other.clone()];
        place(&[], &mut both, &measure);
        let anchor = both[0].labels[0].anchor;
        assert!(anchor.x + width < 0.0, "{anchor:?}");
        // A line without labels, or one that passes close by on its way elsewhere (a
        // constraint's, an ER attribute's), leaves the role where it is: it would not move
        // to the other side but along its line, toward the other end.
        let mut bare = other.clone();
        bare.labels.clear();
        bare.ends = [Rect::new(x - 20.0, -30.0, 40.0, 30.0), bottom];
        let mut passing = other;
        passing.ends = [top, Rect::new(x - 20.0, 200.0, 40.0, 30.0)];
        passing.points[1].y = 200.0;
        for (case, near) in [("bare", bare), ("passing", passing)] {
            let mut both = vec![edge.clone(), near];
            place(&[], &mut both, &measure);
            assert_eq!(both[0].labels[0].anchor, astah, "{case}");
        }
    }

    #[test]
    fn spots_beside_a_line_keep_their_distance() {
        // Beside a vertical line, a box 40 wide keeps 4 from it to the right.
        let up = up_or_right((0.0, 1.0));
        let at = beside(Point::new(100.0, 50.0), up, GAP, (40.0, 15.0));
        assert_eq!(up, (1.0, 0.0));
        assert_eq!(at, Point::new(104.0, 42.5));
    }

    #[test]
    fn labels_keep_a_gap_to_labels_on_their_row_and_to_nodes() {
        // `- gatter` ending where `- eingaenge` starts reads as one text (#52): touching costs,
        // a gap of a few pixels does not.
        let other = Rect::new(0.0, 0.0, 40.0, LABEL_HEIGHT);
        let obstacles = Obstacles { labels: vec![other], ..Obstacles::default() };
        let touching = Rect::new(40.0, 0.0, 60.0, LABEL_HEIGHT);
        let apart = Rect::new(40.0 + GAP + 1.0, 0.0, 60.0, LABEL_HEIGHT);
        assert!(obstacles.cost(touching) > 0.0);
        assert_eq!(obstacles.cost(apart), 0.0);
        // A row below, it may start right there.
        assert_eq!(obstacles.cost(Rect::new(40.0, LABEL_HEIGHT + 1.5, 60.0, LABEL_HEIGHT)), 0.0);
        // Nodes: touching their outline costs, as covering them does (#57).
        let node = Rect::new(100.0, 0.0, 80.0, 50.0);
        let obstacles = Obstacles { boxes: vec![node], ..Obstacles::default() };
        assert!(obstacles.cost(Rect::new(40.0, 10.0, 60.0, LABEL_HEIGHT)) > 0.0);
        assert_eq!(obstacles.cost(Rect::new(30.0, 10.0, 60.0, LABEL_HEIGHT)), 0.0);
    }
}
