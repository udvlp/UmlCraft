//! Automatic routing: right-angled lines around the nodes of a diagram, the way Wybrow,
//! Marriott and Stuckey route connectors ("Orthogonal Connector Routing", 2009), in a simpler
//! form:
//!
//! 1. A grid of the lines along the sides of all nodes (kept [`MARGIN`] away), through their
//!    centers and through the middles of the gaps between them.
//! 2. For each line, the cheapest path through the grid from a side of its source to a side of
//!    its target (A*): length, plus a price for each bend, for stretches that earlier lines
//!    already use, and for running right along a node instead of through the middle of a gap.
//! 3. Lines that run on top of each other are spread apart within the free space around them
//!    ("nudging"); where a shared stretch ends at a node, the lines get ports of their own along
//!    that side.
//!
//! [`route_around`] works on rectangles alone; [`route_lines`] reads a diagram and writes the routes
//! back as the waypoints and anchors of right-angled lines.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use umlcraft_model::{
    DiagramKind, ElementKind, Id, LineShape, Model, Point, Rect, Result, Shape, SharedStyle, Tx,
    View,
};

use crate::labels::segments_cross;
use crate::route::clamped_relative;

/// Distance a route keeps from the nodes it passes.
pub const MARGIN: f32 = 12.0;
/// Distance between lines that share a stretch, where there is room.
const SPACING: f32 = 8.0;
/// The same for stretches that start or end at a port, where the lines' labels go.
const PORT_SPACING: f32 = 20.0;
/// What a bend costs, as a length.
const BEND: f32 = 50.0;
/// Extra cost per unit of length of a stretch that an earlier route already uses.
const SHARED: f32 = 0.6;
/// Extra cost per unit of length for running along a node's margin.
const HUG: f32 = 0.05;
/// How close to a corner of its node a port may move.
const PORT_INSET: f32 = 4.0;
/// How close to a corner a port may slide to make a line straighter (at most a quarter of
/// the side), and what that costs per unit of length away from the middle: much less than
/// the length it saves, so that a port leaves the middle for a straight line through a
/// narrow overlap of two nodes, and to spread the ends of lines on a crowded side.
const SLIDE_INSET: f32 = 12.0;
const OFF_MIDDLE: f32 = 0.2;
/// What a port costs at most for lying close to a port an earlier line took on the same side,
/// and from how far it costs nothing: lines spread their ends where they can, so that their
/// labels find room.
const CROWD: f32 = 40.0;
const CROWD_RANGE: f32 = 40.0;
/// Coordinates closer than this are the same grid line.
const SAME: f32 = 0.5;
/// Distance a route keeps from texts drawn outside nodes, such as a pin's name, where it can.
const TEXT_MARGIN: f32 = 4.0;
/// Extra cost per unit of length of a stretch through such a text: routes may cross texts,
/// but go around them where that is not much longer.
const THROUGH_TEXT: f32 = 6.0;
/// The same for a stretch along or across a line that stays, such as a shared generalization
/// line: a route keeps off it where a way around is not far longer.
const ALONG_LINE: f32 = 20.0;
/// How far from the height of a compartment separator a line leaves the side of its box.
const DIVIDER_ROOM: f32 = 6.0;

/// A line to route from box `source` to box `target` (indices into the boxes). With `facing`,
/// boxes clear of each other above and below (or side by side) are joined through the sides
/// they turn to each other, where those are free, as generalization trees are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Request {
    pub source: usize,
    pub target: usize,
    pub facing: bool,
    /// Whether an arrowhead, triangle or diamond sits at the source and the target end: the
    /// line then keeps from bending right at that node, where the bend would meet the marker.
    pub markers: [bool; 2],
}

/// What a bend right outside a node costs where a marker sits at that end of the line, on top
/// of [`BEND`]: the last stretch would be [`MARGIN`] long, hardly longer than the marker.
const SHORT_END: f32 = 60.0;

/// Whether an arrowhead, triangle or diamond sits at the source and the target end of a line
/// showing `element`.
fn end_markers(element: Option<&umlcraft_model::Element>) -> [bool; 2] {
    use umlcraft_model::{Aggregation, Navigability};
    let marked = |navigability, aggregation| {
        navigability == Navigability::Navigable || aggregation != Aggregation::None
    };
    match element.map(|e| e.kind()) {
        Some(ElementKind::Association(a)) => {
            a.ends.each_ref().map(|end| marked(end.navigability, end.aggregation))
        }
        Some(ElementKind::Link(l)) => {
            l.ends.each_ref().map(|end| marked(end.navigability, end.aggregation))
        }
        Some(
            ElementKind::Generalization(_)
            | ElementKind::Realization(_)
            | ElementKind::Dependency(_)
            | ElementKind::Include(_)
            | ElementKind::Extend(_)
            | ElementKind::Message(_)
            | ElementKind::ActivityEdge(_)
            | ElementKind::Transition(_),
        ) => [false, true],
        // Connectors, ER lines and the like end plainly.
        _ => [false, false],
    }
}

impl Request {
    /// The sides the line may leave `source` and enter `target` by.
    fn sides(self, source: Rect, target: Rect) -> (Vec<Side>, Vec<Side>) {
        let pair = |s: Side, t: Side| (vec![s], vec![t]);
        match () {
            _ if !self.facing => (Side::ALL.to_vec(), Side::ALL.to_vec()),
            _ if source.y >= target.bottom() => pair(Side::Top, Side::Bottom),
            _ if source.bottom() <= target.y => pair(Side::Bottom, Side::Top),
            _ if source.x >= target.right() => pair(Side::Left, Side::Right),
            _ if source.right() <= target.x => pair(Side::Right, Side::Left),
            _ => (Side::ALL.to_vec(), Side::ALL.to_vec()),
        }
    }
}

/// The sides of a box, in the order the router tries them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Side {
    Right,
    Left,
    Bottom,
    Top,
}

impl Side {
    const ALL: [Side; 4] = [Side::Right, Side::Left, Side::Bottom, Side::Top];

    /// The direction leaving through this side.
    fn outward(self) -> Dir {
        match self {
            Side::Right => Dir::East,
            Side::Left => Dir::West,
            Side::Bottom => Dir::South,
            Side::Top => Dir::North,
        }
    }

    /// The ports this side of `r` offers on `grid`: where each grid line across it meets it,
    /// clear of the corners and, on the left and right, [`DIVIDER_ROOM`] clear of `dividers`
    /// (heights of compartment separators), with the point `MARGIN` outside it and how far it
    /// lies from the middle. The middle is one of them where it is that clear.
    fn ports(self, r: Rect, grid: &Grid, dividers: &[f32]) -> Vec<(Point, Point, f32)> {
        let (port, exit) = self.port(r);
        let vertical = matches!(self, Side::Top | Side::Bottom);
        let (lo, hi, middle, lines, straight) = if vertical {
            (r.x, r.right(), port.x, &grid.xs, &grid.straight_xs)
        } else {
            (r.y, r.bottom(), port.y, &grid.ys, &grid.straight_ys)
        };
        let slide = SLIDE_INSET.min((hi - lo) / 4.0);
        let inset = |at: f32| {
            if straight.iter().any(|&s| (s - at).abs() < SAME) { PORT_INSET } else { slide }
        };
        let divides =
            |at: f32| !vertical && dividers.iter().any(|&d| (at - d).abs() < DIVIDER_ROOM - SAME);
        let mut out = vec![(port, exit, 0.0)];
        for &at in lines.iter().filter(|&&v| v >= lo + inset(v) && v <= hi - inset(v)) {
            if (at - middle).abs() < SAME {
                continue;
            }
            let moved = |p: Point| if vertical { Point::new(at, p.y) } else { Point::new(p.x, at) };
            out.push((moved(port), moved(exit), (at - middle).abs()));
        }
        out.retain(|&(p, _, _)| !divides(p.y));
        out
    }

    /// Where `p` lies along this side.
    fn along(self, p: Point) -> f32 {
        if matches!(self, Side::Top | Side::Bottom) { p.x } else { p.y }
    }

    /// The middle of this side of `r`, and the point `MARGIN` outside it.
    fn port(self, r: Rect) -> (Point, Point) {
        let c = r.center();
        match self {
            Side::Right => (Point::new(r.right(), c.y), Point::new(r.right() + MARGIN, c.y)),
            Side::Left => (Point::new(r.x, c.y), Point::new(r.x - MARGIN, c.y)),
            Side::Bottom => (Point::new(c.x, r.bottom()), Point::new(c.x, r.bottom() + MARGIN)),
            Side::Top => (Point::new(c.x, r.y), Point::new(c.x, r.y - MARGIN)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    East,
    West,
    South,
    North,
}

impl Dir {
    const ALL: [Dir; 4] = [Dir::East, Dir::West, Dir::South, Dir::North];

    fn index(self) -> usize {
        self as usize
    }

    fn opposite(self) -> Dir {
        match self {
            Dir::East => Dir::West,
            Dir::West => Dir::East,
            Dir::South => Dir::North,
            Dir::North => Dir::South,
        }
    }

    fn horizontal(self) -> bool {
        matches!(self, Dir::East | Dir::West)
    }
}

/// Sorted, distinct coordinates of grid lines, each marked when it runs along a node's margin.
fn grid_lines(mut values: Vec<(f32, bool)>) -> (Vec<f32>, Vec<bool>) {
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut lines: Vec<(f32, bool)> = Vec::new();
    for (v, hug) in values {
        match lines.last_mut() {
            Some(last) if v - last.0 < SAME => last.1 |= hug,
            _ => lines.push((v, hug)),
        }
    }
    // The middles of the gaps, so that a lone line can run between two nodes.
    let mut with_middles = Vec::with_capacity(lines.len() * 2);
    for (i, &line) in lines.iter().enumerate() {
        if let Some(&(next, _)) = lines.get(i + 1)
            && next - line.0 > 4.0 * SPACING
        {
            with_middles.push(line);
            with_middles.push(((line.0 + next) / 2.0, false));
        } else {
            with_middles.push(line);
        }
    }
    with_middles.into_iter().unzip()
}

/// The index of the grid line at `v`, which must be one: the nearest, as two lines may lie just
/// `SAME` apart.
fn line_index(lines: &[f32], v: f32) -> usize {
    let i = lines.partition_point(|&l| l < v);
    let i = if i == lines.len() || (i > 0 && v - lines[i - 1] < lines[i] - v) {
        i.saturating_sub(1)
    } else {
        i
    };
    debug_assert!(i < lines.len() && (lines[i] - v).abs() < SAME, "{v} is no grid line");
    i
}

struct Grid {
    xs: Vec<f32>,
    ys: Vec<f32>,
    /// The middles of where the two ends of a line overlap across and along: a port may lie
    /// there closer to a corner than elsewhere, for a straight line.
    straight_xs: Vec<f32>,
    straight_ys: Vec<f32>,
    hug_x: Vec<bool>,
    hug_y: Vec<bool>,
    /// The boxes (with their margin) each vertex lies inside, by `j * nx + i`, as an index
    /// into `sets`.
    cells: Vec<u32>,
    /// The boxes each stretch from vertex `(i, j)` to `(i + 1, j)` runs through, the same way.
    east: Vec<u32>,
    /// The boxes each stretch from vertex `(i, j)` to `(i, j + 1)` runs through.
    south: Vec<u32>,
    /// The distinct lists of boxes of `cells`, `east` and `south`, the empty one first: most
    /// vertices and stretches lie in no box, and the others share a few lists.
    sets: BoxSets,
    /// What the stretch from vertex `(i, j)` to `(i + 1, j)` costs extra per unit of length:
    /// for running through a text or along a line that stays.
    text_east: Vec<f32>,
    /// The same for the stretch from vertex `(i, j)` to `(i, j + 1)`.
    text_south: Vec<f32>,
    /// What a vertex costs extra per unit of length for lying in a text (with its margin) or
    /// beside a line that stays.
    text_cells: Vec<f32>,
}

impl Grid {
    /// `texts`: what to keep off, each with its extra cost per unit of length through it.
    fn new(
        boxes: &[Rect],
        texts: &[(Rect, f32)],
        taken: &[Point],
        dividers: &[(usize, f32)],
        requests: &[Request],
    ) -> Grid {
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for r in boxes {
            let p = r.inflate(MARGIN);
            let c = r.center();
            xs.extend([(p.x, true), (p.right(), true), (c.x, false)]);
            ys.extend([(p.y, true), (p.bottom(), true), (c.y, false)]);
        }
        // Through the middle of where the two ends of a line overlap, however narrow, so that
        // a straight line can run there.
        let (mut straight_xs, mut straight_ys) = (Vec::new(), Vec::new());
        for r in requests {
            let (a, b) = (boxes[r.source], boxes[r.target]);
            let (x0, x1) = (a.x.max(b.x), a.right().min(b.right()));
            let (y0, y1) = (a.y.max(b.y), a.bottom().min(b.bottom()));
            if x1 > x0 {
                xs.push(((x0 + x1) / 2.0, false));
                straight_xs.push((x0 + x1) / 2.0);
            }
            if y1 > y0 {
                ys.push(((y0 + y1) / 2.0, false));
                straight_ys.push((y0 + y1) / 2.0);
            }
        }
        for (r, _) in texts {
            let p = r.inflate(TEXT_MARGIN);
            xs.extend([(p.x, false), (p.right(), false)]);
            ys.extend([(p.y, false), (p.bottom(), false)]);
        }
        // Clear of compartment separators, where a line can leave the side of its box.
        for &(_, y) in dividers {
            ys.extend([(y - DIVIDER_ROOM, false), (y + DIVIDER_ROOM, false)]);
        }
        // Beside the ports of lines that stay, where a line routed now can have its own.
        for p in taken {
            xs.extend([(p.x - PORT_SPACING, false), (p.x + PORT_SPACING, false)]);
            ys.extend([(p.y - PORT_SPACING, false), (p.y + PORT_SPACING, false)]);
        }
        let (xs, hug_x) = grid_lines(xs);
        let (ys, hug_y) = grid_lines(ys);
        let (nx, ny) = (xs.len(), ys.len());
        let mut grid = Grid {
            cells: vec![0; nx * ny],
            east: vec![0; nx * ny],
            south: vec![0; nx * ny],
            sets: BoxSets::new(),
            text_east: vec![0.0; nx * ny],
            text_south: vec![0.0; nx * ny],
            text_cells: vec![0.0; nx * ny],
            xs,
            ys,
            straight_xs,
            straight_ys,
            hug_x,
            hug_y,
        };
        for (b, r) in boxes.iter().enumerate() {
            let p = r.inflate(MARGIN);
            let (x0, x1) = (line_index(&grid.xs, p.x), line_index(&grid.xs, p.right()));
            let (y0, y1) = (line_index(&grid.ys, p.y), line_index(&grid.ys, p.bottom()));
            let b = b as u32;
            for j in y0..=y1 {
                for i in x0..=x1 {
                    let k = j * nx + i;
                    let inside_x = x0 < i && i < x1;
                    let inside_y = y0 < j && j < y1;
                    if inside_x && inside_y {
                        grid.cells[k] = grid.sets.with(grid.cells[k], b);
                    }
                    if i < x1 && inside_y {
                        grid.east[k] = grid.sets.with(grid.east[k], b);
                    }
                    if j < y1 && inside_x {
                        grid.south[k] = grid.sets.with(grid.south[k], b);
                    }
                }
            }
        }
        for &(r, cost) in texts {
            let p = r.inflate(TEXT_MARGIN);
            let (x0, x1) = (line_index(&grid.xs, p.x), line_index(&grid.xs, p.right()));
            let (y0, y1) = (line_index(&grid.ys, p.y), line_index(&grid.ys, p.bottom()));
            for j in y0..=y1 {
                for i in x0..=x1 {
                    let k = j * nx + i;
                    if i < x1 && y0 < j && j < y1 {
                        grid.text_east[k] = grid.text_east[k].max(cost);
                    }
                    if j < y1 && x0 < i && i < x1 {
                        grid.text_south[k] = grid.text_south[k].max(cost);
                    }
                    if x0 < i && i < x1 && y0 < j && j < y1 {
                        grid.text_cells[k] = grid.text_cells[k].max(cost);
                    }
                }
            }
        }
        grid
    }

    fn nx(&self) -> usize {
        self.xs.len()
    }

    /// The boxes vertex `v` lies inside.
    fn cell(&self, v: usize) -> &[u32] {
        self.sets.get(self.cells[v])
    }

    /// The index of the stretch between the neighbouring vertices `v` and `w`: two per vertex,
    /// the one to the east and the one to the south.
    fn stretch(&self, v: usize, w: usize) -> usize {
        let low = v.min(w);
        if v / self.nx() == w / self.nx() { 2 * low } else { 2 * low + 1 }
    }

    fn vertex(&self, p: Point) -> usize {
        line_index(&self.ys, p.y) * self.nx() + line_index(&self.xs, p.x)
    }

    fn point(&self, v: usize) -> Point {
        Point::new(self.xs[v % self.nx()], self.ys[v / self.nx()])
    }

    /// The step from vertex `v`, in column `i` and row `j`, in direction `d`; `None` at the
    /// border of the grid.
    fn step(&self, v: usize, (i, j): (usize, usize), d: Dir) -> Option<Step<'_>> {
        let (nx, ny) = (self.nx(), self.ys.len());
        // The vertex reached, its column and row, and the stretch between (at its west or
        // north end).
        let (w, to, low) = match d {
            Dir::East if i + 1 < nx => (v + 1, (i + 1, j), v),
            Dir::West if i > 0 => (v - 1, (i - 1, j), v - 1),
            Dir::South if j + 1 < ny => (v + nx, (i, j + 1), v),
            Dir::North if j > 0 => (v - nx, (i, j - 1), v - nx),
            _ => return None,
        };
        let (set, text, stretch, length, hugs) = if d.horizontal() {
            let length = (self.xs[to.0] - self.xs[i]).abs();
            (self.east[low], self.text_east[low], 2 * low, length, self.hug_y[j])
        } else {
            let length = (self.ys[to.1] - self.ys[j]).abs();
            (self.south[low], self.text_south[low], 2 * low + 1, length, self.hug_x[i])
        };
        Some(Step { to: w, at: to, through: self.sets.get(set), text, stretch, length, hugs })
    }

    /// Passes to `add` each stretch ([`Grid::stretch`]) that the segment from `a` to `b`, which
    /// may be slanted, crosses.
    fn cross(&self, a: Point, b: Point, mut add: impl FnMut(usize)) {
        let (nx, ny) = (self.nx(), self.ys.len());
        // The grid lines strictly between two values, by index.
        let between = |lines: &[f32], p: f32, q: f32| {
            let (lo, hi) = (p.min(q), p.max(q));
            lines.partition_point(|&v| v <= lo)..lines.partition_point(|&v| v < hi)
        };
        // Down each grid line the segment crosses, the stretch between the rows around it.
        for i in between(&self.xs, a.x, b.x) {
            let y = a.y + (self.xs[i] - a.x) * (b.y - a.y) / (b.x - a.x);
            let j = self.ys.partition_point(|&v| v <= y);
            if j > 0 && j < ny {
                add(2 * ((j - 1) * nx + i) + 1);
            }
        }
        // Across each grid line it crosses, the stretch between the columns around it.
        for j in between(&self.ys, a.y, b.y) {
            let x = a.x + (self.ys[j] - a.y) * (b.x - a.x) / (b.y - a.y);
            let i = self.xs.partition_point(|&v| v <= x);
            if i > 0 && i < nx {
                add(2 * (j * nx + i - 1));
            }
        }
    }

    /// Passes to `add`, by [`Grid::stretch`], what running along each stretch through `r`
    /// costs at `cost` per unit of length inside it.
    fn mark(&self, r: Rect, cost: f32, mut add: impl FnMut(usize, f32)) {
        let (nx, ny) = (self.nx(), self.ys.len());
        // The grid lines from the last before `r` to the first after it.
        let span = |lines: &[f32], from: f32, to: f32| {
            let first = lines.partition_point(|&v| v < from).saturating_sub(1);
            let last = lines.partition_point(|&v| v <= to).min(lines.len() - 1);
            first..=last
        };
        for j in span(&self.ys, r.y, r.bottom()) {
            for i in span(&self.xs, r.x, r.right()) {
                let v = j * nx + i;
                let a = self.point(v);
                for w in [(i + 1 < nx).then(|| v + 1), (j + 1 < ny).then(|| v + nx)] {
                    let Some(w) = w else { continue };
                    let inside = crate::labels::inside_length(r, a, self.point(w));
                    if inside > 0.0 {
                        add(self.stretch(v, w), inside * cost);
                    }
                }
            }
        }
    }
}

/// One step of a route on the grid ([`Grid::step`]).
struct Step<'a> {
    /// The vertex it reaches, and that vertex's column and row.
    to: usize,
    at: (usize, usize),
    /// The boxes it runs through.
    through: &'a [u32],
    /// What it costs extra per unit of length: through a text or along a line that stays.
    text: f32,
    /// The stretch it runs along ([`Grid::stretch`]), and its length.
    stretch: usize,
    length: f32,
    /// Whether it runs along a node's margin.
    hugs: bool,
}

/// Distinct lists of box indices, each built by adding boxes one by one to an earlier one:
/// [`BoxSets::with`] gives the same index for the same list.
struct BoxSets {
    lists: Vec<Vec<u32>>,
    /// The list made by adding a box to a list, by both indices.
    added: HashMap<(u32, u32), u32>,
}

impl BoxSets {
    fn new() -> Self {
        Self { lists: vec![Vec::new()], added: HashMap::new() }
    }

    fn get(&self, set: u32) -> &[u32] {
        &self.lists[set as usize]
    }

    /// The list `set` with box `b` added at its end.
    fn with(&mut self, set: u32, b: u32) -> u32 {
        if let Some(&next) = self.added.get(&(set, b)) {
            return next;
        }
        let mut list = self.lists[set as usize].clone();
        list.push(b);
        let next = self.lists.len() as u32;
        self.lists.push(list);
        self.added.insert((set, b), next);
        next
    }
}

/// An entry of the A* queue, cheapest first. Of those with the same estimate the one that got
/// furthest goes first (the most cost, the least left), which spares searching the many
/// routes that cost the same; then the lower state, so that the result does not depend on the
/// order things were pushed in.
#[derive(Clone, Copy, PartialEq)]
struct Entry {
    estimate: f32,
    cost: f32,
    state: u32,
}

impl Eq for Entry {}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .estimate
            .total_cmp(&self.estimate)
            .then_with(|| self.cost.total_cmp(&other.cost))
            .then_with(|| other.state.cmp(&self.state))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// What routes keep off besides the boxes, for [`route_around`].
#[derive(Default)]
pub(crate) struct Around<'a> {
    /// Texts drawn outside nodes.
    pub texts: &'a [Rect],
    /// Stretches of lines that stay as they are.
    pub lines: &'a [Rect],
    /// Labels of lines that stay as they are.
    pub labels: &'a [Rect],
    /// Lines from a box to itself, by box and waypoints.
    pub loops: &'a [(usize, Vec<Point>)],
    /// Where lines that stay as they are meet a box, by box and point on its border.
    pub taken: &'a [(usize, Point)],
    /// Heights of compartment separators, by box: a line leaving a side there would read as the
    /// separator running on.
    pub dividers: &'a [(usize, f32)],
    /// Segments of lines that stay as they are, slanted ones too: a route pays [`CROSSING`] for
    /// crossing one.
    pub crossed: &'a [(Point, Point)],
}

/// What a route pays for crossing a line that stays ([`Around::crossed`]).
const CROSSING: f32 = 100.0;

/// Routes `requests` around `boxes`. A route runs from the border of its source through its
/// corners to the border of its target; consecutive points differ in x or in y only. `None`
/// where there is no route: a box contains the other end, or the ends are shut in.
///
/// Routes keep off the texts and the loops of `around` where a way around them is not much longer, and off its lines where a way around
/// them is not far longer. The ends of the loops count as ports already taken, as do its
/// taken points; no line leaves or enters a box at the height of one of its dividers. `rooms`
/// gives for each request the labels beside its middle and end stretches (none where missing):
/// lines spread apart at a port leave room for them between each other, and lines routed
/// later keep off where the roles and multiplicities of those routed before may go
/// ([`Rooms::zones`]), as off the labels of `around`.
fn route_around(
    boxes: &[Rect],
    around: &Around<'_>,
    requests: &[Request],
    rooms: &[Rooms],
) -> Vec<Option<Vec<Point>>> {
    let Around { texts, lines, labels, loops, taken, dividers, crossed } = *around;
    let mut ports: Ports = HashMap::new();
    // Grid lines beside the taken ports, where a line routed now can have its own: only on the
    // boxes lines are routed to now. Elsewhere they would only make the grid larger, by four
    // lines for every line that stays.
    let routed_boxes: HashSet<usize> = requests.iter().flat_map(|r| [r.source, r.target]).collect();
    let mut beside = Vec::new();
    for &(b, p) in taken {
        let (side, port) = on_side(boxes[b], p);
        ports.entry((b, side)).or_default().push(side.along(port));
        if routed_boxes.contains(&b) {
            beside.push(port);
        }
    }
    let mut texts: Vec<(Rect, f32)> = texts.iter().map(|&r| (r, THROUGH_TEXT)).collect();
    texts.extend(lines.iter().map(|&r| (r, ALONG_LINE)));
    for (b, waypoints) in loops {
        let (Some(&first), Some(&last)) = (waypoints.first(), waypoints.last()) else { continue };
        let r = boxes[*b];
        let mut area = Rect::from_corners(first, first);
        for p in waypoints.iter().copied().chain([leaving(r, first).1, leaving(r, last).1]) {
            area = area.union(&Rect::from_corners(p, p));
        }
        texts.push((area, THROUGH_TEXT));
        for p in [first, last] {
            let (side, port) = leaving(r, p);
            ports.entry((*b, side)).or_default().push(side.along(port));
        }
    }
    let grid = Grid::new(boxes, &texts, &beside, dividers, requests);
    let mut used = Used::new(&grid);
    for &label in labels {
        used.mark(&grid, label.inflate(TEXT_MARGIN), None);
    }
    for &(a, b) in crossed {
        grid.cross(a, b, |stretch| used.labels[stretch] += CROSSING);
    }
    let mut search = Search::default();
    let mut order: Vec<usize> = (0..requests.len()).collect();
    let span = |r: &Request| {
        let (a, b) = (boxes[r.source].center(), boxes[r.target].center());
        (a.x - b.x).abs() + (a.y - b.y).abs()
    };
    order.sort_by(|&a, &b| span(&requests[a]).total_cmp(&span(&requests[b])).then(a.cmp(&b)));
    let mut routes = vec![None; requests.len()];
    let mut sides = vec![None; requests.len()];
    for i in order {
        let request = requests[i];
        if let Some((points, vertices, ends)) =
            shortest(&grid, boxes, request, &used, &ports, dividers, &mut search)
        {
            for pair in vertices.windows(2) {
                used.lines[grid.stretch(pair[0], pair[1])] += 1;
            }
            let points =
                lengthen_ends(unjog(points, boxes, request, dividers), boxes, request, dividers);
            for (end, zone) in rooms.get(i).map(|r| r.zones(&points)).unwrap_or_default() {
                let b = if end == 0 { request.source } else { request.target };
                used.mark(&grid, zone, Some(b));
            }
            for (b, side, p) in [
                (request.source, ends.0, points[0]),
                (request.target, ends.1, points[points.len() - 1]),
            ] {
                ports.entry((b, side)).or_default().push(side.along(p));
            }
            routes[i] = Some(points);
            sides[i] = Some(ends);
        }
    }
    uncross(&mut routes, &sides, boxes, requests, dividers, requests.len());
    nudge(&mut routes, &sides, boxes, requests, rooms, true);
    nudge(&mut routes, &sides, boxes, requests, rooms, false);
    let soft: Vec<Rect> = texts.iter().map(|t| t.0).chain(labels.iter().copied()).collect();
    let mut kept_ends: Vec<(usize, Point)> = taken.to_vec();
    for (b, waypoints) in loops {
        let ends = [waypoints.first(), waypoints.last()].into_iter().flatten();
        kept_ends.extend(ends.map(|&p| (*b, leaving(boxes[*b], p).1)));
    }
    let keep = Keep { boxes, dividers, soft: &soft, ends: &kept_ends };
    smooth(&mut routes, requests, &keep);
    routes
}

/// Longest jog [`smooth`] takes out of a route.
const SMOOTH_JOG: f32 = 80.0;

/// What [`smooth`] keeps routes clear of besides each other.
struct Keep<'a> {
    boxes: &'a [Rect],
    /// Heights of compartment separators, by box.
    dividers: &'a [(usize, f32)],
    /// Texts, loops, lines and labels that stay: a route may not run through more of them.
    soft: &'a [Rect],
    /// Where lines that are not routed now meet a box, by box.
    ends: &'a [(usize, Point)],
}

/// Takes jogs out of routes: where a short stretch between two bends joins two stretches that
/// run on the same way, one of those moves across to the level of the other, which saves two
/// bends. It keeps clear of the nodes (half the margin), crosses no more lines and runs beside
/// no more of them (closer than their spacing) than before, nor through more texts or labels;
/// a stretch into a node keeps its port on its side, clear of the corners, the compartment
/// separators and the other lines' ports, and no shorter than [`END_STRETCH`] where it was
/// longer. Spreading lines apart ([`nudge`]) and stepping aside for a label in the search
/// leave such jogs.
fn smooth(routes: &mut [Option<Vec<Point>>], requests: &[Request], keep: &Keep<'_>) {
    for _ in 0..4 {
        let mut changed = false;
        for line in 0..routes.len() {
            while let Some(points) =
                routes[line].as_deref().and_then(|p| unjogged(p, line, routes, requests, keep))
            {
                routes[line] = Some(points);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// `points`, the route of `line`, with its first jog that [`smooth`] can take out taken out.
fn unjogged(
    points: &[Point],
    line: usize,
    routes: &[Option<Vec<Point>>],
    requests: &[Request],
    keep: &Keep<'_>,
) -> Option<Vec<Point>> {
    let n = points.len();
    if n < 4 {
        return None;
    }
    for k in 1..n - 2 {
        let (a, b) = (points[k], points[k + 1]);
        // The jog runs across the stretches on either side of it, which lie at a level.
        let vertical = (a.x - b.x).abs() < SAME;
        let level = |p: Point| if vertical { p.y } else { p.x };
        let along = |p: Point| if vertical { p.x } else { p.y };
        if (level(a) - level(b)).abs() > SMOOTH_JOG {
            continue;
        }
        let before = along(points[k]) - along(points[k - 1]);
        let after = along(points[k + 2]) - along(points[k + 1]);
        if before * after <= 0.0 {
            continue;
        }
        // The shorter stretch moves first.
        let mut tries = [(k - 1, level(b), before.abs()), (k + 1, level(a), after.abs())];
        tries.sort_by(|x, y| x.2.total_cmp(&y.2));
        for (first, to) in tries.map(|t| (t.0, t.1)) {
            let mut moved = points.to_vec();
            for p in [first, first + 1] {
                if vertical {
                    moved[p].y = to;
                } else {
                    moved[p].x = to;
                }
            }
            if fits(points, &moved, first, k, line, routes, requests, keep) {
                return Some(straighten(moved));
            }
        }
    }
    None
}

/// Whether `moved`, `points` with the stretch from point `first` to the next moved across onto
/// the level of the stretch beyond the jog (stretch `jog`), is fit to replace them as the
/// route of `line` ([`smooth`]).
#[allow(clippy::too_many_arguments)]
fn fits(
    points: &[Point],
    moved: &[Point],
    first: usize,
    jog: usize,
    line: usize,
    routes: &[Option<Vec<Point>>],
    requests: &[Request],
    keep: &Keep<'_>,
) -> bool {
    let n = points.len();
    let request = requests[line];
    let (source, target) = (keep.boxes[request.source], keep.boxes[request.target]);
    // The stretches that change: the one moved and those on either side of it.
    let window = first.saturating_sub(1)..(first + 2).min(n - 1);
    let segments =
        |p: &[Point]| -> Vec<(Point, Point)> { window.clone().map(|s| (p[s], p[s + 1])).collect() };
    let (old, new) = (segments(points), segments(moved));
    // The stretches beside the moved one keep their way, and those into a node their length
    // up to the end stretch; the jog goes.
    for s in window.clone().filter(|&s| s != first && s != jog) {
        let way = |p: &[Point]| p[s + 1].x - p[s].x + p[s + 1].y - p[s].y;
        let (was, now) = (way(points), way(moved));
        let end = s == 0 || s + 2 == n;
        if now * was < 0.0 || (end && (now.abs() < SAME || now.abs() < was.abs().min(END_STRETCH)))
        {
            return false;
        }
    }
    // A port moved along its side stays on it, clear of the corners, the separators and the
    // other ends there.
    for (at, b, rect) in [(0, request.source, source), (n - 1, request.target, target)] {
        let (p, q) = (points[at], moved[at]);
        if p.distance(q) < SAME {
            continue;
        }
        let side = on_side(rect, p).0;
        let (lo, hi) = match side {
            Side::Top | Side::Bottom => (rect.x, rect.right()),
            Side::Left | Side::Right => (rect.y, rect.bottom()),
        };
        let place = side.along(q);
        let divides = matches!(side, Side::Left | Side::Right)
            && keep
                .dividers
                .iter()
                .any(|&(d, y)| d == b && (place - y).abs() < DIVIDER_ROOM - SAME);
        if place < lo + PORT_INSET || place > hi - PORT_INSET || divides {
            return false;
        }
        let others = routes
            .iter()
            .enumerate()
            .filter(|&(k, _)| k != line)
            .filter_map(|(k, r)| Some((requests[k], r.as_deref()?)))
            .flat_map(|(r, route)| [(r.source, route[0]), (r.target, route[route.len() - 1])])
            .chain(keep.ends.iter().copied());
        let crowded = others
            .filter(|&(other, _)| other == b)
            .any(|(_, e)| e.distance(q) < PORT_SPACING - SAME && e.distance(q) < e.distance(p));
        if crowded {
            return false;
        }
    }
    // Clear of the nodes but those around an end; the own nodes are only touched at the ports.
    let clear = keep.boxes.iter().enumerate().all(|(i, r)| {
        let own = i == request.source || i == request.target;
        if !own && (r.contains_rect(&source) || r.contains_rect(&target)) {
            return true;
        }
        let r = if own { *r } else { r.inflate(MARGIN / 2.0 - 1.0) };
        new.iter().all(|&(a, b)| !orthogonal_hits(a, b, r))
    });
    if !clear {
        return false;
    }
    // No more crossings, lines close alongside, texts or labels run through.
    let count = |segments: &[(Point, Point)]| {
        let mut crossings = 0;
        let mut beside = 0;
        for (k, route) in routes.iter().enumerate() {
            let Some(route) = route.as_deref().filter(|_| k != line) else { continue };
            for w in route.windows(2) {
                for &(a, b) in segments {
                    if segments_cross(a, b, w[0], w[1]) {
                        crossings += 1;
                    }
                    if alongside(a, b, w[0], w[1]) {
                        beside += 1;
                    }
                }
            }
        }
        let through = keep
            .soft
            .iter()
            .map(|r| segments.iter().filter(|&&(a, b)| orthogonal_hits(a, b, *r)).count())
            .sum::<usize>();
        (crossings, beside, through)
    };
    let (was, now) = (count(&old), count(&new));
    now.0 <= was.0 && now.1 <= was.1 && now.2 <= was.2
}

/// Whether the segments from `a` to `b` and from `c` to `d` run the same way closer than
/// [`SPACING`] beside each other, along a common stretch.
fn alongside(a: Point, b: Point, c: Point, d: Point) -> bool {
    let horizontal = |p: Point, q: Point| (p.y - q.y).abs() < SAME && (p.x - q.x).abs() >= SAME;
    let vertical = |p: Point, q: Point| (p.x - q.x).abs() < SAME && (p.y - q.y).abs() >= SAME;
    let (level, from, to, other) = if horizontal(a, b) && horizontal(c, d) {
        ((a.y - c.y).abs(), a.x.min(b.x), a.x.max(b.x), (c.x.min(d.x), c.x.max(d.x)))
    } else if vertical(a, b) && vertical(c, d) {
        ((a.x - c.x).abs(), a.y.min(b.y), a.y.max(b.y), (c.y.min(d.y), c.y.max(d.y)))
    } else {
        return false;
    };
    level < SPACING - SAME && from < other.1 - 1.0 && to > other.0 + 1.0
}

/// Two lines that leave one side of a node and cross where they part swap their ports when that
/// clears crossings without a longer way, so that the one turning off first leaves on the side
/// it turns to (#77). Only the first `movable` routes are new; a pair of two others stays as it
/// is (#78).
fn uncross(
    routes: &mut [Option<Vec<Point>>],
    sides: &[Option<(Side, Side)>],
    boxes: &[Rect],
    requests: &[Request],
    dividers: &[(usize, f32)],
    movable: usize,
) {
    // Each line end: the line, whether it is the far end, the node and the side.
    let mut ends = Vec::new();
    for (i, s) in sides.iter().enumerate() {
        if let Some((from, to)) = *s {
            ends.push((i, false, requests[i].source, from));
            ends.push((i, true, requests[i].target, to));
        }
    }
    // A route as seen from one of its ends.
    let oriented = |route: &[Point], far: bool| {
        let mut points = route.to_vec();
        if far {
            points.reverse();
        }
        points
    };
    let crossings = |a: &[Point], b: &[Point]| -> usize {
        a.windows(2)
            .map(|s| b.windows(2).filter(|t| segments_cross(s[0], s[1], t[0], t[1])).count())
            .sum()
    };
    let length = |p: &[Point]| p.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
    let bounds = |p: &[Point]| {
        p.iter().fold(Rect::from_corners(p[0], p[0]), |r, &q| r.union(&Rect::from_corners(q, q)))
    };
    let mut extents: Vec<Rect> = routes
        .iter()
        .map(|r| r.as_deref().filter(|p| !p.is_empty()).map_or(Rect::default(), bounds))
        .collect();
    // The later ends at the same side of the same node, for each end.
    let mut at_side: HashMap<(usize, Side), Vec<usize>> = HashMap::new();
    for (x, &(_, _, node, side)) in ends.iter().enumerate() {
        at_side.entry((node, side)).or_default().push(x);
    }
    for _ in 0..ends.len() {
        let mut swapped = false;
        for (x, &(i, i_far, node, side)) in ends.iter().enumerate() {
            for &y in at_side[&(node, side)].iter().filter(|&&y| y > x) {
                let (j, j_far, ..) = ends[y];
                if i == j || i.min(j) >= movable {
                    continue;
                }
                let (Some(ri), Some(rj)) = (&routes[i], &routes[j]) else { continue };
                let (pi, pj) = (oriented(ri, i_far), oriented(rj, j_far));
                // The route with its port and first bend moved to `at` along the side, as long as
                // it still leaves straight out and turns the same way, clear of other nodes. A
                // straight line moves its far end along as well, which has to stay on its side
                // of the node there, clear of that node's compartment separators.
                let moved = |p: &[Point], at: f32, line: usize, far: bool| {
                    let along = |q: Point| side.along(q);
                    let put = |q: Point| match side {
                        Side::Top | Side::Bottom => Point::new(at, q.y),
                        Side::Left | Side::Right => Point::new(q.x, at),
                    };
                    if p.len() < 2 || (along(p[0]) - along(p[1])).abs() >= SAME {
                        return None;
                    }
                    let request = requests[line];
                    let mut q = p.to_vec();
                    q[0] = put(q[0]);
                    q[1] = put(q[1]);
                    if p.len() == 2 {
                        let there = if far { request.source } else { request.target };
                        let r = boxes[there];
                        let (lo, hi) = match side {
                            Side::Top | Side::Bottom => (r.x, r.right()),
                            Side::Left | Side::Right => (r.y, r.bottom()),
                        };
                        let divides = matches!(side, Side::Left | Side::Right)
                            && dividers
                                .iter()
                                .any(|&(b, y)| b == there && (at - y).abs() < DIVIDER_ROOM - SAME);
                        // Nor too close to where another line ends.
                        let crowded = routes
                            .iter()
                            .enumerate()
                            .filter(|&(k, _)| k != line)
                            .filter_map(|(_, r)| r.as_deref())
                            .flat_map(|r| [r[0], r[r.len() - 1]])
                            .any(|e| e.distance(q[1]) < PORT_SPACING - SAME);
                        if at < lo + PORT_INSET || at > hi - PORT_INSET || divides || crowded {
                            return None;
                        }
                    } else {
                        let (was, now) = (along(p[2]) - along(p[1]), along(q[2]) - along(q[1]));
                        if now.abs() < SAME || was.signum() != now.signum() {
                            return None;
                        }
                    }
                    let clear = boxes.iter().enumerate().all(|(b, r)| {
                        b == request.source
                            || b == request.target
                            || q[..q.len().min(3)]
                                .windows(2)
                                .all(|w| !orthogonal_hits(w[0], w[1], *r))
                    });
                    clear.then_some(q)
                };
                let (Some(qi), Some(qj)) = (
                    moved(&pi, side.along(pj[0]), i, i_far),
                    moved(&pj, side.along(pi[0]), j, j_far),
                ) else {
                    continue;
                };
                // The crossings of the two lines with each other and with the other lines. Only
                // the stretches up to the second bend move, so the others' crossings with the
                // rest are the same either way and not counted; nor are lines whose bounds lie
                // clear of the moving stretches.
                let head = |p: &[Point]| p.len().min(3);
                let (hi, hj, gi, gj) = (head(&pi), head(&pj), head(&qi), head(&qj));
                let reach = bounds(&pi[..hi])
                    .union(&bounds(&pj[..hj]))
                    .union(&bounds(&qi[..gi]))
                    .union(&bounds(&qj[..gj]))
                    .inflate(1.0);
                let others = |p: &[Point], q: &[Point]| -> usize {
                    crossings(p, q)
                        + routes
                            .iter()
                            .zip(&extents)
                            .enumerate()
                            .filter(|&(k, (_, e))| k != i && k != j && e.intersects(&reach))
                            .filter_map(|(_, (r, _))| r.as_deref())
                            .map(|r| crossings(&p[..head(p)], r) + crossings(&q[..head(q)], r))
                            .sum::<usize>()
                };
                if others(&qi, &qj) < others(&pi, &pj)
                    && length(&qi) + length(&qj) <= length(&pi) + length(&pj) + SAME
                {
                    extents[i] = bounds(&qi);
                    extents[j] = bounds(&qj);
                    routes[i] = Some(oriented(&qi, i_far));
                    routes[j] = Some(oriented(&qj, j_far));
                    swapped = true;
                }
            }
        }
        if !swapped {
            break;
        }
    }
}

/// The side of `r` a line to `p` outside it leaves by, and about where: across from `p`, or
/// at the end of the side nearest to it.
fn leaving(r: Rect, p: Point) -> (Side, Point) {
    let (x, y) = (p.x.clamp(r.x, r.right()), p.y.clamp(r.y, r.bottom()));
    match () {
        _ if p.x > r.right() => (Side::Right, Point::new(r.right(), y)),
        _ if p.x < r.x => (Side::Left, Point::new(r.x, y)),
        _ if p.y < r.y => (Side::Top, Point::new(x, r.y)),
        _ => (Side::Bottom, Point::new(x, r.bottom())),
    }
}

/// The side of `r` nearest to `p`, a point on or near its border, and `p` moved onto it.
fn on_side(r: Rect, p: Point) -> (Side, Point) {
    let (x, y) = (p.x.clamp(r.x, r.right()), p.y.clamp(r.y, r.bottom()));
    [
        (Side::Left, (p.x - r.x).abs(), Point::new(r.x, y)),
        (Side::Right, (p.x - r.right()).abs(), Point::new(r.right(), y)),
        (Side::Top, (p.y - r.y).abs(), Point::new(x, r.y)),
        (Side::Bottom, (p.y - r.bottom()).abs(), Point::new(x, r.bottom())),
    ]
    .into_iter()
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(side, _, port)| (side, port))
    .expect("four sides")
}

/// The exits of a target by the side they lie on, to bound from below what is left of a
/// route: the way to an exit, what entering there costs and the bends it takes at least to
/// arrive heading into that side.
struct Reach {
    sides: Vec<ReachSide>,
}

/// The exits of one side for [`Reach`]: all lie on one line `MARGIN` outside the side.
struct ReachSide {
    side: Side,
    /// The exits' coordinate across the side.
    at: f32,
    /// Their coordinates along it, ascending, each with the least of `cost - along` of it and
    /// those before, and the least of `along + cost` of it and those after: the cheapest exit
    /// on either side of a point is found by one binary search.
    along: Vec<f32>,
    before: Vec<f32>,
    after: Vec<f32>,
}

impl ReachSide {
    /// The least of the way along the side from `x` to an exit plus that exit's cost.
    fn cheapest(&self, x: f32) -> f32 {
        let i = self.along.partition_point(|&a| a <= x);
        let left = if i > 0 { x + self.before[i - 1] } else { f32::INFINITY };
        let right = if i < self.along.len() { self.after[i] - x } else { f32::INFINITY };
        left.min(right)
    }
}

impl Reach {
    /// `exits`: the side, the point and what entering there costs.
    fn new(exits: impl Iterator<Item = (Side, Point, f32)>) -> Self {
        // By side: where it runs, then each exit's place along it and cost.
        type Exits = (Side, f32, Vec<(f32, f32)>);
        let mut by_side: Vec<Exits> = Vec::new();
        for (side, p, cost) in exits {
            let (at, along) = match side {
                Side::Top | Side::Bottom => (p.y, p.x),
                Side::Left | Side::Right => (p.x, p.y),
            };
            match by_side.iter_mut().find(|s| s.0 == side) {
                Some(s) => s.2.push((along, cost)),
                None => by_side.push((side, at, vec![(along, cost)])),
            }
        }
        let sides = by_side
            .into_iter()
            .map(|(side, at, mut exits)| {
                exits.sort_by(|a, b| a.0.total_cmp(&b.0));
                let along: Vec<f32> = exits.iter().map(|e| e.0).collect();
                let before = exits
                    .iter()
                    .scan(f32::INFINITY, |least, &(a, c)| {
                        *least = least.min(c - a);
                        Some(*least)
                    })
                    .collect();
                let mut after: Vec<f32> = exits
                    .iter()
                    .rev()
                    .scan(f32::INFINITY, |least, &(a, c)| {
                        *least = least.min(a + c);
                        Some(*least)
                    })
                    .collect();
                after.reverse();
                ReachSide { side, at, along, before, after }
            })
            .collect();
        Self { sides }
    }

    /// The least a route from `p`, arriving there heading `d`, still costs to an exit: its
    /// length, the exit's cost and its bends, the one into the exit included. A route arrives
    /// at an exit heading into its side, or bends there; one heading the other way bends
    /// twice, as does one that has yet to come round to the outside of the side or across to
    /// its exits.
    fn least(&self, p: Point, d: Dir) -> f32 {
        self.sides
            .iter()
            .map(|s| {
                let (side, at) = (s.side, s.at);
                let (lo, hi) = (s.along[0], s.along[s.along.len() - 1]);
                let inward = side.outward().opposite();
                let (across, along) = match side {
                    Side::Top | Side::Bottom => (p.y, p.x),
                    Side::Left | Side::Right => (p.x, p.y),
                };
                // On the outside of the exits' line, or on it.
                let outside = match side {
                    Side::Top | Side::Left => across <= at + SAME,
                    Side::Bottom | Side::Right => across >= at - SAME,
                };
                let within = along >= lo - SAME && along <= hi + SAME;
                let turns = match () {
                    _ if d == inward => 0.0,
                    _ if d == inward.opposite() => 2.0,
                    _ => 1.0,
                };
                // Heading along the side, away from its exits: round, back and in.
                let away = match d {
                    Dir::East | Dir::South => along > hi + SAME,
                    Dir::West | Dir::North => along < lo - SAME,
                };
                let bends = match () {
                    _ if !outside => f32::max(turns, 2.0),
                    _ if turns == 0.0 && !within => 2.0,
                    _ if turns == 1.0 && away => 3.0,
                    _ => turns,
                };
                (across - at).abs() + s.cheapest(along) + bends * BEND
            })
            .fold(f32::INFINITY, f32::min)
    }
}

/// A route found on the grid: its points, the grid vertices it passes and the sides it leaves
/// and enters by.
type Found = (Vec<Point>, Vec<usize>, (Side, Side));

/// The ports earlier lines took, by box and side, as their place along the side.
type Ports = HashMap<(usize, Side), Vec<f32>>;

/// What a port at `at` along side `side` of box `b` costs for the ports already taken there.
fn crowd(ports: &Ports, b: usize, side: Side, at: f32) -> f32 {
    ports.get(&(b, side)).map_or(0.0, |taken| {
        taken.iter().map(|&p| CROWD * (1.0 - (at - p).abs() / CROWD_RANGE).max(0.0)).sum()
    })
}

/// Hashes grid indices (vertices, states, stretches) by one multiplication: they need no
/// protection against chosen keys, and the default hasher would cost more than the search.
#[derive(Clone, Copy, Default)]
struct IndexHasher(u64);

impl std::hash::Hasher for IndexHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

/// A map from grid indices: as large as what was stored, not as the grid.
type IndexMap<V> = HashMap<usize, V, std::hash::BuildHasherDefault<IndexHasher>>;

/// What the search for a state of the grid keeps: in which search it was last reached and
/// whether it is a start there (`round`, the start in its top bit), its cheapest cost then and
/// where from.
#[derive(Clone, Copy, Default)]
struct Slot {
    round: u32,
    best: f32,
    came: u32,
}

/// What the search for a route keeps of the states it reached, one slot per state of the
/// grid, kept from one route to the next: a new search only counts up its round, so that
/// the slots of earlier searches read as unreached without being cleared.
#[derive(Default)]
struct Search {
    slots: Vec<Slot>,
    round: u32,
}

impl Search {
    /// No state came from another.
    const NONE: u32 = u32::MAX;
    /// The bit of [`Slot::round`] that marks a start.
    const START: u32 = 1 << 31;

    /// Starts a new search over `states` states.
    fn begin(&mut self, states: usize) {
        if self.slots.len() != states || self.round + 1 == Self::START {
            self.slots = vec![Slot::default(); states];
            self.round = 0;
        }
        self.round += 1;
    }

    fn slot(&self, state: usize) -> Option<&Slot> {
        self.slots.get(state).filter(|s| s.round & !Self::START == self.round)
    }

    fn slot_mut(&mut self, state: usize) -> &mut Slot {
        let round = self.round;
        let slot = &mut self.slots[state];
        if slot.round & !Self::START != round {
            *slot = Slot { round, best: f32::INFINITY, came: Self::NONE };
        }
        slot
    }

    fn best(&self, state: usize) -> Option<f32> {
        self.slot(state).map(|s| s.best)
    }

    fn set_best(&mut self, state: usize, cost: f32) {
        self.slot_mut(state).best = cost;
    }

    fn came(&self, state: usize) -> Option<usize> {
        self.slot(state).filter(|s| s.came != Self::NONE).map(|s| s.came as usize)
    }

    fn set_start(&mut self, state: usize) {
        self.slot_mut(state).round |= Self::START;
    }

    fn is_start(&self, state: usize) -> bool {
        self.slot(state).is_some_and(|s| s.round & Self::START != 0)
    }
}

/// What earlier routes take of each stretch of the grid (by [`Grid::stretch`]), one entry
/// per stretch: a lookup costs no more than reading it, as the search does for every step.
struct Used {
    /// How many routes run along it.
    lines: Vec<u32>,
    /// What running along it costs for labels that stay, where the end labels of earlier
    /// routes go and for crossing lines that stay ([`CROSSING`]).
    labels: Vec<f32>,
    /// Of `labels`, what the end labels at each box cost ([`Rooms::zones`]): a route to or from
    /// that box does not pay it, since the lines that meet a box side by side are spread so
    /// that their labels fit between them ([`nudge`]).
    ends: IndexMap<IndexMap<f32>>,
}

impl Used {
    fn new(grid: &Grid) -> Self {
        let stretches = 2 * grid.cells.len();
        Self { lines: vec![0; stretches], labels: vec![0.0; stretches], ends: IndexMap::default() }
    }

    /// Adds what running through `zone` costs for labels, as the end labels at box `b` where
    /// there is one.
    fn mark(&mut self, grid: &Grid, zone: Rect, b: Option<usize>) {
        let labels = &mut self.labels;
        grid.mark(zone, THROUGH_LABEL, |stretch, cost| labels[stretch] += cost);
        if let Some(b) = b {
            let ends = self.ends.entry(b).or_default();
            grid.mark(zone, THROUGH_LABEL, |stretch, cost| {
                *ends.entry(stretch).or_default() += cost
            });
        }
    }

    /// What running along `stretch` costs for labels, on a route between the boxes whose end
    /// labels `own` holds.
    fn labels(&self, stretch: usize, own: &[&IndexMap<f32>]) -> f32 {
        let all = self.labels[stretch];
        if all <= 0.0 {
            return 0.0;
        }
        let own: f32 = own.iter().map(|costs| costs.get(&stretch).copied().unwrap_or(0.0)).sum();
        (all - own).max(0.0)
    }
}

/// The cheapest route for `request`, around what earlier routes took (`used`).
fn shortest(
    grid: &Grid,
    boxes: &[Rect],
    request: Request,
    used: &Used,
    ports: &Ports,
    dividers: &[(usize, f32)],
    search: &mut Search,
) -> Option<Found> {
    let dividers_of =
        |b: usize| dividers.iter().filter(|d| d.0 == b).map(|d| d.1).collect::<Vec<f32>>();
    let (source_dividers, target_dividers) =
        (dividers_of(request.source), dividers_of(request.target));
    let (source, target) = (boxes[request.source], boxes[request.target]);
    if request.source == request.target
        || source.contains_rect(&target)
        || target.contains_rect(&source)
    {
        return None;
    }
    // Boxes around either end (packages, components, nodes) may be crossed.
    let passable: Vec<u32> = (0..boxes.len())
        .filter(|&b| b != request.source && b != request.target)
        .filter(|&b| boxes[b].contains_rect(&source) || boxes[b].contains_rect(&target))
        .map(|b| b as u32)
        .collect();
    let blocked = |list: &[u32]| list.iter().any(|b| !passable.contains(b));

    // Facing sides that are shut lift the restriction.
    let anywhere = |search: &mut Search| {
        let request = Request { facing: false, ..request };
        shortest(grid, boxes, request, used, ports, dividers, search)
    };
    let (source_sides, target_sides) = request.sides(source, target);

    // States are (vertex, direction of arrival); the goal is one state past the target's
    // exits, reached through any of them.
    let goal = grid.cells.len() * 4;
    // Each with what its distance from the middle of its side costs.
    let exits: Vec<(usize, Side, Point, f32)> = target_sides
        .iter()
        .flat_map(|&side| {
            side.ports(target, grid, &target_dividers).into_iter().map(move |(port, exit, off)| {
                let cost = off * OFF_MIDDLE + crowd(ports, request.target, side, side.along(port));
                (grid.vertex(exit), side, port, cost)
            })
        })
        .filter(|&(v, _, _, _)| !blocked(grid.cell(v)))
        .collect();
    // Leaving or entering a node through a text costs as running through it.
    let stub = |v: usize| MARGIN * (1.0 + grid.text_cells[v]);
    if exits.is_empty() {
        return if request.facing { anywhere(search) } else { None };
    }
    // The exits by their vertex, to find those at a vertex by a binary search; and by their
    // side, for what is left of a route at least (the heuristic of the search).
    let mut exits_at: Vec<(usize, usize)> =
        exits.iter().enumerate().map(|(k, &(e, ..))| (e, k)).collect();
    exits_at.sort_unstable();
    let reach =
        Reach::new(exits.iter().map(|&(e, side, _, cost)| (side, grid.point(e), cost + stub(e))));
    let heuristic =
        |(i, j): (usize, usize), d: Dir| reach.least(Point::new(grid.xs[i], grid.ys[j]), d);
    search.begin(goal);
    // The goal states, one per exit.
    let mut done_best: Vec<Option<f32>> = vec![None; exits.len()];
    let mut done_came: Vec<usize> = vec![0; exits.len()];
    let mut queue = BinaryHeap::new();
    let mut starts: HashMap<usize, (Side, Point)> = HashMap::new();
    for side in source_sides {
        for (port, exit, off) in side.ports(source, grid, &source_dividers) {
            let v = grid.vertex(exit);
            if blocked(grid.cell(v)) {
                continue;
            }
            let state = v * 4 + side.outward().index();
            let cost =
                stub(v) + off * OFF_MIDDLE + crowd(ports, request.source, side, side.along(port));
            if search.best(state).is_some_and(|b| b <= cost) {
                continue;
            }
            search.set_best(state, cost);
            search.set_start(state);
            starts.insert(state, (side, port));
            let at = (v % grid.nx(), v / grid.nx());
            queue.push(Entry {
                estimate: cost + heuristic(at, side.outward()),
                cost,
                state: state as u32,
            });
        }
    }
    // The end labels at the line's own boxes, which it does not pay for.
    let own: Vec<&IndexMap<f32>> =
        [request.source, request.target].iter().filter_map(|b| used.ends.get(b)).collect();
    let mut finish = None;
    while let Some(Entry { cost, state, .. }) = queue.pop() {
        let state = state as usize;
        if state >= goal {
            finish = Some(state - goal);
            break;
        }
        if search.best(state).is_some_and(|b| cost > b + 1e-3) {
            continue;
        }
        let (v, arrived) = (state / 4, Dir::ALL[state % 4]);
        let (i, j) = (v % grid.nx(), v / grid.nx());
        // Turning right after leaving the source.
        let short_start = request.markers[0] && search.is_start(state);
        let first = exits_at.partition_point(|&(e, _)| e < v);
        for &(_, k) in exits_at[first..].iter().take_while(|&&(e, _)| e == v) {
            let (e, side, _, off) = exits[k];
            let inward = side.outward().opposite();
            let bend = match () {
                _ if arrived == inward => 0.0,
                _ if request.markers[1] => BEND + SHORT_END,
                _ => BEND,
            };
            let total = cost + stub(e) + off + bend;
            if done_best[k].is_none_or(|b| total < b) {
                done_best[k] = Some(total);
                done_came[k] = state;
                queue.push(Entry { estimate: total, cost: total, state: (goal + k) as u32 });
            }
        }
        for d in Dir::ALL {
            if d == arrived.opposite() {
                continue;
            }
            let Some(Step { to: w, at, through, text, stretch, length, hugs }) =
                grid.step(v, (i, j), d)
            else {
                continue;
            };
            if blocked(through) || blocked(grid.cell(w)) {
                continue;
            }
            let shared = used.lines[stretch] as f32;
            let labels = used.labels(stretch, &own);
            let step = length * (1.0 + if hugs { HUG } else { 0.0 } + SHARED * shared + text)
                + labels
                + match () {
                    _ if d == arrived => 0.0,
                    _ if short_start => BEND + SHORT_END,
                    _ => BEND,
                };
            let next = w * 4 + d.index();
            let total = cost + step;
            let slot = search.slot_mut(next);
            if total < slot.best - 1e-3 {
                (slot.best, slot.came) = (total, state as u32);
                queue.push(Entry {
                    estimate: total + heuristic(at, d),
                    cost: total,
                    state: next as u32,
                });
            }
        }
    }
    let Some(exit) = finish else {
        return if request.facing { anywhere(search) } else { None };
    };
    let (_, entered, end_port, _) = exits[exit];
    let mut states = vec![done_came[exit]];
    while let Some(previous) = search.came(*states.last().expect("not empty")) {
        states.push(previous);
    }
    states.reverse();
    let (left, start_port) = starts[&states[0]];
    let vertices: Vec<usize> = states.iter().map(|s| s / 4).collect();
    let mut points = vec![start_port];
    points.extend(vertices.iter().map(|&v| grid.point(v)));
    points.push(end_port);
    Some((straighten(points), vertices, (left, entered)))
}

/// Longest middle stretch of a Z-shaped route that [`unjog`] straightens.
const JOG: f32 = 40.0;

/// A Z-shaped route with a short middle stretch, between boxes that face each other with an
/// overlap, made a straight line where one fits through the overlap, halfway between the boxes'
/// middles where it can, and not at the height of a compartment separator of either box.
fn unjog(
    points: Vec<Point>,
    boxes: &[Rect],
    request: Request,
    dividers: &[(usize, f32)],
) -> Vec<Point> {
    let [a, b, c, d] = points[..] else { return points };
    let vertical = (a.x - b.x).abs() < SAME && (c.x - d.x).abs() < SAME;
    let horizontal = (a.y - b.y).abs() < SAME && (c.y - d.y).abs() < SAME;
    let (source, target) = (boxes[request.source], boxes[request.target]);
    let (s, t) = (source.center(), target.center());
    let (lo, hi, at, jog) = if vertical {
        (source.x.max(target.x), source.right().min(target.right()), (s.x + t.x) / 2.0, b.x - c.x)
    } else if horizontal {
        (source.y.max(target.y), source.bottom().min(target.bottom()), (s.y + t.y) / 2.0, b.y - c.y)
    } else {
        return points;
    };
    let (lo, hi) = (lo + PORT_INSET, hi - PORT_INSET);
    if jog.abs() > JOG || lo > hi {
        return points;
    }
    let at = at.clamp(lo, hi);
    let on_divider = |&(b, y): &(usize, f32)| {
        (b == request.source || b == request.target) && (at - y).abs() < DIVIDER_ROOM - SAME
    };
    if horizontal && dividers.iter().any(on_divider) {
        return points;
    }
    let (from, to) = if vertical {
        (Point::new(at, a.y), Point::new(at, d.y))
    } else {
        (Point::new(a.x, at), Point::new(d.x, at))
    };
    // Boxes around an end are crossed anyway.
    let free = boxes.iter().enumerate().all(|(i, r)| {
        i == request.source
            || i == request.target
            || r.contains_rect(&source)
            || r.contains_rect(&target)
            || !orthogonal_hits(from, to, r.inflate(MARGIN / 2.0 - 1.0))
    });
    if free { vec![from, to] } else { points }
}

/// How long the last stretch of a route into a node is where there is room: clearly longer
/// than an arrowhead or triangle, and no mere hook at the node.
const END_STRETCH: f32 = 30.0;

/// `points` with the bends next to either end moved away from the node where the stretch into
/// it is shorter than [`END_STRETCH`]: up to half way to the bend before, or, for a route with
/// one bend, by sliding the port at the other node along its side, clear of its `dividers`.
fn lengthen_ends(
    points: Vec<Point>,
    boxes: &[Rect],
    request: Request,
    dividers: &[(usize, f32)],
) -> Vec<Point> {
    let points = lengthen_end(points, boxes, request.source, request.target, dividers);
    let mut back: Vec<Point> = points.into_iter().rev().collect();
    back = lengthen_end(back, boxes, request.target, request.source, dividers);
    back.reverse();
    back
}

/// [`lengthen_ends`] for the last stretch of `points`, which run from box `from` to box `to`.
fn lengthen_end(
    points: Vec<Point>,
    boxes: &[Rect],
    from: usize,
    to: usize,
    dividers: &[(usize, f32)],
) -> Vec<Point> {
    let n = points.len();
    if n < 3 {
        return points;
    }
    let (tip, bend, before) = (points[n - 1], points[n - 2], points[n - 3]);
    let len = tip.distance(bend);
    if !(1e-3..END_STRETCH).contains(&len) {
        return points;
    }
    // Away from the node.
    let u = ((bend.x - tip.x) / len, (bend.y - tip.y) / len);
    let along = |a: Point, b: Point| (b.x - a.x) * u.0 + (b.y - a.y) * u.1;
    let mut wanted = END_STRETCH;
    if n == 3 {
        // The port at the other node slides along its side, clear of the corners.
        let r = boxes[from];
        let (lo, hi) = if u.0.abs() > 0.5 { (r.x, r.right()) } else { (r.y, r.bottom()) };
        let inset = SLIDE_INSET.min((hi - lo) / 4.0);
        let at = if u.0.abs() > 0.5 { before.x } else { before.y };
        let sign = if u.0 + u.1 > 0.0 { 1.0 } else { -1.0 };
        let room = if sign > 0.0 { hi - inset - at } else { at - (lo + inset) };
        wanted = wanted.min(len + room.max(0.0));
        // Sliding down the left or right side, the port keeps clear of the compartment
        // separators there: past one where the side has room, else short of it.
        if u.0.abs() <= 0.5 {
            let by = wanted - len;
            let target = at + sign * by;
            let near = dividers
                .iter()
                .filter(|d| d.0 == from)
                .map(|d| d.1)
                .find(|&d| (target - d).abs() < DIVIDER_ROOM - SAME);
            if let Some(d) = near {
                let past = (d + sign * DIVIDER_ROOM - at) * sign;
                let short = (d - sign * DIVIDER_ROOM - at) * sign;
                wanted = len + if past <= room { past } else { short };
            }
        }
    } else {
        // Sharing the way with the stretch before the bends, if that runs the same way.
        let earlier = along(before, points[n - 4]);
        if earlier > 0.0 {
            wanted = wanted.min((len + earlier) / 2.0);
        }
    }
    let by = wanted - len;
    if by < 1.0 {
        return points;
    }
    let mut moved = points.clone();
    moved[n - 2] = bend.offset(u.0 * by, u.1 * by);
    moved[n - 3] = before.offset(u.0 * by, u.1 * by);
    let (source, target) = (boxes[from], boxes[to]);
    let free = boxes.iter().enumerate().all(|(i, r)| {
        let own = i == from || i == to;
        if !own && (r.contains_rect(&source) || r.contains_rect(&target)) {
            return true;
        }
        let r = if own { *r } else { r.inflate(MARGIN / 2.0 - 1.0) };
        !moved[n.saturating_sub(4)..].windows(2).any(|w| orthogonal_hits(w[0], w[1], r))
    });
    if free { moved } else { points }
}

/// `points` without those that do not turn the line.
fn straighten(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for p in points {
        if out.last().is_some_and(|q| (q.x - p.x).abs() < SAME && (q.y - p.y).abs() < SAME) {
            continue;
        }
        if out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let vertical = (a.x - b.x).abs() < SAME && (b.x - p.x).abs() < SAME;
            let horizontal = (a.y - b.y).abs() < SAME && (b.y - p.y).abs() < SAME;
            if vertical || horizontal {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// A stretch of a route: segment `k` of route `line`, at `level` (its y if horizontal, its x
/// if vertical) from `from` to `to` along it, and the room its line's labels take across it
/// ([`Rooms::across`]).
#[derive(Clone, Copy, Debug)]
struct Segment {
    line: usize,
    k: usize,
    level: f32,
    from: f32,
    to: f32,
    room: f32,
}

/// Spreads apart horizontal (or vertical) segments that lie on top of each other.
fn nudge(
    routes: &mut [Option<Vec<Point>>],
    sides: &[Option<(Side, Side)>],
    boxes: &[Rect],
    requests: &[Request],
    rooms: &[Rooms],
    horizontal: bool,
) {
    // Along and across the segments.
    let along = |p: Point| if horizontal { p.x } else { p.y };
    let across = |p: Point| if horizontal { p.y } else { p.x };
    let mut segments = Vec::new();
    for (line, route) in routes.iter().enumerate() {
        let Some(points) = route else { continue };
        for k in 0..points.len().saturating_sub(1) {
            let (a, b) = (points[k], points[k + 1]);
            if (across(a) - across(b)).abs() < SAME && (along(a) - along(b)).abs() >= SAME {
                let (from, to) = (along(a).min(along(b)), along(a).max(along(b)));
                let room = rooms.get(line).map_or(0.0, |r| r.across(k, points.len(), horizontal));
                segments.push(Segment { line, k, level: across(a), from, to, room });
            }
        }
    }
    // Whether a segment leaves or enters a node through the side it would move its port along.
    let at_port = |s: &Segment| {
        let (Some(points), Some((left, entered))) = (&routes[s.line], sides[s.line]) else {
            return false;
        };
        let along_side = |side: Side| matches!(side, Side::Left | Side::Right) == horizontal;
        (s.k == 0 && along_side(left)) || (s.k + 2 == points.len() && along_side(entered))
    };
    let ports: Vec<bool> = segments.iter().map(at_port).collect();
    let mut segments: Vec<(Segment, bool)> = segments.into_iter().zip(ports).collect();
    segments.sort_by(|a, b| a.0.level.total_cmp(&b.0.level).then(a.0.from.total_cmp(&b.0.from)));
    for (mut group, ports) in nudge_groups(&segments, true) {
        let spacing = if ports { PORT_SPACING } else { SPACING };
        let at = nudge_levels(routes, sides, boxes, requests, &mut group, ports, horizontal, true);
        // Where the bounds squeeze lines of the wider group closer than the plain spacing, they
        // are spread as if they had no labels: by the plain spacing, in the groups that
        // spacing makes. (A label beside them may still go to the other side of its line.)
        let roomy = ports && group.iter().any(|s| s.room > spacing);
        let mut levels = at.clone();
        levels.sort_by(f32::total_cmp);
        let closest = levels.windows(2).map(|w| w[1] - w[0]).fold(f32::INFINITY, f32::min);
        let placed = if !roomy || closest >= SPACING - SAME {
            vec![(group, at)]
        } else {
            let members: HashSet<(usize, usize)> = group.iter().map(|s| (s.line, s.k)).collect();
            let plain: Vec<(Segment, bool)> = segments
                .iter()
                .filter(|(s, _)| members.contains(&(s.line, s.k)))
                .copied()
                .collect();
            nudge_groups(&plain, false)
                .into_iter()
                .map(|(mut group, ports)| {
                    let at = nudge_levels(
                        routes, sides, boxes, requests, &mut group, ports, horizontal, false,
                    );
                    (group, at)
                })
                .collect()
        };
        for (group, at) in placed {
            for (s, target) in group.iter().zip(at) {
                let points = routes[s.line].as_mut().expect("grouped routes exist");
                for p in [s.k, s.k + 1] {
                    if horizontal {
                        points[p].y = target;
                    } else {
                        points[p].x = target;
                    }
                }
            }
        }
    }
}

/// The groups of `segments` (each with whether it is at a port, sorted by level) that
/// [`nudge`] spreads apart, each with whether one of it is at a port. Segments closer than
/// their spacing to one of a group along a common stretch join it; at ports the spacing is
/// wider, so that the labels at the ends fit between the lines, and with `roomy` wider still
/// where the labels beside them need more ([`Rooms`]). Only a stretch beside one of the group
/// counts, not one that merely lies within the group's reach: the stretches of one line that
/// meet at a bend are not side by side.
fn nudge_groups(segments: &[(Segment, bool)], roomy: bool) -> Vec<(Vec<Segment>, bool)> {
    let mut groups: Vec<(Vec<Segment>, bool)> = Vec::new();
    for &(s, port) in segments {
        let close = |(group, ports): &(Vec<Segment>, bool)| {
            group.iter().any(|g| {
                let gap = match () {
                    _ if !(port && *ports) => SPACING,
                    _ if roomy => PORT_SPACING.max(s.room).max(g.room),
                    _ => PORT_SPACING,
                };
                s.level - g.level < gap - SAME && s.from < g.to - 1.0 && s.to > g.from + 1.0
            })
        };
        match groups.iter_mut().rev().take(8).find(|g| close(g)) {
            Some((group, ports)) => {
                *ports = *ports || port;
                group.push(s);
            }
            None => groups.push((vec![s], port)),
        }
    }
    groups.retain(|g| g.0.len() > 1);
    groups
}

/// The levels [`nudge`] gives the segments of `group` (`ports` if one of them is at a port),
/// in the order it sorts them into: apart by the spacing, at ports with `roomy` by the room
/// their labels need, within the free space around them and the bounds of each.
#[allow(clippy::too_many_arguments)]
fn nudge_levels(
    routes: &[Option<Vec<Point>>],
    sides: &[Option<(Side, Side)>],
    boxes: &[Rect],
    requests: &[Request],
    group: &mut [Segment],
    ports: bool,
    horizontal: bool,
    roomy: bool,
) -> Vec<f32> {
    let across = |p: Point| if horizontal { p.y } else { p.x };
    // Lines that turn toward lower levels at their ends go first, so that they do not
    // cross the others where they leave the shared stretch.
    let turn = |s: &Segment| {
        let points = routes[s.line].as_ref().expect("grouped routes exist");
        let mut sum = 0.0;
        if s.k > 0 {
            sum += (across(points[s.k - 1]) - s.level).signum();
        }
        if s.k + 2 < points.len() {
            sum += (across(points[s.k + 2]) - s.level).signum();
        }
        sum
    };
    group.sort_by(|a, b| {
        turn(a).total_cmp(&turn(b)).then(a.level.total_cmp(&b.level)).then(a.line.cmp(&b.line))
    });
    let level = group.iter().map(|s| s.level).sum::<f32>() / group.len() as f32;
    // The free space on either side: up to the nearest box that a stretch passes, on the
    // side of the stretches that pass it.
    let (mut low, mut high) = (f32::NEG_INFINITY, f32::INFINITY);
    for r in boxes {
        let (r_from, r_to) = if horizontal { (r.x, r.right()) } else { (r.y, r.bottom()) };
        let (r_low, r_high) = if horizontal { (r.y, r.bottom()) } else { (r.x, r.right()) };
        let passing: Vec<f32> = group
            .iter()
            .filter(|s| r_to > s.from + SAME && r_from < s.to - SAME)
            .map(|s| s.level)
            .collect();
        if passing.is_empty() {
            continue;
        }
        if passing.iter().all(|&l| r_high <= l + SAME) {
            low = low.max(r_high + MARGIN / 2.0);
        } else if passing.iter().all(|&l| r_low >= l - SAME) {
            high = high.min(r_low - MARGIN / 2.0);
        }
    }
    // At ports, the labels beside the lines need their room between them.
    let mut gaps: Vec<f32> = group
        .windows(2)
        .map(|w| match () {
            _ if !ports => SPACING,
            _ if roomy => PORT_SPACING.max(w[0].room).max(w[1].room),
            _ => PORT_SPACING,
        })
        .collect();
    let total: f32 = gaps.iter().sum();
    let mut start = level - total / 2.0;
    if high - low >= total {
        start = start.clamp(low, high - total);
    } else if high > low {
        let scale = (high - low) / total;
        gaps.iter_mut().for_each(|g| *g *= scale);
        start = low;
    }
    let offsets: Vec<f32> = std::iter::once(0.0)
        .chain(gaps.iter().scan(0.0, |at, g| {
            *at += g;
            Some(*at)
        }))
        .collect();
    // A stretch that starts or ends at a port moves the port along its side, so it stays
    // within that side.
    let bounds: Vec<(f32, f32)> = group
        .iter()
        .map(|s| {
            // Clear of the boxes it passes, on the side it passes them.
            let (mut lo, mut hi) = (f32::NEG_INFINITY, f32::INFINITY);
            for r in boxes {
                let (r_from, r_to) = if horizontal { (r.x, r.right()) } else { (r.y, r.bottom()) };
                let (r_low, r_high) = if horizontal { (r.y, r.bottom()) } else { (r.x, r.right()) };
                if r_to <= s.from + SAME || r_from >= s.to - SAME {
                    continue;
                }
                if r_high <= s.level + SAME {
                    lo = lo.max(r_high + MARGIN / 2.0);
                } else if r_low >= s.level - SAME {
                    hi = hi.min(r_low - MARGIN / 2.0);
                }
            }
            let Some((left, entered)) = sides[s.line] else { return (lo, hi) };
            let request = requests[s.line];
            let last = routes[s.line].as_ref().map_or(0, |p| p.len().saturating_sub(2));
            for (at_end, side, rect) in [
                (s.k == 0, left, boxes[request.source]),
                (s.k == last, entered, boxes[request.target]),
            ] {
                if at_end && matches!(side, Side::Left | Side::Right) == horizontal {
                    let (a, b) =
                        if horizontal { (rect.y, rect.bottom()) } else { (rect.x, rect.right()) };
                    // Sides too short for the inset, like a fork's, keep the port in the
                    // middle.
                    let (a, b) = if b - a > 2.0 * PORT_INSET {
                        (a + PORT_INSET, b - PORT_INSET)
                    } else {
                        ((a + b) / 2.0, (a + b) / 2.0)
                    };
                    (lo, hi) = (lo.max(a), hi.min(b));
                }
            }
            if lo > hi { ((lo + hi) / 2.0, (lo + hi) / 2.0) } else { (lo, hi) }
        })
        .collect();
    // Each as close to its place as the others' spacing and its bounds allow: pushed down
    // past the one before, then up below the one after.
    let mut at: Vec<f32> = offsets.iter().map(|o| start + o).collect();
    for i in 0..at.len() {
        let after = if i > 0 { at[i - 1] + gaps[i - 1] } else { f32::NEG_INFINITY };
        at[i] = at[i].max(bounds[i].0).max(after);
    }
    for i in (0..at.len()).rev() {
        let before = if i + 1 < at.len() { at[i + 1] - gaps[i] } else { f32::INFINITY };
        at[i] = at[i].min(bounds[i].1).min(before).clamp(bounds[i].0, bounds[i].1);
    }
    at
}

/// What a label keeps across from its own line (4) and, further, from the next (10), so that
/// it reads as its own line's.
const LABEL_ROOM: f32 = 14.0;

/// How many rows a transition's label takes: `trigger [guard] / effect`, the guard and effect
/// on a second row when there is a trigger (as [`crate::scene`] draws it); none for lines of
/// other kinds.
fn transition_rows(kind: &ElementKind) -> f32 {
    let ElementKind::Transition(t) = kind else { return 0.0 };
    match () {
        _ if t.label().trim().is_empty() => 0.0,
        _ if t.trigger.trim().is_empty() || t.guard.trim().is_empty() => 1.0,
        _ => 2.0,
    }
}
/// Extra cost per unit of length of a stretch where the labels of a line routed before may go
/// ([`Rooms::zones`]): routes keep clear of them where a way around is not much longer.
const THROUGH_LABEL: f32 = 2.0;

/// The labels of a line that the layout places beside it ([`crate::labels`]), as the size
/// (width, height) of the largest at each place: the name (with its stereotypes, a
/// transition's `trigger [guard] / effect`) beside the middle stretch, the roles and
/// multiplicities beside the stretches at the source and the target end. Lines that run side
/// by side leave room for them between each other where they spread apart at a port.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rooms {
    pub name: (f32, f32),
    pub ends: [(f32, f32); 2],
}

impl Rooms {
    /// The labels of `edge` that the layout places: those not placed by hand.
    fn of(edge: &crate::scene::EdgeShape, measure: &dyn crate::scene::TextMeasure) -> Self {
        use crate::labels::LabelKind;
        let mut rooms = Self::default();
        for free in &edge.free_labels {
            let Some(lines) = edge.labels.get(free.index..free.index + free.lines) else {
                continue;
            };
            let width = lines
                .iter()
                .map(|l| crate::scene::label_width(&l.text, measure))
                .fold(0.0, f32::max);
            let height = lines.len() as f32 * crate::scene::LABEL_HEIGHT;
            let slot = match free.kind {
                LabelKind::Name | LabelKind::Keyword => &mut rooms.name,
                LabelKind::Role { source } | LabelKind::Multiplicity { source } => {
                    &mut rooms.ends[usize::from(!source)]
                }
            };
            *slot = (slot.0.max(width), slot.1.max(height));
        }
        rooms
    }

    /// Where the roles and multiplicities at the ends of a line through `points` may go, on
    /// either side of its end stretches: from the node to as far along as Astah puts a role
    /// ([`crate::scene`]), as far across as Astah puts them, whichever side the layout chooses
    /// ([`crate::labels`]); each with its end (0 at the source, 1 at the target). Lines routed
    /// later keep out of these where they can. (A name has no such zone: measured on the
    /// layout report's corpus, keeping lines off the middles of others made them cross more
    /// lines than the names it cleared.)
    fn zones(&self, points: &[Point]) -> Vec<(usize, Rect)> {
        // How far along and across from the end Astah puts the middle of a role.
        const ALONG: f32 = 27.0;
        const ACROSS: f32 = 18.0;
        let n = points.len();
        if n < 2 {
            return Vec::new();
        }
        let ends =
            [(self.ends[0], points[0], points[1]), (self.ends[1], points[n - 1], points[n - 2])];
        ends.into_iter()
            .enumerate()
            .filter(|&(_, ((w, _), tip, next))| w > 0.0 && tip.distance(next) > 1e-3)
            .map(|(end, ((w, h), tip, next))| {
                let d = tip.distance(next);
                let u = ((next.x - tip.x) / d, (next.y - tip.y) / d);
                let half_along = (u.0.abs() * w + u.1.abs() * h) / 2.0;
                let across = ACROSS + (u.1.abs() * w + u.0.abs() * h) / 2.0;
                let far = ALONG + half_along;
                let normal = (-u.1, u.0);
                let corner = |s: f32, t: f32| {
                    Point::new(tip.x + u.0 * s + normal.0 * t, tip.y + u.1 * s + normal.1 * t)
                };
                (end, Rect::from_corners(corner(0.0, -across), corner(far, across)))
            })
            .collect()
    }

    /// The room across segment `k` of a route with `points` points, which runs horizontally
    /// (`horizontal`) or vertically: what the labels beside it take, with [`LABEL_ROOM`]; none
    /// where no label stands beside it.
    fn across(&self, k: usize, points: usize, horizontal: bool) -> f32 {
        let size = |(w, h): (f32, f32)| {
            let size = if horizontal { h } else { w };
            if size > 0.0 { size + LABEL_ROOM } else { 0.0 }
        };
        let mut room: f32 = 0.0;
        if k + 1 == points / 2 {
            room = room.max(size(self.name));
        }
        if k == 0 {
            room = room.max(size(self.ends[0]));
        }
        if k + 2 == points {
            room = room.max(size(self.ends[1]));
        }
        room
    }
}

/// Routes lines just drawn or brought along, like [`route_lines`], except on use case and ER diagrams,
/// whose lines are drawn straight (on ER diagrams spread apart where they join the same two
/// nodes as another line), and on composite structure diagrams, whose connectors start at
/// ports half inside a class; Route lines still routes them on request.
pub fn route_new_lines(tx: &mut Tx<'_>, diagram: Id, edges: &[Id]) -> Result<usize> {
    match tx.model().element(diagram)?.kind().as_diagram() {
        Some(DiagramKind::EntityRelationship) => {
            crate::er_layout::spread_new_lines(tx, diagram, edges)?;
            return Ok(0);
        }
        Some(DiagramKind::UseCase) => return Ok(0),
        Some(kind) if kind.shows_parts() => return Ok(0),
        _ => {}
    }
    let edges = with_neighbours(tx.model(), diagram, edges);
    route_lines(tx, diagram, &edges)
}

/// Routes the edges `edges` of `diagram` around its nodes and makes them right-angled lines
/// that the router keeps (`Style::auto_route`). Edges from a node to itself, edges to or from
/// another edge, edges whose node contains the other end and those without a way through stay
/// as they are, as does everything on sequence diagrams. Returns how many were routed.
pub fn route_lines(tx: &mut Tx<'_>, diagram: Id, edges: &[Id]) -> Result<usize> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    if model.element(diagram)?.kind().as_diagram() == Some(DiagramKind::Sequence) {
        return Ok(0);
    }
    let mut boxes = Vec::new();
    let mut index: HashMap<Id, usize> = HashMap::new();
    let mut lollipops: HashSet<usize> = HashSet::new();
    for p in view.presentations() {
        let Shape::Node { bounds, .. } = p.shape else { continue };
        let kind = p.element.and_then(|e| model.get(e)).map(|e| e.kind());
        // Lines cross swimlanes freely.
        if matches!(kind, Some(ElementKind::Partition)) {
            continue;
        }
        let lollipop = p.style.iconic && matches!(kind, Some(ElementKind::Interface(_)));
        let side = crate::scene::LOLLIPOP_BOX;
        let rect = if lollipop { Rect::new(bounds.x, bounds.y, side, side) } else { bounds };
        if lollipop {
            lollipops.insert(boxes.len());
        }
        index.insert(p.id, boxes.len());
        boxes.push(rect);
    }
    // Widths as estimated, which is close enough to steer around texts and to leave room for
    // labels; heights of rows are as drawn.
    let measure = &crate::scene::ApproxMeasure;
    let scene = crate::scene::build_geometry(model, diagram, measure);
    let edge_rooms: HashMap<Id, Rooms> =
        scene.edges.iter().map(|e| (e.id, Rooms::of(e, measure))).collect();
    let mut requests = Vec::new();
    let mut rooms = Vec::new();
    let mut routed = Vec::new();
    for &edge in edges {
        let Some(p) = view.get(edge) else { continue };
        let Shape::Edge { source, target, .. } = &p.shape else { continue };
        // Shared generalizations run over their common line (`crate::shared`).
        if !p.style.shared.is_separate() {
            continue;
        }
        if let (Some(&s), Some(&t)) = (index.get(source), index.get(target))
            && s != t
        {
            let element = p.element.and_then(|e| model.get(e));
            // Realizing a circle is a plain line ([`crate::scene`]): it joins the circle where
            // it is nearest, rather than build a tree, and has no triangle to keep clear of.
            let to_lollipop = lollipops.contains(&t)
                && !element.is_some_and(|e| matches!(e.kind(), ElementKind::Dependency(_)));
            let facing = !to_lollipop
                && element.is_some_and(|e| {
                    matches!(e.kind(), ElementKind::Generalization(_) | ElementKind::Realization(_))
                });
            let mut markers = end_markers(element);
            if to_lollipop {
                markers[1] = false;
            }
            requests.push(Request { source: s, target: t, facing, markers });
            let mut room = edge_rooms.get(&edge).copied().unwrap_or_default();
            if room.name.0 <= 0.0 {
                // A transition's label placed by hand still takes the room its rows take.
                let rows = element.map_or(0.0, |e| transition_rows(e.kind()));
                let across = rows * crate::scene::LABEL_HEIGHT;
                room.name = (across, across);
            }
            rooms.push(room);
            routed.push(edge);
        }
    }
    // Nothing to route (shared trees, note anchors, self-loops): lines that stay swap ports
    // only with one routed now.
    if requests.is_empty() {
        return Ok(0);
    }
    // On activity diagrams lines keep off the texts outside nodes (pin names, object node
    // properties).
    let texts: Vec<Rect> =
        if model.element(diagram)?.kind().as_diagram().is_some_and(DiagramKind::is_activity) {
            scene.nodes.iter().flat_map(|n| n.outside()).collect()
        } else {
            Vec::new()
        };
    let dividers: Vec<(usize, f32)> = scene
        .nodes
        .iter()
        .filter_map(|n| Some((*index.get(&n.id)?, n.figure.dividers())))
        .flat_map(|(b, ys)| ys.iter().map(move |&y| (b, y)))
        .collect();
    // Lines keep clear of the loops of nodes to themselves, with their corners as drawn.
    let loops: Vec<(usize, Vec<Point>)> = view
        .presentations()
        .iter()
        .filter_map(|p| match &p.shape {
            Shape::Edge { source, target, waypoints, source_anchor, target_anchor, .. }
                if source == target =>
            {
                let &b = index.get(source)?;
                let r = boxes[b];
                let waypoints = if waypoints.is_empty() {
                    crate::scene::self_loop(r)
                } else {
                    waypoints.clone()
                };
                let corners = if p.style.line_shape == LineShape::RightAngle {
                    let from = crate::route::anchor_point(r, *source_anchor);
                    let to = crate::route::anchor_point(r, *target_anchor);
                    crate::route::orthogonalize(r, from, &waypoints, r, to)
                } else {
                    waypoints
                };
                Some((b, corners))
            }
            _ => None,
        })
        .collect();
    // Lines that stay as they are keep their ports: a line routed now takes others.
    let (stems, tree_lines) = trees(model, view, &index, &boxes);
    let routing: HashSet<Id> = routed.iter().copied().collect();
    let taken: Vec<(usize, Point)> = view
        .presentations()
        .iter()
        .filter(|p| !routing.contains(&p.id))
        .flat_map(|p| match &p.shape {
            Shape::Edge { source, target, source_anchor, target_anchor, .. }
                if source != target =>
            {
                vec![(*source, *source_anchor), (*target, *target_anchor)]
            }
            _ => Vec::new(),
        })
        .filter_map(|(node, anchor)| {
            let (&b, anchor) = (index.get(&node)?, anchor?);
            Some((b, crate::route::anchor_point(boxes[b], Some(anchor))))
        })
        .chain(stems)
        .collect();
    // Routed lines that stay, as drawn: a line routed now may swap ports with one (#78).
    let fixed: Vec<(Id, Request, Vec<Point>)> = view
        .presentations()
        .iter()
        .filter(|p| {
            !routing.contains(&p.id)
                && p.style.auto_route
                && p.style.line_shape == LineShape::RightAngle
                && p.style.shared.is_separate()
        })
        .filter_map(|p| {
            let Shape::Edge { source, target, waypoints, source_anchor, target_anchor, .. } =
                &p.shape
            else {
                return None;
            };
            let (&s, &t) = (index.get(source)?, index.get(target)?);
            if s == t {
                return None;
            }
            let from = crate::route::anchor_point(boxes[s], Some((*source_anchor)?));
            let to = crate::route::anchor_point(boxes[t], Some((*target_anchor)?));
            let mut points = vec![from];
            points.extend(waypoints.iter().copied());
            points.push(to);
            let element = p.element.and_then(|e| model.get(e));
            let request =
                Request { source: s, target: t, facing: false, markers: end_markers(element) };
            Some((p.id, request, points))
        })
        .collect();
    // The labels of the lines that stay which were placed by hand; not those of message arrows
    // along a line routed now, which move with it, nor those the layout places, which make way
    // for the lines routed now ([`crate::labels`]).
    let moves = |id: Id| {
        routing.contains(&id)
            || matches!(view.get(id).map(|p| &p.shape), Some(Shape::Arrow { link, .. }) if routing.contains(link))
    };
    let labels: Vec<Rect> = scene
        .edges
        .iter()
        .filter(|e| !moves(e.id))
        .flat_map(|e| {
            let free =
                |k: usize| e.free_labels.iter().any(|f| (f.index..f.index + f.lines).contains(&k));
            e.labels.iter().enumerate().filter(move |&(k, _)| !free(k)).map(|(_, l)| l)
        })
        .filter(|l| !l.text.trim().is_empty())
        .map(|l| crate::labels::label_rect(l, measure))
        .collect();
    // The segments of the lines that stay, which lines routed now cross where they must; not
    // those of shared trees, which they keep off anyway (`tree_lines`), the more so as a tree's
    // common line may still lie where it was before the nodes moved.
    let crossed: Vec<(Point, Point)> = scene
        .edges
        .iter()
        .filter(|e| !moves(e.id))
        .filter(|e| view.get(e.id).is_some_and(|p| p.style.shared.is_separate()))
        .flat_map(|e| e.points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>())
        .collect();
    let around = Around {
        texts: &texts,
        lines: &tree_lines,
        labels: &labels,
        loops: &loops,
        taken: &taken,
        dividers: &dividers,
        crossed: &crossed,
    };
    let mut routes = route_around(&boxes, &around, &requests, &rooms);
    // The new lines and those that stay, to swap ports between them where they cross.
    let movable = routes.len();
    routes.extend(fixed.iter().map(|(_, _, points)| Some(points.clone())));
    let all: Vec<Request> = requests.iter().copied().chain(fixed.iter().map(|f| f.1)).collect();
    let sides: Vec<Option<(Side, Side)>> = routes
        .iter()
        .zip(&all)
        .map(|(route, r)| {
            let points = route.as_ref().filter(|p| p.len() >= 2)?;
            let end = |b: usize, p: Point| on_side(boxes[b], p).0;
            Some((end(r.source, points[0]), end(r.target, points[points.len() - 1])))
        })
        .collect();
    uncross(&mut routes, &sides, &boxes, &all, &dividers, movable);
    let moved: Vec<(Id, Request, Vec<Point>)> = fixed
        .into_iter()
        .zip(routes.drain(movable..))
        .filter_map(|((id, request, before), after)| {
            after.filter(|p| *p != before).map(|p| (id, request, p))
        })
        .collect();
    // The line through `points`, its ends anchored where they meet the boxes.
    let set_route = |tx: &mut Tx<'_>, edge: Id, request: &Request, points: &[Point]| {
        let n = points.len();
        let anchors = (
            Some(clamped_relative(boxes[request.source], points[0])),
            Some(clamped_relative(boxes[request.target], points[n - 1])),
        );
        tx.set_route(diagram, edge, points[1..n - 1].to_vec(), anchors)
    };
    let mut count = 0;
    for ((edge, request), points) in routed.into_iter().zip(requests).zip(routes) {
        let Some(points) = points.filter(|p| p.len() >= 2) else { continue };
        set_route(tx, edge, &request, &points)?;
        tx.update_presentation(diagram, edge, |p| {
            p.style.line_shape = LineShape::RightAngle;
            p.style.auto_route = true;
        })?;
        count += 1;
    }
    for (edge, request, points) in moved {
        set_route(tx, edge, &request, &points)?;
    }
    Ok(count)
}

/// The shared generalization trees of `view`: where they leave their general elements (box
/// index and point, middle of the side the tree runs to) and a port's spacing to either side,
/// which the triangle takes, and where they reach their specific ones: other lines keep their
/// ends clear of these. Also the stretches of the trees' lines, widened so that other lines
/// keep a port's spacing from them.
fn trees(
    model: &Model,
    view: &View,
    index: &HashMap<Id, usize>,
    boxes: &[Rect],
) -> (Vec<(usize, Point)>, Vec<Rect>) {
    let rects: HashMap<Id, Rect> = index.iter().map(|(&id, &b)| (id, boxes[b])).collect();
    let mut common = crate::shared::common_lines(model, view, &rects);
    // The middles of the sides a tree leaves its general (`r`) and reaches a specific (`q`)
    // by, and the way across a port's spacing from the first.
    let sides_of = |r: Rect, q: Rect, vertical: bool| {
        if vertical {
            let below = q.center().y > r.center().y;
            let (y, z) = if below { (r.bottom(), q.y) } else { (r.y, q.bottom()) };
            (Point::new(r.center().x, y), Point::new(q.center().x, z), (PORT_SPACING, 0.0))
        } else {
            let right = q.center().x > r.center().x;
            let (x, z) = if right { (r.right(), q.x) } else { (r.x, q.right()) };
            (Point::new(x, r.center().y), Point::new(z, q.center().y), (0.0, PORT_SPACING))
        }
    };
    // A common line kept from before the nodes moved (as while arranging, before the trees
    // are drawn anew) that no longer runs between a general and its specifics goes where the
    // trees are drawn anew: other lines keep off that, not off the old one.
    let mut groups: HashMap<crate::shared::Group, (Rect, Vec<Rect>, bool)> = HashMap::new();
    for p in view.presentations().iter().filter(|p| !p.style.shared.is_separate()) {
        let Some((general, specific)) = crate::shared::ends(model, view, p) else { continue };
        let (Some(&r), Some(&q)) = (rects.get(&general), rects.get(&specific)) else { continue };
        let Some(key) = crate::shared::group(model, view, p) else { continue };
        let Some(&at) = common.get(&key) else { continue };
        let vertical = p.style.shared != SharedStyle::Horizontal;
        let (stem, end, _) = sides_of(r, q, vertical);
        let (a, b) = if vertical { (stem.y, end.y) } else { (stem.x, end.x) };
        let between = at >= a.min(b) - SAME && at <= a.max(b) + SAME;
        let group = groups.entry(key).or_insert((r, Vec::new(), true));
        group.1.push(q);
        group.2 &= between;
    }
    for (key, (general, specifics, between)) in groups {
        if !between {
            common.insert(key, crate::shared::default_line(general, &specifics, key.1));
        }
    }
    let mut stems = Vec::new();
    let mut lines = Vec::new();
    for p in view.presentations().iter().filter(|p| !p.style.shared.is_separate()) {
        let Some((general, specific)) = crate::shared::ends(model, view, p) else { continue };
        let (Some(&g), Some(&s)) = (index.get(&general), index.get(&specific)) else { continue };
        let (r, q) = (boxes[g], boxes[s]);
        let vertical = p.style.shared != SharedStyle::Horizontal;
        let (stem, end, along) = sides_of(r, q, vertical);
        stems.extend([
            (g, stem),
            (g, stem.offset(-along.0, -along.1)),
            (g, stem.offset(along.0, along.1)),
            (s, end),
        ]);
        if let Some(&at) = crate::shared::group(model, view, p).and_then(|k| common.get(&k)) {
            let mut points = vec![end];
            points.extend(crate::shared::waypoints(end, stem, at, p.style.shared));
            points.push(stem);
            let wide = 2.0 * PORT_SPACING - TEXT_MARGIN;
            lines.extend(points.windows(2).map(|w| Rect::from_corners(w[0], w[1]).inflate(wide)));
        }
    }
    (stems, lines)
}

/// The edges of `diagram` that the router keeps and that need a new route after an edit:
/// new ones, those whose end nodes moved or changed size, those that now run through a
/// node that moved or appeared, and bent ones that a node moved away from: its margin
/// reached their route or their end nodes, so it may have made them go around it (#76).
/// `before` holds the node bounds and the routed edges of the diagram before the edit (see
/// [`snapshot`]).
pub fn stale(tx: &Tx<'_>, diagram: Id, before: &Snapshot) -> Vec<Id> {
    let Some(view) = tx.model().view(diagram) else { return Vec::new() };
    let now = snapshot(tx.model(), diagram);
    let changed: Vec<(Id, Rect)> = now
        .nodes
        .iter()
        .filter(|(id, r)| before.nodes.get(id) != Some(r))
        .map(|(id, r)| (*id, *r))
        .collect();
    if changed.is_empty() && now.edges.iter().all(|e| before.edges.contains(e)) {
        return Vec::new();
    }
    let moved: HashSet<Id> = changed.iter().map(|(c, _)| *c).collect();
    view.presentations()
        .iter()
        .filter(|p| p.style.auto_route)
        .filter_map(|p| match &p.shape {
            Shape::Edge { source, target, waypoints, source_anchor, target_anchor, .. } => {
                let new = !before.edges.contains(&p.id);
                let ends = moved.contains(source) || moved.contains(target);
                // The line as drawn: from its end on the source node over its corners to its
                // end on the target node.
                let end = |node: &Id, anchor: Option<Point>| {
                    now.nodes.get(node).map(|&r| crate::route::anchor_point(r, anchor))
                };
                let mut path: Vec<Point> = Vec::with_capacity(waypoints.len() + 2);
                path.extend(end(source, *source_anchor));
                path.extend(waypoints.iter().copied());
                path.extend(end(target, *target_anchor));
                // A node that moved onto the line, judged by its stretches.
                let crossed = changed.iter().any(|(c, r)| {
                    c != source && c != target && {
                        let r = r.inflate(MARGIN / 2.0);
                        path.windows(2).any(|w| orthogonal_hits(w[0], w[1], r))
                    }
                });
                // A node that moved away from beside a bent line or from the margin of one of
                // its end nodes, where it shut sides the line could have used.
                let vacated = !waypoints.is_empty() && {
                    let ends: Vec<Rect> = [source, target]
                        .into_iter()
                        .filter_map(|n| now.nodes.get(n).map(|r| r.inflate(MARGIN)))
                        .collect();
                    changed.iter().any(|(c, _)| {
                        c != source
                            && c != target
                            && before.nodes.get(c).is_some_and(|old| {
                                let old = old.inflate(MARGIN);
                                path.windows(2).any(|w| orthogonal_hits(w[0], w[1], old))
                                    || ends.iter().any(|e| e.intersects(&old))
                            })
                    })
                };
                (new || ends || crossed || vacated).then_some(p.id)
            }
            _ => None,
        })
        .collect()
}

/// [`snapshot`]s of every diagram, to pass to [`follow`] after an edit.
pub fn snapshots(model: &umlcraft_model::Model) -> HashMap<Id, Snapshot> {
    model.views().map(|(diagram, _)| (diagram, snapshot(model, diagram))).collect()
}

/// Routes again what an edit made [`stale`] on the diagrams of `before`. Returns how many
/// lines were routed.
pub fn follow(tx: &mut Tx<'_>, before: &HashMap<Id, Snapshot>) -> Result<usize> {
    let mut count = 0;
    let mut diagrams: Vec<&Id> = before.keys().collect();
    diagrams.sort();
    for &diagram in diagrams {
        follow_loops(tx, diagram, &before[&diagram])?;
        let edges = stale(tx, diagram, &before[&diagram]);
        if !edges.is_empty() {
            let edges = with_neighbours(tx.model(), diagram, &edges);
            count += route_lines(tx, diagram, &edges)?;
        }
    }
    Ok(count)
}

/// `edges` and the lines the router keeps between the same two nodes as one of them, either
/// way: routed together they run apart, which a line routed alone cannot know of. Lines that
/// share only one node stay as they are, so that moving a node does not reroute every line
/// of its neighbours; the lines routed now keep off their ports.
pub fn with_neighbours(model: &umlcraft_model::Model, diagram: Id, edges: &[Id]) -> Vec<Id> {
    let Some(view) = model.view(diagram) else { return edges.to_vec() };
    let ends = |p: &umlcraft_model::Presentation| match &p.shape {
        Shape::Edge { source, target, .. } => Some((*source, *target)),
        _ => None,
    };
    // Each pair in one order, so that a line and the line back meet.
    let pair = |(s, t): (Id, Id)| if s <= t { (s, t) } else { (t, s) };
    let pairs: HashSet<(Id, Id)> =
        edges.iter().filter_map(|&e| ends(view.get(e)?)).map(pair).collect();
    let mut taken: HashSet<Id> = edges.iter().copied().collect();
    let mut result = edges.to_vec();
    for p in view.presentations() {
        let Some((s, t)) = ends(p) else { continue };
        let kept = p.style.auto_route && p.style.shared.is_separate() && s != t;
        if kept && pairs.contains(&pair((s, t))) && taken.insert(p.id) {
            result.push(p.id);
        }
    }
    result
}

/// How many rounds of loops around one corner [`follow_loops`] looks for.
const LOOP_ROUNDS: usize = 8;

/// Loops from a node to itself keep to their corner of the node: where the node moved or
/// changed size and the edit left its loop as it was, the loop moves as far as that corner,
/// and ends placed at the corner stay there.
fn follow_loops(tx: &mut Tx<'_>, diagram: Id, before: &Snapshot) -> Result<()> {
    let Some(view) = tx.model().view(diagram) else { return Ok(()) };
    let close = |a: Option<Point>, b: Point| {
        a.is_some_and(|a| (a.x - b.x).abs() < 0.001 && (a.y - b.y).abs() < 0.001)
    };
    let mut changes = Vec::new();
    for p in view.presentations() {
        let Shape::Edge { source, target, waypoints, source_anchor, target_anchor, .. } = &p.shape
        else {
            continue;
        };
        if source != target || before.loops.get(&p.id) != Some(waypoints) {
            continue;
        }
        let (Some(&old), Some(new)) =
            (before.nodes.get(source), view.get(*source).and_then(|n| n.bounds()))
        else {
            continue;
        };
        if old == new {
            continue;
        }
        let corner = crate::scene::loop_corner_of(old, waypoints);
        let dx = if matches!(corner, 0 | 1) { new.right() - old.right() } else { new.x - old.x };
        let dy = if matches!(corner, 1 | 2) { new.bottom() - old.bottom() } else { new.y - old.y };
        let points = waypoints.iter().map(|w| w.offset(dx, dy)).collect();
        // Ends placed at the corner, by a loop of any round there, stay at it.
        let placed = (0..LOOP_ROUNDS).map(|round| round * 4 + corner).find(|&slot| {
            let (from, to) = crate::scene::self_loop_anchors_at(old, slot);
            close(*source_anchor, from) && close(*target_anchor, to)
        });
        let anchors = match placed {
            Some(slot) => {
                let (from, to) = crate::scene::self_loop_anchors_at(new, slot);
                (Some(from), Some(to))
            }
            None => (*source_anchor, *target_anchor),
        };
        changes.push((p.id, points, anchors));
    }
    for (edge, points, anchors) in changes {
        tx.set_route(diagram, edge, points, anchors)?;
    }
    Ok(())
}

/// Whether the horizontal or vertical segment from `a` to `b` runs through `r`.
pub(crate) fn orthogonal_hits(a: Point, b: Point, r: Rect) -> bool {
    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
    let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
    x0 < r.right() && x1 > r.x && y0 < r.bottom() && y1 > r.y
}

/// The node bounds, the routed edges and the waypoints of the loops of a diagram, to tell
/// afterwards what an edit changed.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    nodes: HashMap<Id, Rect>,
    edges: HashSet<Id>,
    loops: HashMap<Id, Vec<Point>>,
}

pub fn snapshot(model: &umlcraft_model::Model, diagram: Id) -> Snapshot {
    let Some(view) = model.view(diagram) else { return Snapshot::default() };
    let mut snapshot = Snapshot::default();
    for p in view.presentations() {
        if let Shape::Edge { source, target, waypoints, .. } = &p.shape
            && source == target
        {
            snapshot.loops.insert(p.id, waypoints.clone());
        }
        match &p.shape {
            Shape::Node { bounds, .. } => {
                snapshot.nodes.insert(p.id, *bounds);
            }
            Shape::Edge { .. } if p.style.auto_route => {
                snapshot.edges.insert(p.id);
            }
            _ => {}
        }
    }
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(boxes: &[Rect], requests: &[Request]) -> Vec<Option<Vec<Point>>> {
        route_around(boxes, &Around::default(), requests, &[])
    }

    #[test]
    fn grid_lines_half_a_unit_apart_are_told_apart() {
        assert_eq!(line_index(&[72.5, 73.0], 73.0), 1);
        assert_eq!(line_index(&[72.5, 73.0], 72.5), 0);
        // The margin of one box runs at 72.5, the middle of the other at 73.
        let boxes = [Rect::new(84.5, 0.0, 40.0, 30.0), Rect::new(63.0, 100.0, 20.0, 30.0)];
        let routes =
            route(&boxes, &[Request { source: 0, target: 1, facing: false, markers: [false; 2] }]);
        assert!(routes[0].is_some());
    }

    /// Whether every segment is horizontal or vertical and stays outside every box but the
    /// ends (by at least half the margin).
    fn clear(points: &[Point], boxes: &[Rect], ends: [usize; 2]) -> bool {
        points.windows(2).all(|w| {
            let square = (w[0].x - w[1].x).abs() < SAME || (w[0].y - w[1].y).abs() < SAME;
            let free = boxes.iter().enumerate().all(|(i, r)| {
                ends.contains(&i) || !orthogonal_hits(w[0], w[1], r.inflate(MARGIN / 2.0 - 1.0))
            });
            square && free
        })
    }

    #[test]
    fn lines_keep_clear_of_a_loop() {
        // The boxes overlap narrowly at the corner of the first, where its loop is.
        let boxes = [Rect::new(0.0, 0.0, 100.0, 60.0), Rect::new(75.0, -150.0, 100.0, 60.0)];
        let requests = [Request { source: 0, target: 1, facing: false, markers: [false; 2] }];
        let lp = crate::scene::self_loop(boxes[0]);
        let area = Rect::from_corners(Point::new(80.0, -30.0), Point::new(130.0, 20.0));
        let crosses =
            |points: &[Point]| points.windows(2).any(|w| orthogonal_hits(w[0], w[1], area));
        let straight = route(&boxes, &requests);
        assert!(crosses(straight[0].as_ref().expect("routed")));
        let around = route_around(
            &boxes,
            &Around { loops: &[(0, lp)], ..Around::default() },
            &requests,
            &[],
        );
        let points = around[0].as_ref().expect("routed");
        assert!(!crosses(points) && clear(points, &boxes, [0, 1]), "{points:?}");
    }

    #[test]
    fn lines_at_a_port_leave_room_for_their_end_labels() {
        // Two lines from one wide box down to another, each with a role 120 wide at its end.
        let boxes = [Rect::new(0.0, 0.0, 400.0, 60.0), Rect::new(0.0, 200.0, 400.0, 60.0)];
        let request = Request { source: 0, target: 1, facing: false, markers: [false; 2] };
        let requests = [request, request];
        let apart = |routes: &[Option<Vec<Point>>]| {
            let end = |r: &Option<Vec<Point>>| *r.as_ref().expect("routed").last().unwrap();
            (end(&routes[0]).x - end(&routes[1]).x).abs()
        };
        let plain = apart(&route(&boxes, &requests));
        let role = Rooms { ends: [(0.0, 0.0), (120.0, 15.0)], ..Rooms::default() };
        let roomy = apart(&route_around(&boxes, &Around::default(), &requests, &[role, role]));
        assert!(plain < 120.0 && roomy >= 120.0 + LABEL_ROOM - SAME, "{plain} {roomy}");
    }

    #[test]
    fn end_label_zones_lie_on_either_side_of_the_end_stretches() {
        let rooms = Rooms { ends: [(0.0, 0.0), (60.0, 15.0)], ..Rooms::default() };
        let zones = rooms.zones(&[Point::new(100.0, 0.0), Point::new(100.0, 100.0)]);
        // Up from the target end to 27 and half the label's height, as far across either way
        // as 18 and half its width.
        let expected = Rect::from_corners(Point::new(52.0, 65.5), Point::new(148.0, 100.0));
        assert_eq!(zones.len(), 1);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let (end, z) = zones[0];
        assert_eq!(end, 1);
        assert!(
            close(z.x, expected.x)
                && close(z.y, expected.y)
                && close(z.right(), expected.right())
                && close(z.bottom(), expected.bottom()),
            "{z:?}"
        );
    }

    #[test]
    fn a_line_keeps_off_the_labels_of_a_line_that_stays() {
        let boxes = [Rect::new(0.0, 0.0, 100.0, 60.0), Rect::new(400.0, 0.0, 100.0, 60.0)];
        let requests = [Request { source: 0, target: 1, facing: false, markers: [false; 2] }];
        // A long label right on the straight way between the boxes.
        let label = Rect::new(150.0, 23.0, 200.0, 15.0);
        let hits = |points: &[Point]| points.windows(2).any(|w| orthogonal_hits(w[0], w[1], label));
        let straight = route(&boxes, &requests);
        assert!(hits(straight[0].as_ref().expect("routed")));
        let labels = [label];
        let around =
            route_around(&boxes, &Around { labels: &labels, ..Around::default() }, &requests, &[]);
        let points = around[0].as_ref().expect("routed");
        assert!(!hits(points) && clear(points, &boxes, [0, 1]), "{points:?}");
    }

    #[test]
    fn a_line_keeps_off_the_port_of_a_line_that_stays() {
        let boxes = [Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(300.0, 0.0, 100.0, 100.0)];
        let requests = [Request { source: 0, target: 1, facing: false, markers: [false; 2] }];
        let alone = route(&boxes, &requests);
        let end = *alone[0].as_ref().expect("routed").last().unwrap();
        assert_eq!(end, Point::new(300.0, 50.0));
        // Another line, not routed now, meets the target's left side there.
        let around = route_around(
            &boxes,
            &Around { taken: &[(1, end)], ..Around::default() },
            &requests,
            &[],
        );
        let points = around[0].as_ref().expect("routed");
        assert_ne!(*points.last().unwrap(), end, "{points:?}");
        assert!(clear(points, &boxes, [0, 1]), "{points:?}");
    }

    #[test]
    fn a_line_goes_around_a_box_in_its_way() {
        let boxes = [
            Rect::new(0.0, 0.0, 100.0, 60.0),
            Rect::new(400.0, 0.0, 100.0, 60.0),
            Rect::new(200.0, -60.0, 100.0, 150.0),
        ];
        let routes =
            route(&boxes, &[Request { source: 0, target: 1, facing: false, markers: [false; 2] }]);
        let points = routes[0].as_ref().expect("routed");
        assert!(clear(points, &boxes, [0, 1]), "{points:?}");
        // Below the box, which reaches less far down than up: out of the bottom, across and
        // into the bottom of the target, with two bends; the ports slide towards each other.
        assert_eq!(points.len(), 4, "{points:?}");
        assert_eq!((points[0].y, points[3].y), (60.0, 60.0), "{points:?}");
        assert!(points[1].y > 90.0 && points[1].y == points[2].y, "{points:?}");
        assert!((50.0..=88.0).contains(&points[0].x), "{points:?}");
        assert!((412.0..=450.0).contains(&points[3].x), "{points:?}");
    }

    #[test]
    fn aligned_boxes_get_a_straight_line() {
        let boxes = [Rect::new(0.0, 0.0, 100.0, 60.0), Rect::new(0.0, 200.0, 100.0, 60.0)];
        let routes =
            route(&boxes, &[Request { source: 0, target: 1, facing: false, markers: [false; 2] }]);
        assert_eq!(
            routes[0].as_deref(),
            Some(&[Point::new(50.0, 60.0), Point::new(50.0, 200.0)][..])
        );
    }

    #[test]
    fn lines_leave_a_side_clear_of_compartment_separators() {
        // Side by side, the separators of both right at their middles.
        let boxes = [Rect::new(0.0, 0.0, 80.0, 42.0), Rect::new(200.0, 0.0, 50.0, 42.0)];
        let requests = [Request { source: 0, target: 1, facing: false, markers: [false; 2] }];
        let dividers = [(0, 22.0), (0, 30.0), (1, 22.0), (1, 30.0)];
        let around = Around { dividers: &dividers, ..Around::default() };
        let routes = route_around(&boxes, &around, &requests, &[]);
        let points = routes[0].as_ref().expect("routed");
        assert_eq!(points.len(), 2, "{points:?}");
        for p in points {
            assert!(dividers.iter().all(|&(_, y)| (p.y - y).abs() >= DIVIDER_ROOM - SAME), "{p:?}");
        }
    }

    #[test]
    fn a_straightened_line_keeps_clear_of_compartment_separators() {
        // A Z-shaped route (its straight ports taken), where the middle between the boxes'
        // middles is the source's separator at 40.
        let boxes = [Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(300.0, 0.0, 100.0, 60.0)];
        let request = Request { source: 0, target: 1, facing: false, markers: [false; 2] };
        let z = vec![
            Point::new(100.0, 20.0),
            Point::new(200.0, 20.0),
            Point::new(200.0, 50.0),
            Point::new(300.0, 50.0),
        ];
        let straight = unjog(z.clone(), &boxes, request, &[]);
        assert_eq!(straight, [Point::new(100.0, 40.0), Point::new(300.0, 40.0)]);
        let points = unjog(z, &boxes, request, &[(0, 40.0)]);
        assert!(points.iter().all(|p| (p.y - 40.0).abs() >= DIVIDER_ROOM - SAME), "{points:?}");
    }

    #[test]
    fn lines_leaving_side_by_side_do_not_cross_where_they_part() {
        // #77: two lines from the top of an object to the one above right, one into its left
        // side, the other into its bottom, and two more lines to objects to the right.
        let boxes = [
            Rect::new(40.0, 161.28, 127.0, 61.28),
            Rect::new(251.0, 40.0, 116.0, 61.28),
            Rect::new(251.0, 161.28, 116.0, 61.28),
            Rect::new(251.0, 282.56, 116.0, 61.28),
        ];
        let req = |t| Request { source: 0, target: t, facing: false, markers: [false; 2] };
        let requests = [req(1), req(1), req(2), req(3)];
        let dividers: Vec<(usize, f32)> =
            boxes.iter().enumerate().map(|(i, r)| (i, r.y + 23.09)).collect();
        let around = Around { dividers: &dividers, ..Around::default() };
        let routes = route_around(&boxes, &around, &requests, &[]);
        let segments = |r: &Option<Vec<Point>>| {
            let points = r.as_ref().expect("routed");
            points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>()
        };
        for (i, a) in routes.iter().enumerate() {
            for b in &routes[i + 1..] {
                for &(p, q) in &segments(a) {
                    for &(c, d) in &segments(b) {
                        assert!(!segments_cross(p, q, c, d), "{routes:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_port_slid_to_lengthen_a_stretch_stays_clear_of_separators() {
        // #75: an object with a link to the right and one down to an object below that, the
        // first stretch out of the source short; the port on the lower object slides down.
        let boxes = [
            Rect::new(230.0, 20.0, 162.25, 61.28),
            Rect::new(440.0, 28.0, 184.42, 46.19),
            Rect::new(440.0, 86.0, 120.0, 46.19),
        ];
        let requests = [
            Request { source: 0, target: 1, facing: false, markers: [false; 2] },
            Request { source: 0, target: 2, facing: false, markers: [false; 2] },
        ];
        let dividers = [(0, 43.09), (1, 51.09), (2, 109.09)];
        let around = Around { dividers: &dividers, ..Around::default() };
        let routes = route_around(&boxes, &around, &requests, &[]);
        let points = routes[1].as_ref().expect("routed");
        let end = points[points.len() - 1];
        assert!((end.y - 109.09).abs() >= DIVIDER_ROOM - SAME, "{points:?}");
    }

    #[test]
    fn the_stretch_into_a_node_is_no_mere_hook() {
        let stretches = |points: &[Point]| {
            let n = points.len();
            (points[0].distance(points[1]), points[n - 1].distance(points[n - 2]))
        };
        // One bend, the target right below the source's corner (#67): the port slides.
        let boxes = [Rect::new(260.0, 20.0, 140.0, 46.19), Rect::new(398.0, 120.0, 235.0, 91.47)];
        let requests = [Request { source: 0, target: 1, facing: false, markers: [false; 2] }];
        let points = route(&boxes, &requests)[0].clone().expect("routed");
        assert_eq!(points.len(), 3, "{points:?}");
        assert!(stretches(&points).1 >= END_STRETCH, "{points:?}");
        // Two bends, a triangle at the target (#68): the bends move away from it.
        let boxes = [Rect::new(100.0, 380.0, 113.0, 60.0), Rect::new(320.0, 230.0, 122.0, 72.28)];
        let requests = [Request { source: 0, target: 1, facing: true, markers: [false, true] }];
        let points = route(&boxes, &requests)[0].clone().expect("routed");
        assert_eq!(points.len(), 4, "{points:?}");
        let (first, last) = stretches(&points);
        assert!(first >= END_STRETCH && last >= END_STRETCH, "{points:?}");
    }

    #[test]
    fn nearly_aligned_boxes_get_a_straight_line_too() {
        // Inside a container, like a node in a deployment's cloud.
        let boxes = [
            Rect::new(0.0, 0.0, 100.0, 60.0),
            Rect::new(-20.0, 160.0, 400.0, 200.0),
            Rect::new(6.0, 200.0, 100.0, 60.0),
        ];
        // The source's port slides to the target's middle, rather than take two bends.
        let routes =
            route(&boxes, &[Request { source: 0, target: 2, facing: false, markers: [false; 2] }]);
        assert_eq!(
            routes[0].as_deref(),
            Some(&[Point::new(56.0, 60.0), Point::new(56.0, 200.0)][..])
        );
    }

    #[test]
    fn lines_on_one_stretch_are_spread_apart() {
        let boxes = [
            Rect::new(0.0, 0.0, 100.0, 60.0),
            Rect::new(0.0, 300.0, 100.0, 60.0),
            Rect::new(300.0, 300.0, 100.0, 60.0),
        ];
        let requests = [
            Request { source: 0, target: 1, facing: false, markers: [false; 2] },
            Request { source: 0, target: 2, facing: false, markers: [false; 2] },
        ];
        let routes = route(&boxes, &requests);
        let (a, b) = (routes[0].as_ref().unwrap(), routes[1].as_ref().unwrap());
        assert!(clear(a, &boxes, [0, 1]) && clear(b, &boxes, [0, 2]));
        // They leave the box through different points, far enough apart for their labels.
        assert!(a[0].distance(b[0]) >= PORT_SPACING - 0.1, "{a:?} {b:?}");
    }

    #[test]
    fn a_port_slides_along_its_side_for_a_straight_line() {
        // The middles lie 100 apart, too far for a jog to be straightened: a straight line
        // through the overlap, not one from middle to middle with two bends.
        let boxes = [Rect::new(0.0, 0.0, 300.0, 60.0), Rect::new(100.0, 200.0, 300.0, 60.0)];
        let routes =
            route(&boxes, &[Request { source: 0, target: 1, facing: false, markers: [false; 2] }]);
        let points = routes[0].as_ref().expect("routed");
        assert_eq!(points.len(), 2, "{points:?}");
        assert!(points[0].x > 100.0 && points[0].x < 300.0, "{points:?}");
    }

    #[test]
    fn two_lines_between_the_same_boxes_keep_apart() {
        let boxes = [Rect::new(0.0, 0.0, 200.0, 60.0), Rect::new(0.0, 300.0, 200.0, 60.0)];
        let requests = [
            Request { source: 0, target: 1, facing: false, markers: [false; 2] },
            Request { source: 1, target: 0, facing: false, markers: [false; 2] },
        ];
        let routes = route(&boxes, &requests);
        let (a, b) = (routes[0].as_ref().unwrap(), routes[1].as_ref().unwrap());
        // Both straight, not on top of each other, with room for the labels between them.
        assert_eq!((a.len(), b.len()), (2, 2), "{a:?} {b:?}");
        assert!((a[0].x - b[0].x).abs() >= PORT_SPACING - 0.1, "{a:?} {b:?}");
    }

    #[test]
    fn ports_close_to_a_taken_one_cost_more() {
        let mut ports = Ports::new();
        ports.insert((0, Side::Top), vec![100.0]);
        assert_eq!(crowd(&ports, 0, Side::Top, 100.0), CROWD);
        assert_eq!(crowd(&ports, 0, Side::Top, 100.0 + CROWD_RANGE / 2.0), CROWD / 2.0);
        assert_eq!(crowd(&ports, 0, Side::Top, 100.0 + CROWD_RANGE), 0.0);
        assert_eq!(crowd(&ports, 0, Side::Bottom, 100.0), 0.0);
    }

    #[test]
    fn a_line_out_of_a_container_crosses_its_border() {
        let boxes = [
            Rect::new(0.0, 0.0, 300.0, 200.0),
            Rect::new(40.0, 60.0, 100.0, 60.0),
            Rect::new(500.0, 60.0, 100.0, 60.0),
        ];
        let routes =
            route(&boxes, &[Request { source: 1, target: 2, facing: false, markers: [false; 2] }]);
        assert_eq!(
            routes[0].as_deref(),
            Some(&[Point::new(140.0, 90.0), Point::new(500.0, 90.0)][..]),
            "straight out to the right"
        );
    }

    #[test]
    fn nested_boxes_are_not_routed() {
        let boxes = [Rect::new(0.0, 0.0, 300.0, 200.0), Rect::new(40.0, 60.0, 100.0, 60.0)];
        assert_eq!(
            route(&boxes, &[Request { source: 1, target: 0, facing: false, markers: [false; 2] }]),
            vec![None]
        );
    }

    #[test]
    fn what_is_left_of_a_route_is_bounded_by_the_exits_and_bends() {
        // The exits of a box's top and bottom and of its sides, each costing more the further
        // along it lies.
        let mut exits: Vec<(Side, Point, f32)> = Vec::new();
        for k in 0..12 {
            let x = 100.0 + 9.5 * k as f32;
            exits.push((Side::Top, Point::new(x, 38.0), 3.0 * k as f32));
            exits.push((Side::Bottom, Point::new(x, 212.0), 50.0 - 2.0 * k as f32));
        }
        for k in 0..8 {
            let y = 60.0 + 13.0 * k as f32;
            exits.push((Side::Left, Point::new(88.0, y), 5.0));
            exits.push((Side::Right, Point::new(232.0, y), 7.0 * k as f32));
        }
        let reach = Reach::new(exits.iter().copied());
        // The cheapest exit of one side from `p`, by looking at each.
        let each = |side: Side, p: Point| {
            exits
                .iter()
                .filter(|e| e.0 == side)
                .map(|&(_, q, cost)| (p.x - q.x).abs() + (p.y - q.y).abs() + cost)
                .fold(f32::INFINITY, f32::min)
        };
        for x in [0.0, 99.0, 100.0, 131.2, 150.0, 204.5, 205.0, 400.0] {
            let p = Point::new(x, 0.0);
            let side = &reach.sides[0];
            assert_eq!(side.side, Side::Top);
            assert_eq!(side.cheapest(x) + 38.0, each(Side::Top, p), "{p:?}");
        }
        // Above the top, heading down onto its exits: no bend.
        let p = Point::new(150.0, 0.0);
        assert_eq!(reach.least(p, Dir::South), each(Side::Top, p));
        // Heading up: two bends at least, whichever side it enters.
        let all = Side::ALL.iter().map(|&s| each(s, p)).fold(f32::INFINITY, f32::min);
        assert_eq!(reach.least(p, Dir::North), all + 2.0 * BEND);
        // Above and right of the box heading right, away from it: into the top round, back
        // and in, three bends; into any other side two.
        let p = Point::new(400.0, 0.0);
        let expected = (each(Side::Top, p) + 3.0 * BEND)
            .min(each(Side::Right, p) + 2.0 * BEND)
            .min(each(Side::Bottom, p) + 2.0 * BEND)
            .min(each(Side::Left, p) + 2.0 * BEND);
        assert_eq!(reach.least(p, Dir::East), expected);
        // Right of the box heading left towards it: straight into the right side.
        let p = Point::new(400.0, 120.0);
        assert_eq!(reach.least(p, Dir::West), each(Side::Right, p));
    }

    /// The drawn path of the line `edge`, from end to end.
    fn drawn(model: &Model, diagram: Id, edge: Id) -> Vec<Point> {
        let view = model.view(diagram).unwrap();
        let Shape::Edge { source, target, waypoints, source_anchor, target_anchor, .. } =
            &view.get(edge).unwrap().shape
        else {
            panic!("not a line")
        };
        let rect = |n: &Id| view.get(*n).unwrap().bounds().unwrap();
        let mut path = vec![crate::route::anchor_point(rect(source), *source_anchor)];
        path.extend(waypoints.iter().copied());
        path.push(crate::route::anchor_point(rect(target), *target_anchor));
        path
    }

    #[test]
    fn a_straight_line_goes_around_a_node_moved_onto_it() {
        use crate::palette::{self, EdgeTool, NodeTool};
        use umlcraft_model::Document;
        let measure = crate::scene::ApproxMeasure;
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let d = crate::edit::apply(&mut doc, "diagram", &measure, |tx| {
            crate::edit::create_diagram(tx, root, DiagramKind::Class, "Classes")
        })
        .unwrap();
        let (line, c) = crate::edit::apply(&mut doc, "nodes", &measure, |tx| {
            let (_, a) = palette::create_node(tx, d, NodeTool::Class, Point::new(0.0, 100.0), "A")?;
            let (_, b) =
                palette::create_node(tx, d, NodeTool::Class, Point::new(500.0, 100.0), "B")?;
            let (_, c) =
                palette::create_node(tx, d, NodeTool::Class, Point::new(240.0, 400.0), "C")?;
            let line = palette::connect(tx, d, EdgeTool::Association, a, b)?;
            route_lines(tx, d, &[line])?;
            Ok((line, c))
        })
        .unwrap();
        let path = drawn(doc.model(), d, line);
        assert_eq!(path.len(), 2, "a straight line: {path:?}");
        // C dropped onto the middle of the line.
        let y = path[0].y;
        let to = Rect::new(240.0, y - 20.0, 60.0, 40.0);
        crate::edit::apply(&mut doc, "move", &measure, |tx| tx.set_bounds(d, c, to)).unwrap();
        let path = drawn(doc.model(), d, line);
        assert!(path.windows(2).all(|w| !orthogonal_hits(w[0], w[1], to)), "{path:?}");
    }
}
