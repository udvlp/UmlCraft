//! Placing boxes by constrained stress majorization (after Dwyer, Koren and Marriott,
//! *IPSep-CoLa: An Incremental Procedure for Separation Constraint Layout of Graphs*, 2006).
//!
//! Every pair of connected boxes wants its centers as far apart as their distance in the
//! graph, where each edge asks for its own length between the two boxes. The positions are
//! improved one box at a time (the localized majorization of Gansner, Koren and North,
//! *Graph Drawing by Stress Majorization*, 2004) and after each round projected onto the
//! separation constraints: a general stays above its specifics, and once the picture has
//! settled, boxes that overlap are pushed apart along the axis where that costs least, keeping
//! their order. A pull toward each box's start keeps a picture close to where it was.
//!
//! The result depends only on the input: no randomness, a fixed number of rounds.

use std::collections::HashSet;

use umlcraft_model::{Point, Size};

/// Which axis a separation runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/// An edge between two boxes (indices) that wants `gap` of room between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub gap: f32,
    /// How much the edge counts; 1 for a drawn line, less for a relation the diagram draws no
    /// line for.
    pub weight: f32,
}

/// `upper` before `lower` along `axis`, with at least `gap` between their boxes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Separation {
    pub upper: usize,
    pub lower: usize,
    pub axis: Axis,
    pub gap: f32,
}

/// The centers of `a` and `b` in line along `axis`: the same x for [`Axis::X`] (one above the
/// other), the same y for [`Axis::Y`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alignment {
    pub a: usize,
    pub b: usize,
    pub axis: Axis,
}

/// What to lay out: box sizes, where they start (centers), the edges and the constraints.
#[derive(Clone, Debug, Default)]
pub struct Problem {
    pub sizes: Vec<Size>,
    pub start: Vec<Point>,
    pub links: Vec<Link>,
    pub separations: Vec<Separation>,
    pub alignments: Vec<Alignment>,
    /// How strongly each box is pulled back to its start: 0 lets it go anywhere.
    pub pin: f32,
    /// Room kept between boxes that would overlap.
    pub clearance: f32,
}

/// Rounds of majorization before overlaps are looked at, and after.
const ROUNDS: usize = 120;
const OVERLAP_ROUNDS: usize = 60;
/// Passes over the constraints in each projection.
const PROJECTIONS: usize = 40;
/// Pairs further apart in the graph than this many average edges barely pull.
const FAR: f32 = 6.0;

/// The centers of the boxes of `p`, each connected part laid out on its own where it started.
pub fn solve(p: &Problem) -> Vec<Point> {
    let n = p.sizes.len();
    if n == 0 {
        return Vec::new();
    }
    // A weak link counts at its own length (see `distances`).
    let distance = distances(p);
    // The two ends of a weak link (and no stronger one) pull less.
    let strong: HashSet<(usize, usize)> =
        p.links.iter().filter(|m| m.weight >= 1.0).map(|m| (m.a.min(m.b), m.a.max(m.b))).collect();
    let mut pull = vec![1.0f32; n * n];
    for l in p.links.iter().filter(|l| l.a != l.b && l.weight > 0.0 && l.weight < 1.0) {
        if !strong.contains(&(l.a.min(l.b), l.a.max(l.b))) {
            for (i, j) in [(l.a, l.b), (l.b, l.a)] {
                pull[i * n + j] = l.weight;
            }
        }
    }
    let mut x: Vec<f32> = p.start.iter().map(|q| q.x).collect();
    let mut y: Vec<f32> = p.start.iter().map(|q| q.y).collect();
    // Weights after Kamada and Kawai: near pairs count most; unconnected pairs not at all.
    let mean_edge = {
        let lengths: Vec<f32> = p.links.iter().map(|l| ideal(p, l)).collect();
        if lengths.is_empty() { 100.0 } else { lengths.iter().sum::<f32>() / lengths.len() as f32 }
    };
    let weight = |i: usize, j: usize| {
        let d = distance[i * n + j];
        if !d.is_finite() || d <= 0.0 || d > FAR * mean_edge {
            0.0
        } else {
            pull[i * n + j] / (d * d)
        }
    };
    let mut separations = p.separations.clone();
    let lines = Lines::new(n, &p.alignments);
    project(p, &mut x, &mut y, &separations, &lines);
    for round in 0..ROUNDS + OVERLAP_ROUNDS {
        for i in 0..n {
            let (mut sx, mut sy, mut sw) = (0.0f32, 0.0f32, 0.0f32);
            for j in 0..n {
                if i == j {
                    continue;
                }
                let w = weight(i, j);
                if w == 0.0 {
                    continue;
                }
                let (dx, dy) = (x[i] - x[j], y[i] - y[j]);
                let norm = (dx * dx + dy * dy).sqrt();
                let d = distance[i * n + j];
                // Coincident boxes: push apart along a fixed direction that depends on the pair.
                let (ux, uy) = if norm < 1e-3 {
                    let a = (i * 7 + j * 13) as f32;
                    (a.cos(), a.sin())
                } else {
                    (dx / norm, dy / norm)
                };
                sx += w * (x[j] + d * ux);
                sy += w * (y[j] + d * uy);
                sw += w;
            }
            if p.pin > 0.0 {
                let w = p.pin * sw.max(1e-6);
                sx += w * p.start[i].x;
                sy += w * p.start[i].y;
                sw += w;
            }
            if sw > 0.0 {
                x[i] = sx / sw;
                y[i] = sy / sw;
            }
        }
        // Overlaps as they are now, after IPSep-CoLa: the ones of earlier rounds are dropped,
        // so that boxes may still pass each other while the picture settles.
        if round >= ROUNDS {
            separations.truncate(p.separations.len());
            add_overlaps(p, &x, &y, &mut separations, &lines);
        }
        project(p, &mut x, &mut y, &separations, &lines);
    }
    separations.truncate(p.separations.len());
    // Last, overlaps among all boxes, without pulling them together again.
    for _ in 0..PROJECTIONS {
        add_overlaps(p, &x, &y, &mut separations, &lines);
        project(p, &mut x, &mut y, &separations, &lines);
    }
    (0..n).map(|i| Point::new(x[i], y[i])).collect()
}

/// The length an edge asks for between the centers of its boxes: its gap and half of each box
/// along the way the edge runs, as far as known (the mean of across and down).
fn ideal(p: &Problem, l: &Link) -> f32 {
    let (a, b) = (p.sizes[l.a], p.sizes[l.b]);
    let across = (a.width + b.width) / 2.0;
    let down = (a.height + b.height) / 2.0;
    let (dx, dy) = (p.start[l.b].x - p.start[l.a].x, p.start[l.b].y - p.start[l.a].y);
    // The way the edge runs at the start decides which half counts more.
    let norm = (dx * dx + dy * dy).sqrt();
    let reach = if norm < 1.0 {
        (across + down) / 2.0
    } else {
        // A ray from the center leaves a box where it first meets a side.
        let (cx, cy) = ((dx / norm).abs(), (dy / norm).abs());
        (across / cx.max(1e-3)).min(down / cy.max(1e-3))
    };
    reach + l.gap
}

/// Shortest distances between all pairs along the links (`n * n`, infinite between parts).
fn distances(p: &Problem) -> Vec<f32> {
    let n = p.sizes.len();
    let mut next: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for l in &p.links {
        if l.a == l.b || l.weight <= 0.0 {
            continue;
        }
        // A weak link counts at its own length: longer, it would push a box hanging on it away
        // from everything else, which its own end, pulling less, cannot hold against.
        let d = ideal(p, l);
        next[l.a].push((l.b, d));
        next[l.b].push((l.a, d));
    }
    all_pairs(&next)
}

/// Shortest distances between all pairs of the nodes of a graph given by its neighbours and
/// the lengths to them (`n * n`, row by row; infinite between parts).
pub(crate) fn all_pairs(next: &[Vec<(usize, f32)>]) -> Vec<f32> {
    let n = next.len();
    let mut all = vec![f32::INFINITY; n * n];
    for s in 0..n {
        let row = &mut all[s * n..(s + 1) * n];
        row[s] = 0.0;
        let mut done = vec![false; n];
        // Dense Dijkstra: the graphs are small.
        loop {
            let mut best = None;
            for v in 0..n {
                if !done[v] && row[v].is_finite() && best.is_none_or(|b: usize| row[v] < row[b]) {
                    best = Some(v);
                }
            }
            let Some(u) = best else { break };
            done[u] = true;
            for &(v, d) in &next[u] {
                if row[u] + d < row[v] {
                    row[v] = row[u] + d;
                }
            }
        }
    }
    all
}

/// Sets of indices joined pairwise (union-find). The smallest index of a set stands for it.
pub(crate) struct DisjointSet(Vec<usize>);

impl DisjointSet {
    /// `n` indices, each a set of its own.
    pub(crate) fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    /// The smallest index in the set of `i`.
    pub(crate) fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    /// Joins the sets of `a` and `b`.
    pub(crate) fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        self.0[ra.max(rb)] = ra.min(rb);
    }

    /// The sets, each in ascending order, in the order of their smallest index.
    pub(crate) fn sets(&mut self) -> Vec<Vec<usize>> {
        let mut sets: Vec<Vec<usize>> = Vec::new();
        let mut index = vec![usize::MAX; self.0.len()];
        for i in 0..self.0.len() {
            let root = self.find(i);
            if index[root] == usize::MAX {
                index[root] = sets.len();
                sets.push(Vec::new());
            }
            sets[index[root]].push(i);
        }
        sets
    }
}

/// Adds a separation for each pair of boxes that overlap (with the clearance), along the axis
/// where they overlap least, in the order they have.
fn add_overlaps(
    p: &Problem,
    x: &[f32],
    y: &[f32],
    separations: &mut Vec<Separation>,
    lines: &Lines,
) {
    let n = p.sizes.len();
    let gap = p.clearance;
    let known: HashSet<(usize, usize)> =
        separations.iter().map(|s| (s.upper.min(s.lower), s.upper.max(s.lower))).collect();
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (p.sizes[i], p.sizes[j]);
            let ox = (a.width + b.width) / 2.0 + gap - (x[i] - x[j]).abs();
            let oy = (a.height + b.height) / 2.0 + gap - (y[i] - y[j]).abs();
            if ox <= 0.01 || oy <= 0.01 {
                continue;
            }
            if known.contains(&(i, j)) {
                continue;
            }
            // Boxes in one column can only part up and down, in one row only sideways.
            let by_x = if lines.together(Axis::X, i, j) {
                false
            } else if lines.together(Axis::Y, i, j) {
                true
            } else {
                ox <= oy
            };
            let (axis, first) = if by_x {
                (Axis::X, if x[i] <= x[j] { (i, j) } else { (j, i) })
            } else {
                (Axis::Y, if y[i] <= y[j] { (i, j) } else { (j, i) })
            };
            separations.push(Separation { upper: first.0, lower: first.1, axis, gap });
        }
    }
}

/// Moves the boxes as little as it takes to meet the separations: each violated one pushes its
/// two boxes apart by halves, over and over (Gauss-Seidel projection).
fn project(p: &Problem, x: &mut [f32], y: &mut [f32], separations: &[Separation], lines: &Lines) {
    for _ in 0..PROJECTIONS {
        let mut worst = lines.apply(x, y);
        for s in separations {
            let (pos, half) = match s.axis {
                Axis::X => (&mut *x, (p.sizes[s.upper].width + p.sizes[s.lower].width) / 2.0),
                Axis::Y => (&mut *y, (p.sizes[s.upper].height + p.sizes[s.lower].height) / 2.0),
            };
            let short = pos[s.upper] + half + s.gap - pos[s.lower];
            if short > 0.0 {
                pos[s.upper] -= short / 2.0;
                pos[s.lower] += short / 2.0;
                worst = worst.max(short);
            }
        }
        if worst < 0.5 {
            break;
        }
    }
}

/// The alignments as groups of boxes in one column (x) and in one row (y).
struct Lines {
    /// For each axis, the group of each box.
    group: [Vec<usize>; 2],
    /// For each axis, the groups with more than one box.
    members: [Vec<Vec<usize>>; 2],
}

impl Lines {
    fn new(n: usize, alignments: &[Alignment]) -> Self {
        let mut sets = [DisjointSet::new(n), DisjointSet::new(n)];
        for a in alignments {
            sets[a.axis as usize].union(a.a, a.b);
        }
        let group = sets.each_mut().map(|s| (0..n).map(|i| s.find(i)).collect());
        let members = sets.map(|mut s| s.sets().into_iter().filter(|m| m.len() > 1).collect());
        Self { group, members }
    }

    fn together(&self, axis: Axis, a: usize, b: usize) -> bool {
        self.group[axis as usize][a] == self.group[axis as usize][b]
    }

    /// Puts each group on the mean of its members; returns the largest move.
    fn apply(&self, x: &mut [f32], y: &mut [f32]) -> f32 {
        let mut worst = 0.0f32;
        for (axis, pos) in [(0, &mut *x), (1, &mut *y)] {
            for m in &self.members[axis] {
                let mean = m.iter().map(|&i| pos[i]).sum::<f32>() / m.len() as f32;
                for &i in m {
                    worst = worst.max((pos[i] - mean).abs());
                    pos[i] = mean;
                }
            }
        }
        worst
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(n: usize) -> Vec<Size> {
        vec![Size::new(100.0, 60.0); n]
    }

    fn overlap(p: &Problem, c: &[Point]) -> bool {
        (0..c.len()).any(|i| {
            (i + 1..c.len()).any(|j| {
                (c[i].x - c[j].x).abs() < (p.sizes[i].width + p.sizes[j].width) / 2.0 - 0.5
                    && (c[i].y - c[j].y).abs() < (p.sizes[i].height + p.sizes[j].height) / 2.0 - 0.5
            })
        })
    }

    /// A chain pulled out of one heap comes apart with its links near their length.
    #[test]
    fn a_chain_unfolds() {
        let p = Problem {
            sizes: boxes(4),
            start: vec![Point::new(0.0, 0.0); 4],
            links: (0..3).map(|i| Link { a: i, b: i + 1, gap: 40.0, weight: 1.0 }).collect(),
            clearance: 20.0,
            ..Default::default()
        };
        let c = solve(&p);
        assert!(!overlap(&p, &c), "{c:?}");
        for i in 0..3 {
            let d = ((c[i].x - c[i + 1].x).powi(2) + (c[i].y - c[i + 1].y).powi(2)).sqrt();
            assert!(d > 80.0 && d < 220.0, "{i}: {d} {c:?}");
        }
    }

    /// A general stays above its specifics whatever the edges pull.
    #[test]
    fn separations_hold() {
        let mut start = vec![Point::new(0.0, 200.0), Point::new(-80.0, 0.0), Point::new(80.0, 0.0)];
        start[0].y = 200.0;
        let p = Problem {
            sizes: boxes(3),
            start,
            links: vec![
                Link { a: 0, b: 1, gap: 60.0, weight: 1.0 },
                Link { a: 0, b: 2, gap: 60.0, weight: 1.0 },
            ],
            separations: vec![
                Separation { upper: 0, lower: 1, axis: Axis::Y, gap: 60.0 },
                Separation { upper: 0, lower: 2, axis: Axis::Y, gap: 60.0 },
            ],
            clearance: 20.0,
            ..Default::default()
        };
        let c = solve(&p);
        assert!(c[0].y + 60.0 + 60.0 <= c[1].y + 0.5, "{c:?}");
        assert!(c[0].y + 60.0 + 60.0 <= c[2].y + 0.5, "{c:?}");
        assert!(!overlap(&p, &c), "{c:?}");
    }

    /// The same input gives the same output.
    #[test]
    fn deterministic() {
        let p = Problem {
            sizes: boxes(5),
            start: (0..5).map(|i| Point::new(i as f32 * 10.0, 0.0)).collect(),
            links: vec![
                Link { a: 0, b: 1, gap: 40.0, weight: 1.0 },
                Link { a: 1, b: 2, gap: 40.0, weight: 1.0 },
                Link { a: 2, b: 0, gap: 40.0, weight: 1.0 },
                Link { a: 3, b: 4, gap: 40.0, weight: 0.3 },
                Link { a: 4, b: 0, gap: 40.0, weight: 1.0 },
            ],
            clearance: 20.0,
            ..Default::default()
        };
        assert_eq!(solve(&p), solve(&p));
    }
}
