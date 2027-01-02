//! Automatic placement of class-like diagrams (class, object, package, component and
//! deployment diagrams), after Sugiyama et al.: the nodes go into layers so that generals sit
//! above their specifics and wholes above their parts, the order within each layer is chosen
//! for few crossings (barycenters), and each node is moved as close to the middle of its
//! neighbors as its layer allows. Parts of the diagram that nothing connects are laid out one
//! by one and packed into rows. Packages, components and nodes with something drawn inside
//! are laid out inside first and then placed as one box.
//!
//! On class-like diagrams the nodes may instead be placed by stress ([`stressed`]): only
//! generals rank, the other lines pull their ends to a length, and the ends of lines that run
//! almost straight are put in line. [`arrange`] tries both and keeps what scores best
//! ([`crate::quality`]).
//!
//! [`layered`] and [`stressed`] work on sizes and edges alone; [`arrange`] reads a diagram,
//! moves its nodes and routes its lines ([`crate::autoroute`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc;

use umlcraft_model::{
    ActivityNodeKind, ActivityNodeProps, Aggregation, Changes, DiagramKind, Document, EdgeLabels,
    Element, ElementKind, Id, LineShape, Model, ModelError, Navigability, Point, PseudostateKind,
    Rect, Regions, Result, Shape, SharedStyle, Size, Tx, View,
};

use crate::scene::{self, TextMeasure};
use crate::stress::{self, DisjointSet};
use crate::tidy::{self, TidyBox};

/// Which way the layers run: generals above specifics, or to their left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    #[default]
    Down,
    Right,
}

/// An edge between two nodes (indices): `upper` should go into an earlier layer than `lower`.
/// Hierarchy edges (generalization, realization, composition) keep that order; others give
/// way where the order would make a cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub upper: usize,
    pub lower: usize,
    pub hierarchy: bool,
}

/// Space between neighbors in a layer.
const NODE_GAP: f32 = 60.0;
/// Space next to the points where long edges pass a layer.
const DUMMY_GAP: f32 = 16.0;
/// Space between layers, and more for each edge between them (up to `MAX_EDGE_ROOM` of them),
/// so that their lines have room to turn.
const LAYER_GAP: f32 = 60.0;
const EDGE_ROOM: f32 = 8.0;
const MAX_EDGE_ROOM: usize = 6;
/// Space between parts of the diagram packed into rows.
const PART_GAP: f32 = 60.0;
/// Room inside a container around what it holds, and above it for the name.
const PADDING: f32 = 20.0;
const HEADER: f32 = 40.0;
/// How often the order of the layers and the places in them are improved.
const ORDER_SWEEPS: usize = 24;
/// The narrowest partition and the smallest region the layout makes.
const MIN_LANE: f32 = 120.0;
const EMPTY_REGION: f32 = 40.0;
/// How far fork and join bars reach beyond the middle of the outermost node they join.
const BAR_REACH: f32 = 40.0;
/// Space between actors one below the other.
const ACTOR_GAP: f32 = 20.0;
/// Room between an activity parameter on the frame and what the frame holds.
const PARAMETER_GAP: f32 = 10.0;
const PLACE_SWEEPS: usize = 12;

/// Places nodes of the given `sizes`: returns the top left corner of each, the whole starting
/// at (0, 0).
pub fn layered(sizes: &[Size], edges: &[Edge], direction: Direction) -> Vec<Point> {
    in_parts(sizes, edges, &[], &[], direction, &|sizes, edges, _, _| {
        layered_part(sizes, edges, direction)
    })
}

/// Space between the boxes at the ends of a line that does not rank them (an association, a
/// link, a dependency, a note's anchor), with room for its labels.
const PEER_GAP: f32 = 80.0;
/// How much a relation the diagram draws no line for (an attribute typed by a data type or
/// enumeration shown) counts against a drawn line.
const WEAK: f32 = 0.3;
/// Room [`stress::solve`] keeps between boxes; Tidy evens it out afterwards.
const CLEARANCE: f32 = 40.0;
/// How far apart the middles of a line's two boxes may lie for the stress layout to put them
/// in line (or the narrower box's width or height, if larger).
const ALIGN_REACH: f32 = 120.0;

/// Places nodes of the given `sizes` like [`layered`], but only hierarchy edges rank them:
/// layers give each part its start (of all edges with `by_all`, else of the hierarchy edges
/// alone), then every edge pulls its two boxes to its length by constrained stress
/// ([`crate::stress`]), generals staying above their specifics, the ends of lines that run
/// almost straight are put in line, and the result is lined up and put on the grid
/// ([`crate::tidy::tidy_boxes`]). `weak` are pairs related by the model without a line, which
/// pull less; `rows` are pairs to put side by side in one row where nothing is in the way, such
/// as two objects of one class.
pub fn stressed(
    sizes: &[Size],
    edges: &[Edge],
    weak: &[(usize, usize)],
    rows: &[(usize, usize)],
    direction: Direction,
    by_all: bool,
) -> Vec<Point> {
    in_parts(sizes, edges, weak, rows, direction, &|sizes, edges, weak, rows| {
        if sizes.len() == 1 {
            (vec![Point::new(0.0, 0.0)], sizes[0])
        } else {
            stressed_part(sizes, edges, weak, rows, direction, by_all)
        }
    })
}

/// Up to how many nodes [`arrange`] tries each way of placing them also tidied afterwards,
/// which routes the lines again and takes long on large diagrams.
const TRIAL_NODES: usize = 80;
/// Up to how many nodes [`arrange`] tries the layers on a class-like diagram beside the two
/// starts of the stress layout: beyond, the layers take the longest of the three.
const LAYERS_TRIAL_NODES: usize = 160;

/// How [`arrange`] places the nodes in each container: in layers, or by stress starting from
/// the layers of all edges or of the hierarchy edges alone ([`stressed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    Layers,
    Stress { by_all: bool },
}

/// A layout of one connected part: positions and the size of the whole.
type PartLayout<'a> =
    dyn Fn(&[Size], &[Edge], &[(usize, usize)], &[(usize, usize)]) -> (Vec<Point>, Size) + 'a;

/// Splits the nodes into parts that nothing connects, lays out each with `part` and packs the
/// parts: larger ones first, lone nodes last.
fn in_parts(
    sizes: &[Size],
    edges: &[Edge],
    weak: &[(usize, usize)],
    rows: &[(usize, usize)],
    direction: Direction,
    lay_out_part: &PartLayout<'_>,
) -> Vec<Point> {
    // Parts that nothing connects, each laid out on its own.
    let mut sets = DisjointSet::new(sizes.len());
    for (u, l) in edges.iter().map(|e| (e.upper, e.lower)).chain(weak.iter().copied()) {
        sets.union(u, l);
    }
    let placed: Vec<(Vec<usize>, Vec<Point>, Size)> = sets
        .sets()
        .into_iter()
        .map(|nodes| {
            let local: HashMap<usize, usize> =
                nodes.iter().enumerate().map(|(l, &g)| (g, l)).collect();
            let part_edges: Vec<Edge> = edges
                .iter()
                .filter(|e| e.upper != e.lower && local.contains_key(&e.upper))
                .map(|e| Edge { upper: local[&e.upper], lower: local[&e.lower], ..*e })
                .collect();
            let part_weak: Vec<(usize, usize)> = weak
                .iter()
                .filter(|(a, b)| a != b && local.contains_key(a))
                .map(|(a, b)| (local[a], local[b]))
                .collect();
            let part_rows: Vec<(usize, usize)> = rows
                .iter()
                .filter_map(|(a, b)| Some((*local.get(a)?, *local.get(b)?)))
                .filter(|(a, b)| a != b)
                .collect();
            let part_sizes: Vec<Size> = nodes.iter().map(|&g| sizes[g]).collect();
            let (points, size) = lay_out_part(&part_sizes, &part_edges, &part_weak, &part_rows);
            (nodes, points, size)
        })
        .collect();
    // Laid out to the right, the parts follow each other in one row, top-aligned, as the
    // objects of an object diagram stand side by side; downwards they fill rows of a
    // roughly square block.
    let factor = match direction {
        Direction::Right => f32::INFINITY,
        Direction::Down => 1.4,
    };
    let sized: Vec<(&[usize], Size)> = placed.iter().map(|p| (&p.0[..], p.2)).collect();
    let mut result = vec![Point::new(0.0, 0.0); sizes.len()];
    for ((nodes, points, _), at) in placed.iter().zip(pack_rows(&sized, factor)) {
        for (&g, p) in nodes.iter().zip(points) {
            result[g] = p.offset(at.x, at.y);
        }
    }
    result
}

/// Where each of `parts` (its nodes in ascending order, its size) goes when they are packed
/// in rows, [`PART_GAP`] apart: larger parts first, lone nodes last in the order of the nodes,
/// ties in that order too. A row is as wide as the widest part or `factor` times the side of
/// a square of the parts' total area with their gaps, whichever is more.
pub(crate) fn pack_rows(parts: &[(&[usize], Size)], factor: f32) -> Vec<Point> {
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|&a, &b| {
        let ((a, sa), (b, sb)) = (parts[a], parts[b]);
        let area = |s: Size| s.width * s.height;
        let lone = (a.len() == 1, b.len() == 1);
        let larger = if lone == (true, true) {
            std::cmp::Ordering::Equal
        } else {
            area(sb).total_cmp(&area(sa))
        };
        lone.0.cmp(&lone.1).then(larger).then(a[0].cmp(&b[0]))
    });
    let size = |k: usize| parts[k].1;
    let total: f32 =
        order.iter().map(|&k| (size(k).width + PART_GAP) * (size(k).height + PART_GAP)).sum();
    let widest = order.iter().map(|&k| size(k).width).fold(0.0, f32::max);
    let row_width = widest.max(total.sqrt() * factor);
    let mut at = vec![Point::new(0.0, 0.0); parts.len()];
    let (mut x, mut y, mut row_height) = (0.0_f32, 0.0_f32, 0.0_f32);
    for k in order {
        let s = size(k);
        if x > 0.0 && x + s.width > row_width {
            (x, y, row_height) = (0.0, y + row_height + PART_GAP, 0.0);
        }
        at[k] = Point::new(x, y);
        x += s.width + PART_GAP;
        row_height = row_height.max(s.height);
    }
    at
}

/// Hands the labels of `lines` back to the layout: names, roles, multiplicities, keywords and
/// constraints placed by hand, and the names of message arrows along them (communication
/// diagrams). Their offsets fit the route they were placed beside, not a new one.
pub fn release_labels(tx: &mut Tx<'_>, diagram: Id, lines: &[Id]) -> Result<()> {
    let lines: HashSet<Id> = lines.iter().copied().collect();
    let placed: Vec<Id> = tx
        .model()
        .view_of(diagram)?
        .presentations()
        .iter()
        .filter(|p| match &p.shape {
            Shape::Edge { labels, .. } => {
                lines.contains(&p.id)
                    && (!labels.is_empty() || !p.style.constraint_offsets.is_empty())
            }
            Shape::Arrow { link, labels, .. } => lines.contains(link) && !labels.is_empty(),
            _ => false,
        })
        .map(|p| p.id)
        .collect();
    for id in placed {
        tx.update_presentation(diagram, id, |p| {
            if let Shape::Edge { labels, .. } | Shape::Arrow { labels, .. } = &mut p.shape {
                *labels = EdgeLabels::default();
            }
            p.style.constraint_offsets.clear();
        })?;
    }
    Ok(())
}

/// Whether `from` reaches `to` along `next`.
fn reaches(next: &[Vec<usize>], from: usize, to: usize) -> bool {
    let mut seen = vec![false; next.len()];
    let mut stack = vec![from];
    while let Some(v) = stack.pop() {
        if v == to {
            return true;
        }
        if !std::mem::replace(&mut seen[v], true) {
            stack.extend(&next[v]);
        }
    }
    false
}

/// Lays out one connected part: positions of its nodes and the size of the whole.
fn layered_part(sizes: &[Size], edges: &[Edge], direction: Direction) -> (Vec<Point>, Size) {
    let n = sizes.len();
    // Across the layers (`major`) and along them (`minor`).
    let (major, minor): (Vec<f32>, Vec<f32>) = sizes
        .iter()
        .map(|s| match direction {
            Direction::Down => (s.height, s.width),
            Direction::Right => (s.width, s.height),
        })
        .unzip();

    // 1. Directions without cycles: hierarchy edges first, then the others where they fit.
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut ordered: Vec<&Edge> = edges.iter().filter(|e| e.hierarchy).collect();
    ordered.extend(edges.iter().filter(|e| !e.hierarchy));
    for e in ordered {
        let (u, v) =
            if reaches(&next, e.lower, e.upper) { (e.lower, e.upper) } else { (e.upper, e.lower) };
        if !next[u].contains(&v) {
            next[u].push(v);
        }
    }
    let mut previous: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (u, vs) in next.iter().enumerate() {
        for &v in vs {
            previous[v].push(u);
        }
    }

    // 2. Layers: the longest path from the top, then nodes without anything above them move
    // down next to what they point at.
    let mut indegree: Vec<usize> = previous.iter().map(Vec::len).collect();
    let mut queue: VecDeque<usize> = (0..n).filter(|&v| indegree[v] == 0).collect();
    let mut topological = Vec::with_capacity(n);
    while let Some(v) = queue.pop_front() {
        topological.push(v);
        for &w in &next[v] {
            indegree[w] -= 1;
            if indegree[w] == 0 {
                queue.push_back(w);
            }
        }
    }
    let mut layer = vec![0usize; n];
    for &v in &topological {
        for &w in &next[v] {
            layer[w] = layer[w].max(layer[v] + 1);
        }
    }
    for &v in topological.iter().rev() {
        if previous[v].is_empty()
            && let Some(lowest) = next[v].iter().map(|&w| layer[w]).min()
        {
            layer[v] = lowest.saturating_sub(1).max(layer[v]);
        }
    }
    let layers_count = layer.iter().max().map_or(0, |m| m + 1);

    // 3. Points where edges pass layers they skip; they take part in ordering and placing.
    let mut width: Vec<f32> = minor.clone();
    let mut node_layer = layer.clone();
    let mut up: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut down: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut between = vec![0usize; layers_count];
    for (u, vs) in next.iter().enumerate() {
        for &v in vs {
            let mut from = u;
            for l in layer[u] + 1..layer[v] {
                let dummy = width.len();
                width.push(0.0);
                node_layer.push(l);
                up.push(vec![from]);
                down.push(Vec::new());
                down[from].push(dummy);
                from = dummy;
            }
            down[from].push(v);
            up[v].push(from);
            between[layer[u]] += 1;
        }
    }
    let total = width.len();
    let real = |v: usize| v < n;

    // 4. Order within the layers: first as met going down from the top (from the left, and
    // again from the right), then by barycenters; the order with the fewest crossings is kept.
    let met = |mirrored: bool| {
        let mut layers: Vec<Vec<usize>> = vec![Vec::new(); layers_count];
        let mut seen = vec![false; total];
        let mut queue: VecDeque<usize> = (0..total).filter(|&v| up[v].is_empty()).collect();
        if mirrored {
            queue.make_contiguous().reverse();
        }
        while let Some(v) = queue.pop_front() {
            if std::mem::replace(&mut seen[v], true) {
                continue;
            }
            layers[node_layer[v]].push(v);
            if mirrored {
                queue.extend(down[v].iter().rev().copied());
            } else {
                queue.extend(down[v].iter().copied());
            }
        }
        layers
    };
    let crossings = |layers: &[Vec<usize>]| -> usize {
        let mut position = vec![0usize; total];
        for l in layers {
            for (i, &v) in l.iter().enumerate() {
                position[v] = i;
            }
        }
        let mut count = 0;
        for l in layers {
            let pairs: Vec<(usize, usize)> = l
                .iter()
                .flat_map(|&u| down[u].iter().map(move |&v| (u, v)))
                .map(|(u, v)| (position[u], position[v]))
                .collect();
            for (i, a) in pairs.iter().enumerate() {
                for b in &pairs[i + 1..] {
                    if (a.0 < b.0 && a.1 > b.1) || (a.0 > b.0 && a.1 < b.1) {
                        count += 1;
                    }
                }
            }
        }
        count
    };
    let mut best = met(false);
    let mut fewest = crossings(&best);
    for mirrored in [false, true] {
        if mirrored && fewest == 0 {
            break;
        }
        let mut layers = met(mirrored);
        let count = crossings(&layers);
        if count < fewest {
            (fewest, best) = (count, layers.clone());
        }
        for sweep in 0..ORDER_SWEEPS {
            let downward = sweep % 2 == 0;
            let order: Vec<usize> = if downward {
                (1..layers_count).collect()
            } else {
                (0..layers_count.saturating_sub(1)).rev().collect()
            };
            for l in order {
                let reference = if downward { l - 1 } else { l + 1 };
                let position: HashMap<usize, f32> =
                    layers[reference].iter().enumerate().map(|(i, &v)| (v, i as f32)).collect();
                let mut keyed: Vec<(f32, usize)> = layers[l]
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        let neighbors = if downward { &up[v] } else { &down[v] };
                        let at: Vec<f32> =
                            neighbors.iter().filter_map(|w| position.get(w).copied()).collect();
                        let key = if at.is_empty() {
                            i as f32
                        } else {
                            at.iter().sum::<f32>() / at.len() as f32
                        };
                        (key, v)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
                layers[l] = keyed.into_iter().map(|(_, v)| v).collect();
            }
            let count = crossings(&layers);
            if count < fewest {
                (fewest, best) = (count, layers.clone());
            }
        }
    }
    let layers = best;

    // 5. Places along the layers: each node as close to the middle of its neighbors as the
    // order and the gaps allow (isotonic regression, pool adjacent violators).
    let gap = |a: usize, b: usize| if real(a) && real(b) { NODE_GAP } else { DUMMY_GAP };
    let mut center = vec![0.0f32; total];
    for l in &layers {
        let mut at = 0.0;
        for (i, &v) in l.iter().enumerate() {
            if i > 0 {
                at += gap(l[i - 1], v);
            }
            center[v] = at + width[v] / 2.0;
            at += width[v];
        }
    }
    let place = |center: &mut Vec<f32>, l: &[usize], neighbors: &dyn Fn(usize) -> Vec<usize>| {
        if l.is_empty() {
            return;
        }
        let mut offsets = vec![0.0f32; l.len()];
        for i in 1..l.len() {
            offsets[i] =
                offsets[i - 1] + (width[l[i - 1]] + width[l[i]]) / 2.0 + gap(l[i - 1], l[i]);
        }
        let wanted: Vec<f32> = l
            .iter()
            .map(|&v| {
                let ns = neighbors(v);
                if ns.is_empty() {
                    center[v]
                } else {
                    ns.iter().map(|&w| center[w]).sum::<f32>() / ns.len() as f32
                }
            })
            .collect();
        // Blocks of (sum of weighted targets, weight, count), each block one level.
        let mut blocks: Vec<(f32, f32, usize)> = Vec::new();
        for (i, &v) in l.iter().enumerate() {
            let weight = if real(v) { 1.0 } else { 0.5 };
            blocks.push(((wanted[i] - offsets[i]) * weight, weight, 1));
            while blocks.len() >= 2 {
                let (b, a) = (blocks[blocks.len() - 1], blocks[blocks.len() - 2]);
                if a.0 / a.1 <= b.0 / b.1 {
                    break;
                }
                blocks.pop();
                *blocks.last_mut().expect("two blocks") = (a.0 + b.0, a.1 + b.1, a.2 + b.2);
            }
        }
        let mut i = 0;
        for (sum, weight, count) in blocks {
            for _ in 0..count {
                center[l[i]] = sum / weight + offsets[i];
                i += 1;
            }
        }
    };
    for sweep in 0..PLACE_SWEEPS {
        let downward = sweep % 2 == 0;
        let order: Vec<usize> =
            if downward { (0..layers_count).collect() } else { (0..layers_count).rev().collect() };
        for l in order {
            let neighbors = |v: usize| if downward { up[v].clone() } else { down[v].clone() };
            place(&mut center, &layers[l], &neighbors);
        }
    }
    // Last, from the bottom up, so that generals and wholes end up centered over theirs.
    for l in layers.iter().rev() {
        place(&mut center, l, &|v: usize| down[v].clone());
    }
    let left = (0..total).map(|v| center[v] - width[v] / 2.0).fold(f32::INFINITY, f32::min);

    // 6. Layers one after the other, as deep as their deepest node.
    let mut layer_start = vec![0.0f32; layers_count];
    let mut at = 0.0;
    for l in 0..layers_count {
        layer_start[l] = at;
        let depth = (0..n).filter(|&v| layer[v] == l).map(|v| major[v]).fold(0.0, f32::max);
        at += depth + LAYER_GAP + EDGE_ROOM * between[l].min(MAX_EDGE_ROOM) as f32;
    }
    let mut points = Vec::with_capacity(n);
    let (mut right, mut bottom) = (0.0f32, 0.0f32);
    for v in 0..n {
        let along = center[v] - width[v] / 2.0 - left;
        let across = layer_start[layer[v]];
        right = right.max(along + minor[v]);
        bottom = bottom.max(across + major[v]);
        points.push(match direction {
            Direction::Down => Point::new(along, across),
            Direction::Right => Point::new(across, along),
        });
    }
    let size = match direction {
        Direction::Down => Size::new(right, bottom),
        Direction::Right => Size::new(bottom, right),
    };
    (points, size)
}

/// Lays out one connected part by stress: see [`stressed`].
fn stressed_part(
    sizes: &[Size],
    edges: &[Edge],
    weak: &[(usize, usize)],
    rows: &[(usize, usize)],
    direction: Direction,
    by_all: bool,
) -> (Vec<Point>, Size) {
    let n = sizes.len();
    // Without generals the hierarchy gives no layers, and all start in one row across the
    // direction. That often scores best top down, but left to right is always asked for, and
    // a column would ignore it.
    let unranked = !edges.iter().any(|e| e.hierarchy);
    let start_edges: Vec<Edge> = if by_all || (unranked && direction == Direction::Right) {
        edges.to_vec()
    } else {
        edges.iter().filter(|e| e.hierarchy).copied().collect()
    };
    let (corners, _) = layered_part(sizes, &start_edges, direction);
    let start: Vec<Point> =
        (0..n).map(|i| corners[i].offset(sizes[i].width / 2.0, sizes[i].height / 2.0)).collect();
    let (axis, major) = match direction {
        Direction::Down => (stress::Axis::Y, (|p: Point| p.y) as fn(Point) -> f32),
        Direction::Right => (stress::Axis::X, (|p: Point| p.x) as fn(Point) -> f32),
    };
    let mut links = Vec::new();
    let mut separations = Vec::new();
    for e in edges.iter().filter(|e| e.upper != e.lower) {
        let gap = if e.hierarchy { LAYER_GAP } else { PEER_GAP };
        links.push(stress::Link { a: e.upper, b: e.lower, gap, weight: 1.0 });
        // A cycle of hierarchy edges cannot hold; the start's order decides.
        if e.hierarchy && major(start[e.upper]) < major(start[e.lower]) {
            separations.push(stress::Separation { upper: e.upper, lower: e.lower, axis, gap });
        }
    }
    for &(a, b) in weak {
        links.push(stress::Link { a, b, gap: PEER_GAP, weight: WEAK });
    }
    let mut problem = stress::Problem {
        sizes: sizes.to_vec(),
        start,
        links,
        separations,
        alignments: Vec::new(),
        pin: 0.0,
        clearance: CLEARANCE,
    };
    let centers = stress::solve(&problem);
    // Then the ends of lines that run almost straight are put in line, nearest first (after
    // HOLA), and the boxes placed again with that. A general with several specifics is drawn
    // with a tree, which bends anyway.
    let specifics = |g: usize| edges.iter().filter(|e| e.hierarchy && e.upper == g).count();
    let generals = |s: usize| edges.iter().filter(|e| e.hierarchy && e.lower == s).count();
    let mut candidates: Vec<(f32, usize, usize, stress::Axis)> = edges
        .iter()
        .filter(|e| {
            e.upper != e.lower
                && (!e.hierarchy || (specifics(e.upper) == 1 && generals(e.lower) == 1))
                // Two boxes a general's tree joins: the tree takes the straight way.
                && (e.hierarchy
                    || !edges.iter().any(|h| {
                        h.hierarchy
                            && ((h.upper, h.lower) == (e.upper, e.lower)
                                || (h.upper, h.lower) == (e.lower, e.upper))
                    }))
        })
        .map(|e| {
            let (a, b) = (centers[e.upper], centers[e.lower]);
            let (dx, dy) = ((a.x - b.x).abs(), (a.y - b.y).abs());
            if dx <= dy {
                (dx, e.upper, e.lower, stress::Axis::X)
            } else {
                (dy, e.upper, e.lower, stress::Axis::Y)
            }
        })
        .filter(|&(off, a, b, axis)| {
            let half = match axis {
                stress::Axis::X => sizes[a].width.min(sizes[b].width),
                stress::Axis::Y => sizes[a].height.min(sizes[b].height),
            };
            off <= ALIGN_REACH.max(half)
        })
        .collect();
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    // First what belongs in one row: objects of one class, and the specifics of one general
    // side by side across the layers (as its tree draws them). Nearest first, where that puts
    // no two boxes on each other.
    let layer_axis = match direction {
        Direction::Down => stress::Axis::Y,
        Direction::Right => stress::Axis::X,
    };
    let mut siblings: Vec<(usize, usize, stress::Axis)> = Vec::new();
    for g in 0..n {
        let mut specifics: Vec<usize> = edges
            .iter()
            .filter(|e| e.hierarchy && e.upper == g && e.lower != g)
            .map(|e| e.lower)
            .collect();
        specifics.sort_unstable();
        specifics.dedup();
        siblings.extend(specifics.windows(2).map(|w| (w[0], w[1], layer_axis)));
    }
    let offset = |a: usize, b: usize, axis: stress::Axis| match axis {
        stress::Axis::Y => (centers[a].y - centers[b].y).abs(),
        stress::Axis::X => (centers[a].x - centers[b].x).abs(),
    };
    let mut row_pairs: Vec<(f32, usize, usize, stress::Axis)> = rows
        .iter()
        .map(|&(a, b)| (a, b, stress::Axis::Y))
        .chain(siblings)
        .filter(|(a, b, _)| a != b)
        .map(|(a, b, axis)| (offset(a, b, axis), a.min(b), a.max(b), axis))
        .collect();
    row_pairs.sort_by(|p, q| p.0.total_cmp(&q.0).then((p.1, p.2).cmp(&(q.1, q.2))));
    for (_, a, b, axis) in row_pairs {
        let other = match axis {
            stress::Axis::X => stress::Axis::Y,
            stress::Axis::Y => stress::Axis::X,
        };
        let mut trial = problem.alignments.clone();
        trial.push(stress::Alignment { a, b, axis });
        let (on, across) = (lines_of(n, axis, &trial), lines_of(n, other, &trial));
        if !(0..n).any(|i| (i + 1..n).any(|j| on[i] == on[j] && across[i] == across[j])) {
            problem.alignments = trial;
        }
    }
    for (_, a, b, axis) in candidates {
        let other = match axis {
            stress::Axis::X => stress::Axis::Y,
            stress::Axis::Y => stress::Axis::X,
        };
        // Two boxes in one row and one column would lie on each other.
        let mut trial = problem.alignments.clone();
        trial.push(stress::Alignment { a, b, axis });
        let (on, across) = (lines_of(n, axis, &trial), lines_of(n, other, &trial));
        // Nor may a box of the new row or column stand between the two, in the line's way.
        let along = |i: usize| match axis {
            stress::Axis::X => centers[i].y,
            stress::Axis::Y => centers[i].x,
        };
        let (low, high) = (along(a).min(along(b)), along(a).max(along(b)));
        let between =
            (0..n).any(|c| c != a && c != b && on[c] == on[a] && along(c) > low && along(c) < high);
        let clash =
            between || (0..n).any(|i| (i + 1..n).any(|j| on[i] == on[j] && across[i] == across[j]));
        if !clash {
            problem.alignments = trial;
        }
    }
    let centers = if problem.alignments.is_empty() {
        centers
    } else {
        problem.start = centers;
        stress::solve(&problem)
    };
    let boxes: Vec<TidyBox> = (0..n)
        .map(|i| TidyBox {
            rect: Rect::new(
                centers[i].x - sizes[i].width / 2.0,
                centers[i].y - sizes[i].height / 2.0,
                sizes[i].width,
                sizes[i].height,
            ),
            fixed: false,
            whole_steps: false,
        })
        .collect();
    let pairs: Vec<(usize, usize)> = edges.iter().map(|e| (e.upper, e.lower)).collect();
    let mut corners = tidy::tidy_boxes(&boxes, &pairs);
    compact(&mut corners, sizes, true);
    compact(&mut corners, sizes, false);
    let left = corners.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let top = corners.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let points: Vec<Point> = corners.iter().map(|p| p.offset(-left, -top)).collect();
    let right = (0..n).map(|i| points[i].x + sizes[i].width).fold(0.0, f32::max);
    let bottom = (0..n).map(|i| points[i].y + sizes[i].height).fold(0.0, f32::max);
    (points, Size::new(right, bottom))
}

/// For each of `n` boxes the line `alignments` put it in along `axis`: boxes in one line get the
/// same number.
fn lines_of(n: usize, axis: stress::Axis, alignments: &[stress::Alignment]) -> Vec<usize> {
    let mut sets = DisjointSet::new(n);
    for l in alignments.iter().filter(|l| l.axis == axis) {
        sets.union(l.a, l.b);
    }
    (0..n).map(|i| sets.find(i)).collect()
}

/// Gaps wider than this across a whole layout, where no box stands, are closed down to it.
const WIDEST_EMPTY: f32 = PEER_GAP;

/// Closes empty columns (`across`) or rows: where no box covers a strip wider than
/// [`WIDEST_EMPTY`] from one side of the layout to the other, all beyond it move closer by
/// whole steps of the grid. Order and room between boxes stay.
fn compact(corners: &mut [Point], sizes: &[Size], across: bool) {
    let spans: Vec<(f32, f32)> = corners
        .iter()
        .zip(sizes)
        .map(|(p, s)| if across { (p.x, p.x + s.width) } else { (p.y, p.y + s.height) })
        .collect();
    for (p, by) in corners.iter_mut().zip(close_bands(&spans, WIDEST_EMPTY, Some(tidy::GRID))) {
        if across {
            p.x -= by;
        } else {
            p.y -= by;
        }
    }
}

/// How far back each of `spans` (where a box starts and ends along one axis) moves so that no
/// empty band across all of them is wider than `widest`: what lies beyond one moves closer,
/// everything keeping its order. With a `step`, a band narrows by whole steps only.
pub(crate) fn close_bands(spans: &[(f32, f32)], widest: f32, step: Option<f32>) -> Vec<f32> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by(|&a, &b| spans[a].0.total_cmp(&spans[b].0).then(a.cmp(&b)));
    let mut moves = vec![0.0f32; spans.len()];
    let (mut shift, mut reach) = (0.0f32, f32::NEG_INFINITY);
    for i in order {
        let (start, end) = spans[i];
        if reach > f32::NEG_INFINITY && start - reach > widest {
            let by = start - reach - widest;
            shift += step.map_or(by, |s| (by / s).floor() * s);
        }
        moves[i] = shift;
        reach = reach.max(end);
    }
    moves
}

/// The diagram kinds [`arrange`] lays out by stress ([`stressed`]) rather than in layers:
/// class (and object), component, deployment and block definition diagrams.
pub fn by_stress(kind: DiagramKind) -> bool {
    matches!(
        kind,
        DiagramKind::Class
            | DiagramKind::Component
            | DiagramKind::Deployment
            | DiagramKind::BlockDefinition
    )
}

/// The diagram kinds [`arrange`] lays out. Sequence diagrams have a layout of their own;
/// composite structure diagrams keep parts in their class and ports on borders, which the
/// layers do not know.
pub fn can_arrange(kind: DiagramKind) -> bool {
    kind != DiagramKind::Sequence && !kind.shows_parts()
}

/// How an edge between two shown elements orders them: (the source goes above, hierarchy).
fn order_of(model: &Model, element: Option<&Element>, source: Option<Id>) -> (bool, bool) {
    let Some(element) = element else { return (true, false) };
    let is = |id: Id| source == Some(id);
    match element.kind() {
        ElementKind::Generalization(p) => (is(p.general), true),
        ElementKind::Realization(p) => (is(p.supplier), true),
        ElementKind::Association(p) => {
            match p.ends.iter().position(|e| e.aggregation != Aggregation::None) {
                Some(whole) => (is(p.ends[whole].participant), true),
                None => (true, false),
            }
        }
        ElementKind::Link(p) => {
            match p.ends.iter().position(|e| e.aggregation != Aggregation::None) {
                Some(whole) => (is(p.ends[whole].instance), true),
                None => (true, false),
            }
        }
        ElementKind::Dependency(p) => (is(p.supplier) || model.get(p.supplier).is_none(), false),
        // Flows and transitions run from layer to layer.
        ElementKind::ActivityEdge(p) => (is(p.source), true),
        ElementKind::Transition(p) => (is(p.source), true),
        // The base use case before what it includes, the extended one before its extension.
        ElementKind::Include(p) => (is(p.including), true),
        ElementKind::Extend(p) => (is(p.extended), true),
        _ => (true, false),
    }
}

/// How an association between an actor and a use case orders them: the actor first, unless
/// only the actor's end is navigable (the system calls on it: a secondary actor, which goes
/// after the use cases). `None` for other associations.
fn actor_first(model: &Model, element: &Element, source: Option<Id>) -> Option<bool> {
    let ElementKind::Association(p) = element.kind() else { return None };
    let actor = p.ends.iter().position(|e| {
        model.get(e.participant).is_some_and(|e| matches!(e.kind(), ElementKind::Actor(_)))
    })?;
    let other = 1 - actor;
    if !model
        .get(p.ends[other].participant)
        .is_some_and(|e| matches!(e.kind(), ElementKind::UseCase(_)))
    {
        return None;
    }
    let secondary = p.ends[actor].navigability == Navigability::Navigable
        && p.ends[other].navigability != Navigability::Navigable;
    let source_is_actor = source == Some(p.ends[actor].participant);
    Some(source_is_actor != secondary)
}

/// Initial nodes of activities and initial pseudostates of state machines.
fn is_start(kind: &ElementKind) -> bool {
    match kind {
        ElementKind::ActivityNode(p) => p.node == ActivityNodeKind::Initial,
        ElementKind::Pseudostate(p) => p.pseudostate == PseudostateKind::Initial,
        _ => false,
    }
}

/// For each of `n` nodes, when a breadth-first walk along the edges (`(source, target,
/// source first, _)`) meets it: from `starts` first, then from the nodes nothing leads to, then
/// from the rest in order.
fn discovery(n: usize, edges: &[(usize, usize, bool, bool)], starts: &[usize]) -> Vec<usize> {
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut entered = vec![false; n];
    for &(s, t, above, _) in edges {
        let (u, v) = if above { (s, t) } else { (t, s) };
        next[u].push(v);
        entered[v] = true;
    }
    let mut order = vec![usize::MAX; n];
    let mut count = 0;
    let roots = starts.iter().copied().chain((0..n).filter(|&i| !entered[i])).chain(0..n);
    for root in roots {
        if order[root] != usize::MAX {
            continue;
        }
        order[root] = count;
        count += 1;
        let mut queue = VecDeque::from([root]);
        while let Some(u) = queue.pop_front() {
            for &v in &next[u] {
                if order[v] == usize::MAX {
                    order[v] = count;
                    count += 1;
                    queue.push_back(v);
                }
            }
        }
    }
    order
}

/// The direction [`arrange`] lays out a kind of diagram in unless told otherwise: state
/// machines, use case and ER diagrams from left to right, the others from the top down.
pub fn default_direction(kind: DiagramKind) -> Direction {
    match kind {
        // ER diagrams in Chen are drawn from left to right in school: entity, relationship, entity.
        DiagramKind::StateMachine | DiagramKind::UseCase | DiagramKind::EntityRelationship => {
            Direction::Right
        }
        _ => Direction::Down,
    }
}

/// Arranges the nodes of a class, component or deployment diagram, or with `scope` only those
/// nodes (and what they hold), and routes the lines of what moved. A scope keeps its place
/// (the top left of what it covered); nodes in the way of what it grew into are moved right
/// or down. Returns the nodes that moved.
///
/// On state machine diagrams a state whose left or right side the routed lines crowd so that
/// their labels find no room between them grows to give them room, and the diagram is laid out
/// once more.
pub fn arrange(
    tx: &mut Tx<'_>,
    diagram: Id,
    scope: Option<&[Id]>,
    direction: Direction,
    measure: &dyn TextMeasure,
) -> Result<Vec<Id>> {
    let kind = tx.model().element(diagram)?.kind().as_diagram();
    // Several ways are tried, each scored by the quality score, and the best kept; on a tie the
    // first. Class-like diagrams: the layers and both starts of the stress layout. Each of them
    // also tidied afterwards ([`crate::tidy::tidy`]), which lines up and evens out more. The
    // ways run side by side on copies of the model ([`try_ways`]) and the best is taken over
    // as it is, so they cost little more than the slowest of them alone. Tidy routes the lines
    // once more (ten times as long on some diagrams of 100 nodes), so beyond [`TRIAL_NODES`]
    // the ways are tried without it, and beyond [`LAYERS_TRIAL_NODES`] only the stress starts.
    let nodes = tx
        .model()
        .view_of(diagram)?
        .presentations()
        .iter()
        .filter(|p| p.bounds().is_some())
        .count();
    let stress = kind.is_some_and(by_stress);
    // ER diagrams try their own plans ([`crate::er_layout`]).
    let trials = kind != Some(DiagramKind::EntityRelationship);
    let way = (if stress { Engine::Stress { by_all: true } } else { Engine::Layers }, false);
    if trials {
        // Objects of one class stand in a row, which only the stress layout knows. On large
        // diagrams the layers take longest to route and rarely win.
        let objects = object_rows(tx.model(), diagram);
        let engines: &[Engine] = if stress && (objects || nodes > LAYERS_TRIAL_NODES) {
            &[Engine::Stress { by_all: true }, Engine::Stress { by_all: false }]
        } else if stress {
            &[Engine::Layers, Engine::Stress { by_all: true }, Engine::Stress { by_all: false }]
        } else {
            &[Engine::Layers]
        };
        // A selection keeps its place, which Tidy would line up with the rest. States grow for
        // the labels of their lines as routed, which Tidy would route anew.
        let tidies: &[bool] = if nodes <= TRIAL_NODES
            && scope.is_none()
            && kind.is_some_and(tidy::can_tidy)
            && kind != Some(DiagramKind::StateMachine)
        {
            &[false, true]
        } else {
            &[false]
        };
        let ways: Vec<(Engine, bool)> =
            engines.iter().flat_map(|&e| tidies.iter().map(move |&t| (e, t))).collect();
        if ways.len() > 1 {
            let tried = try_ways(tx.model(), &ways, measure, |tx, measure, (engine, tidied)| {
                let moved = arrange_with(tx, diagram, scope, direction, measure, engine, tidied)?;
                Ok((crate::quality::score(tx.model(), diagram, measure).total(), moved))
            });
            let mut best: Option<(f32, Vec<Id>, Changes)> = None;
            for ((score, moved), changes) in tried.into_iter().flatten() {
                if best.as_ref().is_none_or(|b| score < b.0 - 0.01) {
                    best = Some((score, moved, changes));
                }
            }
            // The best try is taken over as it is, not laid out once more.
            if let Some((_, moved, changes)) = best {
                tx.replay(changes);
                return Ok(moved);
            }
        }
    }
    arrange_with(tx, diagram, scope, direction, measure, way.0, way.1)
}

/// Runs `f` with each of `ways` on a copy of `model`, each on a thread of its own, and returns
/// what each returned with what it changed, in order (`None` where it failed); the changes
/// are for [`Tx::replay`] on `model`. The threads measure text through a [`Relay`] to this
/// thread: `measure` may be the window's, which stays where it is.
fn try_ways<W, R, F>(
    model: &Model,
    ways: &[W],
    measure: &dyn TextMeasure,
    f: F,
) -> Vec<Option<(R, Changes)>>
where
    W: Copy + Send + Sync,
    R: Send,
    F: Fn(&mut Tx<'_>, &dyn TextMeasure, W) -> Result<R> + Sync,
{
    let display = measure.display();
    let (asks, questions) = mpsc::channel::<Question>();
    std::thread::scope(|s| {
        let threads: Vec<_> = ways
            .iter()
            .map(|&way| {
                let relay =
                    Relay { asks: asks.clone(), display, known: RefCell::new(HashMap::new()) };
                let model = model.clone();
                let f = &f;
                s.spawn(move || {
                    let tried = Document::new(model).edit("try", |tx| {
                        let (result, changes) = tx.try_out_kept(|tx| f(tx, &relay, way));
                        result.map(|r| (r, changes))
                    });
                    tried.ok()
                })
            })
            .collect();
        // The questions end when the last relay is gone, with its thread.
        drop(asks);
        for q in questions {
            let width = if q.rounded {
                measure.rounded_width(&q.text, q.size, q.bold)
            } else {
                measure.width(&q.text, q.size, q.bold)
            };
            // A thread that panicked no longer listens.
            let _ = q.answer.send(width);
        }
        threads.into_iter().map(|t| t.join().ok().flatten()).collect()
    })
}

/// A width a [`Relay`] asks for.
struct Question {
    text: String,
    size: f32,
    bold: bool,
    rounded: bool,
    answer: mpsc::Sender<f32>,
}

/// Measures text on another thread by asking the thread that holds the real measure, and
/// remembers each answer. Each question brings its own channel for the answer, so a question
/// dropped unanswered (the asked thread unwinding) wakes the thread that waits for it.
struct Relay {
    asks: mpsc::Sender<Question>,
    display: scene::Display,
    known: RefCell<HashMap<(String, u32, bool, bool), f32>>,
}

impl Relay {
    fn ask(&self, text: &str, size: f32, bold: bool, rounded: bool) -> f32 {
        let key = (text.to_owned(), size.to_bits(), bold, rounded);
        if let Some(&width) = self.known.borrow().get(&key) {
            return width;
        }
        let (answer, answered) = mpsc::channel();
        let question = Question { text: text.to_owned(), size, bold, rounded, answer };
        let width = match self.asks.send(question) {
            Ok(()) => answered.recv().unwrap_or(0.0),
            Err(_) => 0.0,
        };
        self.known.borrow_mut().insert(key, width);
        width
    }
}

impl TextMeasure for Relay {
    fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        self.ask(text, font_size, bold, false)
    }

    fn rounded_width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        self.ask(text, font_size, bold, true)
    }

    fn display(&self) -> scene::Display {
        self.display
    }
}

/// Whether `diagram` shows two objects of one class (which [`stressed`] puts in a row).
fn object_rows(model: &Model, diagram: Id) -> bool {
    let Some(view) = model.view(diagram) else { return false };
    let mut seen = HashSet::new();
    view.presentations().iter().filter(|p| p.bounds().is_some()).any(|p| {
        let classifier = p.element.and_then(|e| model.get(e)).and_then(|e| match e.kind() {
            ElementKind::Instance(i) => i.classifier,
            _ => None,
        });
        classifier.is_some_and(|c| !seen.insert(c))
    })
}

/// [`arrange`] with one `engine`, then tidied if `tidied`.
fn arrange_with(
    tx: &mut Tx<'_>,
    diagram: Id,
    scope: Option<&[Id]>,
    direction: Direction,
    measure: &dyn TextMeasure,
    engine: Engine,
    tidied: bool,
) -> Result<Vec<Id>> {
    let kind = tx.model().element(diagram)?.kind().as_diagram();
    let mut changed =
        arrange_grown(tx, diagram, scope, direction, measure, &HashMap::new(), engine)?;
    if kind == Some(DiagramKind::StateMachine) {
        let grow = crowded_sides(tx.model(), diagram, measure);
        if !grow.is_empty() {
            for id in arrange_grown(tx, diagram, scope, direction, measure, &grow, engine)? {
                if !changed.contains(&id) {
                    changed.push(id);
                }
            }
        }
    }
    if tidied {
        for id in tidy::tidy(tx, diagram, scope, measure)? {
            if !changed.contains(&id) {
                changed.push(id);
            }
        }
    }
    Ok(changed)
}

/// Room a label of a line takes across it at a node's side, besides its own height: the
/// distance it keeps from its own line and from the next (as the router spreads them).
const SIDE_LABEL_ROOM: f32 = 14.0;

/// How much higher the states of a state machine diagram must be for the labels of the
/// transitions that end at their left or right side, as routed: the labels of the lines there
/// stand above or below them, so the side takes all of them, each with `SIDE_LABEL_ROOM`, and
/// the router's margin at either end.
fn crowded_sides(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> HashMap<Id, f32> {
    let Some(view) = model.view(diagram) else { return HashMap::new() };
    let scene = scene::build_geometry(model, diagram, measure);
    let states: Vec<(Id, Rect)> = scene
        .nodes
        .iter()
        .filter(|n| {
            let element = view.get(n.id).and_then(|p| p.element).and_then(|e| model.get(e));
            element.is_some_and(|e| matches!(e.kind(), ElementKind::State(_)))
        })
        .map(|n| (n.id, n.rect))
        .collect();
    let mut sides: HashMap<(Id, bool), f32> = HashMap::new();
    for edge in &scene.edges {
        let transition = view.get(edge.id).and_then(|p| p.element).and_then(|e| model.get(e));
        if !transition.is_some_and(|e| matches!(e.kind(), ElementKind::Transition(_))) {
            continue;
        }
        let n = edge.points.len();
        if n < 2 || edge.labels.is_empty() {
            continue;
        }
        let height = edge.labels.len() as f32 * scene::LABEL_HEIGHT + SIDE_LABEL_ROOM;
        for (tip, rect) in [(edge.points[0], edge.ends[0]), (edge.points[n - 1], edge.ends[1])] {
            let Some(&(id, _)) = states.iter().find(|(_, r)| *r == rect) else { continue };
            let left = (tip.x - rect.x).abs() < 0.5;
            let right = (tip.x - rect.right()).abs() < 0.5;
            if (left || right) && tip.y > rect.y && tip.y < rect.bottom() {
                *sides.entry((id, left)).or_default() += height;
            }
        }
    }
    let mut grow: HashMap<Id, f32> = HashMap::new();
    for ((id, _), needed) in sides {
        let Some(&(_, rect)) = states.iter().find(|(s, _)| *s == id) else { continue };
        let more = needed + 2.0 * crate::autoroute::MARGIN - rect.height;
        if more > 0.5 {
            let g = grow.entry(id).or_default();
            *g = g.max(more);
        }
    }
    grow
}

/// A node [`arrange`] lays out: its size and what holds it.
struct Node {
    id: Id,
    bounds: Rect,
    size: Size,
    container: bool,
    name_width: f32,
    element: Option<Id>,
    /// An orthogonal state's regions as drawn.
    regions: Option<Regions>,
    partition: bool,
    /// A fork or join bar.
    bar: bool,
    /// Room around the node for what is drawn outside it (left, top, right, bottom); its
    /// `size` includes it.
    margin: [f32; 4],
}

impl Node {
    /// The node's bounds in the box `cell` laid out for it with its margin.
    fn inner(&self, cell: Rect) -> Rect {
        let [left, top, right, bottom] = self.margin;
        Rect::new(
            cell.x + left,
            cell.y + top,
            cell.width - left - right,
            cell.height - top - bottom,
        )
    }

    /// The size laid out for the node at `size` with its margin.
    fn with_margin(&self, size: Size) -> Size {
        let [left, top, right, bottom] = self.margin;
        Size::new(size.width + left + right, size.height + top + bottom)
    }
}

/// `i` and the containers around it in `parent`, inside out.
fn ancestors(parent: &[Option<usize>], mut i: usize) -> Vec<usize> {
    let mut chain = vec![i];
    // `parent` has no cycles; the bound only keeps a slip there from hanging Arrange.
    while let Some(p) = parent[i]
        && chain.len() <= parent.len()
    {
        chain.push(p);
        i = p;
    }
    chain
}

/// [`arrange`], with the nodes in `grow` that much higher than they need to be.
fn arrange_grown(
    tx: &mut Tx<'_>,
    diagram: Id,
    scope: Option<&[Id]>,
    direction: Direction,
    measure: &dyn TextMeasure,
    grow: &HashMap<Id, f32>,
    engine: Engine,
) -> Result<Vec<Id>> {
    let kind =
        tx.model().element(diagram)?.kind().as_diagram().ok_or(ModelError::NotADiagram(diagram))?;
    if !can_arrange(kind) {
        return Err(ModelError::Refused(umlcraft_model::Refusal::SequenceNotArranged));
    }
    // Attributes go around what they describe; always the whole diagram.
    if kind == DiagramKind::EntityRelationship {
        return crate::er_layout::arrange(tx, diagram, direction, measure);
    }
    // The pins of each action are laid out along its sides first, clear of each other's
    // texts, the action growing where it must, so that the room they take is known: a pin
    // alone on the left or right side goes to its bottom, its texts below the action.
    if kind.is_activity() {
        crate::activity::spread_pins(tx, diagram, scope, measure)?;
    }
    let model = tx.model();
    let view = model.view_of(diagram)?;

    // Pins go along with their action and activity parameters stay on the frame, so lines to
    // them count as lines to the action or not at all.
    let borne = crate::composite::borne_nodes(model, diagram);
    let nodes = collect_nodes(model, view, diagram, kind, direction, measure, grow, &borne);
    let index: HashMap<Id, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let parent = containers(model, kind, &nodes);
    // Each node and the containers around it, inside out.
    let chain: Vec<Vec<usize>> = (0..nodes.len()).map(|i| ancestors(&parent, i)).collect();
    let actor = |i: usize| {
        let element = nodes[i].element.and_then(|e| model.get(e));
        element.is_some_and(|e| matches!(e.kind(), ElementKind::Actor(_)))
    };

    // What to lay out: the scope's nodes that nothing else in it holds, and what they hold.
    let roots: Vec<usize> = match scope {
        None => (0..nodes.len()).filter(|&i| parent[i].is_none()).collect(),
        Some(ids) => {
            let picked: HashSet<usize> =
                ids.iter().filter_map(|id| index.get(id).copied()).collect();
            picked
                .iter()
                .copied()
                .filter(|&i| !chain[i][1..].iter().any(|a| picked.contains(a)))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        }
    };
    if roots.is_empty() {
        return Ok(Vec::new());
    }
    let in_scope: HashSet<usize> =
        (0..nodes.len()).filter(|&i| chain[i].iter().any(|a| roots.contains(a))).collect();
    let edges = gather_edges(model, view, kind, engine, &nodes, &index, &borne, &in_scope);

    // Activities: the flows give the rows, partitions stay columns side by side and each node
    // stays in its own.
    let lanes = if kind.is_activity() && scope.is_none() {
        Some(lay_out_lanes(&nodes, &parent, &edges.lines)?)
    } else {
        None
    };

    let mut new_regions: Vec<(usize, Regions)> = Vec::new();
    // Whether the actors were put beside the system boundary, their lines to run straight.
    let mut straight = false;
    let mut moved: Vec<(usize, Rect)> = if let Some(lanes) = lanes {
        lanes
    } else {
        let level = Level { chain: &chain, edges: &edges, engine, direction };
        let (size, offset, regions) =
            lay_out_containers(model, kind, &nodes, &parent, &in_scope, &level, &actor);
        new_regions = regions;
        let mut top: Vec<usize> = roots;
        top.sort();
        // With a scope, the roots may sit at different levels; they are laid out among themselves.
        let points = level.lay_out(&top, &size);

        // Where the result goes: where the laid out nodes were.
        let before = top
            .iter()
            .map(|&i| nodes[i].bounds)
            .reduce(|a, b| a.union(&b))
            .expect("roots are not empty");
        let origin = before.origin();
        let mut bounds: HashMap<usize, Rect> = HashMap::new();
        for (&root, p) in top.iter().zip(&points) {
            let cell = Rect::from_origin_size(p.offset(origin.x, origin.y), size[root]);
            bounds.insert(root, nodes[root].inner(cell));
        }
        // Then what each container holds, outside in.
        let mut pending: Vec<usize> = top.clone();
        while let Some(c) = pending.pop() {
            let at = bounds[&c].origin();
            for i in (0..nodes.len()).filter(|&i| parent[i] == Some(c)) {
                let cell = Rect::from_origin_size(at.offset(offset[i].x, offset[i].y), size[i]);
                bounds.insert(i, nodes[i].inner(cell));
                pending.push(i);
            }
        }
        if by_stress(kind) {
            face_outside(&parent, &chain, &edges.lines, direction, &mut bounds);
        }
        // Actors stand left and right of a system boundary, level with the use cases they take
        // part in; without one they go level with them in the columns they were laid out in.
        if kind == DiagramKind::UseCase {
            straight = actors_beside_boundary(
                &top,
                &actor,
                &|i| nodes[i].container,
                &|i, width| {
                    let half = width.max(nodes[i].name_width + 8.0) / 2.0;
                    (half + nodes[i].margin[0], half + nodes[i].margin[2])
                },
                &edges.lines,
                &edges.generals,
                &mut bounds,
            );
        }
        if kind == DiagramKind::UseCase && !straight {
            let mut wanted: Vec<(usize, f32)> = top
                .iter()
                .copied()
                .filter(|&i| actor(i))
                .filter_map(|a| {
                    let ys: Vec<f32> = edges
                        .lines
                        .iter()
                        .filter_map(|&(s, t, _, _)| match (s == a, t == a) {
                            (true, _) => Some(t),
                            (_, true) => Some(s),
                            _ => None,
                        })
                        .filter(|&o| !actor(o))
                        .filter_map(|o| bounds.get(&o).map(|r| r.center().y))
                        .collect();
                    (!ys.is_empty()).then(|| (a, ys.iter().sum::<f32>() / ys.len() as f32))
                })
                .collect();
            wanted.sort_by(|a, b| {
                bounds[&a.0].x.total_cmp(&bounds[&b.0].x).then(a.1.total_cmp(&b.1))
            });
            let mut column: Option<(f32, f32)> = None;
            for (a, y) in wanted {
                let r = bounds[&a];
                let below = match column {
                    Some((x, bottom)) if (x - r.x).abs() < 0.5 => bottom + ACTOR_GAP,
                    _ => f32::NEG_INFINITY,
                };
                let top = (y - r.height / 2.0).max(below);
                bounds.insert(a, Rect::new(r.x, top, r.width, r.height));
                column = Some((r.x, top + r.height));
            }
        }
        let after = top.iter().map(|i| bounds[i]).reduce(|a, b| a.union(&b)).expect("not empty");
        let mut moved: Vec<(usize, Rect)> = bounds.into_iter().collect();
        if scope.is_some() {
            make_room_for_scope(&nodes, &parent, &chain, &in_scope, before, after, &mut moved);
        }
        moved
    };
    moved.sort_by_key(|(i, _)| *i);
    let ids: Vec<Id> = nodes.iter().map(|n| n.id).collect();
    let bars: Vec<Id> = nodes.iter().filter(|n| n.bar).map(|n| n.id).collect();
    let old: Vec<Rect> = nodes.iter().map(|n| n.bounds).collect();
    let mut changed = Vec::new();
    for (i, rect) in moved {
        if rect != old[i] {
            tx.set_bounds(diagram, ids[i], rect)?;
            changed.push(ids[i]);
        }
    }
    // Pins go along with their action, those alone on a side at its bottom again.
    if kind.is_activity() {
        let was: HashMap<Id, Rect> = ids.iter().copied().zip(old.iter().copied()).collect();
        carry_pins(tx, diagram, &was)?;
        pins_to_bottom(tx, diagram, Some(&changed))?;
    }
    // Orthogonal states keep where the lines between their regions go.
    for (i, regions) in new_regions {
        tx.update_presentation(diagram, ids[i], |p| {
            if let Shape::Node { regions: r, .. } = &mut p.shape {
                *r = Some(regions);
            }
        })?;
    }
    // The frame goes around what was arranged; arranging a selection only widens it.
    if let Some(frame) = fit_frame(tx, diagram, &nodes, scope.is_some())? {
        changed.push(frame);
    }
    reroute(tx, diagram, scope, &changed, straight, &bars, direction)?;
    Ok(changed)
}

/// The nodes of `diagram` that [`arrange_grown`] lays out, each with its size and the room
/// around it for what is drawn outside it, those in `grow` that much higher: not the frame,
/// nor the nodes `borne` by others.
#[allow(clippy::too_many_arguments)]
fn collect_nodes(
    model: &Model,
    view: &View,
    diagram: Id,
    kind: DiagramKind,
    direction: Direction,
    measure: &dyn TextMeasure,
    grow: &HashMap<Id, f32>,
    borne: &HashMap<Id, Option<Id>>,
) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    // On activity diagrams the pins of an action and the texts outside nodes (pin names, the
    // properties below an object node) are laid out with their node, so that nothing else
    // lands on them.
    let margins = if kind.is_activity() {
        outside_margins(model, diagram, measure)
    } else if kind == DiagramKind::StateMachine {
        transition_label_margins(model, view, diagram, direction, measure)
    } else if kind == DiagramKind::Communication {
        message_margins(model, view, diagram, direction, measure)
    } else if direction == Direction::Right {
        end_label_margins(model, view, measure)
    } else {
        HashMap::new()
    };
    // States hold substates but keep room for their transitions' labels all the same.
    let container_margins = kind == DiagramKind::StateMachine;
    for p in view.presentations() {
        let Shape::Node { bounds, .. } = p.shape else { continue };
        // The diagram's frame is not laid out but drawn around the rest afterwards.
        if borne.contains_key(&p.id) || p.element == Some(diagram) {
            continue;
        }
        let element = p.element.and_then(|e| model.get(e));
        let kind = element.map(|e| e.kind());
        let lollipop = p.style.iconic && matches!(kind, Some(ElementKind::Interface(_)));
        let size = if lollipop {
            // The circle and the name below it.
            let name = element.map_or(0.0, |e| measure.width(e.name(), scene::FONT_SIZE, true));
            let side = scene::LOLLIPOP_BOX;
            Size::new(name.max(side), side + scene::line_height(scene::FONT_SIZE))
        } else {
            let size = scene::fitted_size(model, p, measure)
                .or_else(|| scene::drawn_size(model, p, measure))
                .unwrap_or(bounds.size());
            Size::new(size.width, size.height + grow.get(&p.id).copied().unwrap_or(0.0))
        };
        let name_width = element.map_or(0.0, |e| measure.width(e.name(), scene::FONT_SIZE, true));
        let container = kind.is_some_and(crate::palette::is_container);
        let partition = matches!(kind, Some(ElementKind::Partition));
        let bar = matches!(
            kind,
            Some(ElementKind::ActivityNode(ActivityNodeProps {
                node: ActivityNodeKind::Fork | ActivityNodeKind::Join,
                ..
            }))
        );
        let margin = match margins.get(&p.id) {
            Some(&m) if (!container || container_margins) && !partition && !bar => m,
            _ => [0.0; 4],
        };
        let size =
            Size::new(size.width + margin[0] + margin[2], size.height + margin[1] + margin[3]);
        nodes.push(Node {
            id: p.id,
            bounds,
            size,
            container,
            name_width,
            element: p.element,
            regions: p.regions().cloned(),
            partition,
            bar,
            margin,
        });
    }
    nodes
}

/// Each node's container: on state machine diagrams the nearest state it belongs to that is
/// drawn, wherever it is drawn; otherwise the smallest container drawn around it. Cycles are
/// broken ([`break_cycles`]).
fn containers(model: &Model, kind: DiagramKind, nodes: &[Node]) -> Vec<Option<usize>> {
    let by_element: HashMap<Id, usize> =
        nodes.iter().enumerate().filter_map(|(i, n)| Some((n.element?, i))).collect();
    let owning_state = |i: usize| {
        let element = nodes[i].element?;
        model
            .ancestors(element)
            .into_iter()
            .filter(|&a| matches!(model.get(a).map(|e| e.kind()), Some(ElementKind::State(_))))
            .find_map(|a| by_element.get(&a).copied().filter(|&c| nodes[c].container))
    };
    // Each node's container, and whether it comes from the model rather than the drawing.
    let (mut parent, from_model): (Vec<Option<usize>>, Vec<bool>) = (0..nodes.len())
        .map(|i| {
            if kind == DiagramKind::StateMachine
                && let Some(c) = owning_state(i)
            {
                return (Some(c), true);
            }
            let drawn = (0..nodes.len())
                .filter(|&c| {
                    c != i
                        && nodes[c].container
                        && nodes[c].bounds.contains_rect(&nodes[i].bounds)
                        && nodes[c].bounds != nodes[i].bounds
                })
                .min_by(|&a, &b| {
                    let area = |r: Rect| r.width * r.height;
                    area(nodes[a].bounds).total_cmp(&area(nodes[b].bounds))
                });
            (drawn, false)
        })
        .unzip();
    break_cycles(&mut parent, &from_model);
    parent
}

/// The edges [`arrange_grown`] lays out by, between the nodes in scope (indices into its
/// nodes).
struct Edges {
    /// Lines: source, target, whether the source goes above, whether the line ranks its ends
    /// (a hierarchy edge).
    lines: Vec<(usize, usize, bool, bool)>,
    /// Laid out by stress: a class and a data type or enumeration shown that types one of its
    /// attributes, with no line between them.
    weak: Vec<(usize, usize)>,
    /// Laid out by stress: objects of one class, each with the next, to put in one row.
    rows: Vec<(usize, usize)>,
    /// On use case diagrams: which node specializes which (specific, general).
    generals: Vec<(usize, usize)>,
}

/// The [`Edges`] between the `nodes` in scope.
#[allow(clippy::too_many_arguments)]
fn gather_edges(
    model: &Model,
    view: &View,
    kind: DiagramKind,
    engine: Engine,
    nodes: &[Node],
    index: &HashMap<Id, usize>,
    borne: &HashMap<Id, Option<Id>>,
    in_scope: &HashSet<usize>,
) -> Edges {
    let by_stress = matches!(engine, Engine::Stress { .. });
    // An interface drawn as a ball stands beside what provides it, not above.
    let ball = |i: usize| {
        view.get(nodes[i].id).is_some_and(|p| {
            p.style.iconic
                && p.element
                    .and_then(|e| model.get(e))
                    .is_some_and(|e| matches!(e.kind(), ElementKind::Interface(_)))
        })
    };
    let mut lines: Vec<(usize, usize, bool, bool)> = Vec::new();
    for p in view.presentations() {
        let Shape::Edge { source, target, .. } = &p.shape else { continue };
        let source_element = view.get(*source).and_then(|p| p.element);
        let carrier = |id: &Id| borne.get(id).copied().flatten().unwrap_or(*id);
        let (Some(&s), Some(&t)) = (index.get(&carrier(source)), index.get(&carrier(target)))
        else {
            continue;
        };
        if s == t || !in_scope.contains(&s) || !in_scope.contains(&t) {
            continue;
        }
        let element = p.element.and_then(|e| model.get(e));
        let (source_above, mut hierarchy) =
            match element.and_then(|e| actor_first(model, e, source_element)) {
                Some(first) => (first, false),
                None => order_of(model, element, source_element),
            };
        // Laid out by stress, wholes and their parts are peers: only generals rank.
        if by_stress
            && element.is_some_and(|e| {
                matches!(e.kind(), ElementKind::Association(_) | ElementKind::Link(_))
            })
        {
            hierarchy = false;
        }
        if element.is_some_and(|e| matches!(e.kind(), ElementKind::Realization(_)))
            && (ball(s) || ball(t))
        {
            hierarchy = false;
        }
        lines.push((s, t, source_above, hierarchy));
    }
    // Laid out by stress, a class pulls the data types and enumerations shown that type its
    // attributes, as if a line joined them.
    let mut weak: Vec<(usize, usize)> = Vec::new();
    if by_stress {
        let shown: HashMap<Id, usize> = (0..nodes.len())
            .filter(|i| in_scope.contains(i))
            .filter_map(|i| Some((nodes[i].element?, i)))
            .collect();
        for (&element, &owner) in &shown {
            for &child in model.children(element) {
                let Some(ElementKind::Attribute(a)) = model.get(child).map(|e| e.kind()) else {
                    continue;
                };
                for id in a.type_ref.iter().flat_map(|t| t.ids()) {
                    let Some(&typed) = shown.get(&id) else { continue };
                    let joined = lines.iter().any(|&(s, t, _, _)| {
                        (s == owner && t == typed) || (s == typed && t == owner)
                    });
                    if typed != owner && !joined && !weak.contains(&(owner, typed)) {
                        weak.push((owner, typed));
                    }
                }
            }
        }
        weak.sort();
    }
    // Objects of one class go in one row where they can: each with the next of its class.
    let mut rows: Vec<(usize, usize)> = Vec::new();
    if by_stress {
        let mut last: HashMap<Id, usize> = HashMap::new();
        for i in (0..nodes.len()).filter(|i| in_scope.contains(i) && !nodes[*i].container) {
            let classifier =
                nodes[i].element.and_then(|e| model.get(e)).and_then(|e| match e.kind() {
                    ElementKind::Instance(p) => p.classifier,
                    _ => None,
                });
            let Some(classifier) = classifier else { continue };
            if let Some(previous) = last.insert(classifier, i) {
                rows.push((previous, i));
            }
        }
    }
    let generals: Vec<(usize, usize)> = if kind == DiagramKind::UseCase {
        view.presentations()
            .iter()
            .filter_map(|p| {
                let (general, specific) = crate::shared::ends(model, view, p)?;
                Some((*index.get(&specific)?, *index.get(&general)?))
            })
            .collect()
    } else {
        Vec::new()
    };
    // Where flows and transitions make cycles, the edges met first going out from the start
    // keep their direction and the ones that close a cycle give way.
    if kind.is_activity() || kind == DiagramKind::StateMachine {
        let starts: Vec<usize> = (0..nodes.len())
            .filter(|&i| {
                let element = view.get(nodes[i].id).and_then(|p| p.element);
                element.and_then(|e| model.get(e)).is_some_and(|e| is_start(e.kind()))
            })
            .collect();
        let order = discovery(nodes.len(), &lines, &starts);
        lines.sort_by_key(|&(s, t, above, _)| order[if above { s } else { t }]);
    }
    Edges { lines, weak, rows, generals }
}

/// How [`arrange_grown`] lays out the nodes of one level, of which none holds another.
struct Level<'a> {
    /// Each node and the containers around it, inside out.
    chain: &'a [Vec<usize>],
    edges: &'a Edges,
    engine: Engine,
    direction: Direction,
}

impl Level<'_> {
    /// Places `children`, at their `size` (by node), as [`layered`] or [`stressed`] does.
    fn lay_out(&self, children: &[usize], size: &[Size]) -> Vec<Point> {
        let local: HashMap<usize, usize> =
            children.iter().enumerate().map(|(l, &g)| (g, l)).collect();
        // An edge counts between the children that hold its ends.
        let representative =
            |i: usize| self.chain[i].iter().copied().find(|a| local.contains_key(a));
        let level_edges: Vec<Edge> = self
            .edges
            .lines
            .iter()
            .filter_map(|&(s, t, source_above, hierarchy)| {
                let (a, b) = (representative(s)?, representative(t)?);
                (a != b).then(|| {
                    let (upper, lower) = if source_above { (a, b) } else { (b, a) };
                    Edge { upper: local[&upper], lower: local[&lower], hierarchy }
                })
            })
            .collect();
        let sizes: Vec<Size> = children.iter().map(|&c| size[c]).collect();
        if let Engine::Stress { by_all } = self.engine {
            let level_weak: Vec<(usize, usize)> = self
                .edges
                .weak
                .iter()
                .filter_map(|&(a, b)| {
                    let (a, b) = (representative(a)?, representative(b)?);
                    (a != b).then(|| (local[&a], local[&b]))
                })
                .collect();
            // Objects of one class side by side: only where both stand on this level.
            let level_rows: Vec<(usize, usize)> = self
                .edges
                .rows
                .iter()
                .filter_map(|(a, b)| Some((*local.get(a)?, *local.get(b)?)))
                .collect();
            stressed(&sizes, &level_edges, &level_weak, &level_rows, self.direction, by_all)
        } else {
            layered(&sizes, &level_edges, self.direction)
        }
    }
}

/// Lays out what each container in scope holds, inside out, and sizes the container around
/// it: the size of each node, where it goes in its container, and the regions of the
/// orthogonal states laid out anew.
fn lay_out_containers(
    model: &Model,
    kind: DiagramKind,
    nodes: &[Node],
    parent: &[Option<usize>],
    in_scope: &HashSet<usize>,
    level: &Level<'_>,
    actor: &dyn Fn(usize) -> bool,
) -> (Vec<Size>, Vec<Point>, Vec<(usize, Regions)>) {
    let mut size: Vec<Size> = nodes.iter().map(|n| n.size).collect();
    let mut offset: Vec<Point> = vec![Point::new(0.0, 0.0); nodes.len()];
    let mut new_regions: Vec<(usize, Regions)> = Vec::new();
    let depth = |i: usize| level.chain[i].len();
    let mut containers: Vec<usize> = in_scope
        .iter()
        .copied()
        .filter(|&c| (0..nodes.len()).any(|i| parent[i] == Some(c)))
        .collect();
    containers.sort_by(|&a, &b| depth(b).cmp(&depth(a)).then(a.cmp(&b)));
    let lay_out = |children: &[usize], size: &[Size]| level.lay_out(children, size);
    for &c in &containers {
        let mut children: Vec<usize> = (0..nodes.len()).filter(|&i| parent[i] == Some(c)).collect();
        children.sort();
        if let Some((s, regions)) =
            lay_out_regions(model, nodes, c, &children, &size, &mut offset, lay_out)
        {
            size[c] = s;
            new_regions.push((c, regions));
            continue;
        }
        let mut points = lay_out(&children, &size);
        // The use cases of a system boundary stand in one column, as laid out from left to
        // right and top down, so that actors on both sides reach them with straight lines.
        let boundary = nodes[c].element.and_then(|e| model.get(e));
        if kind == DiagramKind::UseCase
            && boundary.is_some_and(|e| matches!(e.kind(), ElementKind::SystemBoundary))
            && children.iter().all(|&i| !nodes[i].container)
        {
            let mut order: Vec<usize> = (0..children.len()).collect();
            order.sort_by(|&a, &b| {
                points[a].x.total_cmp(&points[b].x).then(points[a].y.total_cmp(&points[b].y))
            });
            let mut cases: Vec<usize> = order.iter().map(|&k| children[k]).collect();
            let actors: Vec<usize> =
                (0..nodes.len()).filter(|&i| parent[i].is_none() && actor(i)).collect();
            order_use_cases(&mut cases, &actors, actor, &level.edges.lines, &level.edges.generals);
            let widest = children.iter().map(|&i| size[i].width).fold(0.0, f32::max);
            let mut y = 0.0;
            for case in cases {
                let k = children.iter().position(|&c| c == case).expect("a child");
                let s = size[case];
                points[k] = Point::new((widest - s.width) / 2.0, y);
                y += s.height + USE_CASE_GAP;
            }
        }
        let (mut right, mut bottom) = (0.0f32, 0.0f32);
        for (&child, p) in children.iter().zip(&points) {
            offset[child] = p.offset(PADDING, HEADER);
            right = right.max(p.x + size[child].width);
            bottom = bottom.max(p.y + size[child].height);
        }
        let width = (right + 2.0 * PADDING).max(nodes[c].name_width + 2.0 * PADDING);
        size[c] = nodes[c].with_margin(Size::new(width, bottom + HEADER + PADDING));
    }
    (size, offset, new_regions)
}

/// Makes room for a scope arranged from `before` to `after`: containers around it grow to hold
/// it, and the other nodes give way to it and then to each other, each no further than it must
/// ([`tidy::separate`]), so that nothing is pushed onto its neighbor. What moves goes to
/// `moved`.
fn make_room_for_scope(
    nodes: &[Node],
    parent: &[Option<usize>],
    chain: &[Vec<usize>],
    in_scope: &HashSet<usize>,
    before: Rect,
    after: Rect,
    moved: &mut Vec<(usize, Rect)>,
) {
    let outside: Vec<usize> = (0..nodes.len())
        .filter(|i| !in_scope.contains(i) && parent[*i].is_none_or(|p| !in_scope.contains(&p)))
        .collect();
    let kept = |rect: Rect, fixed: bool| TidyBox { rect, fixed, whole_steps: true };
    // What stays: the arranged scope with room around it, or what is drawn around it.
    let mut boxes: Vec<TidyBox> = Vec::new();
    let mut free: Vec<usize> = Vec::new();
    for i in outside {
        let r = nodes[i].bounds;
        // Only a container is drawn around the scope; a class the scope was dragged
        // into gives way like the rest.
        if nodes[i].container && r.contains_rect(&before) {
            let wanted = r.union(&after.inflate(PADDING));
            if wanted != r {
                moved.push((i, wanted));
            }
            if parent[i].is_none() {
                boxes.push(kept(wanted, true));
            }
        } else if parent[i].is_none() {
            free.push(i);
        }
    }
    if boxes.is_empty() {
        boxes.push(kept(after.inflate(PADDING), true));
    }
    let fixed = boxes.len();
    boxes.extend(free.iter().map(|&i| kept(nodes[i].bounds, false)));
    let places = tidy::separate(&boxes);
    for (&i, place) in free.iter().zip(&places[fixed..]) {
        let r = nodes[i].bounds;
        let (dx, dy) = (place.x - r.x, place.y - r.y);
        if dx != 0.0 || dy != 0.0 {
            // What it holds moves along.
            for j in (0..nodes.len()).filter(|&j| chain[j].contains(&i)) {
                moved.push((j, nodes[j].bounds.translate(dx, dy)));
            }
        }
    }
}

/// Turns what each container in `bounds` holds toward what it is connected to outside: its
/// children's places are mirrored left to right or top to bottom (not across the layers where
/// a general stands above a specific among them), whichever brings the inner ends of the lines
/// that leave the container nearest to their outer ends. Each child keeps its own layout; outer
/// containers go first. `chain` has each node and the containers around it, inside out.
fn face_outside(
    parent: &[Option<usize>],
    chain: &[Vec<usize>],
    edges: &[(usize, usize, bool, bool)],
    direction: Direction,
    bounds: &mut HashMap<usize, Rect>,
) {
    let n = parent.len();
    let children_of = |c: usize, bounds: &HashMap<usize, Rect>| -> Vec<usize> {
        (0..n).filter(|&i| parent[i] == Some(c) && bounds.contains_key(&i)).collect()
    };
    let mut containers: Vec<usize> =
        (0..n).filter(|&c| bounds.contains_key(&c) && children_of(c, bounds).len() >= 2).collect();
    containers.sort_by_key(|&c| (chain[c].len(), c));
    for c in containers {
        let children = children_of(c, bounds);
        let child_of = |i: usize| chain[i].iter().copied().find(|a| children.contains(a));
        let inside = |i: usize| chain[i].contains(&c);
        // Lines that leave the container: (end inside, its child, end outside).
        let mut outward: Vec<(usize, usize, usize)> = Vec::new();
        let mut ranked = false;
        for &(s, t, _, hierarchy) in edges {
            if !bounds.contains_key(&s) || !bounds.contains_key(&t) {
                continue;
            }
            match (child_of(s), child_of(t)) {
                (Some(a), None) if !inside(t) => outward.push((s, a, t)),
                (None, Some(b)) if !inside(s) => outward.push((t, b, s)),
                (Some(a), Some(b)) if a != b && hierarchy => ranked = true,
                _ => {}
            }
        }
        if outward.is_empty() {
            continue;
        }
        let Some(content) = children.iter().map(|i| bounds[i]).reduce(|a, b| a.union(&b)) else {
            continue;
        };
        let (flip_x, flip_y) = match direction {
            Direction::Down => (true, !ranked),
            Direction::Right => (!ranked, true),
        };
        // How far a child moves when mirrored.
        let shift = |r: Rect, fx: bool, fy: bool| {
            let dx = if fx { content.x + content.right() - r.right() - r.x } else { 0.0 };
            let dy = if fy { content.y + content.bottom() - r.bottom() - r.y } else { 0.0 };
            (dx, dy)
        };
        let cost = |fx: bool, fy: bool| -> f32 {
            outward
                .iter()
                .map(|&(i, k, o)| {
                    let (dx, dy) = shift(bounds[&k], fx, fy);
                    let (p, q) = (bounds[&i].center(), bounds[&o].center());
                    ((p.x + dx - q.x).powi(2) + (p.y + dy - q.y).powi(2)).sqrt()
                })
                .sum()
        };
        let mut best = (false, false);
        let mut least = cost(false, false);
        for (fx, fy) in [(true, false), (false, true), (true, true)] {
            if (fx && !flip_x) || (fy && !flip_y) {
                continue;
            }
            let mirrored = cost(fx, fy);
            // Only for a clear gain: a mirrored picture is no better than the one laid out.
            if mirrored < least - 20.0 {
                (least, best) = (mirrored, (fx, fy));
            }
        }
        if best == (false, false) {
            continue;
        }
        for &k in &children {
            let (dx, dy) = shift(bounds[&k], best.0, best.1);
            for (&j, r) in bounds.iter_mut() {
                if chain[j].contains(&k) {
                    *r = r.translate(dx, dy);
                }
            }
        }
    }
}

/// Lays out an activity diagram in lanes: the flows (`edges`, as [`arrange_grown`] gathers them)
/// give the rows, partitions stay columns side by side and each node stays in its own. The new
/// bounds by index into `nodes`.
fn lay_out_lanes(
    nodes: &[Node],
    parent: &[Option<usize>],
    edges: &[(usize, usize, bool, bool)],
) -> Result<Vec<(usize, Rect)>> {
    let partitions: Vec<usize> = (0..nodes.len()).filter(|&i| nodes[i].partition).collect();
    let leaves: Vec<usize> = {
        let mut leaves: Vec<usize> = partitions
            .iter()
            .copied()
            .filter(|&q| !partitions.iter().any(|&r| parent[r] == Some(q)))
            .collect();
        leaves.sort_by(|&a, &b| nodes[a].bounds.x.total_cmp(&nodes[b].bounds.x));
        leaves
    };
    let side_by_side = leaves.windows(2).all(|w| {
        let (a, b) = (nodes[w[0]].bounds, nodes[w[1]].bounds);
        a.right().min(b.right()) - b.x <= a.width.min(b.width) / 2.0
    });
    if !side_by_side {
        return Err(ModelError::Refused(umlcraft_model::Refusal::PartitionsStacked));
    }
    let movable: Vec<usize> = (0..nodes.len()).filter(|&i| !nodes[i].partition).collect();
    let local: HashMap<usize, usize> = movable.iter().enumerate().map(|(l, &g)| (g, l)).collect();
    let flows: Vec<Edge> = edges
        .iter()
        .filter_map(|&(s, t, above, hierarchy)| {
            let (a, b) = (*local.get(&s)?, *local.get(&t)?);
            let (upper, lower) = if above { (a, b) } else { (b, a) };
            Some(Edge { upper, lower, hierarchy })
        })
        .collect();
    // Fork and join bars get as wide as what they join after the others are placed; they
    // may reach across partitions.
    let sizes: Vec<Size> =
        movable
            .iter()
            .map(|&i| {
                if nodes[i].bar {
                    Size::new(BAR_REACH, nodes[i].size.height)
                } else {
                    nodes[i].size
                }
            })
            .collect();
    let points = layered(&sizes, &flows, Direction::Down);
    // Rows from the layers (nodes of a layer share their top), columns from the partitions.
    let mut tops: Vec<f32> = points.iter().map(|p| p.y).collect();
    tops.sort_by(f32::total_cmp);
    tops.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    let row_of = |l: usize| tops.iter().position(|t| (t - points[l].y).abs() < 0.5).unwrap_or(0);
    let lane_of = |i: usize| parent[i].and_then(|p| leaves.iter().position(|&q| q == p));
    // Column 0 holds what lies in no partition, the partitions follow.
    let columns = leaves.len() + 1;
    let mut cells: Vec<Vec<Vec<usize>>> = vec![vec![Vec::new(); tops.len()]; columns];
    let mut row_depth = vec![0.0f32; tops.len()];
    let mut bars: Vec<usize> = Vec::new();
    for (l, &i) in movable.iter().enumerate() {
        row_depth[row_of(l)] = row_depth[row_of(l)].max(sizes[l].height);
        if nodes[i].bar {
            bars.push(l);
            continue;
        }
        let column = lane_of(i).map_or(0, |k| k + 1);
        cells[column][row_of(l)].push(l);
    }
    for column in &mut cells {
        for cell in column.iter_mut() {
            cell.sort_by(|&a, &b| points[a].x.total_cmp(&points[b].x));
        }
    }
    let needed = |cell: &[usize]| {
        cell.iter().map(|&l| sizes[l].width).sum::<f32>()
            + NODE_GAP * cell.len().saturating_sub(1) as f32
    };
    let widths: Vec<f32> = (0..columns)
        .map(|c| {
            let content = cells[c].iter().map(|cell| needed(cell)).fold(0.0, f32::max);
            if c == 0 {
                content
            } else {
                let name = nodes[leaves[c - 1]].name_width;
                (content.max(name) + 2.0 * PADDING).max(MIN_LANE)
            }
        })
        .collect();
    let depth_of =
        |q: usize| ancestors(parent, q)[1..].iter().filter(|&&a| nodes[a].partition).count();
    let deepest = leaves.iter().map(|&q| depth_of(q)).max().unwrap_or(0);
    let origin = (0..nodes.len())
        .map(|i| nodes[i].bounds)
        .reduce(|a, b| a.union(&b))
        .expect("a diagram with flows has nodes")
        .origin();
    let mut row_top = Vec::with_capacity(tops.len());
    let mut y = origin.y + (deepest + 1) as f32 * scene::PARTITION_HEADER + PADDING;
    for depth in &row_depth {
        row_top.push(y);
        y += depth + LAYER_GAP;
    }
    let bottom = y - LAYER_GAP + PADDING;
    let mut x = origin.x;
    let mut placed: Vec<(usize, Rect)> = Vec::new();
    for c in 0..columns {
        if c == 0 && widths[0] == 0.0 {
            continue;
        }
        for (row, cell) in cells[c].iter().enumerate() {
            let mut at = x + (widths[c] - needed(cell)) / 2.0;
            for &l in cell {
                let top = row_top[row] + (row_depth[row] - sizes[l].height) / 2.0;
                let cell = Rect::from_origin_size(Point::new(at, top), sizes[l]);
                placed.push((movable[l], nodes[movable[l]].inner(cell)));
                at += sizes[l].width + NODE_GAP;
            }
        }
        if c > 0 {
            let q = leaves[c - 1];
            let top = origin.y + depth_of(q) as f32 * scene::PARTITION_HEADER;
            placed.push((q, Rect::new(x, top, widths[c], bottom - top)));
        }
        x += widths[c] + if c == 0 { NODE_GAP } else { 0.0 };
    }
    // The bars from the leftmost to the rightmost of what they join, and a little beyond.
    for l in bars {
        // A fork spans where it leads, a join what leads to it: the side with more flows.
        let after: Vec<usize> = flows.iter().filter(|e| e.upper == l).map(|e| e.lower).collect();
        let before: Vec<usize> = flows.iter().filter(|e| e.lower == l).map(|e| e.upper).collect();
        let joined = if after.len() >= before.len() { after } else { before };
        let centers: Vec<f32> = joined
            .into_iter()
            .filter_map(|o| placed.iter().find(|(i, _)| *i == movable[o]))
            .map(|(_, r)| r.center().x)
            .collect();
        let (lo, hi) = centers
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &c| (lo.min(c), hi.max(c)));
        let (left, width) = if lo.is_finite() {
            (lo - BAR_REACH / 2.0, hi - lo + BAR_REACH)
        } else {
            (points[l].x + origin.x, BAR_REACH)
        };
        let row = row_of(l);
        let top = row_top[row] + (row_depth[row] - sizes[l].height) / 2.0;
        placed.push((movable[l], Rect::new(left, top, width, sizes[l].height)));
    }
    // Partitions that hold others span them.
    let mut outer: Vec<usize> =
        partitions.iter().copied().filter(|q| !leaves.contains(q)).collect();
    outer.sort_by_key(|&q| std::cmp::Reverse(depth_of(q)));
    for q in outer {
        let inner = placed
            .iter()
            .filter(|(i, _)| nodes[*i].partition && parent[*i] == Some(q))
            .map(|(_, r)| *r)
            .reduce(|a, b| a.union(&b));
        if let Some(inner) = inner {
            let top = origin.y + depth_of(q) as f32 * scene::PARTITION_HEADER;
            placed.push((q, Rect::new(inner.x, top, inner.width, bottom - top)));
        }
    }
    Ok(placed)
}

/// Lays out what orthogonal state `c` holds (`children`), region by region: each on its own,
/// the regions one below the other or side by side, the first one holding the name. Sets the
/// children's `offset` in the state and returns its size and regions; None for other nodes.
fn lay_out_regions(
    model: &Model,
    nodes: &[Node],
    c: usize,
    children: &[usize],
    size: &[Size],
    offset: &mut [Point],
    lay_out: impl Fn(&[usize], &[Size]) -> Vec<Point>,
) -> Option<(Size, Regions)> {
    let (Some(regions), Some(state)) = (&nodes[c].regions, nodes[c].element) else {
        return None;
    };
    let owners = crate::state_edit::regions_of(model, state);
    let count = owners.len().max(regions.separators.len() + 1);
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); count];
    for &child in children {
        let owner = nodes[child].element.and_then(|e| model.get(e)).and_then(|e| e.owner());
        let k = owners.iter().position(|&r| Some(r) == owner).unwrap_or(0);
        groups[k].push(child);
    }
    let (mut along, mut deepest, mut separators) = (0.0f32, 0.0f32, Vec::new());
    for (k, group) in groups.iter().enumerate() {
        let points = lay_out(group, size);
        let (mut w, mut h) = (0.0f32, 0.0f32);
        for (&child, p) in group.iter().zip(&points) {
            w = w.max(p.x + size[child].width);
            h = h.max(p.y + size[child].height);
        }
        let (w, h) = (w.max(EMPTY_REGION), h.max(EMPTY_REGION));
        let at = if regions.vertical {
            if k > 0 {
                separators.push(along);
            }
            let at = Point::new(along + PADDING, HEADER);
            (along, deepest) = (along + w + 2.0 * PADDING, deepest.max(h));
            at
        } else {
            let top = if k == 0 { HEADER } else { along + PADDING };
            if k > 0 {
                separators.push(along);
            }
            (along, deepest) = (top + h + PADDING, deepest.max(w));
            Point::new(PADDING, top)
        };
        for (&child, p) in group.iter().zip(&points) {
            offset[child] = p.offset(at.x, at.y);
        }
    }
    let name = nodes[c].name_width + 2.0 * PADDING;
    let size = nodes[c].with_margin(if regions.vertical {
        Size::new(along.max(name), HEADER + deepest + PADDING)
    } else {
        Size::new((deepest + 2.0 * PADDING).max(name), along)
    });
    Some((size, Regions { vertical: regions.vertical, separators }))
}

/// Fits the frame of `diagram` around the arranged `nodes` and the texts outside them, which
/// Astah's frame also holds; `widen_only` (arranging a selection) only widens it. Returns the
/// frame if it changed.
fn fit_frame(tx: &mut Tx<'_>, diagram: Id, nodes: &[Node], widen_only: bool) -> Result<Option<Id>> {
    let view = tx.model().view_of(diagram)?;
    let frame = view.presentations().iter().find(|p| p.element == Some(diagram));
    if let Some((frame, old_frame)) = frame.and_then(|f| Some((f.id, f.bounds()?))) {
        // With the texts outside the nodes, which Astah's frame also holds.
        let content = nodes
            .iter()
            .filter_map(|n| {
                let r = view.get(n.id).and_then(|p| p.bounds())?;
                let [left, top, right, bottom] = n.margin;
                Some(Rect::new(
                    r.x - left,
                    r.y - top,
                    r.width + left + right,
                    r.height + top + bottom,
                ))
            })
            .reduce(|a, b| a.union(&b));
        if let Some(content) = content {
            // Activity parameters reach into the frame by half their size; the frame keeps
            // them clear of the content on their side.
            let mut reach = [0.0f32; 4];
            for p in view.presentations() {
                let parameter = p.element.and_then(|e| tx.model().get(e)).is_some_and(|e| {
                    matches!(e.kind(), ElementKind::ActivityNode(n)
                        if n.node == ActivityNodeKind::ActivityParameter)
                });
                let Some(r) = p.bounds().filter(|_| parameter) else { continue };
                let side = crate::composite::border_place(old_frame, r.center()).0;
                let half = if side.is_multiple_of(2) { r.height } else { r.width } / 2.0;
                reach[side as usize] = reach[side as usize].max(half + PARAMETER_GAP);
            }
            let around = crate::activity::frame_around(content);
            let around = Rect::from_corners(
                Point::new(around.x.min(content.x - reach[3]), around.y.min(content.y - reach[0])),
                Point::new(
                    around.right().max(content.right() + reach[1]),
                    around.bottom().max(content.bottom() + reach[2]),
                ),
            );
            let wanted = if widen_only { old_frame.union(&around) } else { around };
            if wanted != old_frame {
                tx.set_bounds(diagram, frame, wanted)?;
                return Ok(Some(frame));
            }
        }
    }

    Ok(None)
}

/// After arranging: loops follow their node, and the lines at the nodes that moved (`changed`,
/// or all without a `scope`) are routed; with `straight`, the lines of actors beside the system
/// boundary run straight.
fn reroute(
    tx: &mut Tx<'_>,
    diagram: Id,
    scope: Option<&[Id]>,
    changed: &[Id],
    straight: bool,
    bars: &[Id],
    direction: Direction,
) -> Result<()> {
    let view = tx.model().view_of(diagram)?;
    let mut loops = Vec::new();
    let mut lines = Vec::new();
    // The loops of a node go to its corners in turn, first to those whose sides the lines to
    // other nodes leave free.
    let mut slots: HashMap<Id, usize> = HashMap::new();
    for p in view.presentations() {
        let Shape::Edge { source, target, .. } = &p.shape else { continue };
        let touched = changed.contains(source) || changed.contains(target) || scope.is_none();
        if !touched {
            continue;
        }
        if source == target {
            if let Some(r) = view.get(*source).and_then(|n| n.bounds()) {
                let count = slots.entry(*source).or_default();
                let corners = scene::free_corners(view, *source, r);
                let slot = *count / 4 * 4 + corners[*count % 4];
                let at = (scene::self_loop_at(r, slot), scene::self_loop_anchors_at(r, slot));
                *count += 1;
                loops.push((p.id, at.0, at.1));
            }
        } else {
            lines.push(p.id);
        }
    }
    let rerouted: Vec<Id> = loops.iter().map(|l| l.0).chain(lines.iter().copied()).collect();
    release_labels(tx, diagram, &rerouted)?;
    for (edge, waypoints, (from, to)) in loops {
        tx.set_route(diagram, edge, waypoints, (Some(from), Some(to)))?;
    }
    // Lines of actors beside the system boundary run straight, as textbooks draw them.
    if straight {
        let model = tx.model();
        let view = model.view_of(diagram)?;
        let actor = |id: &Id| {
            let element = view.get(*id).and_then(|p| p.element).and_then(|e| model.get(e));
            element.is_some_and(|e| matches!(e.kind(), ElementKind::Actor(_)))
        };
        let direct: Vec<Id> = lines
            .iter()
            .copied()
            .filter(|&id| {
                view.get(id).is_some_and(|p| match &p.shape {
                    Shape::Edge { source, target, .. } => {
                        p.style.shared.is_separate() && (actor(source) || actor(target))
                    }
                    _ => false,
                })
            })
            .collect();
        lines.retain(|id| !direct.contains(id));
        for edge in direct {
            tx.set_route(diagram, edge, Vec::new(), (None, None))?;
            tx.update_presentation(diagram, edge, |p| {
                p.style.line_shape = LineShape::Line;
                p.style.auto_route = false;
            })?;
        }
    }
    crate::autoroute::route_lines(tx, diagram, &lines)?;
    straighten_at_bars(tx, diagram, bars, &lines)?;
    share_and_reroute(tx, diagram, &lines, direction)
}

/// Routes `lines` of `diagram` again, generalizations to one general sharing a tree where
/// [`arrange`] would give them one, as after arranging.
pub(crate) fn reroute_lines(
    tx: &mut Tx<'_>,
    diagram: Id,
    lines: &[Id],
    direction: Direction,
) -> Result<()> {
    crate::autoroute::route_lines(tx, diagram, lines)?;
    share_and_reroute(tx, diagram, lines, direction)
}

/// Gives generalizations and realizations among `lines` shared trees, then routes the other
/// lines at the nodes of those trees again.
fn share_and_reroute(
    tx: &mut Tx<'_>,
    diagram: Id,
    lines: &[Id],
    direction: Direction,
) -> Result<()> {
    share_generalization_trees(tx, diagram, lines, direction)?;
    // The other lines at the nodes of a shared tree are routed again, now that the tree runs
    // over its common line: the way a generalization took on its own is free again.
    let view = tx.model().view_of(diagram)?;
    let in_trees: HashSet<Id> = view
        .presentations()
        .iter()
        .filter(|p| !p.style.shared.is_separate())
        .filter_map(|p| match &p.shape {
            Shape::Edge { source, target, .. } => Some([*source, *target]),
            _ => None,
        })
        .flatten()
        .collect();
    let again: Vec<Id> = lines
        .iter()
        .copied()
        .filter(|&id| {
            view.get(id).is_some_and(|p| match &p.shape {
                Shape::Edge { source, target, .. } => {
                    p.style.shared.is_separate()
                        && p.style.auto_route
                        && (in_trees.contains(source) || in_trees.contains(target))
                }
                _ => false,
            })
        })
        .collect();
    if !in_trees.is_empty() && !again.is_empty() {
        crate::autoroute::route_lines(tx, diagram, &again)?;
    }
    Ok(())
}

/// Grows the frame of `diagram`, if it has one, around everything else it shows.
pub(crate) fn fit_frame_around(tx: &mut Tx<'_>, diagram: Id) -> Result<()> {
    let view = tx.model().view_of(diagram)?;
    let Some((frame, old)) = view
        .presentations()
        .iter()
        .find(|p| p.element == Some(diagram))
        .and_then(|f| Some((f.id, f.bounds()?)))
    else {
        return Ok(());
    };
    let content = view
        .presentations()
        .iter()
        .filter(|p| p.id != frame)
        .filter_map(|p| match p.shape {
            Shape::Node { bounds, .. } => Some(bounds),
            _ => None,
        })
        .reduce(|a, b| a.union(&b));
    if let Some(content) = content {
        let wanted = old.union(&crate::activity::frame_around(content));
        if wanted != old {
            tx.set_bounds(diagram, frame, wanted)?;
        }
    }
    Ok(())
}

/// Room between use cases one below the other in a system boundary.
const USE_CASE_GAP: f32 = 40.0;
/// Room between an actor and the specialized one below it, for the generalization's arrow.
const SPECIFIC_GAP: f32 = 40.0;
/// Room below an actor for its name.
const ACTOR_NAME_ROOM: f32 = 20.0;

/// Makes the container relation `parent` acyclic. A substate drawn around its parent state (a
/// state shrunk over a substate keeps it) makes the drawn containment point back up the model's
/// one; in each cycle the first link taken from the drawing rather than the model (`from_model`)
/// is dropped, or the link that closes the cycle if all come from the model.
pub(crate) fn break_cycles(parent: &mut [Option<usize>], from_model: &[bool]) {
    for start in 0..parent.len() {
        let mut chain = vec![start];
        let mut i = start;
        while let Some(p) = parent[i] {
            if let Some(at) = chain.iter().position(|&c| c == p) {
                let cut = chain[at..].iter().copied().find(|&c| !from_model[c]).unwrap_or(i);
                parent[cut] = None;
                break;
            }
            chain.push(p);
            i = p;
        }
    }
}

/// The `actors` in groups related by generalization (`generals`: (specific, general)), each
/// general one followed by those that specialize it; the groups with the most lines to use
/// cases (`edges` to nodes that are not `actor`s) first.
fn actor_groups(
    actors: &[usize],
    actor: &dyn Fn(usize) -> bool,
    edges: &[(usize, usize, bool, bool)],
    generals: &[(usize, usize)],
) -> Vec<Vec<usize>> {
    let general_of: HashMap<usize, usize> = generals
        .iter()
        .rev()
        .filter(|(s, g)| actors.contains(s) && actors.contains(g))
        .map(|&(s, g)| (s, g))
        .collect();
    let mut grouped: HashSet<usize> = HashSet::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let roots = actors.iter().copied().filter(|a| !general_of.contains_key(a));
    // Actors in a cycle of generalizations come last, each alone.
    for root in roots.chain(actors.iter().copied()) {
        if !grouped.insert(root) {
            continue;
        }
        let mut group = vec![root];
        let mut pending = vec![root];
        while let Some(g) = pending.pop() {
            let at = group.iter().position(|&m| m == g).map_or(group.len(), |p| p + 1);
            let specifics: Vec<usize> = actors
                .iter()
                .copied()
                .filter(|s| general_of.get(s) == Some(&g) && grouped.insert(*s))
                .collect();
            for (k, &s) in specifics.iter().enumerate() {
                group.insert(at + k, s);
            }
            pending.extend(specifics.iter().rev());
        }
        groups.push(group);
    }
    let cases = |m: usize| {
        edges.iter().filter(|&&(s, t, _, _)| (s == m && !actor(t)) || (t == m && !actor(s))).count()
    };
    groups.sort_by_key(|g| std::cmp::Reverse(g.iter().map(|&m| cases(m)).sum::<usize>()));
    groups
}

/// Orders the use cases `cases` of a system boundary for a column: those of the first actor
/// (in [`actor_groups`] order) first, then those of the next one; a use case no actor takes
/// part in right after one it is related to.
fn order_use_cases(
    cases: &mut [usize],
    actors: &[usize],
    actor: &dyn Fn(usize) -> bool,
    edges: &[(usize, usize, bool, bool)],
    generals: &[(usize, usize)],
) {
    let rank: HashMap<usize, usize> = actor_groups(actors, actor, edges, generals)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(r, a)| (a, r))
        .collect();
    let between = |a: usize, b: usize| {
        edges.iter().any(|&(s, t, _, _)| (s == a && t == b) || (s == b && t == a))
    };
    let mut key: HashMap<usize, f32> = cases
        .iter()
        .filter_map(|&c| {
            let r = rank.iter().filter(|&(&a, _)| between(a, c)).map(|(_, &r)| r).min()?;
            Some((c, r as f32))
        })
        .collect();
    // Those without an actor follow a related one, as far as the relations reach.
    let mut anchor: HashMap<usize, usize> = HashMap::new();
    for _ in 0..cases.len() {
        let next: Vec<(usize, f32, usize)> = cases
            .iter()
            .filter(|c| !key.contains_key(c))
            .filter_map(|&c| {
                let (k, o) = cases
                    .iter()
                    .filter(|&&o| between(o, c))
                    .filter_map(|&o| Some((*key.get(&o)?, o)))
                    .min_by(|a, b| a.0.total_cmp(&b.0))?;
                Some((c, k + 0.5, o))
            })
            .collect();
        if next.is_empty() {
            break;
        }
        for (c, k, o) in next {
            key.insert(c, k);
            anchor.insert(c, o);
        }
    }
    let key = |c: &usize| key.get(c).copied().unwrap_or(f32::INFINITY);
    // Each of them right below the one it follows (and below what follows that one already),
    // so that the «include» or «extend» between them is short and crosses no other use case.
    let follows = |mut c: usize, a: usize| {
        while let Some(&o) = anchor.get(&c) {
            if o == a {
                return true;
            }
            c = o;
        }
        false
    };
    let mut column: Vec<usize> =
        cases.iter().copied().filter(|c| !anchor.contains_key(c)).collect();
    column.sort_by(|a, b| key(a).total_cmp(&key(b)));
    let mut followers: Vec<usize> =
        cases.iter().copied().filter(|c| anchor.contains_key(c)).collect();
    followers.sort_by(|a, b| key(a).total_cmp(&key(b)));
    for f in followers {
        let a = anchor[&f];
        let mut at = column.iter().position(|&c| c == a).map_or(column.len(), |p| p + 1);
        while at < column.len() && follows(column[at], a) {
            at += 1;
        }
        column.insert(at, f);
    }
    cases.copy_from_slice(&column);
}

/// On use case diagrams with a system boundary: puts the actors among the `top` nodes into a
/// column left and one right of the rest, each level with the use cases it takes part in and
/// specialized actors below their general one, so that the lines to the use cases can run
/// straight. A group of actors related by generalization stays on one side; the groups with
/// the most use cases are placed first, each on the side its use cases lean to or else the side
/// with fewer actors, secondary actors (those the system calls on) to the right. `reach` gives
/// how far a node of a width reaches left and right of its middle with its name, `generals`
/// the (specific, general) pairs. The result keeps the top left of what it covered. Returns
/// whether it placed the actors: not without a boundary or actors.
fn actors_beside_boundary(
    top: &[usize],
    actor: &dyn Fn(usize) -> bool,
    container: &dyn Fn(usize) -> bool,
    reach: &dyn Fn(usize, f32) -> (f32, f32),
    edges: &[(usize, usize, bool, bool)],
    generals: &[(usize, usize)],
    bounds: &mut HashMap<usize, Rect>,
) -> bool {
    let actors: Vec<usize> = top.iter().copied().filter(|&i| actor(i)).collect();
    if actors.is_empty() || !top.iter().any(|&i| !actor(i) && container(i)) {
        return false;
    }
    let union = |rects: &mut dyn Iterator<Item = Rect>| rects.reduce(|a, b| a.union(&b));
    let Some(system) = union(&mut top.iter().filter(|&&i| !actor(i)).map(|i| bounds[i])) else {
        return false;
    };
    let Some(before) = union(&mut top.iter().map(|i| bounds[i])) else { return false };

    // What each actor takes part in: the middles of its use cases and whether it is a primary
    // actor there.
    let cases: HashMap<usize, Vec<(Point, bool)>> = actors
        .iter()
        .map(|&a| {
            let cases = edges
                .iter()
                .filter_map(|&(s, t, above, _)| {
                    let (other, primary) = match (s == a, t == a) {
                        (true, false) => (t, above),
                        (false, true) => (s, !above),
                        _ => return None,
                    };
                    (!actor(other)).then_some(())?;
                    Some((bounds.get(&other)?.center(), primary))
                })
                .collect();
            (a, cases)
        })
        .collect();

    // The side of each group.
    let groups = actor_groups(&actors, actor, edges, generals);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for group in groups {
        let all: Vec<(Point, bool)> = group.iter().flat_map(|m| cases[m].clone()).collect();
        let lean = if all.is_empty() {
            0.0
        } else {
            all.iter().map(|(p, _)| p.x).sum::<f32>() / all.len() as f32 - system.center().x
        };
        let secondary = !all.is_empty() && all.iter().all(|&(_, primary)| !primary);
        let members = |side: &Vec<Vec<usize>>| side.iter().map(Vec::len).sum::<usize>();
        let to_right = if lean.abs() > system.width / 6.0 {
            lean > 0.0
        } else if members(&left) != members(&right) {
            members(&right) < members(&left)
        } else {
            secondary
        };
        if to_right { right.push(group) } else { left.push(group) }
    }

    // Each side's column: the groups level with their use cases, one below the other. In a
    // group each level of specialization is a row below the one it specializes, those with
    // use cases nearest the boundary, a general actor alone in its row over the middle of its
    // specialized ones.
    let wanted = |m: usize| {
        let ys: Vec<f32> = cases[&m].iter().map(|(p, _)| p.y).collect();
        (!ys.is_empty()).then(|| ys.iter().sum::<f32>() / ys.len() as f32 - bounds[&m].height / 2.0)
    };
    let general_of: HashMap<usize, usize> = generals
        .iter()
        .rev()
        .filter(|(s, g)| actors.contains(s) && actors.contains(g))
        .map(|&(s, g)| (s, g))
        .collect();
    let depth = |m: usize| {
        let (mut depth, mut at) = (0, m);
        while let Some(&g) = general_of.get(&at)
            && depth < actors.len()
        {
            (depth, at) = (depth + 1, g);
        }
        depth
    };
    let row_height =
        |row: &[usize]| row.iter().map(|m| bounds[m].height).fold(0.0, f32::max) + ACTOR_NAME_ROOM;
    let row_wanted = |row: &[usize]| {
        let ys: Vec<f32> = row.iter().filter_map(|&m| wanted(m)).collect();
        (!ys.is_empty()).then(|| ys.iter().sum::<f32>() / ys.len() as f32)
    };
    let mut placed: Vec<(usize, Rect)> = Vec::new();
    for (side, groups) in [(0, &left), (1, &right)] {
        let outward = if side == 0 { -1.0 } else { 1.0 };
        let edge = if side == 0 { system.x - LAYER_GAP } else { system.right() + LAYER_GAP };
        // Each group as (actor, middle, top).
        let mut stacks: Vec<Vec<(usize, f32, f32)>> = groups
            .iter()
            .map(|group| {
                let mut rows: Vec<Vec<usize>> = Vec::new();
                for &m in group {
                    let d = depth(m);
                    if rows.len() <= d {
                        rows.resize(d + 1, Vec::new());
                    }
                    rows[d].push(m);
                }
                rows.retain(|row| !row.is_empty());
                for row in &mut rows {
                    row.sort_by_key(|m| cases[m].is_empty());
                }
                // Where the first row goes so that the others can reach their place.
                let mut offset = 0.0;
                let mut first = None::<f32>;
                for row in &rows {
                    if let Some(y) = row_wanted(row) {
                        first = Some(first.map_or(y - offset, |f| f.min(y - offset)));
                    }
                    offset += row_height(row) + SPECIFIC_GAP;
                }
                let mut y = first.unwrap_or(bounds[&group[0]].y);
                let mut stack = Vec::new();
                let mut alone = HashSet::new();
                for (k, row) in rows.iter().enumerate() {
                    if k > 0 {
                        y = y.max(row_wanted(row).unwrap_or(y));
                    }
                    if row.len() == 1 {
                        alone.insert(row[0]);
                    }
                    // From the boundary outwards.
                    let mut at = edge;
                    for &m in row {
                        let (l, r) = reach(m, bounds[&m].width);
                        let (inner, outer) = if side == 0 { (r, l) } else { (l, r) };
                        let middle = at + outward * inner;
                        at = middle + outward * (outer + ACTOR_GAP);
                        stack.push((m, middle, y));
                    }
                    y += row_height(row) + SPECIFIC_GAP;
                }
                // Bottom up, so that a general actor follows its specialized ones.
                let mut middles: HashMap<usize, f32> =
                    stack.iter().map(|&(m, x, _)| (m, x)).collect();
                for k in (0..stack.len()).rev() {
                    let m = stack[k].0;
                    let below: Vec<f32> = stack
                        .iter()
                        .filter(|(s, _, _)| general_of.get(s) == Some(&m))
                        .map(|(s, _, _)| middles[s])
                        .collect();
                    if alone.contains(&m) && !below.is_empty() {
                        let middle = below.iter().sum::<f32>() / below.len() as f32;
                        middles.insert(m, middle);
                        stack[k].1 = middle;
                    }
                }
                stack
            })
            .collect();
        stacks.sort_by(|a, b| a[0].2.total_cmp(&b[0].2));
        let mut floor = f32::NEG_INFINITY;
        for stack in &mut stacks {
            let shift = (floor - stack[0].2).max(0.0);
            for (m, middle, y) in stack.iter_mut() {
                *y += shift;
                let r = bounds[m];
                floor = floor.max(*y + r.height + ACTOR_NAME_ROOM + ACTOR_GAP);
                placed.push((*m, Rect::new(*middle - r.width / 2.0, *y, r.width, r.height)));
            }
        }
    }
    for (m, r) in placed {
        bounds.insert(m, r);
    }

    // Back to where the laid out nodes began.
    let left_edge = top
        .iter()
        .map(|&i| {
            if actor(i) {
                bounds[&i].center().x - reach(i, bounds[&i].width).0
            } else {
                bounds[&i].x
            }
        })
        .fold(f32::INFINITY, f32::min);
    let top_edge = top.iter().map(|i| bounds[i].y).fold(f32::INFINITY, f32::min);
    let (dx, dy) = (before.x - left_edge, before.y - top_edge);
    for r in bounds.values_mut() {
        *r = r.translate(dx, dy);
    }
    true
}

/// The pins on `diagram` on the border of their action: each pin's presentation and bounds,
/// and its action's presentation and bounds.
fn borne_pins<'a>(
    model: &'a Model,
    view: &'a View,
    diagram: Id,
) -> impl Iterator<Item = (&'a umlcraft_model::Presentation, Rect, Id, Rect)> {
    crate::composite::borne_nodes(model, diagram).into_iter().filter_map(move |(pin, host)| {
        let (host, p) = (host?, view.get(pin)?);
        let is_pin = p
            .element
            .and_then(|e| model.get(e))
            .is_some_and(|e| matches!(e.kind(), ElementKind::ActivityNode(n) if n.node.is_pin()));
        if !is_pin {
            return None;
        }
        Some((p, p.bounds()?, host, view.get(host)?.bounds()?))
    })
}

/// Takes the pins of the actions that moved (`old` bounds by presentation) along to the same
/// place on their action's border.
fn carry_pins(tx: &mut Tx<'_>, diagram: Id, old: &HashMap<Id, Rect>) -> Result<()> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let reach = scene::PIN_SIZE / 2.0;
    let mut moves: Vec<(Id, Rect)> = Vec::new();
    for (p, r, host, now) in borne_pins(model, view, diagram) {
        let Some(&was) = old.get(&host) else { continue };
        if now == was {
            continue;
        }
        let place = crate::composite::border_place(was.inflate(reach), r.center());
        let at = crate::composite::border_point(now.inflate(reach), place);
        moves.push((p.id, crate::composite::centered(at, r)));
    }
    moves.sort_by_key(|(pin, _)| *pin);
    for (pin, r) in moves {
        tx.set_bounds(diagram, pin, r)?;
    }
    Ok(())
}

/// Moves a pin that is alone on the left or right side of its action to the bottom end of
/// that side, level with the action's bottom, so that its name and properties stand below the
/// action rather than over its border. Only the actions in `hosts` (presentations), or all.
fn pins_to_bottom(tx: &mut Tx<'_>, diagram: Id, hosts: Option<&[Id]>) -> Result<()> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    // The pins on each side of each action: the pin, its bounds and the action's.
    type Placed = (Id, Rect, Rect);
    let mut sides: HashMap<(Id, u8), Vec<Placed>> = HashMap::new();
    for (p, r, host, h) in borne_pins(model, view, diagram) {
        if hosts.is_some_and(|hs| !hs.contains(&host)) || p.style.name_offset.is_some() {
            continue;
        }
        let side = crate::composite::border_place(h.inflate(scene::PIN_SIZE / 2.0), r.center()).0;
        if side == 1 || side == 3 {
            sides.entry((host, side)).or_default().push((p.id, r, h));
        }
    }
    let mut moves: Vec<(Id, Rect)> = sides
        .into_iter()
        .filter(|(_, pins)| pins.len() == 1)
        .map(|((_, side), pins)| {
            let (pin, r, h) = pins[0];
            let x = if side == 1 { h.right() } else { h.x - r.width };
            let y = (h.bottom() - r.height).max(h.y);
            (pin, Rect::new(x, y, r.width, r.height))
        })
        .filter(|(pin, r)| view.get(*pin).and_then(|p| p.bounds()) != Some(*r))
        .collect();
    moves.sort_by_key(|(pin, _)| *pin);
    for (pin, r) in moves {
        tx.set_bounds(diagram, pin, r)?;
    }
    Ok(())
}

/// How far what is drawn for each node of `diagram` reaches beyond its bounds (left, top,
/// right, bottom): its pins with their names, and texts outside it such as an object node's
/// properties or the name below an hourglass. Left and right are made equal, so that the node
/// stays centered in its column and straight lines stay straight. Nodes drawn within their
/// bounds are left out.
fn outside_margins(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> HashMap<Id, [f32; 4]> {
    let scene = scene::build_geometry(model, diagram, measure);
    let borne = crate::composite::borne_nodes(model, diagram);
    let rects: HashMap<Id, Rect> = scene.nodes.iter().map(|n| (n.id, n.rect)).collect();
    let mut extents: HashMap<Id, Rect> = HashMap::new();
    for n in &scene.nodes {
        // A pin counts for its action, with all it shows; a node for the texts outside it.
        let (owner, own) = match borne.get(&n.id) {
            Some(Some(host)) => (*host, Some(n.rect)),
            Some(None) => continue,
            None => (n.id, None),
        };
        let Some(&base) = rects.get(&owner) else { continue };
        let extent = extents.entry(owner).or_insert(base);
        for r in own.into_iter().chain(n.outside()) {
            *extent = extent.union(&r);
        }
    }
    extents
        .into_iter()
        .filter_map(|(id, e)| {
            let r = rects[&id];
            let side = (r.x - e.x).max(e.right() - r.right()).max(0.0);
            let margin = [side, (r.y - e.y).max(0.0), side, (e.bottom() - r.bottom()).max(0.0)];
            margin.iter().any(|&m| m > 0.01).then_some((id, margin))
        })
        .collect()
}

/// Room left and right of the nodes laid out left to right for the roles and multiplicities
/// of the associations ending at them: those of an end stand along the line beside its node,
/// so the space between two layers takes the widest of each end, apart from the other end's.
fn end_label_margins(
    model: &Model,
    view: &View,
    measure: &dyn TextMeasure,
) -> HashMap<Id, [f32; 4]> {
    let mut widest: HashMap<Id, f32> = HashMap::new();
    for p in view.presentations() {
        let Shape::Edge { source, target, .. } = &p.shape else { continue };
        let Some(ElementKind::Association(a)) =
            p.element.and_then(|e| model.get(e)).map(|e| e.kind())
        else {
            continue;
        };
        for (end, node) in a.ends.iter().zip([*source, *target]) {
            let role = crate::member::role_text(end);
            let multiplicity = end.multiplicity.map(|m| m.to_string()).unwrap_or_default();
            let width = [role, multiplicity]
                .iter()
                .filter(|t| !t.is_empty())
                .map(|t| scene::label_width(t, measure))
                .fold(0.0, f32::max);
            let w = widest.entry(node).or_default();
            *w = w.max(width);
        }
    }
    widest
        .into_iter()
        .filter_map(|(node, width)| {
            // A label keeps its gap from its node and as much from the other end's labels.
            let side = (width + 2.0 * scene::END_LABEL_GAP - LAYER_GAP / 2.0).max(0.0);
            (side > 0.01).then_some((node, [side, 0.0, side, 0.0]))
        })
        .collect()
}

/// Room around the states for the labels of their transitions (`trigger [guard] / effect`, the
/// guard on a second line): a label stands beside the middle of its line, between the two
/// layers, so the space between layers takes the widest label of each node's lines, laid out
/// left to right, or the highest, laid out top down, with `LABEL_ROOM` on either side.
fn transition_label_margins(
    model: &Model,
    view: &View,
    diagram: Id,
    direction: Direction,
    measure: &dyn TextMeasure,
) -> HashMap<Id, [f32; 4]> {
    const LABEL_ROOM: f32 = 8.0;
    let scene = scene::build_geometry(model, diagram, measure);
    let mut largest: HashMap<Id, Size> = HashMap::new();
    for edge in &scene.edges {
        let Some(p) = view.get(edge.id) else { continue };
        let Shape::Edge { source, target, .. } = &p.shape else { continue };
        let transition = p.element.and_then(|e| model.get(e)).map(|e| e.kind());
        if !matches!(transition, Some(ElementKind::Transition(_))) || edge.labels.is_empty() {
            continue;
        }
        let width = edge.labels.iter().map(|l| scene::label_width(&l.text, measure));
        let size =
            Size::new(width.fold(0.0, f32::max), edge.labels.len() as f32 * scene::LABEL_HEIGHT);
        for node in [*source, *target] {
            let s = largest.entry(node).or_insert(Size::new(0.0, 0.0));
            *s = Size::new(s.width.max(size.width), s.height.max(size.height));
        }
    }
    largest
        .into_iter()
        .filter_map(|(node, size)| {
            let margin = match direction {
                Direction::Right => {
                    let side = ((size.width + 2.0 * LABEL_ROOM - LAYER_GAP) / 2.0).max(0.0);
                    [side, 0.0, side, 0.0]
                }
                // Beside a line running down, as wide as the label.
                Direction::Down => {
                    let side = ((size.width + 2.0 * LABEL_ROOM - NODE_GAP) / 2.0).max(0.0);
                    let ends = ((size.height + 2.0 * LABEL_ROOM - LAYER_GAP) / 2.0).max(0.0);
                    [side, ends, side, ends]
                }
            };
            margin.iter().any(|&m| m > 0.01).then_some((node, margin))
        })
        .collect()
}

/// Room around the lifelines of a communication diagram for the messages along their links:
/// a link with arrows is long enough for them (one in the middle, more at 0.3 and 0.7 of its
/// length), and the labels beside it have room across it.
fn message_margins(
    model: &Model,
    view: &View,
    diagram: Id,
    direction: Direction,
    measure: &dyn TextMeasure,
) -> HashMap<Id, [f32; 4]> {
    let scene = scene::build_geometry(model, diagram, measure);
    // Arrows and the widest label per link.
    let mut links: HashMap<Id, (usize, f32)> = HashMap::new();
    for p in view.presentations() {
        let Shape::Arrow { link, .. } = p.shape else { continue };
        let width = scene
            .edges
            .iter()
            .find(|e| e.id == p.id)
            .and_then(|e| e.labels.first())
            .map_or(0.0, |l| scene::label_width(&l.text, measure));
        let entry = links.entry(link).or_default();
        entry.0 += 1;
        entry.1 = entry.1.max(width);
    }
    let mut margins: HashMap<Id, [f32; 4]> = HashMap::new();
    for (link, (count, width)) in links {
        let Some((source, target)) = view.get(link).and_then(|p| p.endpoints()) else {
            continue;
        };
        let length = if count > 1 { 250.0 } else { 110.0 };
        let margin = match direction {
            // Labels left and right of a line running down.
            Direction::Down => {
                let along = ((length - LAYER_GAP) / 2.0).max(0.0);
                let beside = ((45.0 + width - 50.0 - NODE_GAP / 2.0) / 2.0).max(0.0);
                [beside, along, beside, along]
            }
            // Labels above and below a line running right, as wide as the line is long.
            Direction::Right => {
                let along = ((length.max(width + 20.0) - LAYER_GAP) / 2.0).max(0.0);
                let beside = ((45.0 + scene::LABEL_HEIGHT - 15.0 - NODE_GAP / 2.0) / 2.0).max(0.0);
                [along, beside, along, beside]
            }
        };
        for node in [source, target] {
            let m = margins.entry(node).or_insert([0.0; 4]);
            for (a, b) in m.iter_mut().zip(margin) {
                *a = a.max(b);
            }
        }
    }
    margins
}

/// Generalization trees share their triangle, as Astah's shared style draws them: where two or
/// more of the lines just routed end at one general element, all its specific elements lie
/// beyond it in the direction of the layout and the shared lines run clear of the other nodes,
/// the generalizations to it get the shared style. Realizations of one supplier (an interface,
/// not drawn as a circle) get it alike, unless its generalizations are or become shared: the
/// two trees would leave the node on one stem.
fn share_generalization_trees(
    tx: &mut Tx<'_>,
    diagram: Id,
    lines: &[Id],
    direction: Direction,
) -> Result<()> {
    use crate::shared::Tree;
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let bounds = |id: Id| view.get(id).and_then(|p| p.bounds());
    let mut groups: HashMap<(Id, Tree), Vec<Id>> = HashMap::new();
    // Lines chosen separate stay so, and so do the others of their tree.
    let mut kept = HashSet::new();
    // The nodes with a shared tree already, by kind.
    let mut trees = HashSet::new();
    for p in view.presentations() {
        if let Some((general, specific)) = crate::shared::ends(model, view, p)
            && let Some(tree) = crate::shared::tree(model, p)
            && general != specific
        {
            groups.entry((general, tree)).or_default().push(specific);
            if p.style.shared_chosen && p.style.shared.is_separate() {
                kept.insert((general, tree));
            }
            if !p.style.shared.is_separate() {
                trees.insert((general, tree));
            }
        }
    }
    groups.retain(|key, _| !kept.contains(key));
    // A circle has no triangle to share.
    groups.retain(|&(general, tree), _| {
        tree == Tree::Generalization || !view.get(general).is_some_and(|p| p.style.iconic)
    });
    // The trees of `lines`.
    let lines: HashSet<Id> = lines.iter().copied().collect();
    let touched_trees: HashSet<(Id, Tree)> = view
        .presentations()
        .iter()
        .filter(|p| lines.contains(&p.id))
        .filter_map(|p| {
            Some((crate::shared::ends(model, view, p)?.0, crate::shared::tree(model, p)?))
        })
        .collect();
    let mut shared = Vec::new();
    for (&(general, tree), specifics) in &groups {
        let touched = touched_trees.contains(&(general, tree));
        let Some(g) = bounds(general) else { continue };
        let beyond = specifics.iter().filter_map(|&s| bounds(s)).all(|s| match direction {
            Direction::Down => s.y >= g.bottom(),
            Direction::Right => s.x >= g.right(),
        });
        if touched
            && specifics.len() >= 2
            && beyond
            && shared_lines_clear(view, general, specifics, direction)
        {
            shared.push((general, tree));
        }
    }
    // One tree per node: generalizations go first, a tree already shared stays alone.
    shared.sort_by_key(|&(_, tree)| tree);
    let mut taken: HashSet<Id> = HashSet::new();
    shared.retain(|&(general, tree)| {
        let other = match tree {
            Tree::Generalization => Tree::Realization,
            Tree::Realization => Tree::Generalization,
        };
        !trees.contains(&(general, other)) && taken.insert(general)
    });
    let style = match direction {
        Direction::Down => SharedStyle::Vertical,
        Direction::Right => SharedStyle::Horizontal,
    };
    for (general, tree) in shared {
        let model = tx.model();
        let view = model.view_of(diagram)?;
        let edge = view
            .presentations()
            .iter()
            .find(|p| {
                crate::shared::tree(model, p) == Some(tree)
                    && crate::shared::ends(model, view, p).is_some_and(|(g, _)| g == general)
            })
            .map(|p| p.id);
        if let Some(edge) = edge {
            crate::shared::arrange_style(tx, diagram, edge, style)?;
        }
    }
    Ok(())
}

/// Whether the shared lines from `general` to `specifics` would run clear of the other nodes:
/// the stem out of the general element, the common line and the line into each specific one,
/// each straight from the middle of its node, where the shared style draws them.
fn shared_lines_clear(view: &View, general: Id, specifics: &[Id], direction: Direction) -> bool {
    let bounds = |id: Id| view.get(id).and_then(|p| p.bounds());
    let Some(g) = bounds(general) else { return false };
    let rects: Vec<(Id, Rect)> = specifics.iter().filter_map(|&s| Some((s, bounds(s)?))).collect();
    let specific_rects: Vec<Rect> = rects.iter().map(|r| r.1).collect();
    let style = match direction {
        Direction::Down => SharedStyle::Vertical,
        Direction::Right => SharedStyle::Horizontal,
    };
    let at = crate::shared::default_line(g, &specific_rects, style);
    // A point at `along` across the layout and `level` in its direction.
    let point = |along: f32, level: f32| match direction {
        Direction::Down => Point::new(along, level),
        Direction::Right => Point::new(level, along),
    };
    let middle = |r: &Rect| match direction {
        Direction::Down => r.center().x,
        Direction::Right => r.center().y,
    };
    let near = |r: &Rect| match direction {
        Direction::Down => r.y,
        Direction::Right => r.x,
    };
    let (g_middle, g_far) = match direction {
        Direction::Down => (g.center().x, g.bottom()),
        Direction::Right => (g.center().y, g.right()),
    };
    // Each segment with the node it may end in.
    let mut segments = vec![(point(g_middle, g_far), point(g_middle, at), general)];
    let (lo, hi) = rects
        .iter()
        .map(|(_, r)| middle(r))
        .fold((g_middle, g_middle), |(lo, hi), m| (lo.min(m), hi.max(m)));
    segments.push((point(lo, at), point(hi, at), general));
    for (s, r) in &rects {
        segments.push((point(middle(r), at), point(middle(r), near(r)), *s));
    }
    let ends: Vec<Rect> = std::iter::once(g).chain(specific_rects.iter().copied()).collect();
    view.presentations().iter().all(|p| {
        let Shape::Node { bounds: r, .. } = p.shape else { return true };
        // Containers around an end are crossed anyway.
        if ends.iter().any(|e| *e != r && r.contains_rect(e)) {
            return true;
        }
        segments.iter().all(|&(a, b, own)| {
            p.id == own
                || p.id == general
                || !crate::autoroute::orthogonal_hits(a, b, r.inflate(-1.0))
        })
    })
}

/// Lines between a fork or join bar and a node above or below it run straight up or down.
fn straighten_at_bars(tx: &mut Tx<'_>, diagram: Id, bars: &[Id], lines: &[Id]) -> Result<()> {
    let view = tx.model().view_of(diagram)?;
    let bounds = |id: Id| view.get(id).and_then(|p| p.bounds());
    let mut straight = Vec::new();
    for &line in lines {
        let Some(Shape::Edge { source, target, .. }) = view.get(line).map(|p| &p.shape) else {
            continue;
        };
        let (Some(s), Some(t)) = (bounds(*source), bounds(*target)) else { continue };
        let (bar, node, bar_is_source) = match (bars.contains(source), bars.contains(target)) {
            (true, false) => (s, t, true),
            (false, true) => (t, s, false),
            _ => continue,
        };
        let x = node.center().x;
        if x < bar.x || x > bar.right() {
            continue;
        }
        let at_bar = Point::new((x - bar.x) / bar.width, 0.5);
        let at_node = Point::new(0.5, 0.5);
        let anchors = if bar_is_source { (at_bar, at_node) } else { (at_node, at_bar) };
        straight.push((line, anchors));
    }
    for (line, (a, b)) in straight {
        tx.set_route(diagram, line, Vec::new(), (Some(a), Some(b)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(sizes: &[Size], points: &[Point]) -> Vec<Rect> {
        sizes.iter().zip(points).map(|(s, p)| Rect::from_origin_size(*p, *s)).collect()
    }

    fn overlap(rects: &[Rect]) -> bool {
        rects.iter().enumerate().any(|(i, a)| rects[i + 1..].iter().any(|b| a.intersects(b)))
    }

    #[test]
    fn generals_go_above_their_specifics() {
        // 0 is the general of 1 and 2; 3 is part of 1.
        let sizes = [Size::new(120.0, 60.0); 4];
        let edges = [
            Edge { upper: 0, lower: 1, hierarchy: true },
            Edge { upper: 0, lower: 2, hierarchy: true },
            Edge { upper: 1, lower: 3, hierarchy: true },
        ];
        let points = layered(&sizes, &edges, Direction::Down);
        assert!(points[0].y < points[1].y && points[1].y == points[2].y);
        assert!(points[3].y > points[1].y);
        assert!(!overlap(&boxes(&sizes, &points)));
        // The general is centered over its two specifics.
        let middle = (points[1].x + points[2].x) / 2.0;
        assert!((points[0].x - middle).abs() < 1.0, "{points:?}");
    }

    #[test]
    fn trying_ways_panics_when_the_measure_does() {
        struct Failing;
        impl TextMeasure for Failing {
            fn width(&self, _: &str, _: f32, _: bool) -> f32 {
                panic!("measure failed")
            }
        }
        let (done, finished) = mpsc::channel();
        std::thread::spawn(move || {
            let tried = std::panic::catch_unwind(|| {
                try_ways(&Model::new("m"), &[0, 1], &Failing, |_, measure, way| {
                    Ok(measure.width(&format!("way {way}"), 12.0, false))
                })
            });
            let _ = done.send(tried.is_err());
        });
        let panicked = finished.recv_timeout(std::time::Duration::from_secs(10));
        assert_eq!(panicked, Ok(true), "trying ways hangs or swallows the panic");
    }

    #[test]
    fn plain_edges_give_way_in_a_cycle() {
        let sizes = [Size::new(100.0, 40.0); 3];
        let edges = [
            Edge { upper: 0, lower: 1, hierarchy: true },
            Edge { upper: 1, lower: 2, hierarchy: true },
            Edge { upper: 2, lower: 0, hierarchy: false },
        ];
        let points = layered(&sizes, &edges, Direction::Down);
        assert!(points[0].y < points[1].y && points[1].y < points[2].y, "{points:?}");
    }

    #[test]
    fn unconnected_parts_are_packed_without_overlap() {
        let sizes: Vec<Size> =
            (0..9).map(|i| Size::new(80.0 + 10.0 * i as f32, 40.0 + 5.0 * i as f32)).collect();
        let edges = [Edge { upper: 0, lower: 1, hierarchy: false }];
        let points = layered(&sizes, &edges, Direction::Down);
        assert!(!overlap(&boxes(&sizes, &points)));
        assert!(points.iter().all(|p| p.x >= 0.0 && p.y >= 0.0));
    }

    #[test]
    fn unconnected_nodes_laid_out_to_the_right_stand_in_one_row() {
        let sizes: Vec<Size> = (0..4).map(|i| Size::new(100.0 + 20.0 * i as f32, 40.0)).collect();
        let points = layered(&sizes, &[], Direction::Right);
        assert!(points.iter().all(|p| p.y == 0.0), "{points:?}");
        assert!(points.windows(2).all(|w| w[0].x < w[1].x), "{points:?}");
        assert!(!overlap(&boxes(&sizes, &points)));
    }

    #[test]
    fn left_to_right_puts_generals_left() {
        let sizes = [Size::new(120.0, 60.0); 2];
        let edges = [Edge { upper: 0, lower: 1, hierarchy: true }];
        let points = layered(&sizes, &edges, Direction::Right);
        assert!(points[0].x + 120.0 <= points[1].x && points[0].y == points[1].y, "{points:?}");
    }

    #[test]
    fn layouts_do_not_change_from_run_to_run() {
        let sizes: Vec<Size> = (0..12).map(|i| Size::new(60.0 + 7.0 * i as f32, 40.0)).collect();
        let edges: Vec<Edge> =
            (1..12).map(|i| Edge { upper: (i * 7) % i, lower: i, hierarchy: i % 3 == 0 }).collect();
        assert_eq!(
            layered(&sizes, &edges, Direction::Down),
            layered(&sizes, &edges, Direction::Down)
        );
    }

    /// The node rects of a diagram, without those drawn around others.
    fn leaves(model: &Model, diagram: Id) -> Vec<Rect> {
        let rects: Vec<Rect> = model
            .view(diagram)
            .unwrap()
            .presentations()
            .iter()
            .filter_map(|p| p.bounds())
            .collect();
        rects
            .iter()
            .copied()
            .filter(|r| !rects.iter().any(|o| o != r && r.contains_rect(o)))
            .collect()
    }

    #[test]
    fn a_whole_diagram_is_arranged_and_its_lines_routed() {
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        for diagram in [ids.class_diagram, ids.component_diagram, ids.deployment_diagram] {
            doc.edit("arrange", |tx| {
                arrange(tx, diagram, None, Direction::Down, &scene::ApproxMeasure)
            })
            .unwrap();
            let model = doc.model();
            assert!(!overlap(&leaves(model, diagram)), "{diagram:?}");
            let view = model.view(diagram).unwrap();
            for p in view.presentations() {
                if let Shape::Edge { source, target, .. } = p.shape
                    && source != target
                {
                    assert!(p.style.auto_route || !p.style.shared.is_separate(), "{p:?}");
                }
            }
            model.check().unwrap();
        }
    }

    /// A class diagram of `n` classes: an inheritance tree over the first third, associations
    /// among the rest and into the tree. Returns the document, the diagram and the
    /// (general, specific) presentations.
    fn big_class_diagram(n: usize) -> (umlcraft_model::Document, Id, Vec<(Id, Id)>) {
        use crate::palette::{EdgeTool, NodeTool, connect, create_node};
        let mut doc = umlcraft_model::Document::new(Model::new("m"));
        let root = doc.model().root();
        let (d, generals) = doc
            .edit("build", |tx| {
                let d = crate::edit::create_diagram(tx, root, DiagramKind::Class, "Big")?;
                let mut nodes = Vec::new();
                for i in 0..n {
                    let at = Point::new((i % 12) as f32 * 30.0, (i / 12) as f32 * 30.0);
                    nodes.push(create_node(tx, d, NodeTool::Class, at, "C")?.1);
                }
                let mut generals = Vec::new();
                for i in 1..n / 3 {
                    let g = nodes[(i - 1) / 3];
                    connect(tx, d, EdgeTool::Generalization, nodes[i], g)?;
                    generals.push((g, nodes[i]));
                }
                for i in n / 3..n {
                    connect(tx, d, EdgeTool::Association, nodes[i], nodes[(i * 7 + 3) % i])?;
                }
                Ok((d, generals))
            })
            .unwrap();
        (doc, d, generals)
    }

    /// Objects of one class linked to one hub stand in a row, not around it.
    #[test]
    fn objects_of_one_class_stand_in_a_row() {
        let sizes = vec![Size::new(120.0, 60.0); 4];
        let edges: Vec<Edge> =
            (1..4).map(|i| Edge { upper: 0, lower: i, hierarchy: false }).collect();
        let at = stressed(&sizes, &edges, &[], &[(1, 2), (2, 3)], Direction::Down, true);
        assert!(at[1].y == at[2].y && at[2].y == at[3].y, "{at:?}");
        let rects: Vec<Rect> =
            at.iter().zip(&sizes).map(|(p, s)| Rect::from_origin_size(*p, *s)).collect();
        for (i, a) in rects.iter().enumerate() {
            assert!(rects[i + 1..].iter().all(|b| !a.intersects(b)), "{rects:?}");
        }
    }

    /// Arranged, the objects of one class on an object diagram stand in one row, even where
    /// their links make a chain that layers would stack.
    #[test]
    fn arranged_objects_of_one_class_stand_in_a_row() {
        use umlcraft_model::{ElementData, InstanceKind, InstanceProps};
        let mut doc = umlcraft_model::Document::new(Model::new("m"));
        let root = doc.model().root();
        let (d, orders) = doc
            .edit("build", |tx| {
                let class = |tx: &mut Tx<'_>, name: &str| {
                    tx.create(root, ElementData::new(name, ElementKind::Class(Default::default())))
                };
                let (customer, order) = (class(tx, "Customer")?, class(tx, "Order")?);
                let object = |tx: &mut Tx<'_>, name: &str, classifier: Id| {
                    let kind = ElementKind::Instance(InstanceProps {
                        instance: InstanceKind::Object,
                        classifier: Some(classifier),
                    });
                    tx.create(root, ElementData::new(name, kind))
                };
                let ada = object(tx, "ada", customer)?;
                let os =
                    [object(tx, "o1", order)?, object(tx, "o2", order)?, object(tx, "o3", order)?];
                let d = tx.create(
                    root,
                    ElementData::new("Objects", ElementKind::diagram(DiagramKind::Class)),
                )?;
                let n_ada = tx.add_node(d, Some(ada), Rect::new(0.0, 0.0, 120.0, 50.0))?;
                let mut shown = Vec::new();
                for (i, &o) in os.iter().enumerate() {
                    let at = Rect::new(i as f32 * 40.0, 100.0 + i as f32 * 90.0, 120.0, 50.0);
                    shown.push(tx.add_node(d, Some(o), at)?);
                }
                // ada – o1 – o2 – o3: a chain the layers would put one below the other.
                let ends = [(ada, os[0], n_ada, shown[0]), (os[0], os[1], shown[0], shown[1])];
                let ends = ends.into_iter().chain([(os[1], os[2], shown[1], shown[2])]);
                for (a, b, na, nb) in ends {
                    let link = tx.create(root, ElementData::new("", ElementKind::link(a, b)))?;
                    tx.add_edge(d, Some(link), na, nb, vec![])?;
                }
                Ok((d, shown))
            })
            .unwrap();
        doc.edit("arrange", |tx| arrange(tx, d, None, Direction::Down, &scene::ApproxMeasure))
            .unwrap();
        let view = doc.model().view(d).unwrap();
        let ys: Vec<f32> =
            orders.iter().map(|&n| view.get(n).unwrap().bounds().unwrap().y).collect();
        assert!(ys.iter().all(|&y| y == ys[0]), "{ys:?}");
        assert!(!overlap(&leaves(doc.model(), d)));
    }

    /// Labels placed by hand beside a line's old route go back to the layout when Arrange
    /// routes the line anew.
    #[test]
    fn arrange_hands_placed_labels_back_to_the_layout() {
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let edge = doc
            .model()
            .view(d)
            .unwrap()
            .presentations()
            .iter()
            .find(|p| matches!(p.shape, Shape::Edge { .. }))
            .unwrap()
            .id;
        doc.edit("place", |tx| {
            tx.update_presentation(d, edge, |p| {
                if let Shape::Edge { labels, .. } = &mut p.shape {
                    labels.name = Some(Point::new(40.0, -30.0));
                    labels.target_role = Some(Point::new(-60.0, 12.0));
                }
                p.style.constraint_offsets = vec![Some(Point::new(5.0, 5.0))];
            })
        })
        .unwrap();
        doc.edit("arrange", |tx| arrange(tx, d, None, Direction::Down, &scene::ApproxMeasure))
            .unwrap();
        let p = doc.model().view(d).unwrap().get(edge).unwrap();
        let Shape::Edge { labels, .. } = &p.shape else { panic!() };
        assert!(labels.is_empty() && p.style.constraint_offsets.is_empty(), "{p:?}");
    }

    /// Arranged by stress or in layers, whichever scores better: nothing overlaps and every
    /// general stays above its specifics.
    #[test]
    fn a_large_class_diagram_keeps_generals_above() {
        let (mut doc, d, generals) = big_class_diagram(45);
        doc.edit("arrange", |tx| arrange(tx, d, None, Direction::Down, &scene::ApproxMeasure))
            .unwrap();
        let model = doc.model();
        assert!(!overlap(&leaves(model, d)));
        let view = model.view(d).unwrap();
        let r = |p: Id| view.get(p).unwrap().bounds().unwrap();
        for (g, s) in generals {
            assert!(r(g).bottom() <= r(s).y, "{:?} {:?}", r(g), r(s));
        }
        model.check().unwrap();
    }

    /// The ways run on threads of their own and the best is taken over: the same diagram
    /// arranged twice comes out the same, also beyond the sizes the layers are tried for, and
    /// one undo takes it all back.
    #[test]
    fn arranging_takes_over_the_best_try_the_same_each_time() {
        for n in [30, LAYERS_TRIAL_NODES + 2] {
            let (mut doc, d, _) = big_class_diagram(n);
            let before = doc.model().clone();
            let mut twin = umlcraft_model::Document::new(before.clone());
            let arrange_in = |doc: &mut umlcraft_model::Document| {
                doc.edit("arrange", |tx| {
                    arrange(tx, d, None, Direction::Down, &scene::ApproxMeasure)
                })
                .unwrap()
            };
            let moved = arrange_in(&mut doc);
            assert_eq!(moved, arrange_in(&mut twin));
            assert!(!moved.is_empty());
            assert!(doc.model() == twin.model() && doc.model() != &before);
            doc.model().check().unwrap();
            assert!(doc.undo());
            assert!(doc.model() == &before);
        }
    }

    /// How long Arrange takes on 200 classes (or `ARRANGE_NODES`): `cargo test --release -p
    /// umlcraft-notation arrange_time -- --ignored --nocapture`. About 0.2 s for 40, 0.9 s
    /// for 80 (the most it tries six ways for, side by side), 0.9 s for 120 and 1.8 s for 160
    /// (three ways), 0.8 s for 200 and 4 s for 300 (the two stress starts). How the lines run
    /// counts as much as how many there are; with Tidy, 100 took 9.9 s.
    #[test]
    #[ignore]
    fn arrange_time() {
        let n: usize =
            std::env::var("ARRANGE_NODES").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
        let (mut doc, d, _) = big_class_diagram(n);
        let start = std::time::Instant::now();
        doc.edit("arrange", |tx| arrange(tx, d, None, Direction::Down, &scene::ApproxMeasure))
            .unwrap();
        println!("arrange of {n} classes: {:?}", start.elapsed());
    }

    #[test]
    fn arranging_a_selection_keeps_its_place_and_pushes_others_aside() {
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let view = doc.model().view(d).unwrap();
        let nodes: Vec<(Id, Rect)> =
            view.presentations().iter().filter_map(|p| Some((p.id, p.bounds()?))).collect();
        let picked: Vec<Id> = nodes.iter().take(2).map(|n| n.0).collect();
        let corner = nodes[..2].iter().map(|n| n.1).reduce(|a, b| a.union(&b)).unwrap().origin();
        doc.edit("arrange", |tx| {
            arrange(tx, d, Some(&picked), Direction::Right, &scene::ApproxMeasure)
        })
        .unwrap();
        let view = doc.model().view(d).unwrap();
        let after = picked
            .iter()
            .map(|&id| view.get(id).unwrap().bounds().unwrap())
            .reduce(|a, b| a.union(&b))
            .unwrap();
        assert_eq!(after.origin(), corner);
        assert!(!overlap(&leaves(doc.model(), d)));
        doc.model().check().unwrap();
    }

    /// A node dragged onto another and arranged on its own stays, and the others give way to
    /// it and to each other: none is pushed onto its neighbor.
    #[test]
    fn arranging_a_node_dragged_onto_another_leaves_no_overlap() {
        use umlcraft_model::sample::order_system;
        let (doc, ids) = order_system();
        let d = ids.class_diagram;
        let view = doc.model().view(d).unwrap();
        let nodes: Vec<(Id, Rect)> =
            view.presentations().iter().filter_map(|p| Some((p.id, p.bounds()?))).collect();
        for &(id, r) in &nodes {
            for &(_, o) in nodes.iter().filter(|n| n.0 != id) {
                let mut doc = doc.clone();
                let to = Rect::new(o.x + 40.0, o.y + 30.0, r.width, r.height);
                doc.edit("arrange", |tx| {
                    tx.set_bounds(d, id, to)?;
                    arrange(tx, d, Some(&[id]), Direction::Down, &scene::ApproxMeasure)
                })
                .unwrap();
                let view = doc.model().view(d).unwrap();
                assert_eq!(view.get(id).unwrap().bounds().unwrap().origin(), to.origin());
                assert!(!overlap(&leaves(doc.model(), d)), "{r:?} onto {o:?}");
            }
        }
    }

    /// The presentation of `element` on `diagram`, its bounds.
    fn shown(model: &Model, diagram: Id, element: Id) -> Rect {
        let view = model.view(diagram).unwrap();
        view.presentations_of(element).next().unwrap().bounds().unwrap()
    }

    fn elements_of(model: &Model, diagram: Id, pick: fn(&ElementKind) -> bool) -> Vec<Id> {
        let view = model.view(diagram).unwrap();
        view.presentations()
            .iter()
            .filter_map(|p| p.element)
            .filter(|&e| model.get(e).is_some_and(|e| pick(e.kind())))
            .collect()
    }

    #[test]
    fn activities_run_down_and_keep_their_partitions() {
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        let d = ids.activity_diagram;
        let partitions = elements_of(doc.model(), d, |k| matches!(k, ElementKind::Partition));
        let steps = elements_of(doc.model(), d, |k| matches!(k, ElementKind::ActivityNode(_)));
        let lane = |model: &Model, step: Id| {
            let c = shown(model, d, step).center();
            partitions.iter().copied().find(|&q| shown(model, d, q).contains(c))
        };
        let before: Vec<Option<Id>> = steps.iter().map(|&s| lane(doc.model(), s)).collect();
        doc.edit("arrange", |tx| {
            arrange(tx, d, None, default_direction(DiagramKind::Activity), &scene::ApproxMeasure)
        })
        .unwrap();
        let model = doc.model();
        let after: Vec<Option<Id>> = steps.iter().map(|&s| lane(model, s)).collect();
        assert_eq!(after, before);
        let lanes: Vec<Rect> = partitions.iter().map(|&q| shown(model, d, q)).collect();
        assert!(lanes.windows(2).all(|w| w[0].y == w[1].y && w[0].height == w[1].height));
        assert!(!overlap(&lanes.iter().map(|r| r.inflate(-0.5)).collect::<Vec<_>>()));
        let rects: Vec<Rect> = steps.iter().map(|&s| shown(model, d, s)).collect();
        assert!(!overlap(&rects));
        // The start is above everything else.
        let start = steps
            .iter()
            .position(|&s| {
                matches!(model.get(s).unwrap().kind(), ElementKind::ActivityNode(p) if p.node == ActivityNodeKind::Initial)
            })
            .unwrap();
        assert!(rects.iter().all(|r| r.y >= rects[start].y));
        model.check().unwrap();
    }

    #[test]
    fn the_frame_goes_around_an_arranged_activity() {
        use crate::palette::NodeTool;
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        let d = ids.activity_diagram;
        fn is_parameter(k: &ElementKind) -> bool {
            matches!(k, ElementKind::ActivityNode(p) if p.node == ActivityNodeKind::ActivityParameter)
        }
        // A parameter dropped far below adds a frame around it and the rest. The edits run as
        // the app runs them, so the parameter follows the frame.
        let measure = scene::ApproxMeasure;
        crate::edit::apply(&mut doc, "parameter", &measure, |tx| {
            crate::activity::create_node(
                tx,
                d,
                NodeTool::ActivityParameter,
                Point::new(0.0, 2000.0),
                "order",
            )
            .map(|_| ())
        })
        .unwrap();
        crate::edit::apply(&mut doc, "arrange", &measure, |tx| {
            arrange(tx, d, None, default_direction(DiagramKind::Activity), &measure)
        })
        .unwrap();
        let model = doc.model();
        let frame = shown(model, d, d);
        let nodes = elements_of(model, d, |k| {
            matches!(k, ElementKind::ActivityNode(_) | ElementKind::Partition) && !is_parameter(k)
        });
        for node in nodes {
            assert!(frame.contains_rect(&shown(model, d, node)), "{frame:?}");
        }
        let parameter = elements_of(model, d, is_parameter)[0];
        let at = shown(model, d, parameter).center();
        let on_border = [frame.x, frame.right()].iter().any(|x| (at.x - x).abs() < 0.5)
            || [frame.y, frame.bottom()].iter().any(|y| (at.y - y).abs() < 0.5);
        assert!(on_border, "{at:?} {frame:?}");
        model.check().unwrap();
    }

    /// After arranging, the names of pins and the properties below an object node have room:
    /// no other node and no line runs over them, and a pin alone on a side of its action
    /// stands at the bottom of that side, its texts below the action.
    #[test]
    fn arranging_leaves_room_for_pin_names_and_properties() {
        use crate::palette::{self, EdgeTool, NodeTool};
        use umlcraft_model::{Document, ObjectOrdering};
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let measure = scene::ApproxMeasure;
        let d = crate::edit::apply(&mut doc, "diagram", &measure, |tx| {
            crate::edit::create_diagram(tx, root, DiagramKind::Activity, "Order")
        })
        .unwrap();
        let node = |doc: &mut Document, tool: NodeTool, name: &str, at: Point| {
            crate::edit::apply(doc, "node", &measure, |tx| {
                let (element, node) = palette::create_node(tx, d, tool, at, name)?;
                if tool.is_named() {
                    tx.rename(element, name)?;
                }
                Ok((element, node))
            })
            .unwrap()
        };
        let (_, start) = node(&mut doc, NodeTool::InitialNode, "", Point::new(100.0, 0.0));
        let (_, check) = node(&mut doc, NodeTool::Action, "Check", Point::new(100.0, 100.0));
        let a = doc.model().view(d).unwrap().get(check).unwrap().bounds().unwrap();
        let (pin, pin_node) = node(
            &mut doc,
            NodeTool::InputPin,
            "order with a long name",
            Point::new(a.x - 10.0, a.y + 2.0),
        );
        let (_, out) =
            node(&mut doc, NodeTool::OutputPin, "result", Point::new(a.right() - 5.0, a.y + 2.0));
        let (object, invoice) =
            node(&mut doc, NodeTool::ObjectNode, "Invoice", Point::new(100.0, 200.0));
        let (_, pay) = node(&mut doc, NodeTool::Action, "Pay", Point::new(100.0, 300.0));
        let (_, end) = node(&mut doc, NodeTool::ActivityFinal, "", Point::new(100.0, 400.0));
        // A parameter, which brings the frame.
        node(&mut doc, NodeTool::ActivityParameter, "order", Point::new(0.0, 100.0));
        crate::edit::apply(&mut doc, "details", &measure, |tx| {
            for id in [pin, object] {
                tx.update(id, |data| {
                    if let ElementKind::ActivityNode(p) = &mut data.kind {
                        p.ordering = Some(ObjectOrdering::Fifo);
                        p.upper_bound = "3".into();
                        p.is_control = true;
                        p.is_exception = true;
                    }
                })?;
            }
            for (a, b) in [(start, check), (out, invoice), (invoice, pay), (pay, end)] {
                palette::connect(tx, d, EdgeTool::Flow, a, b)?;
            }
            Ok(())
        })
        .unwrap();
        crate::edit::apply(&mut doc, "arrange", &measure, |tx| {
            arrange(tx, d, None, Direction::Down, &measure)
        })
        .unwrap();
        doc.model().check().unwrap();

        let scene = scene::build(doc.model(), d, &scene::Preview::default(), &measure);
        let action = scene.node(check).unwrap().rect;
        // The pins alone on their sides stand level with the action's bottom.
        for p in [pin_node, out] {
            let r = scene.node(p).unwrap().rect;
            assert!((r.bottom() - action.bottom()).abs() < 0.01, "{r:?} {action:?}");
            let texts: Vec<Rect> = scene.node(p).unwrap().rows.iter().map(|r| r.rect).collect();
            assert!(texts.iter().all(|t| t.y >= action.bottom() - 0.01), "{texts:?}");
        }
        // Texts outside nodes are clear of every other node and of every line.
        let borne = crate::composite::borne_nodes(doc.model(), d);
        let frame_node = scene.nodes.iter().find(|n| n.element == Some(d)).unwrap();
        let (frame, frame_id) = (frame_node.rect, frame_node.id);
        for n in &scene.nodes {
            let parameter = borne.get(&n.id).copied().flatten() == Some(frame_id);
            for text in n.outside() {
                assert!(
                    parameter || frame.contains_rect(&text),
                    "{text:?} outside the frame {frame:?}"
                );
                for other in &scene.nodes {
                    // A pin's texts may touch its own action.
                    let own = other.id == n.id
                        || other.element == Some(d)
                        || borne.get(&n.id).copied().flatten() == Some(other.id);
                    assert!(own || !other.rect.intersects(&text), "{text:?} on {:?}", other.rect);
                }
                for edge in &scene.edges {
                    let hits = edge.points.windows(2).any(|w| {
                        let s = Rect::from_corners(w[0], w[1]);
                        s.x < text.right()
                            && s.right() > text.x
                            && s.y < text.bottom()
                            && s.bottom() > text.y
                    });
                    assert!(!hits, "{:?} runs over {text:?}", edge.points);
                }
            }
        }
        // The object node's properties stand below it, its triangle beside it.
        assert!(scene.node(invoice).unwrap().outside().len() >= 4);
    }

    #[test]
    fn states_stay_in_their_states_and_regions() {
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let states = elements_of(doc.model(), d, |k| matches!(k, ElementKind::State(_)));
        let open = *states.iter().find(|&&s| doc.model().get(s).unwrap().name() == "Open").unwrap();
        // Two regions, one below the other; the existing substates go into the first.
        doc.edit("regions", |tx| {
            crate::state_edit::add_region(tx, open, false, Some(d)).map(|_| ())
        })
        .unwrap();
        let regions = crate::state_edit::regions_of(doc.model(), open);
        let second = regions[1];
        doc.edit("into the second", |tx| {
            let state = tx.create(
                second,
                umlcraft_model::ElementData::new("Paid", ElementKind::State(Default::default())),
            )?;
            let r = shown(tx.model(), d, open);
            tx.add_node(d, Some(state), Rect::new(r.x + 20.0, r.bottom() - 50.0, 80.0, 40.0))
                .map(|_| ())
        })
        .unwrap();
        let owners = |model: &Model| -> Vec<Option<Id>> {
            elements_of(model, d, |k| k.is_vertex())
                .iter()
                .map(|&v| model.get(v).unwrap().owner())
                .collect()
        };
        let before = owners(doc.model());
        doc.edit("arrange", |tx| {
            arrange(
                tx,
                d,
                None,
                default_direction(DiagramKind::StateMachine),
                &scene::ApproxMeasure,
            )
        })
        .unwrap();
        let model = doc.model();
        assert_eq!(owners(model), before);
        let view = model.view(d).unwrap();
        let p = view.presentations_of(open).next().unwrap();
        let (outer, separators) = (p.bounds().unwrap(), p.regions().unwrap().separators.clone());
        assert_eq!(separators.len(), 1);
        for vertex in elements_of(model, d, |k| k.is_vertex()) {
            let owner = model.get(vertex).unwrap().owner().unwrap();
            let r = shown(model, d, vertex);
            if owner == regions[0] {
                assert!(outer.contains_rect(&r) && r.bottom() <= outer.y + separators[0], "{r:?}");
            } else if owner == second {
                assert!(outer.contains_rect(&r) && r.y >= outer.y + separators[0], "{r:?}");
            }
        }
        // Transitions run from left to right.
        let rect = |name: &str| {
            let state = states.iter().find(|&&s| model.get(s).unwrap().name() == name).unwrap();
            shown(model, d, *state)
        };
        assert!(rect("Open").right() < rect("Submitted").x);
        assert!(rect("Submitted").right() < rect("Shipped").x);
        model.check().unwrap();
    }

    #[test]
    fn a_substate_drawn_around_its_state_does_not_hang_arrange() {
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let states = elements_of(doc.model(), d, |k| matches!(k, ElementKind::State(_)));
        let open = *states.iter().find(|&&s| doc.model().get(s).unwrap().name() == "Open").unwrap();
        let sub = *states
            .iter()
            .find(|&&s| s != open && doc.model().ancestors(s).contains(&open))
            .expect("Open has a substate");
        // The substate keeps its owner but is drawn around its state, as a state shrunk over
        // its substate and then moved into it leaves them.
        doc.edit("swap", |tx| {
            let view = tx.model().view(d).unwrap();
            let p_open = view.presentations_of(open).next().unwrap().id;
            let p_sub = view.presentations_of(sub).next().unwrap().id;
            tx.set_bounds(d, p_sub, Rect::new(40.0, 40.0, 400.0, 300.0))?;
            tx.set_bounds(d, p_open, Rect::new(100.0, 100.0, 120.0, 80.0))
        })
        .unwrap();
        doc.edit("arrange", |tx| {
            arrange(
                tx,
                d,
                None,
                default_direction(DiagramKind::StateMachine),
                &scene::ApproxMeasure,
            )
        })
        .unwrap();
        doc.model().check().unwrap();
    }

    #[test]
    fn container_cycles_are_broken_at_a_drawn_link() {
        // 0 belongs to 1 in the model, 1 is drawn inside 0; 2 is drawn inside 0.
        let mut parent = vec![Some(1), Some(0), Some(0)];
        break_cycles(&mut parent, &[true, false, false]);
        assert_eq!(parent, vec![Some(1), None, Some(0)]);
        // A cycle of drawn links only loses one link.
        let mut parent = vec![Some(1), Some(2), Some(0)];
        break_cycles(&mut parent, &[false; 3]);
        assert_eq!(parent.iter().filter(|p| p.is_none()).count(), 1);
    }

    #[test]
    fn actors_stand_beside_the_system_boundary() {
        use umlcraft_model::sample::order_system;
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        doc.edit("boundary", |tx| {
            let owner = tx.model().get(d).unwrap().owner().unwrap();
            let boundary = tx.create(
                owner,
                umlcraft_model::ElementData::new("Shop", ElementKind::SystemBoundary),
            )?;
            // Around all use cases.
            let view = tx.model().view(d).unwrap();
            let around = view
                .presentations()
                .iter()
                .filter(|p| {
                    p.element
                        .and_then(|e| tx.model().get(e))
                        .is_some_and(|e| matches!(e.kind(), ElementKind::UseCase(_)))
                })
                .filter_map(|p| p.bounds())
                .reduce(|a, b| a.union(&b))
                .unwrap()
                .inflate(30.0);
            tx.add_node(d, Some(boundary), around).map(|_| ())
        })
        .unwrap();
        doc.edit("arrange", |tx| {
            arrange(tx, d, None, default_direction(DiagramKind::UseCase), &scene::ApproxMeasure)
        })
        .unwrap();
        let model = doc.model();
        let boundary = elements_of(model, d, |k| matches!(k, ElementKind::SystemBoundary))[0];
        let frame = shown(model, d, boundary);
        let actors = elements_of(model, d, |k| matches!(k, ElementKind::Actor(_)));
        assert!(!actors.is_empty());
        for actor in actors {
            let r = shown(model, d, actor);
            assert!(r.right() <= frame.x || r.x >= frame.right(), "{r:?} {frame:?}");
        }
        for case in elements_of(model, d, |k| matches!(k, ElementKind::UseCase(_))) {
            assert!(frame.contains_rect(&shown(model, d, case)));
        }
        model.check().unwrap();
    }
}
