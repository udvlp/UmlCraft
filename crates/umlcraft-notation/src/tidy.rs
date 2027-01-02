//! Tidying a diagram: the nodes keep where they are relative to each other, but what is almost
//! lined up is lined up, lines that are almost straight become straight, gaps that are almost
//! equal become equal, nothing overlaps, and the nodes lie on the grid. Then the right-angled
//! lines at what moved are routed again.
//!
//! [`tidy_boxes`] works on rectangles alone: it lines boxes up in rows and columns, removes
//! overlaps with the least movement (after Dwyer, Marriott and Stuckey, *Fast Node Overlap
//! Removal*, 2005: separation constraints solved one axis at a time) and snaps the result to the
//! grid. [`tidy`] reads a diagram and applies it to the nodes of each container, inside out,
//! moving what a container holds along with it.

use std::collections::{HashMap, HashSet};

use umlcraft_model::{DiagramKind, Id, LineShape, Point, Rect, Result, Shape, Tx};

use crate::scene::{self, Figure, TextMeasure};

/// The grid nodes are put on.
pub const GRID: f32 = 10.0;
/// The least room between two nodes.
const MIN_GAP: f32 = 10.0;
/// How far apart the sides or middles of two nodes may be to be lined up.
const ALIGN: f32 = 12.0;
/// How far a node may move to make a line to it straight.
const STRAIGHTEN: f32 = 30.0;
/// Gaps in a row or column that differ by less than this share of their median become equal.
const EVEN: f32 = 0.25;
/// Wider gaps are not evened out.
const EVEN_MAX: f32 = 200.0;
/// Room inside a container around what it holds, and above it for the name.
const PADDING: f32 = 20.0;
const HEADER: f32 = 40.0;
/// Weight of a node that must not move.
const FIXED: f32 = 1.0e6;
/// How often overlaps are looked for again after removing them.
const ROUNDS: usize = 6;
/// How often the boxes are tidied again until they settle.
const PASSES: usize = 4;

/// The diagram kinds [`tidy`] works on: those whose nodes the user places. Sequence and timing
/// diagrams, mind maps, tables, matrices and traceability maps lay themselves out.
pub fn can_tidy(kind: DiagramKind) -> bool {
    !matches!(
        kind,
        DiagramKind::Sequence
            | DiagramKind::Timing
            | DiagramKind::MindMap
            | DiagramKind::RequirementTable
            | DiagramKind::CrudMatrix
            | DiagramKind::TraceabilityMap
    )
}

/// A box for [`tidy_boxes`]: where it is, and whether it must stay there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TidyBox {
    pub rect: Rect,
    pub fixed: bool,
    /// Moves only by whole steps of the grid: a container, so that what it holds and has
    /// been put on the grid stays there.
    pub whole_steps: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

/// Which part of two boxes is lined up along an axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Anchor {
    Start,
    Middle,
    End,
}

fn interval(r: &Rect, axis: Axis) -> (f32, f32) {
    match axis {
        Axis::X => (r.x, r.right()),
        Axis::Y => (r.y, r.bottom()),
    }
}

fn length(r: &Rect, axis: Axis) -> f32 {
    match axis {
        Axis::X => r.width,
        Axis::Y => r.height,
    }
}

fn key(r: &Rect, axis: Axis, anchor: Anchor) -> f32 {
    let (a, b) = interval(r, axis);
    match anchor {
        Anchor::Start => a,
        Anchor::Middle => (a + b) / 2.0,
        Anchor::End => b,
    }
}

fn other(axis: Axis) -> Axis {
    match axis {
        Axis::X => Axis::Y,
        Axis::Y => Axis::X,
    }
}

/// Whether two intervals overlap, with `gap` of room between them counted as overlap.
fn overlapping(a: (f32, f32), b: (f32, f32), gap: f32) -> bool {
    a.0 < b.1 + gap - 0.01 && b.0 < a.1 + gap - 0.01
}

/// The grid line nearest to `v`.
pub(crate) fn snap(v: f32) -> f32 {
    (v / GRID).round() * GRID
}

/// Boxes lined up along one axis: they share one variable there, each at its offset from it.
#[derive(Clone, Debug)]
struct Alignment {
    /// Variable of each box, and its position relative to the variable (start of the box).
    var: Vec<usize>,
    offset: Vec<f32>,
    /// Desired position of each variable, and its weight.
    desired: Vec<f32>,
    weight: Vec<f32>,
    /// The boxes of each variable.
    members: Vec<Vec<usize>>,
    /// Where the grid of each variable lies: 0, or for a variable that moves in whole steps
    /// where it was, modulo the grid.
    phase: Vec<f32>,
}

impl Alignment {
    /// For `n` boxes, with no variables yet.
    fn new(n: usize) -> Self {
        Self {
            var: vec![0; n],
            offset: vec![0.0; n],
            desired: Vec::new(),
            weight: Vec::new(),
            members: Vec::new(),
            phase: Vec::new(),
        }
    }

    /// Gives box `i` a variable of its own, wanted at `start` (on the grid with `snap`, unless
    /// the box is fixed).
    fn alone(&mut self, i: usize, b: &TidyBox, start: f32, snap: bool) {
        self.var[i] = self.desired.len();
        self.offset[i] = 0.0;
        let phase = if b.whole_steps { start.rem_euclid(GRID) } else { 0.0 };
        self.desired.push(if snap && !b.fixed { snap_at(start, phase) } else { start });
        self.weight.push(if b.fixed { FIXED } else { 1.0 });
        self.members.push(vec![i]);
        self.phase.push(phase);
    }

    /// Where `boxes` lie with `self` along x and `ys` along y.
    fn rects(&self, ys: &Alignment, boxes: &[TidyBox]) -> Vec<Rect> {
        boxes
            .iter()
            .enumerate()
            .map(|(i, b)| {
                Rect::new(
                    self.desired[self.var[i]] + self.offset[i],
                    ys.desired[ys.var[i]] + ys.offset[i],
                    b.rect.width,
                    b.rect.height,
                )
            })
            .collect()
    }
}

/// `v` on the grid shifted by `phase`.
fn snap_at(v: f32, phase: f32) -> f32 {
    phase + snap(v - phase)
}

/// Groups boxes that should line up along `axis`: the two ends of a line that is almost straight
/// across it, and boxes whose sides or middles are almost in line (or already are). Boxes in one
/// group lie apart from each other along the other axis, so lining them up makes no overlap.
fn align(boxes: &[TidyBox], links: &[(usize, usize)], axis: Axis) -> Alignment {
    let n = boxes.len();
    let across = other(axis);
    // Candidates: (priority, how far off, a, b, anchor).
    let mut candidates: Vec<(u8, f32, usize, usize, Anchor)> = Vec::new();
    // Lined up along `axis`, two boxes must lie apart along the other axis, or overlap so that
    // moving them apart along it is the shorter way.
    let apart = |a: usize, b: usize| {
        let (p, q) = (&boxes[a].rect, &boxes[b].rect);
        let (pa, qa) = (interval(p, across), interval(q, across));
        if !overlapping(pa, qa, 0.0) {
            return true;
        }
        let (pi, qi) = (interval(p, axis), interval(q, axis));
        let need = |i: (f32, f32), j: (f32, f32)| (i.1 + MIN_GAP - j.0).min(j.1 + MIN_GAP - i.0);
        overlapping(pi, qi, MIN_GAP) && need(pa, qa) <= need(pi, qi)
    };
    // A line made straight between `a` and `b` would run through another box between them.
    let blocked = |a: usize, b: usize| {
        let (p, q) = (&boxes[a].rect, &boxes[b].rect);
        let at = (key(p, axis, Anchor::Middle) + key(q, axis, Anchor::Middle)) / 2.0;
        let (pa, qa) = (interval(p, across), interval(q, across));
        let between = (pa.1.min(qa.1), pa.0.max(qa.0));
        (0..n).any(|c| {
            let r = &boxes[c].rect;
            let (along, side) = (interval(r, axis), interval(r, across));
            c != a
                && c != b
                && along.0 - MIN_GAP < at
                && at < along.1 + MIN_GAP
                && overlapping(side, between, 0.0)
        })
    };
    for &(a, b) in links {
        if a == b || !apart(a, b) {
            continue;
        }
        let off = (key(&boxes[a].rect, axis, Anchor::Middle)
            - key(&boxes[b].rect, axis, Anchor::Middle))
        .abs();
        if off <= STRAIGHTEN && !blocked(a, b) {
            candidates.push((1, off, a.min(b), a.max(b), Anchor::Middle));
        }
    }
    for a in 0..n {
        for b in a + 1..n {
            if !apart(a, b) {
                continue;
            }
            for anchor in [Anchor::Start, Anchor::Middle, Anchor::End] {
                let off =
                    (key(&boxes[a].rect, axis, anchor) - key(&boxes[b].rect, axis, anchor)).abs();
                // Boxes of one size lined up by one side are lined up by the others too: the
                // start stands for them. Lined up anew, boxes go by their starts, which keeps
                // them on the grid; middles and ends stay lined up where they are.
                let same = (length(&boxes[a].rect, axis) - length(&boxes[b].rect, axis)).abs();
                let exact = off < 0.5;
                if (same < 0.5 || !exact) && anchor != Anchor::Start {
                    continue;
                }
                if off <= ALIGN {
                    candidates.push((if exact { 0 } else { 2 }, off, a, b, anchor));
                }
            }
        }
    }
    // What is lined up already first, then lines, then the nearest; the rest by index, so the
    // result is the same every time.
    candidates.sort_by(|p, q| {
        p.0.cmp(&q.0)
            .then(p.1.total_cmp(&q.1))
            .then((p.2, p.3).cmp(&(q.2, q.3)))
            .then((p.4 as u8).cmp(&(q.4 as u8)))
    });

    // Groups: members and anchor; each box in at most one group.
    let mut group_of: Vec<Option<usize>> = vec![None; n];
    let mut groups: Vec<(Vec<usize>, Anchor, f32)> = Vec::new();
    for (priority, _, a, b, anchor) in candidates {
        let limit = if priority == 1 { STRAIGHTEN } else { ALIGN };
        let mut members: Vec<usize> = Vec::new();
        for i in [a, b] {
            match group_of[i] {
                Some(g) if groups[g].1 != anchor => {
                    members.clear();
                    break;
                }
                Some(g) => {
                    for &m in &groups[g].0 {
                        if !members.contains(&m) {
                            members.push(m);
                        }
                    }
                }
                None => members.push(i),
            }
        }
        if members.len() < 2 || (group_of[a].is_some() && group_of[a] == group_of[b]) {
            continue;
        }
        let keys: Vec<f32> = members.iter().map(|&m| key(&boxes[m].rect, axis, anchor)).collect();
        let spread = keys.iter().copied().fold(f32::MIN, f32::max)
            - keys.iter().copied().fold(f32::MAX, f32::min);
        // At most one box that must stay; all apart along the other axis.
        let fixed = members.iter().filter(|&&m| boxes[m].fixed).count();
        let disjoint =
            members.iter().enumerate().all(|(i, &p)| members[i + 1..].iter().all(|&q| apart(p, q)));
        if spread > limit || fixed > 1 || !disjoint {
            continue;
        }
        let olds: Vec<usize> = [a, b].iter().filter_map(|&i| group_of[i]).collect();
        let g = groups.len();
        groups.push((members.clone(), anchor, limit));
        for &m in &members {
            group_of[m] = Some(g);
        }
        for old in olds {
            groups[old].0.clear();
        }
    }

    let mut result = Alignment::new(n);
    for (members, anchor, _) in groups.iter().filter(|g| !g.0.is_empty()) {
        let v = result.desired.len();
        let fixed = members.iter().find(|&&m| boxes[m].fixed);
        // The grid of the group: where it puts the start of a container that moves in whole
        // steps where it is, else the start of its first box on the grid.
        let phase = match members.iter().find(|&&m| boxes[m].whole_steps) {
            Some(&m) => key(&boxes[m].rect, axis, *anchor).rem_euclid(GRID),
            None => {
                let m = members[0];
                (key(&boxes[m].rect, axis, *anchor) - interval(&boxes[m].rect, axis).0)
                    .rem_euclid(GRID)
            }
        };
        let target = match fixed {
            Some(&m) => key(&boxes[m].rect, axis, *anchor),
            None => snap_at(
                members.iter().map(|&m| key(&boxes[m].rect, axis, *anchor)).sum::<f32>()
                    / members.len() as f32,
                phase,
            ),
        };
        // The variable is where the anchors line up; each box starts at its offset from it.
        for &m in members {
            result.var[m] = v;
            result.offset[m] =
                -(key(&boxes[m].rect, axis, *anchor) - interval(&boxes[m].rect, axis).0);
        }
        result.desired.push(target);
        result.weight.push(if fixed.is_some() { FIXED } else { members.len() as f32 });
        result.members.push(members.clone());
        result.phase.push(phase);
    }
    for (i, b) in boxes.iter().enumerate() {
        if !group_of[i].is_some_and(|g| !groups[g].0.is_empty()) {
            result.alone(i, b, interval(&b.rect, axis).0, true);
        }
    }
    result
}

/// Evens out the gaps between the boxes of each row (lined up along `across`) along `axis`: when
/// they differ by less than [`EVEN`] of their median, each becomes the median, on the grid.
fn even_gaps(boxes: &[TidyBox], along: &mut Alignment, rows: &Alignment, axis: Axis) {
    for members in rows.members.iter().filter(|m| m.len() >= 3) {
        let mut row: Vec<usize> = members.clone();
        // Where the boxes start before any of them moves.
        let starts: HashMap<usize, f32> =
            row.iter().map(|&i| (i, along.desired[along.var[i]] + along.offset[i])).collect();
        let start = |i: usize| starts[&i];
        row.sort_by(|&a, &b| start(a).total_cmp(&start(b)));
        let gaps: Vec<f32> = row
            .windows(2)
            .map(|w| start(w[1]) - (start(w[0]) + length(&boxes[w[0]].rect, axis)))
            .collect();
        if gaps.iter().any(|&g| g <= 0.0) {
            continue;
        }
        let mut sorted = gaps.clone();
        sorted.sort_by(f32::total_cmp);
        let median = sorted[sorted.len() / 2];
        let gap = snap(median).max(MIN_GAP);
        // Gaps as equal as the grid allows (boxes whose sizes are off the grid) are left as
        // they are, and so are wide ones: boxes far apart do not read as a row.
        if gaps.iter().any(|&g| (g - median).abs() > EVEN * median)
            || gaps.iter().all(|&g| (g - gap).abs() <= GRID / 2.0 + 0.01)
            || median > EVEN_MAX
        {
            continue;
        }
        // Each box only moves on its own: one that is lined up with others stays.
        let mut at = start(row[0]) + length(&boxes[row[0]].rect, axis);
        for &i in &row[1..] {
            let v = along.var[i];
            let begin = if along.members[v].len() == 1 && !boxes[i].fixed {
                let begin = snap_at(at + gap, along.phase[v]);
                along.desired[v] = begin;
                begin
            } else {
                start(i)
            };
            at = begin + length(&boxes[i].rect, axis);
        }
    }
}

/// A separation constraint: `pos[right] - pos[left] >= gap`.
#[derive(Clone, Copy, Debug)]
struct Separation {
    left: usize,
    right: usize,
    gap: f32,
}

/// Positions as near to `desired` (by `weight`) as the separations allow: Dwyer, Marriott and
/// Stuckey's `satisfy`. The variables must be given in an order the separations go along
/// (`order`): every separation's left variable comes earlier.
fn satisfy(
    desired: &[f32],
    weight: &[f32],
    order: &[usize],
    separations: &[Separation],
) -> Vec<f32> {
    let n = desired.len();
    let mut block_of: Vec<usize> = vec![usize::MAX; n];
    let mut offset = vec![0.0f32; n];
    // Blocks: members, position.
    let mut blocks: Vec<(Vec<usize>, f32)> = Vec::new();
    let incoming: Vec<Vec<Separation>> = {
        let mut into = vec![Vec::new(); n];
        for &s in separations {
            into[s.right].push(s);
        }
        into
    };
    let position = |blocks: &[(Vec<usize>, f32)], block_of: &[usize], offset: &[f32], v: usize| {
        blocks[block_of[v]].1 + offset[v]
    };
    for &v in order {
        let b = blocks.len();
        blocks.push((vec![v], desired[v]));
        block_of[v] = b;
        offset[v] = 0.0;
        loop {
            // The most violated separation into this block from another one.
            let mut worst: Option<(f32, Separation)> = None;
            for &m in &blocks[b].0 {
                for s in &incoming[m] {
                    let l = block_of[s.left];
                    if l == usize::MAX || l == b {
                        continue;
                    }
                    let violation = position(&blocks, &block_of, &offset, s.left) + s.gap
                        - position(&blocks, &block_of, &offset, s.right);
                    if violation > 0.01 && worst.is_none_or(|(w, _)| violation > w) {
                        worst = Some((violation, *s));
                    }
                }
            }
            let Some((_, s)) = worst else { break };
            // Merge the left block into this one, with the separation tight.
            let l = block_of[s.left];
            let shift = offset[s.right] - offset[s.left] - s.gap;
            let moved = std::mem::take(&mut blocks[l].0);
            for &m in &moved {
                offset[m] += shift;
                block_of[m] = b;
            }
            blocks[b].0.extend(moved);
            let (sum, total) = blocks[b].0.iter().fold((0.0f32, 0.0f32), |(s, t), &m| {
                (s + weight[m] * (desired[m] - offset[m]), t + weight[m])
            });
            blocks[b].1 = sum / total;
        }
    }
    (0..n).map(|v| position(&blocks, &block_of, &offset, v)).collect()
}

/// Positions of the variables of `a` along `axis` with the boxes kept `MIN_GAP` apart where
/// `separate` says so for a pair (in the order of their current positions).
fn solve(boxes: &[TidyBox], a: &Alignment, axis: Axis, pairs: &[(usize, usize)]) -> Vec<f32> {
    let start = |i: usize| a.desired[a.var[i]] + a.offset[i];
    let mut separations: HashMap<(usize, usize), f32> = HashMap::new();
    for &(p, q) in pairs {
        let (l, r) = if (start(p), p) <= (start(q), q) { (p, q) } else { (q, p) };
        let (vl, vr) = (a.var[l], a.var[r]);
        if vl == vr {
            continue;
        }
        let gap = a.offset[l] + length(&boxes[l].rect, axis) + MIN_GAP - a.offset[r];
        let e = separations.entry((vl, vr)).or_insert(f32::MIN);
        *e = e.max(gap);
    }
    // Variables in the order of their positions; a separation between two variables in the
    // other order (boxes of two groups crossing) is dropped.
    let mut order: Vec<usize> = (0..a.desired.len()).collect();
    order.sort_by(|&p, &q| a.desired[p].total_cmp(&a.desired[q]).then(p.cmp(&q)));
    let mut rank = vec![0; order.len()];
    for (i, &v) in order.iter().enumerate() {
        rank[v] = i;
    }
    let separations: Vec<Separation> = separations
        .into_iter()
        .filter(|&((l, r), _)| rank[l] < rank[r])
        .map(|((left, right), gap)| Separation { left, right, gap })
        .collect();
    let mut separations = separations;
    separations.sort_by_key(|s| (s.left, s.right));
    let positions = satisfy(&a.desired, &a.weight, &order, &separations);
    // On the grid, pushing on to the right where that breaks a separation.
    let mut snapped: Vec<f32> = positions
        .iter()
        .enumerate()
        .map(|(v, &p)| if a.weight[v] >= FIXED { p } else { snap_at(p, a.phase[v]) })
        .collect();
    for &v in &order {
        for s in separations.iter().filter(|s| s.right == v) {
            let least = snapped[s.left] + s.gap;
            if snapped[v] < least - 0.01 && a.weight[v] < FIXED {
                let phase = a.phase[v];
                snapped[v] = phase + ((least - phase) / GRID).ceil() * GRID;
            }
        }
    }
    snapped
}

/// Tidies boxes: lines up what is almost lined up (and the ends of lines in `links` that are
/// almost straight), evens out gaps, keeps them `MIN_GAP` apart with the least movement and puts
/// them on the grid. Returns the new top left corners; fixed boxes keep theirs.
///
/// Putting boxes on the grid can bring two of them close enough to be lined up, so this goes on
/// until nothing moves (a few times at most): tidying the result again changes nothing.
pub fn tidy_boxes(boxes: &[TidyBox], links: &[(usize, usize)]) -> Vec<Point> {
    let mut current: Vec<TidyBox> = boxes.to_vec();
    for _ in 0..PASSES {
        let at = tidy_once(&current, links);
        let settled = at.iter().zip(&current).all(|(p, b)| p.x == b.rect.x && p.y == b.rect.y);
        for (b, p) in current.iter_mut().zip(&at) {
            b.rect = Rect::from_origin_size(*p, b.rect.size());
        }
        if settled {
            break;
        }
    }
    current.iter().map(|b| b.rect.origin()).collect()
}

fn tidy_once(boxes: &[TidyBox], links: &[(usize, usize)]) -> Vec<Point> {
    let n = boxes.len();
    if n == 0 {
        return Vec::new();
    }
    let mut xs = align(boxes, links, Axis::X);
    let mut ys = align(boxes, links, Axis::Y);
    // Rows are lined up along y and evened out along x; columns the other way.
    even_gaps(boxes, &mut xs, &ys, Axis::X);
    even_gaps(boxes, &mut ys, &xs, Axis::Y);
    let mut rects = remove_overlaps(boxes, &mut xs, &mut ys);
    // Lined up boxes move together, and that can leave two of them in each other's way: what
    // still overlaps is separated again with each box on its own.
    if crowded(&rects) {
        let (mut xs, mut ys) = (free(boxes, &rects, Axis::X), free(boxes, &rects, Axis::Y));
        rects = remove_overlaps(boxes, &mut xs, &mut ys);
    }
    (0..n)
        .map(|i| if boxes[i].fixed { boxes[i].rect.origin() } else { rects[i].origin() })
        .collect()
}

/// Each of `boxes` on its own along `axis`, lined up with nothing, at its place in `rects`.
fn free(boxes: &[TidyBox], rects: &[Rect], axis: Axis) -> Alignment {
    let mut a = Alignment::new(boxes.len());
    for (i, (r, b)) in rects.iter().zip(boxes).enumerate() {
        a.alone(i, b, interval(r, axis).0, false);
    }
    a
}

/// Moves boxes apart until no two are closer than [`MIN_GAP`], with the least movement and
/// nothing else: no lining up, no evening out. Returns the new top left corners; fixed boxes
/// keep theirs, and where nothing is too close every box does.
pub(crate) fn separate(boxes: &[TidyBox]) -> Vec<Point> {
    let mut rects: Vec<Rect> = boxes.iter().map(|b| b.rect).collect();
    for _ in 0..PASSES {
        if !crowded(&rects) {
            break;
        }
        let (mut xs, mut ys) = (free(boxes, &rects, Axis::X), free(boxes, &rects, Axis::Y));
        rects = remove_overlaps(boxes, &mut xs, &mut ys);
    }
    boxes
        .iter()
        .zip(&rects)
        .map(|(b, r)| if b.fixed { b.rect.origin() } else { r.origin() })
        .collect()
}

/// Whether two of `rects` are closer than [`MIN_GAP`].
fn crowded(rects: &[Rect]) -> bool {
    rects.iter().enumerate().any(|(p, a)| {
        rects[p + 1..].iter().any(|b| {
            overlapping(interval(a, Axis::X), interval(b, Axis::X), MIN_GAP - 0.5)
                && overlapping(interval(a, Axis::Y), interval(b, Axis::Y), MIN_GAP - 0.5)
        })
    })
}

/// Moves the variables of `xs` and `ys` until no two boxes are closer than [`MIN_GAP`] (or
/// [`ROUNDS`] are up), and returns where the boxes are then.
fn remove_overlaps(boxes: &[TidyBox], xs: &mut Alignment, ys: &mut Alignment) -> Vec<Rect> {
    let n = boxes.len();
    let mut rects = xs.rects(ys, boxes);
    for _ in 0..ROUNDS {
        // Pairs too close: each is pulled apart along the axis that needs less movement, or
        // along the one they are not lined up on.
        let mut along_x = Vec::new();
        let mut along_y = Vec::new();
        for p in 0..n {
            for q in p + 1..n {
                let (ix, jx) = (interval(&rects[p], Axis::X), interval(&rects[q], Axis::X));
                let (iy, jy) = (interval(&rects[p], Axis::Y), interval(&rects[q], Axis::Y));
                let ox = overlapping(ix, jx, MIN_GAP);
                let oy = overlapping(iy, jy, MIN_GAP);
                if ox && oy {
                    let dx = (ix.1 + MIN_GAP - jx.0).min(jx.1 + MIN_GAP - ix.0);
                    let dy = (iy.1 + MIN_GAP - jy.0).min(jy.1 + MIN_GAP - iy.0);
                    let x_locked = xs.var[p] == xs.var[q];
                    let y_locked = ys.var[p] == ys.var[q];
                    if !x_locked && (dx <= dy || y_locked) {
                        along_x.push((p, q));
                    } else if !y_locked {
                        along_y.push((p, q));
                    }
                } else if oy {
                    along_x.push((p, q));
                } else if ox {
                    along_y.push((p, q));
                }
            }
        }
        let crowded = !(along_x.is_empty() && along_y.is_empty()) && crowded(&rects);
        let x = solve(boxes, xs, Axis::X, &along_x);
        let y = solve(boxes, ys, Axis::Y, &along_y);
        xs.desired = x;
        ys.desired = y;
        rects = xs.rects(ys, boxes);
        if !crowded {
            break;
        }
    }
    rects
}

/// A node of the diagram as [`tidy`] sees it.
struct Node {
    id: Id,
    /// Bounds as drawn.
    rect: Rect,
    /// The container it lies in, if any.
    parent: Option<usize>,
    /// Holds other nodes that are tidied among themselves.
    container: bool,
    /// Stays where it is: a swimlane, or what lies in a state with regions.
    fixed: bool,
    /// A swimlane: only a background. What lies in lanes is tidied together, across them.
    lane: bool,
}

/// Tidies the nodes of `diagram`, or with `scope` only those (and what they hold; the others
/// stay but are kept clear of), inside out: what a container holds first, the container then
/// grown around it and tidied with its neighbors, its contents moving along. Lines routed at
/// right angles at what moved are routed again. Returns the nodes that moved.
pub fn tidy(
    tx: &mut Tx<'_>,
    diagram: Id,
    scope: Option<&[Id]>,
    measure: &dyn TextMeasure,
) -> Result<Vec<Id>> {
    let model = tx.model();
    let kind = model.diagram_kind(diagram);
    if !kind.is_some_and(can_tidy) {
        return Ok(Vec::new());
    }
    let view = model.view_of(diagram)?;
    let scene = scene::build_geometry(model, diagram, measure);
    let borne = crate::composite::borne_nodes(model, diagram);
    // Nodes that go with another one: pins, parameters, entry and exit points, ports.
    let mut carried: HashMap<Id, Id> = HashMap::new();
    for (&node, host) in &borne {
        if let Some(host) = host {
            carried.insert(node, *host);
        }
    }
    let ports: HashSet<Id> = scene
        .nodes
        .iter()
        .filter(|n| matches!(n.figure, Figure::Port { .. }))
        .map(|n| n.id)
        .collect();
    let mut nodes: Vec<Node> = Vec::new();
    for n in &scene.nodes {
        let Some(p) = view.get(n.id) else { continue };
        if !matches!(p.shape, Shape::Node { .. })
            || p.element == Some(diagram)
            || borne.contains_key(&n.id)
            || ports.contains(&n.id)
        {
            continue;
        }
        let container = matches!(
            n.figure,
            Figure::Boundary
                | Figure::Package { .. }
                | Figure::Partition { .. }
                | Figure::State { .. }
                | Figure::Cube { .. }
                | Figure::Component { .. }
                | Figure::Artifact { .. }
                | Figure::Structured { .. }
                | Figure::Part { .. }
        );
        let lane = matches!(n.figure, Figure::Partition { .. });
        nodes.push(Node { id: n.id, rect: n.rect, parent: None, container, fixed: lane, lane });
    }
    let index: HashMap<Id, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    // Each node's container: the smallest one that holds it, and whether that comes from the
    // model (a substate in its state) rather than from the drawing. Two containers drawn on the
    // same bounds hold each other, so neither counts as holding the other.
    let mut from_model = vec![false; nodes.len()];
    for c in 0..nodes.len() {
        if !nodes[c].container {
            continue;
        }
        let state = scene
            .node(nodes[c].id)
            .filter(|n| matches!(n.figure, Figure::State { .. }))
            .and_then(|n| n.element);
        for id in scene::with_contents(model, &scene, &[nodes[c].id]) {
            let Some(&i) = index.get(&id) else { continue };
            if i == c {
                continue;
            }
            let element = scene.node(id).and_then(|n| n.element);
            let substate = state.zip(element).is_some_and(|(s, e)| model.is_ancestor(s, e));
            if !substate && nodes[i].rect == nodes[c].rect {
                continue;
            }
            let area = |k: usize| nodes[k].rect.width * nodes[k].rect.height;
            if nodes[i].parent.is_none_or(|p| area(c) < area(p)) {
                nodes[i].parent = Some(c);
                from_model[i] = substate;
            }
        }
    }
    // A node that reaches out of a container, such as a use case over the system boundary or a
    // fork bar across swimlanes, belongs to the one its middle lies in: it is tidied with what
    // that holds (which grows around it), not pushed out of it.
    let area = |r: &Rect| r.width * r.height;
    for i in 0..nodes.len() {
        let center = nodes[i].rect.center();
        let own = area(&nodes[i].rect);
        let within = (0..nodes.len())
            .filter(|&c| {
                c != i
                    && nodes[c].container
                    && area(&nodes[c].rect) > own
                    && nodes[c].rect.contains(center)
            })
            .min_by(|&a, &b| area(&nodes[a].rect).total_cmp(&area(&nodes[b].rect)));
        if let Some(c) = within
            && nodes[i].parent.is_none_or(|p| area(&nodes[c].rect) < area(&nodes[p].rect))
        {
            nodes[i].parent = Some(c);
            from_model[i] = false;
        }
    }
    // A substate drawn around its own state is held by the state in the model and holds it in
    // the drawing: the drawn container gives way, so that every walk up the containers ends.
    let mut parent: Vec<Option<usize>> = nodes.iter().map(|n| n.parent).collect();
    crate::layout::break_cycles(&mut parent, &from_model);
    for (n, p) in nodes.iter_mut().zip(parent) {
        n.parent = p;
    }
    // A state with regions keeps what its regions hold where it is: moving a vertex across a
    // separator would move it into another region.
    for i in 0..nodes.len() {
        let regions = view
            .get(nodes[i].id)
            .and_then(|p| p.regions())
            .is_some_and(|r| !r.separators.is_empty());
        if regions {
            for n in nodes.iter_mut().filter(|n| n.parent == Some(i)) {
                n.fixed = true;
            }
        }
    }
    // The container each node is tidied in: swimlanes are skipped, so that what lies in
    // neighboring lanes lines up and lines between lanes stay straight.
    let outer: Vec<Option<usize>> = (0..nodes.len())
        .map(|i| {
            let mut p = nodes[i].parent;
            while let Some(c) = p
                && nodes[c].lane
            {
                p = nodes[c].parent;
            }
            p
        })
        .collect();
    // What may move: everything, or the scope with what it holds.
    let movable: HashSet<Id> = match scope {
        None => nodes.iter().map(|n| n.id).collect(),
        Some(ids) => scene::with_contents(model, &scene, ids).into_iter().collect(),
    };
    // Lines between nodes, by the nodes they join.
    let edges: Vec<(Id, Id, Id)> = view
        .presentations()
        .iter()
        .filter_map(|p| match &p.shape {
            Shape::Edge { source, target, .. } if source != target => {
                let end = |id: &Id| carried.get(id).copied().unwrap_or(*id);
                Some((p.id, end(source), end(target)))
            }
            _ => None,
        })
        .collect();
    // Straight lines without bends: lining up their ends makes them horizontal or vertical. A
    // right-angled line runs straight wherever its ends face each other, as its ends slide along
    // the sides.
    let straight: HashSet<Id> = view
        .presentations()
        .iter()
        .filter(|p| match &p.shape {
            Shape::Edge { waypoints, .. } => {
                p.style.line_shape == LineShape::Line && !p.style.auto_route && waypoints.is_empty()
            }
            _ => false,
        })
        .map(|p| p.id)
        .collect();

    // Depth of each node: containers deeper inside first.
    let depth = |mut i: usize| {
        let mut d = 0;
        while let Some(p) = nodes[i].parent {
            d += 1;
            i = p;
        }
        d
    };
    let mut rects: Vec<Rect> = nodes.iter().map(|n| n.rect).collect();
    let mut groups: Vec<Option<usize>> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.container && !n.lane)
        .map(|(i, _)| Some(i))
        .collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.map_or(0, |i| depth(i) + 1)));
    groups.push(None);
    // The sibling among `members` that holds node `i`, if any.
    let sibling_of = |i: usize, parent: Option<usize>| {
        let mut k = i;
        loop {
            if outer[k] == parent {
                return Some(k);
            }
            k = outer[k]?;
        }
    };
    for group in groups {
        let members: Vec<usize> =
            (0..nodes.len()).filter(|&i| !nodes[i].lane && outer[i] == group).collect();
        if members.is_empty() {
            continue;
        }
        let slot: HashMap<usize, usize> =
            members.iter().enumerate().map(|(k, &i)| (i, k)).collect();
        let boxes: Vec<TidyBox> = members
            .iter()
            .map(|&i| TidyBox {
                rect: rects[i],
                fixed: nodes[i].fixed || !movable.contains(&nodes[i].id),
                whole_steps: nodes[i].container && nodes.iter().any(|n| n.parent == Some(i)),
            })
            .collect();
        let mut links = Vec::new();
        for &(edge, a, b) in &edges {
            if !straight.contains(&edge) {
                continue;
            }
            let (Some(&a), Some(&b)) = (index.get(&a), index.get(&b)) else { continue };
            let (Some(a), Some(b)) = (sibling_of(a, group), sibling_of(b, group)) else { continue };
            if a != b {
                links.push((slot[&a], slot[&b]));
            }
        }
        links.sort_unstable();
        links.dedup();
        let mut at = tidy_boxes(&boxes, &links);
        // What lay in a swimlane stays in it.
        for (k, &i) in members.iter().enumerate() {
            let Some(l) = nodes[i].parent.filter(|&l| nodes[l].lane) else { continue };
            let (lane, r) = (rects[l], rects[i]);
            if lane.contains_rect(&r) {
                at[k].x = at[k].x.clamp(lane.x, lane.right() - r.width);
                at[k].y = at[k].y.clamp(lane.y, lane.bottom() - r.height);
            }
        }
        for (k, &i) in members.iter().enumerate() {
            let (dx, dy) = (at[k].x - rects[i].x, at[k].y - rects[i].y);
            if dx.abs() < 0.01 && dy.abs() < 0.01 {
                continue;
            }
            // The node and everything inside it.
            for (j, r) in rects.iter_mut().enumerate() {
                let mut k2 = j;
                let inside = loop {
                    if k2 == i {
                        break true;
                    }
                    match nodes[k2].parent {
                        Some(p) => k2 = p,
                        None => break false,
                    }
                };
                if inside {
                    *r = r.translate(dx, dy);
                }
            }
        }
        // The container grows around what it holds.
        if let Some(c) = group
            && !nodes[c].fixed
        {
            let content = members.iter().map(|&i| rects[i]).reduce(|a, b| a.union(&b));
            if let Some(content) = content {
                let needed = Rect::from_corners(
                    Point::new(content.x - PADDING, content.y - HEADER),
                    Point::new(content.right() + PADDING, content.bottom() + PADDING),
                );
                let r = rects[c];
                // Only where something now reaches out of it: a container drawn by hand
                // keeps its size.
                if !(r.x <= content.x
                    && r.y <= content.y
                    && r.right() >= content.right()
                    && r.bottom() >= content.bottom())
                {
                    rects[c] = r.union(&needed);
                }
            }
        }
    }

    // New stored bounds: moved like the drawn ones, and grown by as much.
    let mut moves: Vec<(Id, Rect)> = Vec::new();
    let mut moved: Vec<Id> = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let (old, new) = (n.rect, rects[i]);
        if (old.x - new.x).abs() < 0.01
            && (old.y - new.y).abs() < 0.01
            && (old.width - new.width).abs() < 0.01
            && (old.height - new.height).abs() < 0.01
        {
            continue;
        }
        let Some(stored) = view.get(n.id).and_then(|p| p.bounds()) else { continue };
        let r = Rect::new(
            stored.x + new.x - old.x,
            stored.y + new.y - old.y,
            stored.width + new.width - old.width,
            stored.height + new.height - old.height,
        );
        moves.push((n.id, r));
        moved.push(n.id);
    }
    // Pins, ports and the like go with their node.
    for (&node, &host) in &carried {
        let Some(&h) = index.get(&host) else { continue };
        let (old, new) = (nodes[h].rect, rects[h]);
        if old == new {
            continue;
        }
        if let Some(stored) = view.get(node).and_then(|p| p.bounds()) {
            moves.push((node, stored.translate(new.x - old.x, new.y - old.y)));
        }
    }
    for &port in &ports {
        // A port goes with the container it lies on.
        let Some(r) = scene.node(port).map(|n| n.rect) else { continue };
        let host = (0..nodes.len())
            .filter(|&i| {
                nodes[i].container && nodes[i].rect.inflate(scene::PORT_SIZE).contains(r.center())
            })
            .min_by(|&a, &b| {
                (nodes[a].rect.width * nodes[a].rect.height)
                    .total_cmp(&(nodes[b].rect.width * nodes[b].rect.height))
            });
        let Some(h) = host else { continue };
        let (old, new) = (nodes[h].rect, rects[h]);
        if old.origin() == new.origin() {
            continue;
        }
        if let Some(stored) = view.get(port).and_then(|p| p.bounds()) {
            moves.push((port, stored.translate(new.x - old.x, new.y - old.y)));
        }
    }
    if moves.is_empty() {
        return Ok(Vec::new());
    }
    let shapes: HashMap<Id, (LineShape, bool)> = view
        .presentations()
        .iter()
        .map(|p| (p.id, (p.style.line_shape, p.style.auto_route)))
        .collect();
    // Bends of lines that are not routed again, between two nodes that both moved, move along
    // by as much as the two ends did on average, so the line keeps its course beside the nodes.
    let rerouted = |id: &Id| {
        kind != Some(DiagramKind::EntityRelationship)
            && shapes.get(id).is_some_and(|&(shape, auto)| auto || shape == LineShape::RightAngle)
    };
    let delta: HashMap<Id, Point> = moves
        .iter()
        .filter_map(|&(id, r)| {
            let old = view.get(id)?.bounds()?;
            Some((id, Point::new(r.x - old.x, r.y - old.y)))
        })
        .collect();
    let bends: Vec<(Id, Vec<Point>)> = view
        .presentations()
        .iter()
        .filter_map(|p| match &p.shape {
            Shape::Edge { source, target, waypoints, .. }
                if !waypoints.is_empty() && source != target && !rerouted(&p.id) =>
            {
                let (a, b) = (delta.get(source)?, delta.get(target)?);
                let (dx, dy) = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                Some((p.id, waypoints.iter().map(|w| Point::new(w.x + dx, w.y + dy)).collect()))
            }
            _ => None,
        })
        .collect();
    crate::edit::set_node_bounds(tx, diagram, &moves)?;
    for (line, points) in bends {
        tx.set_waypoints(diagram, line, points)?;
    }
    crate::layout::fit_frame_around(tx, diagram)?;
    // Right-angled lines at what moved are routed again; straight lines follow their ends.
    if kind != Some(DiagramKind::EntityRelationship) {
        let touched: HashSet<Id> = moves.iter().map(|m| m.0).collect();
        let lines: Vec<Id> = edges
            .iter()
            .filter(|(id, a, b)| {
                (touched.contains(a) || touched.contains(b))
                    && shapes
                        .get(id)
                        .is_some_and(|&(shape, auto)| auto || shape == LineShape::RightAngle)
            })
            .map(|e| e.0)
            .collect();
        if !lines.is_empty() {
            let direction = kind.map(crate::layout::default_direction).unwrap_or_default();
            crate::layout::reroute_lines(tx, diagram, &lines, direction)?;
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x: f32, y: f32, w: f32, h: f32) -> TidyBox {
        TidyBox { rect: Rect::new(x, y, w, h), fixed: false, whole_steps: false }
    }

    #[test]
    fn overlapping_boxes_move_apart_the_shorter_way() {
        let boxes = [b(0.0, 0.0, 100.0, 50.0), b(80.0, 10.0, 100.0, 50.0)];
        let at = tidy_boxes(&boxes, &[]);
        let (a, c) = (
            Rect::from_origin_size(at[0], boxes[0].rect.size()),
            Rect::from_origin_size(at[1], boxes[1].rect.size()),
        );
        assert!(a.right() + MIN_GAP <= c.x + 0.01, "{a:?} {c:?}");
        // Lined up by their tops, which were 10 apart.
        assert_eq!(a.y, c.y);
    }

    #[test]
    fn almost_aligned_boxes_line_up_on_the_grid() {
        let boxes =
            [b(3.0, 0.0, 100.0, 50.0), b(9.0, 120.0, 100.0, 50.0), b(301.0, 4.0, 80.0, 60.0)];
        let at = tidy_boxes(&boxes, &[]);
        assert_eq!(at[0].x, at[1].x);
        assert_eq!(at[0].x % GRID, 0.0);
        // The third one's top lines up with the first's.
        assert_eq!(at[0].y, at[2].y);
    }

    #[test]
    fn an_almost_straight_line_becomes_straight() {
        // Middles 25 apart: more than ALIGN, within STRAIGHTEN.
        let boxes = [b(0.0, 0.0, 100.0, 50.0), b(25.0, 150.0, 100.0, 50.0)];
        let at = tidy_boxes(&boxes, &[(0, 1)]);
        assert_eq!(at[0].x + 50.0, at[1].x + 50.0);
        let without = tidy_boxes(&boxes, &[]);
        assert_ne!(without[0].x, without[1].x);
    }

    #[test]
    fn gaps_in_a_row_even_out() {
        let boxes = [
            b(0.0, 0.0, 100.0, 50.0),
            b(160.0, 0.0, 100.0, 50.0),
            b(330.0, 0.0, 100.0, 50.0),
            b(490.0, 0.0, 100.0, 50.0),
        ];
        let at = tidy_boxes(&boxes, &[]);
        let gaps: Vec<f32> = at.windows(2).map(|w| w[1].x - w[0].x - 100.0).collect();
        assert!(gaps.iter().all(|&g| g == gaps[0]), "{gaps:?}");
    }

    #[test]
    fn a_fixed_box_stays_and_the_other_gives_way() {
        let boxes = [
            TidyBox { rect: Rect::new(0.0, 0.0, 100.0, 50.0), fixed: true, whole_steps: false },
            b(50.0, 5.0, 100.0, 50.0),
        ];
        let at = tidy_boxes(&boxes, &[]);
        assert_eq!(at[0], Point::new(0.0, 0.0));
        assert!(at[1].x >= 100.0 + MIN_GAP || at[1].y >= 50.0 + MIN_GAP, "{at:?}");
    }

    #[test]
    fn order_is_kept_and_nothing_overlaps() {
        // A crowded heap of boxes.
        let boxes: Vec<TidyBox> = (0..12)
            .map(|i| {
                b(
                    (i % 4) as f32 * 70.0 + (i as f32 * 7.0) % 13.0,
                    (i / 4) as f32 * 40.0,
                    90.0,
                    50.0,
                )
            })
            .collect();
        let at = tidy_boxes(&boxes, &[]);
        let rects: Vec<Rect> =
            at.iter().zip(&boxes).map(|(p, b)| Rect::from_origin_size(*p, b.rect.size())).collect();
        for (i, a) in rects.iter().enumerate() {
            for c in &rects[i + 1..] {
                assert!(
                    !(overlapping(interval(a, Axis::X), interval(c, Axis::X), MIN_GAP - 0.5)
                        && overlapping(interval(a, Axis::Y), interval(c, Axis::Y), MIN_GAP - 0.5)),
                    "{a:?} {c:?}"
                );
            }
        }
        // Left of stays left of within a row.
        for i in 0..11 {
            if i / 4 == (i + 1) / 4 {
                assert!(at[i].x < at[i + 1].x);
            }
        }
    }

    /// Whether any two boxes overlap (touching is fine).
    fn overlaps(at: &[Point], boxes: &[TidyBox]) -> Option<(usize, usize)> {
        let rects: Vec<Rect> =
            at.iter().zip(boxes).map(|(p, b)| Rect::from_origin_size(*p, b.rect.size())).collect();
        for (i, a) in rects.iter().enumerate() {
            for (j, c) in rects.iter().enumerate().skip(i + 1) {
                if overlapping(interval(a, Axis::X), interval(c, Axis::X), -0.5)
                    && overlapping(interval(a, Axis::Y), interval(c, Axis::Y), -0.5)
                {
                    return Some((i, j));
                }
            }
        }
        None
    }

    #[test]
    fn random_heaps_never_overlap() {
        // A small linear congruential generator, so the heaps are the same every time.
        let mut seed: u64 = 7;
        let mut next = move |m: f32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) * m
        };
        for case in 0..300 {
            let n = 3 + case % 14;
            let boxes: Vec<TidyBox> = (0..n)
                .map(|_| {
                    let w = 40.0 + next(120.0);
                    let h = 30.0 + next(80.0);
                    b(next(400.0), next(300.0), w, h)
                })
                .collect();
            let links: Vec<(usize, usize)> = (0..n / 2)
                .map(|_| (next(n as f32) as usize % n, next(n as f32) as usize % n))
                .collect();
            let at = tidy_boxes(&boxes, &links);
            assert_eq!(overlaps(&at, &boxes), None, "case {case}: {boxes:?} {links:?} -> {at:?}");
        }
    }

    /// Runs `f` on a thread of its own and returns its result, failing if it takes longer than
    /// a few seconds: a test of something that used to hang must not hang the test run.
    fn in_time<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        use std::sync::mpsc::{RecvTimeoutError, channel};
        let (send, receive) = channel();
        std::thread::spawn(move || send.send(f()));
        match receive.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => panic!("did not return within 30 s"),
            Err(RecvTimeoutError::Disconnected) => panic!("panicked"),
        }
    }

    /// Where `element` is drawn on `diagram`.
    fn drawn(model: &umlcraft_model::Model, diagram: Id, element: Id) -> Rect {
        let scene = scene::build_geometry(model, diagram, &scene::ApproxMeasure);
        scene.nodes.iter().find(|n| n.element == Some(element)).unwrap().rect
    }

    #[test]
    fn two_containers_drawn_on_the_same_bounds_do_not_hang() {
        use umlcraft_model::{Document, ElementData, ElementKind, Model};
        let (model, d, p, q, a) = in_time(|| {
            let measure = scene::ApproxMeasure;
            let mut doc = Document::new(Model::new("m"));
            let root = doc.model().root();
            let (d, p, q, a) = crate::edit::apply(&mut doc, "nodes", &measure, |tx| {
                let d = crate::edit::create_diagram(tx, root, DiagramKind::Class, "Classes")?;
                let p = tx.create(root, ElementData::new("P", ElementKind::Package))?;
                let q = tx.create(root, ElementData::new("Q", ElementKind::Package))?;
                let a =
                    tx.create(p, ElementData::new("A", ElementKind::Class(Default::default())))?;
                let bounds = Rect::new(100.0, 100.0, 300.0, 200.0);
                tx.add_node(d, Some(p), bounds)?;
                tx.add_node(d, Some(q), bounds)?;
                tx.add_node(d, Some(a), Rect::new(150.0, 170.0, 100.0, 50.0))?;
                Ok((d, p, q, a))
            })
            .unwrap();
            crate::edit::apply(&mut doc, "tidy", &measure, |tx| tidy(tx, d, None, &measure))
                .unwrap();
            (doc.model().clone(), d, p, q, a)
        });
        model.check().unwrap();
        let (p, q, a) = (drawn(&model, d, p), drawn(&model, d, q), drawn(&model, d, a));
        // Neither holds the other: they are moved apart, and the class stays in its package.
        assert!(!p.intersects(&q), "{p:?} {q:?}");
        assert!(p.contains_rect(&a), "{a:?} outside {p:?}");
    }

    #[test]
    fn a_substate_drawn_around_its_own_state_does_not_hang() {
        use umlcraft_model::{Document, ElementData, ElementKind, Model};
        let (model, d, outer, inner) = in_time(|| {
            let measure = scene::ApproxMeasure;
            let mut doc = Document::new(Model::new("m"));
            let root = doc.model().root();
            let (d, outer, inner) = crate::edit::apply(&mut doc, "nodes", &measure, |tx| {
                let d = crate::edit::create_diagram(tx, root, DiagramKind::StateMachine, "States")?;
                let machine = tx.model().get(d).unwrap().owner().unwrap();
                let state = |name| ElementData::new(name, ElementKind::State(Default::default()));
                let outer = tx.create(machine, state("Open"))?;
                let inner = tx.create(outer, state("Paid"))?;
                // The substate is drawn around the state it belongs to.
                tx.add_node(d, Some(outer), Rect::new(200.0, 200.0, 120.0, 60.0))?;
                tx.add_node(d, Some(inner), Rect::new(150.0, 150.0, 300.0, 200.0))?;
                // Two states beside them that overlap, so that Tidy moves something.
                let closed = tx.create(machine, state("Closed"))?;
                let done = tx.create(machine, state("Done"))?;
                tx.add_node(d, Some(closed), Rect::new(600.0, 150.0, 100.0, 50.0))?;
                tx.add_node(d, Some(done), Rect::new(620.0, 160.0, 100.0, 50.0))?;
                Ok((d, outer, inner))
            })
            .unwrap();
            crate::edit::apply(&mut doc, "tidy", &measure, |tx| tidy(tx, d, None, &measure))
                .unwrap();
            (doc.model().clone(), d, outer, inner)
        });
        model.check().unwrap();
        // The substate keeps its state as container, which grows around it.
        let (outer, inner) = (drawn(&model, d, outer), drawn(&model, d, inner));
        assert!(outer.contains_rect(&inner), "{inner:?} outside {outer:?}");
    }
}
