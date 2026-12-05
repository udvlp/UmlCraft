//! Arranging ER diagrams, for "Arrange" and the SQL import.
//!
//! 1. Entities, relationships and IS-As are the core graph. Each core node keeps room for its
//!    attributes around it (in IE and IDEF1X they are listed inside, so only room for the ends
//!    of its lines).
//! 2. The core nodes are placed by constrained stress ([`stress::solve`]): lines as springs,
//!    an IS-A below its supertype and above its subtypes; in IE and IDEF1X a referenced table
//!    (the "one" side) before the tables that refer to it along the direction, as a weak
//!    order of the middles, so that a junction table lies between its two parents. In Chen a
//!    relationship between two entities is no node of its own there: it goes on the middle of
//!    the line between them. Stress starts from layered layouts down and across and from the
//!    graph's main axes; the least tangled result wins.
//! 3. Lines close to an axis are made to run along it, the subtypes of an IS-A go into a row,
//!    wide empty bands are closed, parts that no line joins are packed into a block, and
//!    overlaps are removed on the grid ([`tidy_boxes`]).
//! 4. In IE and IDEF1X the lines are right-angled and routed ([`crate::autoroute`]), so that
//!    the crow's feet sit on the sides the tables face each other with.
//! 5. In Chen attributes go on the sides without lines first (top, right, left, bottom): rows
//!    above and below, columns at the sides, keys first, 30 px from their owner, further out
//!    when a side is full. One that would cover a node, a line or a label moves to the next
//!    free place. The parts of a composite attribute go on beyond it. Lines are straight;
//!    several lines between the same two nodes get a waypoint each so they do not lie on top
//!    of each other, and a line that would run through another node goes around it.
//! 6. A self-reference goes round the first corner of its node where it and its labels keep
//!    clear of the others. Nodes take the size their name needs and lie on the 10 px grid
//!    (run to the right in Chen with their middles across); the whole starts at (20, 20).
//!    Notes and free texts stay where they are unless the arranged diagram would cover them;
//!    then they move into a row below it.
//!
//! Steps 2 and 3 give several plans ([`plans`]): plain, folded (chains turn corners), in IE and
//! IDEF1X across the direction, and the layers of the first ER layout. Up to `TRIAL_CORE` core
//! nodes (in IE and IDEF1X `TRIAL_TABLES` tables) each is laid out in full inside
//! [`Tx::try_out`] and costs its [`quality::score`] plus `COVERING` for each thing covering
//! another ([`overlaps`]); the cheapest wins, but a later plan must beat the best so far by
//! `CLEARLY` of its cost. Above, the plain plan is taken without trying.

use std::collections::{HashMap, HashSet};

use umlcraft_model::{
    CardinalityMax, ElementKind, Id, Model, Point, Rect, Result, Shape, Size, Tx,
};

use crate::labels::segments_cross;
use crate::layout::{Direction, Edge, layered};
use crate::quality;
use crate::scene::{self, Preview, Scene, TextMeasure};
use crate::stress::{self, Axis, Link, Problem, Separation};
use crate::tidy::{TidyBox, tidy_boxes};

const GRID: f32 = 10.0;
/// Between a node and its nearest attributes.
const GAP: f32 = 30.0;
/// Between attributes in a row.
const ROW_GAP: f32 = 10.0;
/// From one attribute to the next in a column (a whole grid step more than an attribute's
/// height, so that two neighbours stay apart after snapping).
const COLUMN_PITCH: f32 = 40.0;
/// Between the columns of two rings.
const COLUMN_GAP: f32 = 20.0;
/// From one ring of rows to the next.
const RING_STEP: f32 = 40.0;
/// Attributes per row (top, bottom) and per column (sides) in one ring.
const ROW_CAPACITY: usize = 4;
const COLUMN_CAPACITY: usize = 3;
/// Between lines that join the same two nodes.
const PARALLEL_SPREAD: f32 = 60.0;
/// Free room kept around what is placed.
const CLEARANCE: f32 = 6.0;
/// Between a node and a line led around it.
const DETOUR_GAP: f32 = 20.0;
/// What crossing another line costs a detour, as a length.
const CROSSING: f32 = 120.0;
/// The top left corner of the arranged diagram.
const MARGIN: f32 = 20.0;
/// Room kept around every core node besides that for its attributes: in Chen for the
/// cardinalities at its lines, in IE and IDEF1X for the ends of its lines.
const CHEN_PAD: f32 = 10.0;
const LISTING_PAD: f32 = 20.0;
/// What a line between a node and a relationship or IS-A asks for beyond the room kept around
/// the two; in IE and IDEF1X a line between two tables.
const HUB_GAP: f32 = 60.0;
const TABLE_GAP: f32 = 60.0;
/// Room on either side of a rhombus on the line between two entities.
const RHOMBUS_ROOM: f32 = 30.0;
/// Between what goes before and what goes after: a supertype and its IS-A, the IS-A and its
/// subtypes; in IE and IDEF1X a referenced table and those that refer to it.
const RANK_GAP: f32 = 40.0;
/// Room the stress layout keeps between the rooms of the nodes.
const STRESS_CLEARANCE: f32 = 20.0;
/// Lines closer than this to an axis are made to run along it where their ends can line up.
const ALIGN_DEGREES: f32 = 45.0;
/// How far a node moves at most, at the end, to make one of its lines straight.
const STRAIGHTEN: f32 = 30.0;
/// In a folded plan, how far apart two nodes joined through a third want to be, as a share of
/// the way along their two lines.
const FOLD: f32 = 0.75;
/// Between parts of the diagram that no line joins.
const PART_GAP: f32 = 60.0;
/// The widest empty band left across the picture.
const BAND: f32 = 60.0;
/// Up to this width and height a picture fits on the screen whatever its shape.
const SCREEN: f32 = 800.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    /// The order attributes take the sides in: top, then the sides, the bottom last.
    const ORDER: [Self; 4] = [Self::Top, Self::Right, Self::Left, Self::Bottom];

    const fn index(self) -> usize {
        self as usize
    }

    const fn capacity(self) -> usize {
        match self {
            Self::Top | Self::Bottom => ROW_CAPACITY,
            Self::Left | Self::Right => COLUMN_CAPACITY,
        }
    }

    /// The direction away from the node.
    const fn outward(self) -> (f32, f32) {
        match self {
            Self::Top => (0.0, -1.0),
            Self::Right => (1.0, 0.0),
            Self::Bottom => (0.0, 1.0),
            Self::Left => (-1.0, 0.0),
        }
    }

    /// The side of a `w` × `h` box that the direction `(dx, dy)` leaves it through.
    fn of(dx: f32, dy: f32, w: f32, h: f32) -> Self {
        if dx.abs() * h >= dy.abs() * w {
            if dx > 0.0 { Self::Right } else { Self::Left }
        } else if dy > 0.0 {
            Self::Bottom
        } else {
            Self::Top
        }
    }
}

/// Which sides of each core node lines leave through.
type Used = [bool; 4];

/// A node of the diagram that the layout places.
#[derive(Clone)]
struct Node {
    id: Id,
    bounds: Rect,
    attribute: bool,
    key: bool,
    /// A relationship (a rhombus in Chen, a box in IE and IDEF1X) or an IS-A.
    relationship: bool,
    is_a: bool,
}

/// A line between two placed nodes.
#[derive(Clone)]
struct Line {
    id: Id,
    ends: [usize; 2],
    /// Between two core nodes (not an attribute's line).
    core: bool,
    waypoints: Vec<Point>,
}

/// The diagram as the layout sees it.
#[derive(Clone)]
struct Graph {
    nodes: Vec<Node>,
    lines: Vec<Line>,
    /// Node indices of entities, relationships, IS-As (and attributes without a shown owner).
    core: Vec<usize>,
    /// Core position of a node index.
    position: HashMap<usize, usize>,
    /// Per core node the node indices of its attributes, keys first.
    attributes: Vec<Vec<usize>>,
    /// Parts of composite attributes with their parent, parents before their parts.
    parts: Vec<(usize, usize)>,
    /// The ends of the lines at relationships and IS-As: (hub, other, upper), node indices;
    /// `upper` marks the "one" side of a relationship and the supertype of an IS-A.
    hub_ends: Vec<(usize, usize, bool)>,
    /// Relationships drawn as one line (IE, IDEF1X): (parent, child), node indices.
    direct: Vec<(usize, usize)>,
}

/// Arranges the whole ER diagram `diagram`, its layers running `direction`. Returns the nodes
/// that moved or changed size.
pub fn arrange(
    tx: &mut Tx<'_>,
    diagram: Id,
    direction: Direction,
    measure: &dyn TextMeasure,
) -> Result<Vec<Id>> {
    let Some((g, listing, labels)) = setup(tx.model(), diagram, measure)? else {
        return Ok(Vec::new());
    };
    let before: Vec<Rect> = g.nodes.iter().map(|n| n.bounds).collect();
    // Each plan is laid out in full and scored as drawn; the best is kept, on a tie the
    // first. Large diagrams take the first without trying.
    let trial = g.core.len() <= if listing { TRIAL_TABLES } else { TRIAL_CORE };
    let plans = plans(&g, listing, direction, &labels, trial);
    let mut best = 0;
    if plans.len() > 1 {
        // The score, with each thing covering another ([`overlaps`]) on top; a plan after the
        // plain one, which follows `direction` most closely, must beat the best so far clearly.
        let mut lowest = f32::INFINITY;
        for (k, corners) in plans.iter().enumerate() {
            let cost = tx.try_out(|tx| {
                finish(tx, diagram, g.clone(), corners, listing, measure).map(|_| {
                    let model = tx.model();
                    let covering = overlaps(model, diagram, measure).len() as f32;
                    quality::score(model, diagram, measure).total() + COVERING * covering
                })
            });
            let margin = if k == 0 { 0.0 } else { CLEARLY * lowest + 0.5 };
            if let Ok(cost) = cost
                && cost < lowest - margin
            {
                (lowest, best) = (cost, k);
            }
        }
    }
    let g = finish(tx, diagram, g, &plans[best], listing, measure)?;
    Ok(g.nodes.iter().zip(before).filter(|(n, b)| n.bounds != *b).map(|(n, _)| n.id).collect())
}

/// What [`setup`] finds.
type Setup = (Graph, bool, HashMap<(usize, usize), f32>);

/// The graph of `diagram`, whether its notation lists the attributes in the tables (IE,
/// IDEF1X), and the widest label (cardinality, role) of the lines between each two core nodes
/// (by core position, the lower first). `None` when the diagram shows nothing of an ER
/// diagram.
fn setup(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Result<Option<Setup>> {
    let scene = scene::build_geometry(model, diagram, measure);
    let Some(g) = Graph::of(model, diagram, &scene)? else { return Ok(None) };
    let listing = crate::er::notation(model, diagram).lists_attributes();
    let widest: HashMap<Id, f32> = scene
        .edges
        .iter()
        .map(|e| {
            let width = |l: &scene::EdgeLabel| measure.width(&l.text, scene::FONT_SIZE, false);
            (e.id, e.labels.iter().map(width).fold(0.0, f32::max))
        })
        .collect();
    let mut labels: HashMap<(usize, usize), f32> = HashMap::new();
    for l in g.lines.iter().filter(|l| l.core) {
        let (Some(&a), Some(&b)) = (g.position.get(&l.ends[0]), g.position.get(&l.ends[1])) else {
            continue;
        };
        let width = labels.entry((a.min(b), a.max(b))).or_insert(0.0);
        *width = width.max(widest.get(&l.id).copied().unwrap_or(0.0));
    }
    Ok(Some((g, listing, labels)))
}

/// Up to this many core nodes Arrange lays out each plan and keeps the best; above, the first.
/// In IE and IDEF1X each try routes every line, which takes longer.
const TRIAL_CORE: usize = 80;
const TRIAL_TABLES: usize = 30;
/// By how much of its score a plan must beat the plain one (and half a point more).
const CLEARLY: f32 = 0.02;
/// What a thing covering another costs a plan on top of its score.
const COVERING: f32 = 20.0;

/// How a plan of [`place_core`] goes beyond the plain one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Style {
    /// Chains turn corners: two nodes joined through a third want to be closer than along
    /// the two lines.
    fold: bool,
    /// [`line_up`] moves boxes in each other's way along a row apart.
    spread: bool,
    /// Lines a little off an axis are made straight at the end ([`straighten_lines`]).
    straighten: bool,
    /// What goes before what runs across the direction asked for.
    flip: bool,
}

/// The direction across `d`.
const fn turned(d: Direction) -> Direction {
    match d {
        Direction::Down => Direction::Right,
        Direction::Right => Direction::Down,
    }
}

/// Places the core nodes at `corners` and lays out the rest around them: lines, loops and
/// attributes, notes out of the way.
fn finish(
    tx: &mut Tx<'_>,
    diagram: Id,
    mut g: Graph,
    corners: &[Point],
    listing: bool,
    measure: &dyn TextMeasure,
) -> Result<Graph> {
    apply(&mut g, corners);
    park_attributes(&mut g);
    // Every line runs anew, so labels placed by hand along the old ones go where the layout
    // puts them.
    let lines: Vec<Id> = g.lines.iter().map(|l| l.id).collect();
    crate::layout::release_labels(tx, diagram, &lines)?;
    if listing {
        // IE and IDEF1X: right-angled lines from the router, which keeps them.
        normalize(&mut g);
        write(tx, diagram, &g)?;
        clear_others(tx, diagram, &g)?;
        let routed: Vec<Id> =
            g.lines.iter().filter(|l| l.core && l.ends[0] != l.ends[1]).map(|l| l.id).collect();
        crate::autoroute::route_lines(tx, diagram, &routed)?;
        place_loops(tx, diagram, &mut g, measure)?;
    } else {
        detour(&mut g);
        // Where the lines run and their labels lie follow from the scene of the placed core.
        write(tx, diagram, &g)?;
        place_loops(tx, diagram, &mut g, measure)?;
        let core = scene::build(tx.model(), diagram, &Preview::default(), measure);
        settle_attributes(tx, diagram, &mut g, &core, measure)?;
        normalize(&mut g);
        write(tx, diagram, &g)?;
        clear_others(tx, diagram, &g)?;
    }
    Ok(g)
}

/// Where the core nodes may go (their top left corners), the plain plan first; with `all`
/// also the others:
///
/// 1. by stress, each core node with the same room for its attributes on all sides;
/// 2. the same, folded: chains turn corners, rows push apart what is in the way of a line
///    that wants to run straight, and lines a little off an axis are straightened at the end;
/// 3. in IE and IDEF1X the same, unfolded, but what goes before what runs across `direction`;
/// 4. in layers as the first ER layout did, relationships and IS-As as layers of their own,
///    each node with room for its attributes on the sides its lines leave free.
///
/// Plans that come out the same are given once.
fn plans(
    g: &Graph,
    listing: bool,
    direction: Direction,
    labels: &HashMap<(usize, usize), f32>,
    all: bool,
) -> Vec<Vec<Point>> {
    let mut plans = vec![place_core(g, listing, direction, labels, Style::default())];
    if !all {
        return plans;
    }
    let bold = Style { spread: true, straighten: true, ..Style::default() };
    plans.push(place_core(g, listing, direction, labels, Style { fold: true, ..bold }));
    if listing {
        plans.push(place_core(g, listing, direction, labels, Style { flip: true, ..bold }));
    }
    plans.push(layered_plan(g, direction));
    let mut unique: Vec<Vec<Point>> = Vec::new();
    for p in plans {
        if !unique.contains(&p) {
            unique.push(p);
        }
    }
    unique
}

/// Places the attributes of `diagram` around their owners, which stay where they are: for a
/// diagram turned from IE or IDEF1X back into Chen.
pub fn arrange_attributes(tx: &mut Tx<'_>, diagram: Id, measure: &dyn TextMeasure) -> Result<()> {
    let scene = scene::build(tx.model(), diagram, &Preview::default(), measure);
    let Some(mut g) = Graph::of(tx.model(), diagram, &scene)? else { return Ok(()) };
    if g.attributes.iter().all(Vec::is_empty) && g.parts.is_empty() {
        return Ok(());
    }
    settle_attributes(tx, diagram, &mut g, &scene, measure)
}

/// Places the attributes around their owners clear of the labels of `scene`, and writes them.
/// Labels give way to the attributes where they can; where one moved onto an attribute, the
/// attributes are placed again, clear of both its places, up to three times.
fn settle_attributes(
    tx: &mut Tx<'_>,
    diagram: Id,
    g: &mut Graph,
    scene: &Scene,
    measure: &dyn TextMeasure,
) -> Result<()> {
    let mut labels = label_rects(g, scene, measure);
    for _ in 0..3 {
        place_attributes(g, scene, &labels);
        write(tx, diagram, g)?;
        let now = scene::build(tx.model(), diagram, &Preview::default(), measure);
        let moved = label_rects(g, &now, measure);
        let mut attributes = g.nodes.iter().filter(|n| n.attribute).map(|n| n.bounds);
        if !attributes.any(|a| moved.iter().any(|l| overlap(&a, l))) {
            break;
        }
        labels.extend(moved);
    }
    Ok(())
}

/// The bounds of the node `id` of `view`.
fn node_bounds(view: &umlcraft_model::View, id: Id) -> Option<Rect> {
    match view.get(id).map(|p| &p.shape) {
        Some(&Shape::Node { bounds, .. }) => Some(bounds),
        _ => None,
    }
}

/// Lines just drawn between two nodes that another line already joins, such as the two
/// participations of a recursive relationship, are spread apart as Arrange spreads them: each
/// gets a waypoint beside the middle instead of lying on top of the other. When all of them
/// are straight they go evenly around the middle; otherwise each straight one takes the free
/// place nearest the middle, the others staying as they are.
pub fn spread_new_lines(tx: &mut Tx<'_>, diagram: Id, edges: &[Id]) -> Result<()> {
    for &edge in edges {
        let model = tx.model();
        let view = model.view_of(diagram)?;
        let Some(&Shape::Edge { source, target, .. }) = view.get(edge).map(|p| &p.shape) else {
            continue;
        };
        let (Some(a), Some(b)) = (node_bounds(view, source), node_bounds(view, target)) else {
            continue;
        };
        let (ca, cb) = (a.center(), b.center());
        let (dx, dy) = (cb.x - ca.x, cb.y - ca.y);
        let len = dx.hypot(dy);
        if source == target || len == 0.0 {
            continue;
        }
        let (nx, ny) = (-dy / len, dx / len);
        let mid = Point::new((ca.x + cb.x) / 2.0, (ca.y + cb.y) / 2.0);
        // The straight lines between the two nodes, and how far beside the middle the others
        // run (a routed line without bends counts as running through it).
        let mut straight = Vec::new();
        let mut taken = Vec::new();
        for p in view.presentations() {
            let Shape::Edge {
                source: s, target: t, waypoints, source_anchor, target_anchor, ..
            } = &p.shape
            else {
                continue;
            };
            if (*s, *t) != (source, target) && (*s, *t) != (target, source) {
                continue;
            }
            if !waypoints.is_empty() {
                let n = waypoints.len() as f32;
                let (sx, sy) = waypoints.iter().fold((0.0, 0.0), |(x, y), w| (x + w.x, y + w.y));
                taken.push((sx / n - mid.x) * nx + (sy / n - mid.y) * ny);
            } else if source_anchor.is_some() || target_anchor.is_some() {
                taken.push(0.0);
            } else {
                straight.push(p.id);
            }
        }
        if straight.is_empty() || straight.len() + taken.len() < 2 {
            continue;
        }
        let offsets: Vec<f32> = if taken.is_empty() {
            let m = straight.len() as f32;
            (0..straight.len()).map(|k| (k as f32 - (m - 1.0) / 2.0) * PARALLEL_SPREAD).collect()
        } else {
            let mut offsets = Vec::new();
            for _ in &straight {
                let free = (0..)
                    .map(|k: i32| (k + 1) / 2 * if k % 2 == 1 { 1 } else { -1 })
                    .map(|k| k as f32 * PARALLEL_SPREAD)
                    .find(|o| taken.iter().all(|t| (o - t).abs() >= PARALLEL_SPREAD / 2.0))
                    .unwrap_or(0.0);
                taken.push(free);
                offsets.push(free);
            }
            offsets
        };
        for (line, off) in straight.into_iter().zip(offsets) {
            let waypoints = if off == 0.0 {
                Vec::new()
            } else {
                vec![Point::new((mid.x + nx * off).round(), (mid.y + ny * off).round())]
            };
            tx.set_route(diagram, line, waypoints, (None, None))?;
        }
    }
    Ok(())
}

/// After nodes moved or changed size, a line spread apart beside another line between the same
/// two nodes (one bend and no fixed ends, as [`spread_new_lines`] and Arrange leave it) keeps
/// its place beside the other when only one of its ends moved: its bend keeps how far along the
/// way between the two middles it lies and how far beside it. `before` holds the bounds the
/// changed nodes had; lines between two of them keep their bends as the caller left them.
pub fn follow_nodes(tx: &mut Tx<'_>, diagram: Id, before: &[(Id, Rect)]) -> Result<()> {
    let model = tx.model();
    if !crate::er::is_er(model, diagram) {
        return Ok(());
    }
    let view = model.view_of(diagram)?;
    let old: HashMap<Id, Rect> = before.iter().copied().collect();
    let bounds = |id: Id| node_bounds(view, id);
    let pair = |s: Id, t: Id| if s < t { (s, t) } else { (t, s) };
    let mut joins: HashMap<(Id, Id), usize> = HashMap::new();
    for p in view.presentations() {
        if let Shape::Edge { source, target, .. } = p.shape {
            *joins.entry(pair(source, target)).or_default() += 1;
        }
    }
    let mut bends = Vec::new();
    for p in view.presentations() {
        let Shape::Edge { source: s, target: t, waypoints, source_anchor, target_anchor, .. } =
            &p.shape
        else {
            continue;
        };
        let (s, t) = (*s, *t);
        let spread = waypoints.len() == 1 && source_anchor.is_none() && target_anchor.is_none();
        let parallel = joins.get(&pair(s, t)).is_some_and(|&n| n > 1);
        if s == t || !spread || !parallel || old.contains_key(&s) == old.contains_key(&t) {
            continue;
        }
        let (Some(now_s), Some(now_t)) = (bounds(s), bounds(t)) else { continue };
        let was_s = old.get(&s).copied().unwrap_or(now_s);
        let was_t = old.get(&t).copied().unwrap_or(now_t);
        let was = (was_s.center(), was_t.center());
        if let Some(w) = follow(waypoints[0], was, (now_s.center(), now_t.center())) {
            bends.push((p.id, w));
        }
    }
    for (line, w) in bends {
        tx.set_waypoints(diagram, line, vec![w])?;
    }
    Ok(())
}

/// Where `w`, a point near the way from `a` to `b`, goes when that way runs from `a2` to `b2`:
/// as far along it in proportion and as far beside it in pixels.
fn follow(w: Point, (a, b): (Point, Point), (a2, b2): (Point, Point)) -> Option<Point> {
    let unit = |p: Point, q: Point| {
        let len = (q.x - p.x).hypot(q.y - p.y);
        (len > 0.0).then(|| ((q.x - p.x) / len, (q.y - p.y) / len, len))
    };
    let ((ux, uy, len), (ux2, uy2, len2)) = (unit(a, b)?, unit(a2, b2)?);
    let along = ((w.x - a.x) * ux + (w.y - a.y) * uy) / len * len2;
    let beside = (w.x - a.x) * -uy + (w.y - a.y) * ux;
    Some(Point::new(
        (a2.x + ux2 * along - uy2 * beside).round(),
        (a2.y + uy2 * along + ux2 * beside).round(),
    ))
}

/// Notes, free texts and other nodes that the ER layout does not place stay where they are,
/// unless they lie in the area of the arranged diagram: those go into a row below it, in the
/// order they had from left to right.
fn clear_others(tx: &mut Tx<'_>, diagram: Id, g: &Graph) -> Result<()> {
    let view = tx.model().view_of(diagram)?;
    let ours: HashSet<Id> = g.nodes.iter().map(|n| n.id).collect();
    let Some(block) = g.nodes.iter().map(|n| n.bounds).reduce(|a, b| a.union(&b)) else {
        return Ok(());
    };
    let area = block.inflate(GAP);
    let mut others: Vec<(Id, Rect)> = view
        .presentations()
        .iter()
        .filter(|p| !ours.contains(&p.id) && p.element != Some(diagram))
        .filter_map(|p| Some((p.id, p.bounds()?)))
        .filter(|(_, b)| b.intersects(&area) && !b.contains_rect(&block))
        .collect();
    others.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.1.y.total_cmp(&b.1.y)));
    let (mut x, y) = (block.x, snap_up(block.bottom() + 2.0 * GAP));
    for (id, b) in others {
        tx.set_bounds(diagram, id, Rect::new(x, y, b.width, b.height))?;
        x = snap_up(x + b.width + 2.0 * GRID);
    }
    Ok(())
}

/// Writes the places of the nodes and the routes of the lines.
fn write(tx: &mut Tx<'_>, diagram: Id, g: &Graph) -> Result<()> {
    for n in &g.nodes {
        tx.set_bounds(diagram, n.id, n.bounds)?;
    }
    for l in &g.lines {
        tx.set_route(diagram, l.id, l.waypoints.clone(), (None, None))?;
    }
    Ok(())
}

fn is_hub_line(kind: &ElementKind) -> bool {
    matches!(kind, ElementKind::ErParticipation(_) | ElementKind::ErSubtyping(_))
}

impl Graph {
    /// `None` when the diagram shows nothing of an ER diagram.
    fn of(model: &Model, diagram: Id, scene: &Scene) -> Result<Option<Self>> {
        let view = model.view_of(diagram)?;
        let mut nodes = Vec::new();
        let mut node_of: HashMap<Id, usize> = HashMap::new();
        // The node that shows an element, for its attributes.
        let mut shown: HashMap<Id, usize> = HashMap::new();
        let drawn_nodes = scene.nodes_by_id();
        for p in view.presentations() {
            let Shape::Node { bounds, .. } = p.shape else { continue };
            let Some(element) = p.element.and_then(|e| model.get(e)) else { continue };
            if !crate::er::is_er_kind(element.kind()) {
                continue;
            }
            // As large as it is drawn: a long name makes the box grow.
            let drawn = drawn_nodes.get(&p.id).map_or(bounds, |n| n.rect);
            let bounds = Rect::new(bounds.x, bounds.y, drawn.width, drawn.height);
            let (attribute, key) = match element.kind() {
                ElementKind::ErAttribute(a) => (true, a.key.is_some()),
                _ => (false, false),
            };
            let relationship = matches!(element.kind(), ElementKind::ErRelationship(_));
            let is_a = matches!(element.kind(), ElementKind::ErIsA(_));
            node_of.insert(p.id, nodes.len());
            shown.entry(element.id()).or_insert(nodes.len());
            nodes.push(Node { id: p.id, bounds, attribute, key, relationship, is_a });
        }
        if nodes.is_empty() {
            return Ok(None);
        }
        let element_of = |i: usize| view.get(nodes[i].id).and_then(|p| p.element);
        // Attributes go with the shown node of their owner.
        let mut core = Vec::new();
        let mut roots: Vec<(usize, usize)> = Vec::new();
        let mut parts = Vec::new();
        for i in 0..nodes.len() {
            if !nodes[i].attribute {
                core.push(i);
                continue;
            }
            let owner = element_of(i)
                .and_then(|e| model.get(e)?.owner())
                .and_then(|o| shown.get(&o).copied());
            match owner {
                Some(o) if nodes[o].attribute => parts.push((i, o)),
                Some(o) => roots.push((i, o)),
                None => core.push(i),
            }
        }
        let position: HashMap<usize, usize> =
            core.iter().enumerate().map(|(p, &i)| (i, p)).collect();
        let mut attributes = vec![Vec::new(); core.len()];
        for &(a, o) in &roots {
            attributes[position[&o]].push(a);
        }
        for list in &mut attributes {
            let (keys, rest): (Vec<usize>, Vec<usize>) = list.iter().partition(|&&i| nodes[i].key);
            *list = keys.into_iter().chain(rest).collect();
        }
        // Parents first: a part whose parent is a part waits for it. Attributes without a
        // shown owner are laid out with the core, and their parts go around them.
        let mut ordered: Vec<(usize, usize)> = Vec::new();
        let mut placed: HashSet<usize> = roots.iter().map(|r| r.0).collect();
        placed.extend(core.iter().copied().filter(|&i| nodes[i].attribute));
        let mut rest = parts;
        while !rest.is_empty() {
            let (ready, wait): (Vec<_>, Vec<_>) =
                rest.into_iter().partition(|(_, p)| placed.contains(p));
            if ready.is_empty() {
                break;
            }
            placed.extend(ready.iter().map(|r| r.0));
            ordered.extend(ready);
            rest = wait;
        }
        // The lines, and for the core graph each hub's ends: (hub, other, upper).
        let mut lines = Vec::new();
        let mut ends: Vec<(usize, usize, bool)> = Vec::new();
        let mut direct_lines: Vec<(usize, usize)> = Vec::new();
        for p in view.presentations() {
            let Shape::Edge { source, target, .. } = p.shape else { continue };
            let (Some(&s), Some(&t)) = (node_of.get(&source), node_of.get(&target)) else {
                continue;
            };
            let element = p.element.and_then(|e| model.get(e));
            // In IE and IDEF1X a relationship between two entities is a line, its parent
            // (the source) above the child.
            let direct =
                element.is_some_and(|e| matches!(e.kind(), ElementKind::ErRelationship(_)));
            let core_line = direct || element.is_some_and(|e| is_hub_line(e.kind()));
            lines.push(Line { id: p.id, ends: [s, t], core: core_line, waypoints: Vec::new() });
            if direct && s != t {
                direct_lines.push((s, t));
            }
            let hub_of = |hub: Id| if element_of(s) == Some(hub) { (s, t) } else { (t, s) };
            match element.map(|e| e.kind()) {
                Some(ElementKind::ErParticipation(p)) => {
                    let (hub, other) = hub_of(p.relationship);
                    let one = p.cardinality.is_some_and(|c| c.max == CardinalityMax::Count(1));
                    ends.push((hub, other, one));
                }
                Some(ElementKind::ErSubtyping(p)) => {
                    let (hub, other) = hub_of(p.is_a);
                    ends.push((hub, other, p.supertype));
                }
                _ => {}
            }
        }
        Ok(Some(Self {
            nodes,
            lines,
            core,
            position,
            attributes,
            parts: ordered,
            hub_ends: ends,
            direct: direct_lines,
        }))
    }
}

fn sizes_of(g: &Graph, list: &[usize]) -> Vec<(f32, f32)> {
    list.iter().map(|&a| (g.nodes[a].bounds.width, g.nodes[a].bounds.height)).collect()
}

/// The room kept around core node `c` (across, down), the same on opposite sides and on the
/// grid: for its attributes, rows above and below it and more rings outward for many, and at
/// least `CHEN_PAD` (in IE and IDEF1X `LISTING_PAD`) for the ends of its lines.
fn reserve(g: &Graph, c: usize, listing: bool) -> (f32, f32) {
    let base = if listing { LISTING_PAD } else { CHEN_PAD };
    let attrs = sizes_of(g, &g.attributes[c]);
    if attrs.is_empty() {
        return (base, base);
    }
    let b = g.nodes[g.core[c]].bounds;
    let row = &attrs[..attrs.len().min(ROW_CAPACITY)];
    let row_width = row.iter().map(|a| a.0).sum::<f32>() + ROW_GAP * (row.len() as f32 - 1.0);
    let widest = attrs.iter().map(|a| a.0).fold(0.0, f32::max);
    let tallest = attrs.iter().map(|a| a.1).fold(0.0, f32::max);
    // A ring holds a row above and one below; beyond it the columns at the sides fill too.
    let rings = attrs.len().div_ceil(2 * ROW_CAPACITY);
    let mut across = (row_width - b.width) / 2.0;
    if rings > 1 {
        across = across.max(GAP + widest + (rings - 2) as f32 * (widest + COLUMN_GAP));
    }
    let down = GAP + tallest + (rings - 1) as f32 * RING_STEP;
    (snap_up(across + GRID).max(base), snap_up(down + GRID).max(base))
}

/// The top left corners of the core nodes as the first ER layout put them: in layers along
/// `direction`, a relationship below its "one" side and above its other entities, an IS-A
/// below its supertype and above its subtypes, in IE and IDEF1X a referenced table above the
/// tables referring to it; each node with room for its attributes on the sides its lines leave
/// free (found from a first round without any).
fn layered_plan(g: &Graph, direction: Direction) -> Vec<Point> {
    let edges = core_edges(g);
    let mut placed = g.clone();
    let first = layered_place(g, &edges, &vec![[false; 4]; g.core.len()], direction);
    apply(&mut placed, &first);
    layered_place(g, &edges, &used_sides(&placed), direction)
}

/// The edges between core positions for [`layered_plan`]: the "one" side above a relationship
/// (or else its first end), the others below; the supertype above an IS-A, its subtypes below;
/// a parent table above its child.
fn core_edges(g: &Graph) -> Vec<Edge> {
    let mut hubs: Vec<usize> = Vec::new();
    for &(hub, ..) in &g.hub_ends {
        if !hubs.contains(&hub) {
            hubs.push(hub);
        }
    }
    let mut edges = Vec::new();
    for hub in hubs {
        let Some(&h) = g.position.get(&hub) else { continue };
        let mine: Vec<(usize, bool)> = g
            .hub_ends
            .iter()
            .filter(|&&(x, other, _)| x == hub && other != hub)
            .filter_map(|&(_, other, upper)| Some((*g.position.get(&other)?, upper)))
            .collect();
        let hierarchy = g.nodes[hub].is_a;
        let upper = mine.iter().find(|e| e.1).or(if hierarchy { None } else { mine.first() });
        let upper = upper.map(|e| e.0);
        if let Some(u) = upper {
            edges.push(Edge { upper: u, lower: h, hierarchy });
        }
        let mut seen = Vec::new();
        for &(p, _) in &mine {
            if Some(p) == upper || seen.contains(&p) {
                continue;
            }
            seen.push(p);
            edges.push(Edge { upper: h, lower: p, hierarchy });
        }
    }
    for &(s, t) in &g.direct {
        if let (Some(&upper), Some(&lower)) = (g.position.get(&s), g.position.get(&t)) {
            edges.push(Edge { upper, lower, hierarchy: false });
        }
    }
    edges
}

/// The top left corners of the core nodes in layers of `edges`, on the grid, each with room
/// for its attributes in the places they take with lines on the sides `used`.
fn layered_place(g: &Graph, edges: &[Edge], used: &[Used], direction: Direction) -> Vec<Point> {
    let mut sizes = Vec::with_capacity(g.core.len());
    let mut offsets = Vec::with_capacity(g.core.len());
    for (c, &i) in g.core.iter().enumerate() {
        let b = g.nodes[i].bounds;
        let attrs = sizes_of(g, &g.attributes[c]);
        let slots = slots(b.width, b.height, &attrs, used[c]);
        // The box of the node and its attribute slots, around the node's center.
        let (mut x0, mut y0, mut x1, mut y1) =
            (-b.width / 2.0, -b.height / 2.0, b.width / 2.0, b.height / 2.0);
        for (s, &(w, h)) in slots.iter().zip(&attrs) {
            x0 = x0.min(s.center.x - w / 2.0);
            x1 = x1.max(s.center.x + w / 2.0);
            y0 = y0.min(s.center.y - h / 2.0);
            y1 = y1.max(s.center.y + h / 2.0);
        }
        let slack = if attrs.is_empty() { 0.0 } else { GRID };
        sizes.push(Size::new(x1 - x0 + 2.0 * slack, y1 - y0 + 2.0 * slack));
        offsets.push(Point::new(-x0 + slack - b.width / 2.0, -y0 + slack - b.height / 2.0));
    }
    let corners = layered(&sizes, edges, direction);
    // Run to the right, the middles go on the grid across the layers rather than the tops, so
    // that the line from an entity (40 high) to a relationship beside it (50 high) runs
    // straight.
    corners
        .iter()
        .zip(&offsets)
        .zip(&g.core)
        .map(|((p, o), &i)| {
            let (x, y, b) = (p.x + o.x, p.y + o.y, g.nodes[i].bounds);
            match direction {
                Direction::Down => Point::new(snap(x), snap(y)),
                Direction::Right => Point::new(snap(x), snap(y + b.height / 2.0) - b.height / 2.0),
            }
        })
        .collect()
}

/// The top left corners of the core nodes.
///
/// Entities, IS-As and the relationships that are not simply on a line between two entities
/// are placed by stress ([`stress::solve`]), each with the room for its attributes around it:
/// an IS-A below its supertype and above its subtypes; in IE and IDEF1X a referenced table
/// (the "one" side) before the tables that refer to it, along the flow. In Chen a
/// relationship between two entities goes on the straight line between them, several between
/// the same two side by side. Lines close to an axis are then made to run along it, parts that
/// no line joins are packed into a block, overlaps are removed and the nodes put on the grid
/// ([`tidy_boxes`]): their tops and left sides, but in Chen run to the right their middles
/// across, so that the line from an entity (40 high) to a relationship beside it (50 high)
/// runs straight. `labels` holds the widest label of the lines between each two core nodes
/// (by core position, the lower first): a line keeps room for it. `style` says how the plan
/// goes beyond the plain one (along `direction`, unfolded).
fn place_core(
    g: &Graph,
    listing: bool,
    direction: Direction,
    labels: &HashMap<(usize, usize), f32>,
    style: Style,
) -> Vec<Point> {
    let n = g.core.len();
    if n == 0 {
        return Vec::new();
    }
    let label = |a: usize, b: usize| labels.get(&(a.min(b), a.max(b))).copied().unwrap_or(0.0);
    let bounds = |c: usize| g.nodes[g.core[c]].bounds;
    let pads: Vec<(f32, f32)> = (0..n).map(|c| reserve(g, c, listing)).collect();
    // In Chen whole double grid steps, so that a room with its corner on the grid has its
    // middle there; in IE and IDEF1X the tables' corners go on the grid.
    let even = |v: f32| if listing { v } else { (v / (2.0 * GRID)).ceil() * 2.0 * GRID };
    let room: Vec<Size> = (0..n)
        .map(|c| {
            let b = bounds(c);
            Size::new(even(b.width + 2.0 * pads[c].0), even(b.height + 2.0 * pads[c].1))
        })
        .collect();
    // The ends of each relationship and IS-A, in core positions.
    let mut hubs: Vec<(usize, Vec<(usize, bool)>)> = Vec::new();
    for &(hub, other, upper) in &g.hub_ends {
        let (Some(&h), Some(&o)) = (g.position.get(&hub), g.position.get(&other)) else {
            continue;
        };
        match hubs.iter_mut().find(|e| e.0 == h) {
            Some(e) => e.1.push((o, upper)),
            None => hubs.push((h, vec![(o, upper)])),
        }
    }
    // Chen: relationships with a line to each of two entities, (relationship, one side, other).
    let mut on_line: Vec<(usize, usize, usize)> = Vec::new();
    if !listing {
        for (h, ends) in &hubs {
            if !g.nodes[g.core[*h]].relationship || ends.len() != 2 {
                continue;
            }
            let [(a, a_one), (b, _)] = [ends[0], ends[1]];
            if a == b || a == *h || b == *h {
                continue;
            }
            let b_one = ends[1].1;
            on_line.push(if b_one && !a_one { (*h, b, a) } else { (*h, a, b) });
        }
    }
    let lies_on_line = |c: usize| on_line.iter().any(|l| l.0 == c);
    let members: Vec<usize> = (0..n).filter(|&c| !lies_on_line(c)).collect();
    let mut stress_of: Vec<Option<usize>> = vec![None; n];
    for (k, &c) in members.iter().enumerate() {
        stress_of[c] = Some(k);
    }
    let m = members.len();
    // The links between the placed nodes (each pair once, the longest gap) and the same,
    // oriented for the start: the "one" side first.
    let mut links: Vec<Link> = Vec::new();
    let mut link_of: HashMap<(usize, usize), usize> = HashMap::new();
    let mut oriented: Vec<(usize, usize)> = Vec::new();
    let mut add = |a: Option<usize>, b: Option<usize>, gap: f32| {
        let (Some(a), Some(b)) = (a, b) else { return };
        if a == b {
            return;
        }
        let key = (a.min(b), a.max(b));
        match link_of.get(&key) {
            Some(&k) => links[k].gap = links[k].gap.max(gap),
            None => {
                link_of.insert(key, links.len());
                links.push(Link { a: key.0, b: key.1, gap, weight: 1.0 });
                oriented.push((a, b));
            }
        }
    };
    for &(h, a, b) in &on_line {
        let side = |o: usize| RHOMBUS_ROOM.max(label(h, o) + GRID);
        let gap = room[h].width.max(room[h].height) + side(a) + side(b);
        add(stress_of[a], stress_of[b], gap);
    }
    for (h, ends) in &hubs {
        if lies_on_line(*h) {
            continue;
        }
        let first = ends.iter().find(|e| e.1).map(|e| e.0);
        for &(o, _) in ends {
            let (hub, other) = (stress_of[*h], stress_of[o]);
            let gap = HUB_GAP.max(label(*h, o) + 2.0 * GRID);
            if Some(o) == first { add(other, hub, gap) } else { add(hub, other, gap) }
        }
    }
    for &(parent, child) in &g.direct {
        let (Some(&p), Some(&c)) = (g.position.get(&parent), g.position.get(&child)) else {
            continue;
        };
        add(stress_of[p], stress_of[c], TABLE_GAP.max(label(p, c) + 2.0 * GRID));
    }
    // What goes before what: an IS-A below its supertype and above its subtypes; in IE and
    // IDEF1X the "one" side of a relationship before it and it before the others, along the
    // flow: `direction`, or across it in a flipped plan.
    let flow = if style.flip { turned(direction) } else { direction };
    let along = match flow {
        Direction::Down => Axis::Y,
        Direction::Right => Axis::X,
    };
    let sizes: Vec<Size> = members.iter().map(|&c| room[c]).collect();
    // In IE and IDEF1X the order is weak: only the middles keep it, so that a table may stand
    // beside the one it refers to.
    let gap = |hard: bool, a: usize, b: usize, axis: Axis| {
        if hard {
            RANK_GAP
        } else {
            match axis {
                Axis::X => -(sizes[a].width + sizes[b].width) / 2.0,
                Axis::Y => -(sizes[a].height + sizes[b].height) / 2.0,
            }
        }
    };
    // (upper, lower, axis, gap) and whether it is the second, optional order of a pair.
    let mut ranked: Vec<((usize, usize, Axis, f32), bool)> = Vec::new();
    for (h, ends) in &hubs {
        let is_a = g.nodes[g.core[*h]].is_a;
        let Some(hs) = stress_of[*h] else { continue };
        if !is_a && !listing {
            continue;
        }
        let first = ends.iter().find(|e| e.1).map(|e| e.0);
        // A relationship without a "one" side has nothing before it.
        if !is_a && first.is_none() {
            continue;
        }
        let axis = if is_a { Axis::Y } else { along };
        for &(o, _) in ends {
            let Some(os) = stress_of[o].filter(|&os| os != hs) else { continue };
            let (upper, lower) = if Some(o) == first { (os, hs) } else { (hs, os) };
            ranked.push(((upper, lower, axis, gap(is_a, upper, lower, axis)), false));
            if !is_a {
                let other = if axis == Axis::X { Axis::Y } else { Axis::X };
                ranked.push(((upper, lower, other, gap(false, upper, lower, other)), true));
            }
        }
    }
    if listing {
        for &(parent, child) in &g.direct {
            let at = |i: usize| g.position.get(&i).and_then(|&c| stress_of[c]);
            if let (Some(p), Some(c)) = (at(parent), at(child)) {
                ranked.push(((p, c, along, gap(false, p, c, along)), false));
                let other = if along == Axis::X { Axis::Y } else { Axis::X };
                ranked.push(((p, c, other, gap(false, p, c, other)), true));
            }
        }
    }
    // In IE and IDEF1X a referenced table goes before the others along `direction` and, where
    // that untangles the picture as well, also not after them across it: above or left.
    let firm: Vec<_> = ranked.iter().filter(|r| !r.1).map(|r| r.0).collect();
    let all_ranked: Vec<_> = ranked.iter().map(|r| r.0).collect();
    let mut orders = vec![acyclic(m, &firm)];
    if listing {
        orders.insert(0, acyclic(m, &all_ranked));
    }
    // The start: layers of what goes before what, the other links ordered the same way.
    let mut start_edges: Vec<Edge> = orders[orders.len() - 1]
        .iter()
        .map(|s| Edge { upper: s.upper, lower: s.lower, hierarchy: true })
        .collect();
    start_edges.extend(oriented.iter().map(|&(a, b)| Edge {
        upper: a,
        lower: b,
        hierarchy: false,
    }));
    let layers = |direction: Direction| -> Vec<Point> {
        layered(&sizes, &start_edges, direction)
            .iter()
            .zip(&sizes)
            .map(|(p, s)| Point::new(p.x + s.width / 2.0, p.y + s.height / 2.0))
            .collect()
    };
    let pairs: Vec<(usize, usize)> = links.iter().map(|l| (l.a, l.b)).collect();
    let all: Vec<usize> = (0..m).collect();
    // The subtypes of each IS-A, each with the next.
    let mut siblings = Vec::new();
    for (h, ends) in &hubs {
        if g.nodes[g.core[*h]].is_a {
            let subtypes: Vec<usize> =
                ends.iter().filter(|e| !e.1).filter_map(|e| stress_of[e.0]).collect();
            siblings.extend(subtypes.windows(2).map(|w| (w[0], w[1])));
        }
    }
    // Stress finds a good picture near where it starts: from layers down, layers across and
    // the graph's own main axes, the least tangled picture wins, then the smallest.
    // Layers along the flow first: between equally good pictures it wins.
    let starts = [layers(flow), layers(turned(flow)), mds_start(&sizes, &links)];
    // Folded: two nodes with a line each to a third (none of them an IS-A) want to be only
    // `FOLD` times as far apart as along the two lines, so that a chain turns corners
    // instead of running on in a straight line.
    let mut stress_links = links.clone();
    if style.fold {
        let reach = |a: usize, b: usize| {
            (sizes[a].width + sizes[b].width + sizes[a].height + sizes[b].height) / 4.0
        };
        let is_a = |k: usize| g.nodes[g.core[members[k]]].is_a;
        for mid in (0..m).filter(|&k| !is_a(k)) {
            let ends: Vec<(usize, f32)> = links
                .iter()
                .filter_map(|l| match (l.a == mid, l.b == mid) {
                    (true, _) => Some((l.b, l.gap)),
                    (_, true) => Some((l.a, l.gap)),
                    _ => None,
                })
                .filter(|&(o, _)| !is_a(o))
                .collect();
            for (i, &(a, ga)) in ends.iter().enumerate() {
                for &(c, gc) in &ends[i + 1..] {
                    let key = (a.min(c), a.max(c));
                    if links.iter().any(|l| (l.a, l.b) == key) {
                        continue;
                    }
                    let along = reach(a, mid) + ga + reach(mid, c) + gc;
                    let gap = (FOLD * along - reach(a, c)).max(ga.min(gc));
                    stress_links.push(Link { a: key.0, b: key.1, gap, weight: 1.0 });
                }
            }
        }
    }
    let mut best: Option<((usize, f32), Vec<Point>)> = None;
    for separations in &orders {
        for start in &starts {
            let problem = Problem {
                sizes: sizes.clone(),
                start: start.clone(),
                links: stress_links.clone(),
                separations: separations.clone(),
                alignments: Vec::new(),
                pin: 0.0,
                clearance: STRESS_CLEARANCE,
            };
            let mut centers = stress::solve(&problem);
            line_up(&mut centers, &sizes, &pairs, &siblings, separations, style.spread);
            let key = (tangle(&centers, &sizes, &pairs, &all), extent(&centers, &sizes));
            // A smaller picture wins only by a tenth.
            let better = |b: &(usize, f32)| key.0 < b.0 || (key.0 == b.0 && key.1 < 0.9 * b.1);
            if best.as_ref().is_none_or(|b| better(&b.0)) {
                best = Some((key, centers));
            }
        }
    }
    let Some((_, centers)) = best else { return Vec::new() };
    let mut at: Vec<Point> = vec![Point::new(0.0, 0.0); n];
    for (k, &c) in members.iter().enumerate() {
        at[c] = centers[k];
    }
    on_lines(&mut at, &on_line, &room);
    let mut joined: Vec<(usize, usize)> = g
        .lines
        .iter()
        .filter(|l| l.core)
        .filter_map(|l| Some((*g.position.get(&l.ends[0])?, *g.position.get(&l.ends[1])?)))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    joined.sort_unstable();
    joined.dedup();
    // Each node with its room around it: the same on opposite sides, as the attributes are put
    // only once the lines are drawn.
    let rect = |c: usize, p: Point| {
        Rect::new(
            p.x - room[c].width / 2.0,
            p.y - room[c].height / 2.0,
            room[c].width,
            room[c].height,
        )
    };
    let mut placed: Vec<Rect> = (0..n).map(|c| rect(c, at[c])).collect();
    close_gaps(&mut placed, Axis::X);
    close_gaps(&mut placed, Axis::Y);
    pack(&mut placed, &joined);
    for (c, r) in placed.iter().enumerate() {
        at[c] = r.center();
    }
    on_lines(&mut at, &on_line, &room);
    let boxes: Vec<TidyBox> = (0..n)
        .map(|c| TidyBox { rect: rect(c, at[c]), fixed: false, whole_steps: false })
        .collect();
    let mut origins = tidy_boxes(&boxes, &joined);
    let sizes: Vec<Size> = boxes.iter().map(|b| b.rect.size()).collect();
    push_apart(&mut origins, &sizes);
    straighten(&mut origins, &sizes, &on_line);
    if style.straighten {
        straighten_lines(&mut origins, &sizes, &joined);
    }
    (0..n)
        .map(|c| {
            let b = bounds(c);
            let center =
                Point::new(origins[c].x + room[c].width / 2.0, origins[c].y + room[c].height / 2.0);
            let x = snap(center.x - b.width / 2.0);
            if !listing && direction == Direction::Right {
                Point::new(x, snap(center.y) - b.height / 2.0)
            } else {
                Point::new(x, snap(center.y - b.height / 2.0))
            }
        })
        .collect()
}

/// A relationship of `on_line` alone between two entities in a row (or column) that is a grid
/// step or so beside it moves into the row, where its room stays clear of the others: boxes of
/// `sizes` at `origins`, on the grid with their middles.
fn straighten(origins: &mut [Point], sizes: &[Size], on_line: &[(usize, usize, usize)]) {
    let center = |o: &[Point], i: usize| {
        Point::new(o[i].x + sizes[i].width / 2.0, o[i].y + sizes[i].height / 2.0)
    };
    for &(h, a, b) in on_line {
        let alone = on_line.iter().filter(|l| (l.1.min(l.2), l.1.max(l.2)) == (a.min(b), a.max(b)));
        if alone.count() > 1 {
            continue;
        }
        let (ca, cb, ch) = (center(origins, a), center(origins, b), center(origins, h));
        let mut moved = origins[h];
        if (ca.y - cb.y).abs() < 0.5 && (ch.y - ca.y).abs() <= GRID + 0.5 {
            moved.y = ca.y - sizes[h].height / 2.0;
        } else if (ca.x - cb.x).abs() < 0.5 && (ch.x - ca.x).abs() <= GRID + 0.5 {
            moved.x = ca.x - sizes[h].width / 2.0;
        } else {
            continue;
        }
        let r = Rect::from_origin_size(moved, sizes[h]);
        let clear = (0..origins.len())
            .all(|i| i == h || !overlap(&r, &Rect::from_origin_size(origins[i], sizes[i])));
        if clear {
            origins[h] = moved;
        }
    }
}

/// Lines of `joined` that run a little off an axis are made straight: the boxes of `sizes` at
/// `origins` at one end, with all that its straight lines
/// along that axis join it to, move across by up to `STRAIGHTEN`, where they keep clear of the
/// others; the smaller group first. Moving a whole row (or column) keeps its own lines
/// straight.
fn straighten_lines(origins: &mut [Point], sizes: &[Size], joined: &[(usize, usize)]) {
    let n = origins.len();
    let center = |o: &[Point], i: usize| {
        Point::new(o[i].x + sizes[i].width / 2.0, o[i].y + sizes[i].height / 2.0)
    };
    // The boxes that straight lines along a row (or a column) join to `i`.
    let group = |o: &[Point], i: usize, row: bool| {
        let mut members = vec![i];
        let mut k = 0;
        while k < members.len() {
            let m = members[k];
            for &(a, b) in joined {
                let other = if a == m {
                    b
                } else if b == m {
                    a
                } else {
                    continue;
                };
                let (p, q) = (center(o, m), center(o, other));
                let level = if row { (p.y - q.y).abs() } else { (p.x - q.x).abs() };
                if level < 0.5 && !members.contains(&other) {
                    members.push(other);
                }
            }
            k += 1;
        }
        members
    };
    for _ in 0..3 {
        let mut moved = false;
        for &(a, b) in joined {
            let (p, q) = (center(origins, a), center(origins, b));
            let (dx, dy) = (q.x - p.x, q.y - p.y);
            let near = |d: f32| d.abs() >= 0.5 && d.abs() <= STRAIGHTEN;
            // A row moves up or down, a column sideways.
            let row = dx.abs() >= dy.abs();
            if !(if row { near(dy) } else { near(dx) }) {
                continue;
            }
            let (ga, gb) = (group(origins, a, row), group(origins, b, row));
            if ga.iter().any(|m| gb.contains(m)) {
                continue;
            }
            let shift = |sign: f32| {
                if row { Point::new(0.0, sign * dy) } else { Point::new(sign * dx, 0.0) }
            };
            let mut tries = [(ga, shift(1.0)), (gb, shift(-1.0))];
            if tries[1].0.len() < tries[0].0.len() {
                tries.swap(0, 1);
            }
            for (members, by) in tries {
                let rect = |i: usize| {
                    let o = if members.contains(&i) {
                        origins[i].offset(by.x, by.y)
                    } else {
                        origins[i]
                    };
                    Rect::from_origin_size(o, sizes[i])
                };
                let clear = members
                    .iter()
                    .all(|&m| (0..n).all(|k| members.contains(&k) || !overlap(&rect(m), &rect(k))));
                // No other line at what moves may leave the band near an axis.
                let mut trial = origins.to_vec();
                for &m in &members {
                    trial[m] = trial[m].offset(by.x, by.y);
                }
                let near = |o: &[Point]| {
                    joined
                        .iter()
                        .filter(|&&(p, q)| members.contains(&p) != members.contains(&q))
                        .filter(|&&(p, q)| near_axis(center(o, p), center(o, q)))
                        .count()
                };
                if clear && near(&trial) >= near(origins) {
                    for &m in &members {
                        origins[m] = origins[m].offset(by.x, by.y);
                    }
                    moved = true;
                    break;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

/// Whether the line from `p` to `q` runs within [`quality::NEAR_AXIS_DEGREES`] of an axis.
fn near_axis(p: Point, q: Point) -> bool {
    let angle = (q.y - p.y).abs().atan2((q.x - p.x).abs()).to_degrees();
    angle <= quality::NEAR_AXIS_DEGREES || angle >= 90.0 - quality::NEAR_AXIS_DEGREES
}

/// Puts each relationship of `on_line` (relationship, one entity, the other) on the middle of
/// the line between its two entities; several between the same two side by side across it,
/// as far apart as their `room` needs.
fn on_lines(at: &mut [Point], on_line: &[(usize, usize, usize)], room: &[Size]) {
    let mut pairs: Vec<((usize, usize), Vec<usize>)> = Vec::new();
    for &(h, a, b) in on_line {
        let key = (a.min(b), a.max(b));
        match pairs.iter_mut().find(|p| p.0 == key) {
            Some(p) => p.1.push(h),
            None => pairs.push((key, vec![h])),
        }
    }
    for ((a, b), rhombi) in pairs {
        let (pa, pb) = (at[a], at[b]);
        let (dx, dy) = (pb.x - pa.x, pb.y - pa.y);
        let len = dx.hypot(dy);
        let (nx, ny) = if len > 0.0 { (-dy / len, dx / len) } else { (0.0, 1.0) };
        // The middle of the stretch between the rooms of the two, where the line leaves them.
        let leaves = |s: Size| {
            let (ux, uy) = (ny.abs(), nx.abs());
            let x = if ux > 0.0 { s.width / 2.0 / ux } else { f32::INFINITY };
            let y = if uy > 0.0 { s.height / 2.0 / uy } else { f32::INFINITY };
            x.min(y)
        };
        let (ta, tb) = (leaves(room[a]), leaves(room[b]));
        let t = if len > 0.0 && ta + tb < len { (ta + (len - tb)) / 2.0 / len } else { 0.5 };
        let mid = Point::new(pa.x + t * dx, pa.y + t * dy);
        let spread = rhombi
            .iter()
            .map(|&h| nx.abs() * room[h].width + ny.abs() * room[h].height)
            .fold(0.0, f32::max)
            + ROW_GAP;
        let k = rhombi.len() as f32;
        for (i, &h) in rhombi.iter().enumerate() {
            let off = (i as f32 - (k - 1.0) / 2.0) * spread;
            at[h] = Point::new(mid.x + nx * off, mid.y + ny * off);
        }
    }
}

/// The area of the bounding box of boxes of `sizes` around `centers`, times how far its sides
/// are from 1:1 beyond 2:1; nothing while it fits on a screen (`SCREEN` by `SCREEN`), where
/// any shape will do.
fn extent(centers: &[Point], sizes: &[Size]) -> f32 {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (c, s) in centers.iter().zip(sizes) {
        x0 = x0.min(c.x - s.width / 2.0);
        x1 = x1.max(c.x + s.width / 2.0);
        y0 = y0.min(c.y - s.height / 2.0);
        y1 = y1.max(c.y + s.height / 2.0);
    }
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    if w.max(h) <= SCREEN {
        return 0.0;
    }
    let long = (w / h).max(h / w);
    w * h * (long / 2.0).max(1.0)
}

/// Start positions by classical scaling (Torgerson): the two main axes of the squared
/// distances in the graph, found by power iteration from a fixed vector. Parts that no line
/// joins are as far apart as the longest distance and a half.
fn mds_start(sizes: &[Size], links: &[Link]) -> Vec<Point> {
    let n = sizes.len();
    if n < 3 {
        return (0..n).map(|i| Point::new(i as f32 * 200.0, 0.0)).collect();
    }
    let mut next: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for l in links {
        let (a, b) = (sizes[l.a], sizes[l.b]);
        let d = (a.width + b.width + a.height + b.height) / 4.0 + l.gap;
        next[l.a].push((l.b, d));
        next[l.b].push((l.a, d));
    }
    let mut d = vec![f32::INFINITY; n * n];
    for s in 0..n {
        let row = &mut d[s * n..(s + 1) * n];
        row[s] = 0.0;
        let mut done = vec![false; n];
        loop {
            let mut best = None;
            for v in 0..n {
                if !done[v] && row[v].is_finite() && best.is_none_or(|b: usize| row[v] < row[b]) {
                    best = Some(v);
                }
            }
            let Some(u) = best else { break };
            done[u] = true;
            for &(v, w) in &next[u] {
                if row[u] + w < row[v] {
                    row[v] = row[u] + w;
                }
            }
        }
    }
    let far = d.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max) * 1.5 + 200.0;
    // B = -1/2 J D² J
    let mut b: Vec<f64> =
        d.iter().map(|&v| if v.is_finite() { f64::from(v) } else { f64::from(far) }).collect();
    for v in &mut b {
        *v = -0.5 * *v * *v;
    }
    let row_mean: Vec<f64> =
        (0..n).map(|i| b[i * n..(i + 1) * n].iter().sum::<f64>() / n as f64).collect();
    let mean = row_mean.iter().sum::<f64>() / n as f64;
    for i in 0..n {
        for j in 0..n {
            b[i * n + j] += mean - row_mean[i] - row_mean[j];
        }
    }
    let mut axes: Vec<(Vec<f64>, f64)> = Vec::new();
    for k in 0..2 {
        let mut v: Vec<f64> = (0..n).map(|i| ((i * 7 + k * 3) % 11) as f64 - 5.0).collect();
        let mut lambda = 0.0;
        for _ in 0..200 {
            // Without the axes found before.
            for (u, _) in &axes {
                let dot: f64 = v.iter().zip(u).map(|(a, b)| a * b).sum();
                for (x, y) in v.iter_mut().zip(u) {
                    *x -= dot * y;
                }
            }
            let mut w = vec![0.0f64; n];
            for i in 0..n {
                w[i] = (0..n).map(|j| b[i * n + j] * v[j]).sum();
            }
            let norm = w.iter().map(|x| x * x).sum::<f64>().sqrt();
            if norm < 1e-9 {
                break;
            }
            lambda = norm;
            v = w.into_iter().map(|x| x / norm).collect();
        }
        axes.push((v, lambda));
    }
    (0..n)
        .map(|i| {
            let x = axes[0].0[i] * axes[0].1.sqrt();
            let y = axes[1].0[i] * axes[1].1.sqrt();
            Point::new(x as f32, y as f32)
        })
        .collect()
}

/// Boxes of `sizes` at `origins` (on the grid) that still overlap are pushed apart: the one
/// further right (or down) moves on, along the axis where they overlap less, to the next grid
/// line clear of the other.
fn push_apart(origins: &mut [Point], sizes: &[Size]) {
    let n = origins.len();
    for _ in 0..n.max(8) {
        let mut moved = false;
        for a in 0..n {
            for b in a + 1..n {
                let (ra, rb) = (
                    Rect::from_origin_size(origins[a], sizes[a]),
                    Rect::from_origin_size(origins[b], sizes[b]),
                );
                if !overlap(&ra, &rb) {
                    continue;
                }
                let ox = (ra.right() - rb.x).min(rb.right() - ra.x);
                let oy = (ra.bottom() - rb.y).min(rb.bottom() - ra.y);
                let (ca, cb) = (ra.center(), rb.center());
                if ox <= oy {
                    let (first, second) = if (ca.x, a) <= (cb.x, b) { (a, b) } else { (b, a) };
                    origins[second].x = snap_up(origins[first].x + sizes[first].width);
                } else {
                    let (first, second) = if (ca.y, a) <= (cb.y, b) { (a, b) } else { (b, a) };
                    origins[second].y = snap_up(origins[first].y + sizes[first].height);
                }
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// The separations `ranked` asks for (upper, lower, axis), in its order, each pair once and
/// without those that would close a cycle along their axis.
fn acyclic(n: usize, ranked: &[(usize, usize, Axis, f32)]) -> Vec<Separation> {
    let mut out = Vec::new();
    let mut next: [Vec<Vec<usize>>; 2] = [vec![Vec::new(); n], vec![Vec::new(); n]];
    for &(upper, lower, axis, gap) in ranked {
        let k = usize::from(axis == Axis::Y);
        if upper == lower || next[k][upper].contains(&lower) {
            continue;
        }
        // Whether `upper` can already be reached from `lower`.
        let mut seen = vec![false; n];
        let mut stack = vec![lower];
        let mut cycle = false;
        while let Some(v) = stack.pop() {
            if v == upper {
                cycle = true;
                break;
            }
            if !std::mem::replace(&mut seen[v], true) {
                stack.extend(&next[k][v]);
            }
        }
        if !cycle {
            next[k][upper].push(lower);
            out.push(Separation { upper, lower, axis, gap });
        }
    }
    out
}

/// Lines that run within `ALIGN_DEGREES` of an axis are made to run along it: their two ends
/// go into one row (or column), the straightest lines first, where the boxes of the row keep
/// clear of each other along it and every separation still holds.
fn line_up(
    centers: &mut [Point],
    sizes: &[Size],
    links: &[(usize, usize)],
    siblings: &[(usize, usize)],
    separations: &[Separation],
    spread: bool,
) {
    let n = centers.len();
    let tan = ALIGN_DEGREES.to_radians().tan();
    // (how far off, a, b, in a row)
    let mut candidates: Vec<(f32, usize, usize, bool)> = Vec::new();
    for &(a, b) in links {
        let dx = (centers[b].x - centers[a].x).abs();
        let dy = (centers[b].y - centers[a].y).abs();
        if dx > 0.0 && dy <= tan * dx {
            candidates.push((dy / dx, a, b, true));
        } else if dy > 0.0 && dx <= tan * dy {
            candidates.push((dx / dy, a, b, false));
        }
    }
    // The subtypes of an IS-A side by side in a row.
    for &(a, b) in siblings {
        let dx = (centers[b].x - centers[a].x).abs();
        if dx > 0.0 {
            candidates.push(((centers[b].y - centers[a].y).abs() / dx, a, b, true));
        }
    }
    candidates.sort_by(|p, q| p.0.total_cmp(&q.0).then((p.1, p.2, p.3).cmp(&(q.1, q.2, q.3))));
    // The row (or column) of each box.
    let mut group: [Vec<usize>; 2] = [(0..n).collect(), (0..n).collect()];
    for (_, a, b, row) in candidates {
        let k = usize::from(!row);
        let (ga, gb) = (group[k][a], group[k][b]);
        if ga == gb {
            continue;
        }
        let joined: Vec<usize> =
            (0..n).filter(|&i| group[k][i] == ga || group[k][i] == gb).collect();
        // Along the row: x for a row, y for a column; across: the other.
        let along = |c: &[Point], i: usize| if row { c[i].x } else { c[i].y };
        let across = |c: &[Point], i: usize| if row { c[i].y } else { c[i].x };
        let length = |i: usize| if row { sizes[i].width } else { sizes[i].height };
        let thickness = |i: usize| if row { sizes[i].height } else { sizes[i].width };
        let clear = joined.iter().enumerate().all(|(i, &p)| {
            joined[i + 1..].iter().all(|&q| {
                (along(centers, p) - along(centers, q)).abs() >= (length(p) + length(q)) / 2.0
            })
        });
        // With `spread`, boxes in each other's way along the row move apart where none of the
        // boxes that move is lined up the other way too.
        let crosswise = |i: usize| (0..n).any(|j| j != i && group[1 - k][j] == group[1 - k][i]);
        let spread = !clear && spread;
        if !clear && !spread {
            continue;
        }
        // The row goes through the middle, or else where the first or the last of it lies.
        let levels = joined.iter().map(|&i| across(centers, i));
        let mean = levels.clone().sum::<f32>() / joined.len() as f32;
        let low = levels.clone().fold(f32::MAX, f32::min);
        let high = levels.fold(f32::MIN, f32::max);
        let axis = if row { Axis::Y } else { Axis::X };
        let holds = |level: f32| {
            let at = |i: usize| if joined.contains(&i) { level } else { across(centers, i) };
            separations
                .iter()
                .filter(|s| {
                    s.axis == axis && (joined.contains(&s.upper) || joined.contains(&s.lower))
                })
                .all(|s| {
                    at(s.upper) + (thickness(s.upper) + thickness(s.lower)) / 2.0 + s.gap
                        <= at(s.lower) + 0.5
                })
        };
        let Some(level) = [mean, high, low].into_iter().find(|&l| holds(l)) else { continue };
        let mut trial = centers.to_vec();
        for &i in &joined {
            if row {
                trial[i].y = level;
            } else {
                trial[i].x = level;
            }
        }
        if spread {
            // Onward from the first, or else back from the last.
            let mut order = joined.clone();
            order.sort_by(|&p, &q| along(centers, p).total_cmp(&along(centers, q)).then(p.cmp(&q)));
            let mut done = false;
            for sign in [1.0f32, -1.0] {
                let mut moved = trial.clone();
                let mut fine = true;
                for w in 1..order.len() {
                    let (p, q) = (order[w - 1], order[w]);
                    let gap = (length(p) + length(q)) / 2.0;
                    if (along(&moved, q) - along(&moved, p)) * sign >= gap {
                        continue;
                    }
                    if crosswise(q) {
                        fine = false;
                        break;
                    }
                    let to = along(&moved, p) + sign * gap;
                    if row {
                        moved[q].x = to;
                    } else {
                        moved[q].y = to;
                    }
                }
                if fine {
                    trial = moved;
                    done = true;
                    break;
                }
                order.reverse();
            }
            if !done {
                continue;
            }
        }
        // Only where the lines at what moves cross no more lines and nodes than before.
        if tangle(&trial, sizes, links, &joined) > tangle(centers, sizes, links, &joined) {
            continue;
        }
        centers.copy_from_slice(&trial);
        for &i in &joined {
            group[k][i] = ga;
        }
    }
}

/// How tangled the lines at the boxes `moved` are, the links drawn straight between centers:
/// crossings of their lines with other lines, and three for each box that a line runs
/// through (theirs through others, others' through theirs).
fn tangle(centers: &[Point], sizes: &[Size], links: &[(usize, usize)], moved: &[usize]) -> usize {
    let rect = |i: usize| {
        let s = sizes[i];
        Rect::new(centers[i].x - s.width / 2.0, centers[i].y - s.height / 2.0, s.width, s.height)
            .inflate(-1.0)
    };
    let touches = |&(a, b): &(usize, usize)| moved.contains(&a) || moved.contains(&b);
    let mut count = 0;
    for (k, &(a, b)) in links.iter().enumerate() {
        let (p, q) = (centers[a], centers[b]);
        if touches(&links[k]) {
            for (j, &(c, d)) in links.iter().enumerate() {
                // Each pair once; lines that share an end do not cross.
                if (touches(&links[j]) && j <= k) || c == a || c == b || d == a || d == b {
                    continue;
                }
                if segments_cross(p, q, centers[c], centers[d]) {
                    count += 1;
                }
            }
            count += 3
                * (0..centers.len())
                    .filter(|&i| i != a && i != b && segment_hits(p, q, &rect(i)))
                    .count();
        } else {
            count += 3 * moved.iter().filter(|&&i| segment_hits(p, q, &rect(i))).count();
        }
    }
    count
}

/// Empty bands across the whole picture, where no box lies, are made at most `BAND` wide
/// along `axis`: what lies beyond one moves closer, everything keeping its order and its
/// rows and columns. Stress pushes the branches of a tree far out.
fn close_gaps(boxes: &mut [Rect], axis: Axis) {
    let span = |i: usize| match axis {
        Axis::X => (boxes[i].x, boxes[i].right()),
        Axis::Y => (boxes[i].y, boxes[i].bottom()),
    };
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| span(a).0.total_cmp(&span(b).0).then(a.cmp(&b)));
    let mut shift = 0.0f32;
    let mut reach = f32::MIN;
    let mut moves = vec![0.0f32; boxes.len()];
    for &i in &order {
        let (start, end) = span(i);
        if reach > f32::MIN && start - reach > BAND {
            shift += start - reach - BAND;
        }
        moves[i] = shift;
        reach = reach.max(end);
    }
    for (b, m) in boxes.iter_mut().zip(moves) {
        match axis {
            Axis::X => b.x -= m,
            Axis::Y => b.y -= m,
        }
    }
}

/// Parts that no line joins go into rows of a roughly square block, the largest first and
/// lone nodes last, each keeping its own shape.
fn pack(boxes: &mut [Rect], links: &[(usize, usize)]) {
    let n = boxes.len();
    let mut part: Vec<usize> = (0..n).collect();
    fn find(part: &mut [usize], mut i: usize) -> usize {
        while part[i] != i {
            part[i] = part[part[i]];
            i = part[i];
        }
        i
    }
    for &(a, b) in links {
        let (ra, rb) = (find(&mut part, a), find(&mut part, b));
        if ra != rb {
            part[ra.max(rb)] = ra.min(rb);
        }
    }
    let mut parts: Vec<Vec<usize>> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    for i in 0..n {
        let root = find(&mut part, i);
        let k = *index.entry(root).or_insert_with(|| {
            parts.push(Vec::new());
            parts.len() - 1
        });
        parts[k].push(i);
    }
    if parts.len() < 2 {
        return;
    }
    let extent = |members: &[usize]| {
        members.iter().map(|&i| boxes[i]).reduce(|a, b| a.union(&b)).unwrap_or_default()
    };
    let mut placed: Vec<(Vec<usize>, Rect)> = parts
        .into_iter()
        .map(|p| {
            let r = extent(&p);
            (p, r)
        })
        .collect();
    placed.sort_by(|a, b| {
        let area = |r: &Rect| r.width * r.height;
        let lone = (a.0.len() == 1, b.0.len() == 1);
        let larger = if lone == (true, true) {
            std::cmp::Ordering::Equal
        } else {
            area(&b.1).total_cmp(&area(&a.1))
        };
        lone.0.cmp(&lone.1).then(larger).then(a.0[0].cmp(&b.0[0]))
    });
    let total: f32 = placed.iter().map(|p| (p.1.width + PART_GAP) * (p.1.height + PART_GAP)).sum();
    let widest = placed.iter().map(|p| p.1.width).fold(0.0, f32::max);
    let row_width = widest.max(total.sqrt() * 1.2);
    let (mut x, mut y, mut row_height) = (0.0f32, 0.0f32, 0.0f32);
    for (members, r) in placed {
        if x > 0.0 && x + r.width > row_width {
            (x, y, row_height) = (0.0, y + row_height + PART_GAP, 0.0);
        }
        for i in members {
            boxes[i] = boxes[i].translate(x - r.x, y - r.y);
        }
        x += r.width + PART_GAP;
        row_height = row_height.max(r.height);
    }
}

/// Puts each attribute on the middle of its owner until it is placed, so that where it was
/// before does not change where the labels of the lines go, and arranging again gives the
/// same picture.
fn park_attributes(g: &mut Graph) {
    for c in 0..g.core.len() {
        let owner = g.nodes[g.core[c]].bounds.center();
        for &a in &g.attributes[c] {
            let b = &mut g.nodes[a].bounds;
            (b.x, b.y) = (owner.x - b.width / 2.0, owner.y - b.height / 2.0);
        }
    }
    for k in 0..g.parts.len() {
        let (part, parent) = g.parts[k];
        let at = g.nodes[parent].bounds.center();
        let b = &mut g.nodes[part].bounds;
        (b.x, b.y) = (at.x - b.width / 2.0, at.y - b.height / 2.0);
    }
}

/// Moves the core nodes; lines that join the same two nodes are spread apart.
fn apply(g: &mut Graph, corners: &[Point]) {
    for (&i, p) in g.core.iter().zip(corners) {
        let b = &mut g.nodes[i].bounds;
        b.x = p.x;
        b.y = p.y;
    }
    let mut order: Vec<(usize, usize)> = Vec::new();
    let mut groups: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (k, l) in g.lines.iter_mut().enumerate() {
        l.waypoints.clear();
        let [a, b] = l.ends;
        let pair = (a.min(b), a.max(b));
        let list = groups.entry(pair).or_default();
        if list.is_empty() {
            order.push(pair);
        }
        list.push(k);
    }
    for pair in order {
        let lines = &groups[&pair];
        if lines.len() < 2 {
            continue;
        }
        let (ca, cb) = (g.nodes[pair.0].bounds.center(), g.nodes[pair.1].bounds.center());
        let (dx, dy) = (cb.x - ca.x, cb.y - ca.y);
        let len = dx.hypot(dy);
        let (nx, ny) = if len > 0.0 { (-dy / len, dx / len) } else { (1.0, 0.0) };
        // A line from a node to itself gets its bend beside the node.
        let reach = if len > 0.0 { 0.0 } else { g.nodes[pair.0].bounds.width / 2.0 + GAP };
        let mid = Point::new((ca.x + cb.x) / 2.0 + reach, (ca.y + cb.y) / 2.0);
        let m = lines.len() as f32;
        for (k, &l) in lines.iter().enumerate() {
            let off = (k as f32 - (m - 1.0) / 2.0) * PARALLEL_SPREAD;
            if off != 0.0 {
                g.lines[l].waypoints = vec![Point::new(mid.x + nx * off, mid.y + ny * off)];
            }
        }
    }
}

/// Lines between core nodes that would run through another core node go around it: with one
/// bend beside it or two along its side, whichever is shortest and clear of the other core
/// nodes. A line that skips a layer of the layered layout passes a node there.
fn detour(g: &mut Graph) {
    let boxes: Vec<(usize, Rect)> = g.core.iter().map(|&i| (i, g.nodes[i].bounds)).collect();
    let center = |g: &Graph, i: usize| g.nodes[i].bounds.center();
    for index in 0..g.lines.len() {
        let line = &g.lines[index];
        if !line.core || line.ends[0] == line.ends[1] {
            continue;
        }
        // The other lines between core nodes, as they run now: a detour crosses few of them.
        let crossed: Vec<Vec<Point>> = g
            .lines
            .iter()
            .enumerate()
            .filter(|(j, o)| *j != index && o.core && o.ends[0] != o.ends[1])
            .map(|(_, o)| {
                std::iter::once(center(g, o.ends[0]))
                    .chain(o.waypoints.iter().copied())
                    .chain([center(g, o.ends[1])])
                    .collect()
            })
            .collect();
        // Crossing another line counts once, running along one twice.
        let crossings = |stretch: &[Point]| -> usize {
            stretch
                .windows(2)
                .map(|w| {
                    crossed
                        .iter()
                        .flat_map(|o| o.windows(2))
                        .map(|v| {
                            if segments_cross(w[0], w[1], v[0], v[1]) {
                                1
                            } else if runs_along(w[0], w[1], v[0], v[1]) {
                                2
                            } else {
                                0
                            }
                        })
                        .sum::<usize>()
                })
                .sum()
        };
        let (from, to) = (center(g, line.ends[0]), center(g, line.ends[1]));
        let l = &mut g.lines[index];
        let [s, t] = l.ends;
        let others: Vec<Rect> =
            boxes.iter().filter(|(i, _)| *i != s && *i != t).map(|(_, r)| *r).collect();
        let path_of = |waypoints: &[Point]| -> Vec<Point> {
            std::iter::once(from).chain(waypoints.iter().copied()).chain([to]).collect()
        };
        // Whether a segment runs through one of the other nodes, kept `by` away from them.
        let blocked = |a: Point, b: Point, by: f32| -> Option<Rect> {
            others.iter().find(|r| segment_hits(a, b, &r.inflate(by))).copied()
        };
        // A bend that spreads parallel lines and fell into another node moves out of it,
        // sideways: to the side of the node's middle it lies on.
        for p in &mut l.waypoints {
            if let Some(r) = others.iter().find(|r| inside(*p, &r.inflate(DETOUR_GAP / 2.0))) {
                let vertical = (to.y - from.y).abs() >= (to.x - from.x).abs();
                let c = r.center();
                if vertical {
                    p.x = if p.x < c.x { r.x - DETOUR_GAP } else { r.x + r.width + DETOUR_GAP };
                    p.x = snap(p.x);
                } else {
                    p.y = if p.y < c.y { r.y - DETOUR_GAP } else { r.y + r.height + DETOUR_GAP };
                    p.y = snap(p.y);
                }
            }
        }
        // Several nodes in a row are passed one after the other.
        for _ in 0..6 {
            let path = path_of(&l.waypoints);
            let Some((k, r)) = path
                .windows(2)
                .enumerate()
                .find_map(|(k, w)| blocked(w[0], w[1], 0.0).map(|r| (k, r)))
            else {
                break;
            };
            let (a, b) = (path[k], path[k + 1]);
            // Past the line ends crowding at the node's edge, one and a half `DETOUR_GAP`
            // away, or halfway to the next node on that side when that is nearer, but at
            // least `DETOUR_GAP`.
            let beside = |o: &Rect, across: bool| {
                if across {
                    o.y < r.y + r.height && r.y < o.y + o.height
                } else {
                    o.x < r.x + r.width && r.x < o.x + o.width
                }
            };
            let toward = |edge: f32, sign: f32, across: bool| -> f32 {
                let next = boxes
                    .iter()
                    .map(|(_, o)| o)
                    .filter(|o| beside(o, across) && **o != r)
                    .map(|o| match (across, sign > 0.0) {
                        (true, true) => o.x - edge,
                        (true, false) => edge - (o.x + o.width),
                        (false, true) => o.y - edge,
                        (false, false) => edge - (o.y + o.height),
                    })
                    .filter(|d| *d > 0.0)
                    .fold(f32::INFINITY, f32::min);
                let reach = (next / 2.0).clamp(DETOUR_GAP, 1.5 * DETOUR_GAP);
                snap(edge + sign * reach)
            };
            let (left, right) = (toward(r.x, -1.0, true), toward(r.x + r.width, 1.0, true));
            let (top, bottom) = (toward(r.y, -1.0, false), toward(r.y + r.height, 1.0, false));
            let (mid_x, mid_y) = (snap(r.x + r.width / 2.0), snap(r.y + r.height / 2.0));
            // Beside the node, on any of its sides: one bend at its middle, or two along the
            // whole side.
            let (first_y, last_y) = if b.y > a.y { (top, bottom) } else { (bottom, top) };
            let (first_x, last_x) = if b.x > a.x { (left, right) } else { (right, left) };
            let candidates: Vec<Vec<Point>> = [left, right]
                .into_iter()
                .flat_map(|x| {
                    [
                        vec![Point::new(x, mid_y)],
                        vec![Point::new(x, first_y), Point::new(x, last_y)],
                    ]
                })
                .chain([top, bottom].into_iter().flat_map(|y| {
                    [
                        vec![Point::new(mid_x, y)],
                        vec![Point::new(first_x, y), Point::new(last_x, y)],
                    ]
                }))
                .collect();
            let length = |p: &[Point]| -> f32 {
                p.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum()
            };
            // The new stretch from `a` through the bends to `b` keeps clear of `r`; of those,
            // the one passing the fewest other nodes (the next round leads it around them),
            // then the shortest, a crossing of another line counting as `CROSSING`.
            let best = candidates
                .into_iter()
                .filter_map(|bends| {
                    let stretch: Vec<Point> =
                        std::iter::once(a).chain(bends.iter().copied()).chain([b]).collect();
                    let near = |w: &[Point], q: &Rect| segment_hits(w[0], w[1], q);
                    if stretch.windows(2).any(|w| near(w, &r.inflate(DETOUR_GAP / 2.0))) {
                        return None;
                    }
                    let passed = stretch
                        .windows(2)
                        .filter(|w| blocked(w[0], w[1], DETOUR_GAP / 2.0).is_some())
                        .count();
                    let cost = length(&stretch) + CROSSING * crossings(&stretch) as f32;
                    let mut waypoints = l.waypoints.clone();
                    waypoints.splice(k..k, bends);
                    Some((passed, cost, waypoints))
                })
                .min_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
            match best {
                Some((_, _, waypoints)) => l.waypoints = waypoints,
                None => break,
            }
        }
        // Bends the line can do without go: those that keep it neither clear of a node nor
        // off another line, such as a spreading bend left behind by a detour.
        let mut i = 0;
        while i < l.waypoints.len() {
            let path = path_of(&l.waypoints);
            let (p, w, q) = (path[i], path[i + 1], path[i + 2]);
            if blocked(p, q, DETOUR_GAP / 2.0).is_none()
                && crossings(&[p, q]) <= crossings(&[p, w, q])
            {
                l.waypoints.remove(i);
            } else {
                i += 1;
            }
        }
    }
}

/// A line from a node to itself (a self-reference in IE and IDEF1X) goes round the first
/// corner of its node, top right, top left, bottom right, bottom left, where it and its labels
/// keep clear of the other core nodes; top right, as drawn by default, if none is.
fn place_loops(
    tx: &mut Tx<'_>,
    diagram: Id,
    g: &mut Graph,
    measure: &dyn TextMeasure,
) -> Result<()> {
    let loops: Vec<usize> = (0..g.lines.len())
        .filter(|&k| {
            let l = &g.lines[k];
            l.core && l.ends[0] == l.ends[1] && l.waypoints.is_empty()
        })
        .collect();
    for k in loops {
        let node = g.lines[k].ends[0];
        let r = g.nodes[node].bounds;
        let others: Vec<Rect> = g
            .core
            .iter()
            .filter(|&&i| i != node)
            .map(|&i| g.nodes[i].bounds.inflate(CLEARANCE))
            .collect();
        let (left, right, top, bottom) = (r.x, r.x + r.width, r.y, r.y + r.height);
        let corners = [
            [(right + 30.0, top + 20.0), (right + 30.0, top - 30.0), (right - 20.0, top - 30.0)],
            [(left - 30.0, top + 20.0), (left - 30.0, top - 30.0), (left + 20.0, top - 30.0)],
            [
                (right + 30.0, bottom - 20.0),
                (right + 30.0, bottom + 30.0),
                (right - 20.0, bottom + 30.0),
            ],
            [
                (left - 30.0, bottom - 20.0),
                (left - 30.0, bottom + 30.0),
                (left + 20.0, bottom + 30.0),
            ],
        ];
        let id = g.lines[k].id;
        let mut chosen = Vec::new();
        // The first corner is the one drawn without waypoints.
        for (c, corner) in corners.into_iter().enumerate() {
            let waypoints: Vec<Point> = if c == 0 {
                Vec::new()
            } else {
                corner.iter().map(|&(x, y)| Point::new(x, y)).collect()
            };
            tx.set_route(diagram, id, waypoints.clone(), (None, None))?;
            let scene = scene::build(tx.model(), diagram, &Preview::default(), measure);
            let Some(edge) = scene.edges.iter().find(|e| e.id == id) else { break };
            let mut rects: Vec<Rect> =
                edge.labels.iter().map(|l| crate::labels::label_rect(l, measure)).collect();
            let xs = edge.points.iter().map(|p| p.x);
            let ys = edge.points.iter().map(|p| p.y);
            let (x0, x1) = (xs.clone().fold(f32::INFINITY, f32::min), xs.fold(f32::MIN, f32::max));
            let (y0, y1) = (ys.clone().fold(f32::INFINITY, f32::min), ys.fold(f32::MIN, f32::max));
            rects.push(Rect::new(x0, y0, x1 - x0, y1 - y0));
            if rects.iter().all(|a| others.iter().all(|o| !overlap(a, o))) {
                chosen = waypoints;
                break;
            }
        }
        tx.set_route(diagram, id, chosen.clone(), (None, None))?;
        g.lines[k].waypoints = chosen;
    }
    Ok(())
}

/// Which sides of each core node lines to other core nodes leave through.
fn used_sides(g: &Graph) -> Vec<Used> {
    let mut used = vec![[false; 4]; g.core.len()];
    for l in g.lines.iter().filter(|l| l.core) {
        let [si, ti] = l.ends;
        let ends = [(si, ti, l.waypoints.first()), (ti, si, l.waypoints.last())];
        for (me, other, toward) in ends {
            let Some(&c) = g.position.get(&me) else { continue };
            let b = g.nodes[me].bounds;
            let from = b.center();
            let to = toward.copied().unwrap_or_else(|| g.nodes[other].bounds.center());
            if from == to {
                continue;
            }
            let side = Side::of(to.x - from.x, to.y - from.y, b.width, b.height);
            used[c][side.index()] = true;
        }
    }
    used
}

/// A place for an attribute next to its owner.
struct Slot {
    side: Side,
    /// Relative to the owner's center.
    center: Point,
}

/// Places for attributes of the given sizes around a `w` × `h` node: the free sides ring by
/// ring, then the sides with lines.
fn slots(w: f32, h: f32, attrs: &[(f32, f32)], used: Used) -> Vec<Slot> {
    // Which (side, ring) each attribute goes to.
    let mut plan: Vec<(Side, usize)> = Vec::with_capacity(attrs.len());
    let free = Side::ORDER.into_iter().filter(|s| !used[s.index()]);
    let busy = Side::ORDER.into_iter().filter(|s| used[s.index()]);
    // Ring by ring: the free sides, then those with lines (attributes there slide past the
    // lines when they are placed).
    let sides: Vec<Side> = free.chain(busy).collect();
    'fill: for ring in 0.. {
        for &side in &sides {
            for _ in 0..side.capacity() {
                if plan.len() == attrs.len() {
                    break 'fill;
                }
                plan.push((side, ring));
            }
        }
    }
    let mut out: Vec<Slot> =
        plan.iter().map(|&(side, _)| Slot { side, center: Point::new(0.0, 0.0) }).collect();
    let rings = plan.iter().map(|p| p.1).max().map_or(0, |r| r + 1);
    // Rows keep clear of the first ring's columns, which may be taller than the node.
    let column = |side: Side| {
        let members: Vec<usize> = (0..plan.len()).filter(|&k| plan[k] == (side, 0)).collect();
        let tallest = members.iter().map(|&k| attrs[k].1).fold(0.0, f32::max);
        match members.len() {
            0 => 0.0,
            n => ((n - 1) as f32 * COLUMN_PITCH + tallest) / 2.0 + ROW_GAP,
        }
    };
    let row_base = (h / 2.0 + GAP).max(column(Side::Left)).max(column(Side::Right));
    for side in Side::ORDER {
        // Inner edge of each ring's column on the sides.
        let mut inner = w / 2.0 + GAP;
        for ring in 0..rings {
            let members: Vec<usize> =
                (0..plan.len()).filter(|&k| plan[k] == (side, ring)).collect();
            if members.is_empty() {
                continue;
            }
            match side {
                Side::Top | Side::Bottom => {
                    let total: f32 = members.iter().map(|&k| attrs[k].0).sum::<f32>()
                        + ROW_GAP * (members.len() as f32 - 1.0);
                    let mut x = -total / 2.0;
                    for &k in &members {
                        let (aw, ah) = attrs[k];
                        let y = row_base + ah / 2.0 + ring as f32 * RING_STEP;
                        out[k].center =
                            Point::new(x + aw / 2.0, if side == Side::Top { -y } else { y });
                        x += aw + ROW_GAP;
                    }
                }
                Side::Left | Side::Right => {
                    let widest = members.iter().map(|&k| attrs[k].0).fold(0.0, f32::max);
                    let m = members.len() as f32;
                    for (n, &k) in members.iter().enumerate() {
                        let x = inner + attrs[k].0 / 2.0;
                        let y = (n as f32 - (m - 1.0) / 2.0) * COLUMN_PITCH;
                        out[k].center = Point::new(if side == Side::Right { x } else { -x }, y);
                    }
                    inner += widest + COLUMN_GAP;
                }
            }
        }
    }
    out
}

/// What attributes keep clear of: nodes, lines and labels.
#[derive(Default)]
struct Obstacles {
    /// Boxes, with the core node whose attribute they are (`None`: nodes, labels).
    rects: Vec<(Rect, Option<usize>)>,
    /// Line segments, with the core node whose attributes may touch them (their own lines).
    segments: Vec<(Point, Point, Option<usize>)>,
    /// Where the boxes and the segments lie, so that a test looks only at those nearby: a
    /// schema of hundreds of tables has thousands of them.
    rect_cells: Cells,
    segment_cells: Cells,
}

impl Obstacles {
    fn add_rect(&mut self, r: Rect, of: Option<usize>) {
        self.rect_cells.insert(&r, self.rects.len());
        self.rects.push((r, of));
    }

    fn add_segment(&mut self, a: Point, b: Point, of: Option<usize>) {
        self.segment_cells.insert(&Rect::from_corners(a, b), self.segments.len());
        self.segments.push((a, b, of));
    }

    /// Whether `r` is free for an attribute of `owner`. `strict` also keeps it off the lines
    /// of its siblings and its own line off them; without, only foreign things count.
    fn free(&self, r: &Rect, owner: Option<usize>, owner_box: &Rect, strict: bool) -> bool {
        let foreign = |of: &Option<usize>| strict || of.is_none() || *of != owner;
        // Each test below implies that the bounds of the two touch, so only the boxes and
        // segments in the cells of the tested area can fail it.
        let rects = |area: &Rect| self.rect_cells.near(area).map(move |i| &self.rects[i]);
        let segments = |area: &Rect| self.segment_cells.near(area).map(move |i| &self.segments[i]);
        let wide = r.inflate(CLEARANCE);
        if rects(&wide).any(|(o, _)| overlap(&wide, o)) {
            return false;
        }
        let near = r.inflate(CLEARANCE / 2.0);
        if segments(&near).any(|(a, b, o)| foreign(o) && segment_hits(*a, *b, &near)) {
            return false;
        }
        // Its own line must not run through another node, nor cross another line.
        let (from, to) = (r.center(), owner_box.center());
        let line = Rect::from_corners(from, to);
        let through = rects(&line).any(|(o, of)| {
            o != owner_box && foreign(of) && segment_hits(from, to, &o.inflate(-1.0))
        });
        !through && !segments(&line).any(|(a, b, o)| foreign(o) && segments_cross(from, to, *a, *b))
    }
}

/// The side of a cell of [`Cells`].
const CELL: f32 = 128.0;

/// Indices of boxes, listed in each cell of a grid they reach into, edges included.
#[derive(Default)]
struct Cells(HashMap<(i32, i32), Vec<u32>>);

impl Cells {
    fn of(r: &Rect) -> impl Iterator<Item = (i32, i32)> + use<> {
        let span = |a: f32, b: f32| (a / CELL).floor() as i32..=(b / CELL).floor() as i32;
        let rows = span(r.y, r.y + r.height);
        span(r.x, r.x + r.width).flat_map(move |x| rows.clone().map(move |y| (x, y)))
    }

    fn insert(&mut self, r: &Rect, index: usize) {
        for cell in Self::of(r) {
            self.0.entry(cell).or_default().push(index as u32);
        }
    }

    /// The boxes that may reach into `area`, some more than once.
    fn near<'a>(&'a self, area: &Rect) -> impl Iterator<Item = usize> + use<'a> {
        Self::of(area).filter_map(|cell| self.0.get(&cell)).flatten().map(|&i| i as usize)
    }
}

/// Where the labels of the lines between core nodes are drawn.
fn label_rects(g: &Graph, scene: &Scene, measure: &dyn TextMeasure) -> Vec<Rect> {
    let drawn = scene.edges_by_id();
    let edges = g.lines.iter().filter(|l| l.core).filter_map(|l| drawn.get(&l.id));
    edges.flat_map(|e| &e.labels).map(|l| crate::labels::label_rect(l, measure)).collect()
}

/// Places the attributes around their owners, clear of the core nodes, the lines between
/// them (as `scene` draws them) and `labels`.
fn place_attributes(g: &mut Graph, scene: &Scene, labels: &[Rect]) {
    let mut obstacles = Obstacles::default();
    for &i in &g.core {
        obstacles.add_rect(g.nodes[i].bounds, None);
    }
    for &r in labels {
        obstacles.add_rect(r, None);
    }
    let drawn = scene.edges_by_id();
    for l in g.lines.iter().filter(|l| l.core) {
        let Some(edge) = drawn.get(&l.id) else { continue };
        for w in edge.points.windows(2) {
            obstacles.add_segment(w[0], w[1], None);
        }
    }
    let used = used_sides(g);
    for (c, &sides) in used.iter().enumerate() {
        let owner = g.nodes[g.core[c]].bounds;
        let attrs = sizes_of(g, &g.attributes[c]);
        let slots = slots(owner.width, owner.height, &attrs, sides);
        for k in 0..attrs.len() {
            let center = owner.center();
            let wanted = Point::new(center.x + slots[k].center.x, center.y + slots[k].center.y);
            let outward = slots[k].side.outward();
            let r = find_place(&obstacles, Some(c), &owner, wanted, outward, attrs[k]);
            g.nodes[g.attributes[c][k]].bounds = r;
            obstacles.add_rect(r, Some(c));
            obstacles.add_segment(r.center(), owner.center(), Some(c));
        }
    }
    for k in 0..g.parts.len() {
        let (part, parent) = g.parts[k];
        let p = g.nodes[parent].bounds;
        let root_owner = root_center(g, parent);
        let (dx, dy) = (p.center().x - root_owner.x, p.center().y - root_owner.y);
        let len = dx.hypot(dy);
        let dir = if len > 0.0 { (dx / len, dy / len) } else { (0.0, -1.0) };
        let (aw, ah) = (g.nodes[part].bounds.width, g.nodes[part].bounds.height);
        let reach = (p.width + aw) / 2.0 * dir.0.abs() + (p.height + ah) / 2.0 * dir.1.abs() + GAP;
        let wanted = Point::new(p.center().x + dir.0 * reach, p.center().y + dir.1 * reach);
        let at = find_place(&obstacles, None, &p, wanted, dir, (aw, ah));
        g.nodes[part].bounds = at;
        obstacles.add_rect(at, None);
        obstacles.add_segment(at.center(), p.center(), None);
    }
}

/// The center of the core node a (possibly nested) attribute belongs to.
fn root_center(g: &Graph, mut attribute: usize) -> Point {
    for _ in 0..16 {
        if let Some(c) = g.attributes.iter().position(|list| list.contains(&attribute)) {
            return g.nodes[g.core[c]].bounds.center();
        }
        match g.parts.iter().find(|(p, _)| *p == attribute) {
            Some(&(_, parent)) => attribute = parent,
            None => break,
        }
    }
    g.nodes[attribute].bounds.center()
}

/// The box for an attribute of `size` centered at `wanted`, on the grid, or the nearest free
/// one: further out in `outward`, then around the owner.
fn find_place(
    obstacles: &Obstacles,
    owner: Option<usize>,
    owner_box: &Rect,
    wanted: Point,
    outward: (f32, f32),
    (w, h): (f32, f32),
) -> Rect {
    let at = |c: Point| Rect::new(snap(c.x - w / 2.0), snap(c.y - h / 2.0), w, h);
    let c = owner_box.center();
    let (rx, ry) = (owner_box.width / 2.0 + GAP + w / 2.0, owner_box.height / 2.0 + GAP + h / 2.0);
    // Along the side: rows slide sideways, columns up and down.
    let along = (outward.1.abs(), outward.0.abs());
    let slides =
        (0..=8).map(|k: i32| ((k + 1) / 2) as f32 * GRID * if k % 2 == 0 { 1.0 } else { -1.0 });
    // Around the owner, starting in the direction of the wanted place.
    let start = (wanted.y - c.y).atan2(wanted.x - c.x);
    let angles: Vec<f32> = (0..24)
        .map(|k: i32| {
            start + ((k + 1) / 2) as f32 * 15f32.to_radians() * if k % 2 == 0 { 1.0 } else { -1.0 }
        })
        .collect();
    // The slot (sliding a little), further out, then around the owner: first clear of
    // everything, then at least clear of what is not the owner's.
    for (strict, rings) in [(true, 12), (false, 30)] {
        for step in 0..=3 {
            let s = step as f32 * RING_STEP;
            for t in slides.clone() {
                let p = Point::new(
                    wanted.x + outward.0 * s + along.0 * t,
                    wanted.y + outward.1 * s + along.1 * t,
                );
                let r = at(p);
                if obstacles.free(&r, owner, owner_box, strict) {
                    return r;
                }
            }
        }
        for ring in 0..rings {
            let grow = ring as f32 * 20.0;
            for &angle in &angles {
                let p =
                    Point::new(c.x + angle.cos() * (rx + grow), c.y + angle.sin() * (ry + grow));
                let r = at(p);
                if obstacles.free(&r, owner, owner_box, strict) {
                    return r;
                }
            }
        }
    }
    at(wanted)
}

/// Moves everything so that the nodes start at (`MARGIN`, `MARGIN`).
fn normalize(g: &mut Graph) {
    let x0 = g.nodes.iter().map(|n| n.bounds.x).fold(f32::INFINITY, f32::min);
    let y0 = g.nodes.iter().map(|n| n.bounds.y).fold(f32::INFINITY, f32::min);
    let (dx, dy) = (snap(MARGIN - x0), snap(MARGIN - y0));
    for n in &mut g.nodes {
        n.bounds.x += dx;
        n.bounds.y += dy;
    }
    for l in &mut g.lines {
        for p in &mut l.waypoints {
            *p = p.offset(dx, dy);
        }
    }
}

fn snap(v: f32) -> f32 {
    (v / GRID).round() * GRID
}

fn snap_up(v: f32) -> f32 {
    (v / GRID).ceil() * GRID
}

/// Whether two boxes share more than a touching edge.
fn overlap(a: &Rect, b: &Rect) -> bool {
    const EPS: f32 = 0.5;
    a.x < b.x + b.width - EPS
        && b.x < a.x + a.width - EPS
        && a.y < b.y + b.height - EPS
        && b.y < a.y + a.height - EPS
}

fn inside(p: Point, r: &Rect) -> bool {
    p.x > r.x && p.x < r.x + r.width && p.y > r.y && p.y < r.y + r.height
}

/// Whether the segment `a`–`b` touches the inside of `r`.
fn segment_hits(a: Point, b: Point, r: &Rect) -> bool {
    if r.width <= 0.0 || r.height <= 0.0 {
        return false;
    }
    if inside(a, r) || inside(b, r) {
        return true;
    }
    let corners = [
        Point::new(r.x, r.y),
        Point::new(r.x + r.width, r.y),
        Point::new(r.x + r.width, r.y + r.height),
        Point::new(r.x, r.y + r.height),
    ];
    (0..4).any(|k| segments_cross(a, b, corners[k], corners[(k + 1) % 4]))
}

/// Whether the segments `a`–`b` and `c`–`d` lie on top of each other for a stretch: nearly
/// parallel, closer than a few pixels and overlapping by more than a grid step.
fn runs_along(a: Point, b: Point, c: Point, d: Point) -> bool {
    let (ux, uy) = (b.x - a.x, b.y - a.y);
    let len = ux.hypot(uy);
    if len < 1.0 || (d.x - c.x).hypot(d.y - c.y) < 1.0 {
        return false;
    }
    let (ux, uy) = (ux / len, uy / len);
    // Distance of `c` and `d` from the line through `a` and `b`, and where they lie along it.
    let off = |p: Point| ((p.x - a.x) * uy - (p.y - a.y) * ux).abs();
    let at = |p: Point| (p.x - a.x) * ux + (p.y - a.y) * uy;
    if off(c) > 4.0 || off(d) > 4.0 {
        return false;
    }
    let (lo, hi) = (at(c).min(at(d)), at(c).max(at(d)));
    hi.min(len) - lo.max(0.0) > GRID
}

/// What covers what in an ER diagram as drawn: nodes on nodes, attributes on lines other than
/// their own and their owner's other attributes', labels on nodes and on each other. Pairs of
/// presentation ids; a label is named by its line.
pub fn overlaps(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Vec<(Id, Id)> {
    let scene = scene::build(model, diagram, &Preview::default(), measure);
    let Some(view) = model.view(diagram) else { return Vec::new() };
    let element = |id: Id| view.get(id).and_then(|p| p.element).and_then(|e| model.get(e));
    let is_attribute =
        |id: Id| matches!(element(id).map(|e| e.kind()), Some(ElementKind::ErAttribute(_)));
    let owner = |id: Id| element(id).and_then(|e| e.owner());
    let mut out = Vec::new();
    for (k, a) in scene.nodes.iter().enumerate() {
        for b in &scene.nodes[k + 1..] {
            if overlap(&a.rect, &b.rect) {
                out.push((a.id, b.id));
            }
        }
    }
    let mut labels: Vec<(Id, Rect)> = Vec::new();
    for e in &scene.edges {
        let ends = view.get(e.id).and_then(|p| p.endpoints());
        // An attribute's line: the attributes of the same owner may touch it.
        let line_owner =
            ends.and_then(|(s, t)| [s, t].into_iter().find(|&n| is_attribute(n)).and_then(owner));
        // No line runs through an attribute, entity, relationship or IS-A it does not join.
        for n in &scene.nodes {
            let attribute = is_attribute(n.id);
            if (!attribute && element(n.id).is_none())
                || ends.is_some_and(|(s, t)| s == n.id || t == n.id)
                || (attribute && line_owner.is_some() && line_owner == owner(n.id))
            {
                continue;
            }
            let r = n.rect.inflate(-1.0);
            if e.points.windows(2).any(|w| segment_hits(w[0], w[1], &r)) {
                out.push((n.id, e.id));
            }
        }
        labels.extend(e.labels.iter().map(|l| (e.id, crate::labels::label_rect(l, measure))));
    }
    for (k, (id, r)) in labels.iter().enumerate() {
        for n in &scene.nodes {
            if overlap(r, &n.rect) {
                out.push((*id, n.id));
            }
        }
        for (other, s) in &labels[k + 1..] {
            if overlap(r, s) {
                out.push((*id, *other));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use umlcraft_model::{
        Cardinality, DiagramKind, Document, ElementData, ElementKind, ErAttributeProps,
        ErEntityProps, ErIsAProps, ErKey, ErNotation, ErRelationshipProps, Model, Rect, Tx,
    };

    use super::*;
    use crate::scene::ApproxMeasure;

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
                let kind = ElementKind::diagram(DiagramKind::EntityRelationship);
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

        /// A new element shown at (0, 0) in the palette's size: (element, node).
        fn add(&mut self, name: &str, kind: ElementKind) -> (Id, Id) {
            let name = name.to_owned();
            let size = crate::palette::default_size_for(&kind);
            self.edit(|tx, package, diagram| {
                let e = tx.create(package, ElementData::new(name, kind))?;
                let bounds = Rect::new(0.0, 0.0, size.width, size.height);
                let n = tx.add_node(diagram, Some(e), bounds)?;
                Ok((e, n))
            })
        }

        fn entity(&mut self, name: &str) -> (Id, Id) {
            self.add(name, ElementKind::ErEntity(ErEntityProps::default()))
        }

        fn attribute(&mut self, owner: Id, name: &str, key: bool) -> Id {
            let key = key.then_some(ErKey::Primary);
            let (_, node) = self.add(
                name,
                ElementKind::ErAttribute(ErAttributeProps { key, ..Default::default() }),
            );
            self.edit(|tx, _, diagram| crate::er::connect(tx, diagram, node, owner));
            node
        }

        /// Joins `relationship` to `entity` with `cardinality`.
        fn join(&mut self, relationship: Id, entity: Id, cardinality: Cardinality) {
            self.edit(|tx, _, diagram| {
                let edge = crate::er::connect(tx, diagram, relationship, entity)?;
                let line = tx.model().view(diagram).unwrap().get(edge).unwrap().element.unwrap();
                tx.update(line, |d| {
                    if let ElementKind::ErParticipation(p) = &mut d.kind {
                        p.cardinality = Some(cardinality);
                    }
                })
            });
        }

        fn arrange(&mut self) {
            self.edit(|tx, _, diagram| arrange(tx, diagram, Direction::Down, &ApproxMeasure));
        }

        fn bounds(&self, node: Id) -> Rect {
            self.doc.model().view(self.diagram).unwrap().get(node).unwrap().bounds().unwrap()
        }

        fn overlaps(&self) -> Vec<(Id, Id)> {
            overlaps(self.doc.model(), self.diagram, &ApproxMeasure)
        }

        fn on_grid(&self) -> bool {
            let view = self.doc.model().view(self.diagram).unwrap();
            view.presentations()
                .iter()
                .filter_map(|p| p.bounds())
                .all(|b| b.x % GRID == 0.0 && b.y % GRID == 0.0)
        }
    }

    /// Kunde – bucht – Ticket, Kunde with six attributes.
    fn sample() -> (Diagram, Id, Id, Id) {
        let mut d = Diagram::new();
        let (_, kunde) = d.entity("Kunde");
        let (_, ticket) = d.entity("Ticket");
        let (_, bucht) =
            d.add("bucht", ElementKind::ErRelationship(ErRelationshipProps::default()));
        d.join(bucht, kunde, Cardinality::ONE_ONE);
        d.join(bucht, ticket, Cardinality::ZERO_MANY);
        for (k, name) in
            ["id", "vorname", "nachname", "adresse", "email", "telefon"].iter().enumerate()
        {
            d.attribute(kunde, name, k == 0);
        }
        d.attribute(ticket, "id", true);
        (d, kunde, ticket, bucht)
    }

    #[test]
    fn lines_on_top_of_each_other_are_told_from_crossing_ones() {
        let p = Point::new;
        assert!(runs_along(p(0.0, 0.0), p(0.0, 100.0), p(2.0, 50.0), p(2.0, 150.0)));
        assert!(!runs_along(p(0.0, 0.0), p(0.0, 100.0), p(20.0, 50.0), p(20.0, 150.0)));
        assert!(!runs_along(p(0.0, 0.0), p(0.0, 100.0), p(0.0, 105.0), p(0.0, 150.0)));
        assert!(!runs_along(p(0.0, 0.0), p(0.0, 100.0), p(-50.0, 50.0), p(50.0, 50.0)));
        assert!(segments_cross(p(0.0, 0.0), p(0.0, 100.0), p(-50.0, 50.0), p(50.0, 50.0)));
    }

    #[test]
    fn ie_referenced_tables_come_first_and_lines_keep_off_other_tables() {
        let mut d = Diagram::new();
        d.edit(|tx, _, diagram| {
            crate::er::set_notation(tx, diagram, ErNotation::Ie, &ApproxMeasure)
        });
        let (_, airport) = d.entity("Flughafen");
        let (_, gate) = d.entity("Gate");
        let (_, flight) = d.entity("Flug");
        let relate = |d: &mut Diagram, line, parent, child| {
            d.edit(|tx, _, diagram| crate::er::relate(tx, diagram, line, parent, child))
        };
        relate(&mut d, crate::er::IeLine::Identifying, airport, gate);
        relate(&mut d, crate::er::IeLine::NonIdentifying, gate, flight);
        // Start and destination: two lines from the airport to the flight.
        let start = relate(&mut d, crate::er::IeLine::NonIdentifying, airport, flight);
        let destination = relate(&mut d, crate::er::IeLine::NonIdentifying, airport, flight);
        d.arrange();
        // A referenced table above the tables that refer to it or, in their row, left of them.
        let first = |p: Id, c: Id| {
            let (p, c) = (d.bounds(p).center(), d.bounds(c).center());
            p.y < c.y || (p.y == c.y && p.x < c.x)
        };
        let all = [airport, gate, flight].map(|n| d.bounds(n));
        assert!(first(airport, gate) && first(gate, flight) && first(airport, flight), "{all:?}");
        assert_eq!(d.overlaps(), []);
        // The lines are right-angled, apart and clear of the tables they do not join.
        let scene = scene::build(d.doc.model(), d.diagram, &Preview::default(), &ApproxMeasure);
        let points = |edge: Id| scene.edge(edge).unwrap().points.clone();
        let (a, b) = (points(start), points(destination));
        assert_ne!(a, b);
        let g = d.bounds(gate).inflate(-1.0);
        for line in [&a, &b] {
            for w in line.windows(2) {
                assert!(w[0].x == w[1].x || w[0].y == w[1].y, "{line:?}");
                assert!(!segment_hits(w[0], w[1], &g), "{line:?} {g:?}");
            }
        }
    }

    #[test]
    fn a_relationship_lies_between_its_two_entities() {
        let (mut d, kunde, ticket, bucht) = sample();
        d.arrange();
        let (k, t, b) =
            (d.bounds(kunde).center(), d.bounds(ticket).center(), d.bounds(bucht).center());
        // On the line between the two, give or take snapping to the grid.
        let between = |p: f32, q: f32, m: f32| p.min(q) - GRID <= m && m <= p.max(q) + GRID;
        assert!(between(k.x, t.x, b.x) && between(k.y, t.y, b.y), "{k:?} {b:?} {t:?}");
        let off = ((t.x - k.x) * (b.y - k.y) - (t.y - k.y) * (b.x - k.x)).abs() / k.distance(t);
        assert!(off <= GRID, "{off}");
        assert_eq!(d.overlaps(), []);
        assert!(d.on_grid());
        let view = d.doc.model().view(d.diagram).unwrap();
        let x0 = view
            .presentations()
            .iter()
            .filter_map(|p| p.bounds())
            .map(|b| b.x)
            .fold(f32::INFINITY, f32::min);
        let y0 = view
            .presentations()
            .iter()
            .filter_map(|p| p.bounds())
            .map(|b| b.y)
            .fold(f32::INFINITY, f32::min);
        assert_eq!((x0, y0), (MARGIN, MARGIN));
    }

    #[test]
    fn attributes_keep_off_the_sides_with_lines() {
        let (mut d, kunde, ..) = sample();
        d.arrange();
        let k = d.bounds(kunde);
        let model = d.doc.model();
        let view = model.view(d.diagram).unwrap();
        let kunde_element = view.get(kunde).unwrap().element;
        // Kunde's line leaves at the bottom: no attribute below it.
        let mut seen = 0;
        for p in view.presentations() {
            let (Some(e), Some(b)) = (p.element.and_then(|e| model.get(e)), p.bounds()) else {
                continue;
            };
            if matches!(e.kind(), ElementKind::ErAttribute(_)) && e.owner() == kunde_element {
                assert!(b.y < k.y + k.height, "{}", e.name());
                seen += 1;
            }
        }
        assert_eq!(seen, 6);
    }

    #[test]
    fn arranging_again_gives_the_same_picture() {
        let (mut d, ..) = sample();
        d.arrange();
        let once = umlcraft_model::Model::clone(d.doc.model());
        d.arrange();
        assert_eq!(*d.doc.model(), once);
    }

    #[test]
    fn self_references_and_parallel_lines_are_spread() {
        let mut d = Diagram::new();
        let (_, m) = d.entity("Mitarbeiter");
        let (_, r) =
            d.add("vorgesetzter", ElementKind::ErRelationship(ErRelationshipProps::default()));
        d.join(r, m, Cardinality::ONE_ONE);
        d.join(r, m, Cardinality::ZERO_MANY);
        let (_, a) = d.entity("A");
        let (_, b) = d.entity("B");
        for name in ["x", "y"] {
            let (_, r) = d.add(name, ElementKind::ErRelationship(ErRelationshipProps::default()));
            d.join(r, a, Cardinality::ONE_ONE);
            d.join(r, b, Cardinality::ZERO_MANY);
        }
        let (_, lonely) = d.entity("Allein");
        d.attribute(lonely, "id", true);
        d.arrange();
        let view = d.doc.model().view(d.diagram).unwrap();
        let routes: Vec<_> = view
            .edges_attached_to(r)
            .filter_map(|p| match &p.shape {
                Shape::Edge { waypoints, .. } => Some(waypoints.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(routes.len(), 2);
        assert_ne!(routes[0], routes[1]);
        assert_eq!(d.overlaps(), []);
        assert!(d.on_grid());
    }

    #[test]
    fn many_attributes_take_more_rings() {
        let mut d = Diagram::new();
        let (_, e) = d.entity("Viel");
        for k in 0..30 {
            d.attribute(e, &format!("spalte_{k}"), false);
        }
        d.arrange();
        assert_eq!(d.overlaps(), []);
        assert!(d.on_grid());
    }

    #[test]
    fn is_a_puts_the_supertype_above() {
        let mut d = Diagram::new();
        let (_, sup) = d.entity("Person");
        let (_, sub) = d.entity("Kunde");
        let (_, is_a) = d.add("", ElementKind::ErIsA(ErIsAProps::default()));
        d.edit(|tx, _, diagram| crate::er::connect(tx, diagram, is_a, sup));
        d.edit(|tx, _, diagram| crate::er::connect(tx, diagram, is_a, sub));
        d.arrange();
        let y = |n: Id| d.bounds(n).y;
        assert!(y(sup) < y(is_a) && y(is_a) < y(sub));
    }

    #[test]
    fn parts_go_around_a_composite_attribute_whose_owner_is_not_shown() {
        let mut d = Diagram::new();
        let (_, e) = d.entity("Kunde");
        let address = d.attribute(e, "adresse", false);
        let parts = [d.attribute(address, "strasse", false), d.attribute(address, "ort", false)];
        d.edit(|tx, _, diagram| tx.remove_presentation(diagram, e));
        d.arrange();
        let a = d.bounds(address);
        let (p, q) = (d.bounds(parts[0]), d.bounds(parts[1]));
        assert!(!p.intersects(&q) && !p.intersects(&a) && !q.intersects(&a), "{a:?} {p:?} {q:?}");
        assert_eq!(d.overlaps(), []);
    }

    /// Rider – rents – Bike – parked at – Dock – belongs to – Station, Bike with two subtypes
    /// below an IS-A, the entities with attributes: the database of the Velo sample.
    fn chain() -> Diagram {
        let mut d = Diagram::new();
        let relationship = || ElementKind::ErRelationship(ErRelationshipProps::default());
        let names = ["Rider", "Bike", "Dock", "Station"];
        let entities: Vec<Id> = names.iter().map(|n| d.entity(n).1).collect();
        for (k, name) in ["rents", "parked at", "belongs to"].iter().enumerate() {
            let (_, r) = d.add(name, relationship());
            d.join(r, entities[k], Cardinality::ZERO_MANY);
            d.join(r, entities[k + 1], Cardinality::ONE_ONE);
        }
        let (_, is_a) = d.add("", ElementKind::ErIsA(ErIsAProps::default()));
        d.edit(|tx, _, diagram| crate::er::connect(tx, diagram, is_a, entities[1]));
        for name in ["E-bike", "Classic bike"] {
            let (_, sub) = d.entity(name);
            d.edit(|tx, _, diagram| crate::er::connect(tx, diagram, is_a, sub));
        }
        for (k, attributes) in
            [&["riderId", "name", "phone"][..], &["serialNo", "age"], &["number"]]
                .iter()
                .enumerate()
        {
            for (i, name) in attributes.iter().enumerate() {
                d.attribute(entities[k], name, i == 0);
            }
        }
        for (i, name) in ["stationId", "name", "free docks", "location"].iter().enumerate() {
            d.attribute(entities[3], name, i == 0);
        }
        d
    }

    #[test]
    fn arrange_keeps_the_plan_that_scores_best() {
        let mut d = chain();
        let measure = ApproxMeasure;
        let (g, listing, labels) = setup(d.doc.model(), d.diagram, &measure).unwrap().unwrap();
        let plans = plans(&g, listing, Direction::Right, &labels, true);
        assert!(plans.len() > 2);
        // Each plan laid out on its own.
        let scores: Vec<f32> = plans
            .iter()
            .map(|corners| {
                let mut doc = d.doc.clone();
                doc.edit("plan", |tx| {
                    finish(tx, d.diagram, g.clone(), corners, listing, &measure).map(|_| ())
                })
                .unwrap();
                quality::score(doc.model(), d.diagram, &measure).total()
            })
            .collect();
        d.edit(|tx, _, diagram| arrange(tx, diagram, Direction::Right, &measure));
        let score = quality::score(d.doc.model(), d.diagram, &measure);
        // One of the plans, and none worse than the plain one.
        assert!(scores.iter().any(|s| (score.total() - s).abs() < 0.01), "{score:?} {scores:?}");
        assert!(score.total() <= scores[0] + 0.01, "{score:?} {scores:?}");
        // The chain turns a corner instead of running on in one long row.
        assert!(score.aspect < 2.0 && 1.0 / score.aspect < 2.0, "{score:?}");
        assert_eq!(d.overlaps(), []);
    }

    #[test]
    fn long_names_make_their_box_grow() {
        let mut d = Diagram::new();
        let (_, e) = d.entity("Fluggesellschaftsverwaltung");
        d.arrange();
        let width = ApproxMeasure.width("Fluggesellschaftsverwaltung", scene::FONT_SIZE, false);
        assert!(d.bounds(e).width >= width);
    }
}
