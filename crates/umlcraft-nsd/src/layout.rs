//! Where Structorizer puts every element, in whole pixels, worked out from its images.
//!
//! Layout runs in two passes: `measure` finds each element's natural size from the inside out,
//! once, into a tree of sizes ([`Measured`]); `place` hands every element its box, which may be larger than its natural size: a sequence
//! is stretched to the width of its parent and its last element takes up spare height (the
//! branches of a structured last element take it in turn). A box is given by its lines: an
//! element at `x` of width `w` draws its left line at `x` and its right line at `x + w`, which
//! is the left line of its neighbour.

use crate::create::Keywords;
use crate::metrics::Metrics;
use crate::model::{Diagram, Element, ElementKind, RootKind, RootStyle, Sequence};
use crate::path::{Selection, Slot};

/// Space around texts and in the diagram's frame (Structorizer's `E_PADDING` at 12 px).
pub const PADDING: i32 = 20;
/// The width and height of the box that stands for an empty sequence (`∅`).
pub const EMPTY: (i32, i32) = (40, 33);
/// Case elements with more branches than this draw single simple elements turned by 90°.
pub const ROTATE_ABOVE: usize = 8;
/// The width of the bar on the left of loops and of the bands of forever loops.
const BAR: i32 = 19;
/// The height of the bottom band of forever loops, try and parallel elements.
const BAND: i32 = 20;
/// The rows of try elements: indents of the bodies.
const TRY_INDENT: i32 = 20;
const CATCH_INDENT: i32 = 40;
/// Parallel elements are at least this wide.
const PARALLEL_MIN: i32 = 31;
/// The first baseline of an alternative's condition below its top line.
pub const COND_BASELINE: i32 = 19;
/// The baseline of an alternative's branch labels above the bottom line of its head.
pub const LABEL_BASELINE: i32 = 10;
/// The least room between a branch label and the diagonal above it.
const LABEL_GAP: i32 = 3;
/// The least room between a line of an alternative's condition and a diagonal, measured at
/// right angles to the diagonal.
pub const COND_GAP: i32 = 2;

/// Where a condition line `w` wide may start so that its bottom corners at `depth` below the
/// top of an alternative's head stay `COND_GAP` clear of both diagonals: the least and the
/// greatest x, for a head from `left` to `right`, `head` high, with its diagonals meeting at
/// `split`. The least is greater than the greatest where the line does not fit there.
pub fn condition_room(
    left: i32,
    right: i32,
    split: i32,
    head: i32,
    depth: i32,
    w: i32,
) -> (i32, i32) {
    let head = f64::from(head.max(1));
    let t = f64::from(depth) / head;
    let gap = f64::from(COND_GAP);
    // A clearance at right angles to a diagonal that runs `run` across the head's height.
    let across = |run: i32| gap * (1.0 + (f64::from(run) / head).powi(2)).sqrt();
    let lo = f64::from(left) + f64::from(split - left) * t + across(split - left);
    let hi = f64::from(right) - f64::from(right - split) * t - across(right - split);
    (lo.ceil() as i32, hi.floor() as i32 - w)
}
/// The include list above the title: its box's top and the space below it (its height and
/// caption width depend on the platform's small font, `Metrics::includes`).
pub const INCLUDES: (i32, i32) = (20, 10);
/// Case heads: the diagonal ends this far above the head's bottom line.
pub const CASE_LABELS: i32 = 24;

/// A box in pixels, by its lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// Where an element is: alternating element and branch indices from the diagram's children,
/// `[2]` the third element, `[2, 1, 0]` the first element in the second branch of that one.
pub type Path = Vec<usize>;

/// The geometry of one element beyond its box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Instructions, calls and jumps; `rotated` in case elements with many branches.
    Plain {
        rotated: bool,
    },
    /// The head's height and the x of the line between the branches.
    Alternative {
        head: i32,
        split: i32,
    },
    /// The head's height, the left x of each shown branch's column and where the diagonal
    /// turns (`x` of the default column, or the right line without one).
    Case {
        head: i32,
        columns: Vec<i32>,
        apex: i32,
        default: bool,
    },
    /// While and for loops: the head's height.
    Head {
        head: i32,
    },
    /// Repeat loops: the y of the footer's top line.
    Foot {
        foot: i32,
    },
    Forever,
    /// The y of the label rows (try, catch, finally) and of the bottom band.
    Try {
        rows: Vec<i32>,
        band: i32,
    },
    /// The left x of each branch's column.
    Parallel {
        columns: Vec<i32>,
    },
}

/// A laid-out sequence (the diagram's body or a branch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeqBox {
    pub rect: Rect,
    /// Its elements, or none for an empty sequence (drawn as `∅`).
    pub elements: Vec<ElementBox>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementBox {
    pub path: Path,
    pub kind: ElementKind,
    pub rect: Rect,
    pub shape: Shape,
    /// One per branch Structorizer draws (a case element without default hides its last).
    pub branches: Vec<SeqBox>,
}

/// A whole diagram laid out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The image: the frame from (0, 0).
    pub size: (i32, i32),
    /// The frame's height down to the body's top line (title area).
    pub header: i32,
    pub body: SeqBox,
}

/// What [`Layout::spot`] finds at a point.
enum Spot<'a> {
    /// An empty sequence, at its path.
    Empty(Path),
    /// An element, `index` in the sequence at `seq`.
    Element { seq: Path, index: usize, element: &'a ElementBox },
}

impl Layout {
    pub fn of(diagram: &Diagram, m: &Metrics) -> Layout {
        Layouter { m, labels: Keywords::of(diagram).branch_labels() }.diagram(diagram)
    }

    /// What a click at a point selects: the innermost element, an empty branch (a try's
    /// missing `finally` in its bottom band), or the diagram itself in its frame and title.
    pub fn hit(&self, x: i32, y: i32) -> Option<Selection> {
        match self.spot(x, y) {
            Some(Spot::Empty(path)) => Some(Selection::Empty(path)),
            Some(Spot::Element { element, .. }) => Some(Selection::element(&element.path)),
            None => {
                (0..=self.size.0).contains(&x).then_some(())?;
                (0..=self.size.1).contains(&y).then_some(Selection::Root)
            }
        }
    }

    /// Where something dropped at a point goes: before an element when the point is in its
    /// upper half (outside its branches), after it in the lower half, into an empty branch,
    /// into a try's missing `finally` in its bottom band.
    pub fn slot_at(&self, x: i32, y: i32) -> Option<Slot> {
        match self.spot(x, y) {
            Some(Spot::Empty(seq)) => Some(Slot { seq, index: 0 }),
            Some(Spot::Element { seq, index, element }) => {
                let after = y >= element.rect.y + element.rect.h / 2;
                Some(Slot { seq, index: index + usize::from(after) })
            }
            None => {
                let inside = (0..=self.size.0).contains(&x) && (0..=self.size.1).contains(&y);
                inside.then(|| {
                    let end = if y < self.body.rect.y { 0 } else { self.body.elements.len() };
                    Slot { seq: Vec::new(), index: end }
                })
            }
        }
    }

    /// The innermost thing of the body at a point: an empty sequence (also a try's missing
    /// `finally` in its bottom band) or an element outside its branches.
    fn spot(&self, x: i32, y: i32) -> Option<Spot<'_>> {
        fn find(seq: &SeqBox, path: Path, x: i32, y: i32) -> Option<Spot<'_>> {
            if seq.elements.is_empty() {
                return seq.rect.contains(x, y).then_some(Spot::Empty(path));
            }
            let (index, e) =
                seq.elements.iter().enumerate().find(|(_, e)| e.rect.contains(x, y))?;
            e.branches
                .iter()
                .enumerate()
                .find_map(|(b, s)| find(s, branch_path(&e.path, b), x, y))
                .or_else(|| {
                    finally_band(e)
                        .filter(|band| band.contains(x, y))
                        .map(|_| Spot::Empty(branch_path(&e.path, 2)))
                })
                .or(Some(Spot::Element { seq: path, index, element: e }))
        }
        find(&self.body, Vec::new(), x, y)
    }

    /// The box of the element at `path` (an odd-length path).
    pub fn element(&self, path: &[usize]) -> Option<&ElementBox> {
        let (last, seq) = path.split_last()?;
        self.sequence(seq)?.elements.get(*last)
    }

    /// The box of the sequence at `seq` (an even-length path; the body for `[]`).
    pub fn sequence(&self, seq: &[usize]) -> Option<&SeqBox> {
        crate::path::descend(&self.body, seq, |s, e, b| s.elements.get(e)?.branches.get(b))
    }

    /// Where the empty `finally` at `seq` (`[.., try, 2]`) would go, which is not drawn, as
    /// in Structorizer: the bottom band of its try element.
    pub fn hidden_finally(&self, seq: &[usize]) -> Option<Rect> {
        let (&branch, owner) = seq.split_last()?;
        if branch != 2 {
            return None;
        }
        finally_band(self.element(owner)?)
    }
}

/// The bottom band of a try element without a `finally`, between its side lines: where a
/// selected empty `finally` shows and where dropped elements go into it.
fn finally_band(e: &ElementBox) -> Option<Rect> {
    match e.shape {
        Shape::Try { band, .. } if e.branches.len() == 2 => Some(Rect::new(
            e.rect.x + TRY_INDENT,
            band,
            e.rect.w - 2 * TRY_INDENT,
            e.rect.bottom() - band,
        )),
        _ => None,
    }
}

fn branch_path(element: &[usize], branch: usize) -> Path {
    let mut p = element.to_vec();
    p.push(branch);
    p
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Size {
    w: i32,
    h: i32,
}

/// The natural size of a sequence or element and those of its parts: the elements of a
/// sequence, the branches of an element. Placing reads it instead of measuring a subtree again
/// on every level.
struct Measured {
    size: Size,
    parts: Vec<Measured>,
}

struct Layouter<'a> {
    m: &'a Metrics,
    /// The labels of an alternative's branches (`T` and `F`, or `ja` and `nein`).
    labels: (&'static str, &'static str),
}

/// Lines of `e`'s text and the widest one.
fn text_of(m: &Metrics, e: &Element) -> (usize, i32) {
    let lines = e.text();
    (lines.len(), m.max_width(&lines, false))
}

fn forever_size(branches: &[Measured]) -> Size {
    let body = branches[0].size;
    Size { w: body.w + PADDING, h: PADDING + body.h + BAND }
}

fn parallel_size(branches: &[Measured]) -> Size {
    let w = (branches.iter().map(|b| b.size.w).sum::<i32>() + 1).max(PARALLEL_MIN);
    let h = branches.iter().map(|b| b.size.h).max().unwrap_or(EMPTY.1);
    Size { w, h: BAND + h + BAND }
}

/// Java's `Math.round` of `a / b` for positive numbers.
fn round_div(a: i64, b: i64) -> i32 {
    ((2 * a + b) / (2 * b)) as i32
}

/// The case lines: discriminator, then one per branch; `%` as the last means no default.
pub(crate) fn case_parts(e: &Element) -> (String, Vec<String>, bool) {
    let mut lines = e.text();
    if lines.is_empty() {
        lines.push(String::new());
    }
    let discriminator = lines.remove(0);
    let default = lines.last().is_none_or(|l| l.trim() != "%");
    (discriminator, lines, default)
}

impl Layouter<'_> {
    fn line(&self) -> i32 {
        self.m.line()
    }

    /// The height of a box holding `n` lines of text.
    fn text_box(&self, n: usize) -> i32 {
        PADDING + self.line() * n as i32
    }

    fn diagram(&self, d: &Diagram) -> Layout {
        let title = d.text();
        let n = title.len().max(1) as i32;
        let title_w = self.m.title_width(&title);
        let measured = self.measure_sequence(&d.children, false);
        let body = measured.size;
        let framed = d.style() == RootStyle::Nice;
        let includes = if d.header("includeList").is_some_and(|l| !l.is_empty()) {
            self.m.includes().height + INCLUDES.1
        } else {
            0
        };
        if framed {
            let header = includes + PADDING + self.m.title_line() * n + PADDING;
            let mut w = (title_w + 2 * PADDING).max(body.w + 2 * PADDING);
            if includes > 0 {
                // The list's caption in its small font with the box's margins.
                w = w.max(self.m.includes().caption + 26 + 2 * PADDING);
            }
            let body_rect = Rect::new(PADDING, header, w - 2 * PADDING, body.h);
            let body = self.place_sequence(&d.children, &measured, body_rect, &[], false);
            Layout { size: (w, header + body_rect.h + PADDING), header, body }
        } else {
            // Unframed: a grey head over the body, which fills the width.
            let header = self.m.title_line() * n + PADDING;
            let w = body.w.max(title_w + PADDING);
            let body_rect = Rect::new(0, header, w, body.h);
            let body = self.place_sequence(&d.children, &measured, body_rect, &[], false);
            let margin = if d.kind() == RootKind::Program { 0 } else { 10 };
            Layout { size: (w, header + body_rect.h + margin), header, body }
        }
    }

    // ---- natural sizes ----

    /// A sequence's natural size with its elements'; `rotate` in a case with many branches.
    fn measure_sequence(&self, seq: &Sequence, rotate: bool) -> Measured {
        if seq.elements.is_empty() {
            return Measured { size: Size { w: EMPTY.0, h: EMPTY.1 }, parts: Vec::new() };
        }
        let one = rotate && seq.elements.len() == 1;
        let parts: Vec<Measured> = seq.elements.iter().map(|e| self.measure(e, one)).collect();
        let w = parts.iter().map(|p| p.size.w).max().unwrap_or(0);
        let h = parts.iter().map(|p| p.size.h).sum();
        Measured { size: Size { w, h }, parts }
    }

    /// An element's natural size with its branches'.
    fn measure(&self, e: &Element, rotate: bool) -> Measured {
        let rotate_branches = e.kind == ElementKind::Case && e.branches.len() > ROTATE_ABOVE;
        let parts: Vec<Measured> =
            e.branches.iter().map(|b| self.measure_sequence(b, rotate_branches)).collect();
        let size = self.element_size(e, rotate, &parts);
        Measured { size, parts }
    }

    /// The unturned size of an instruction, call or jump.
    fn plain_size(&self, e: &Element) -> Size {
        let (n, tw) = text_of(self.m, e);
        let extra = match e.kind {
            ElementKind::Call => 2 * PADDING,
            ElementKind::Jump => PADDING + PADDING / 2,
            _ => PADDING,
        };
        Size { w: tw + extra, h: self.text_box(n) }
    }

    // Laying out recurses once per level of nesting. Each kind is sized and placed in a
    // function of its own, so that a level costs only the stack that kind needs (an unoptimized
    // build gives every local of a function its own slot).

    /// An element's natural size from the sizes of its `branches`.
    fn element_size(&self, e: &Element, rotate: bool, branches: &[Measured]) -> Size {
        match e.kind {
            ElementKind::Instruction | ElementKind::Call | ElementKind::Jump => {
                self.turned_size(e, rotate)
            }
            ElementKind::Alternative => self.alternative_size(e, branches),
            ElementKind::Case => self.case_size(e, branches),
            ElementKind::For | ElementKind::While | ElementKind::Repeat => {
                self.loop_size(e, branches)
            }
            ElementKind::Forever => forever_size(branches),
            ElementKind::Try => self.try_size(e, branches),
            ElementKind::Parallel => parallel_size(branches),
        }
    }

    /// An instruction, call or jump, turned in a case with many branches where that makes it
    /// narrower.
    fn turned_size(&self, e: &Element, rotate: bool) -> Size {
        let s = self.plain_size(e);
        if rotate && s.h < s.w {
            // Only the text turns: the bars of a call and the point of a jump keep their room
            // across, as Structorizer draws them.
            let (_, tw) = text_of(self.m, e);
            let sides = s.w - tw - PADDING;
            Size { w: s.h + sides, h: tw + PADDING }
        } else {
            s
        }
    }

    fn alternative_size(&self, e: &Element, branches: &[Measured]) -> Size {
        let (head, min_w, l, r) = self.alternative_parts(e, branches);
        Size { w: min_w.max(l.w + r.w), h: head + l.h.max(r.h) }
    }

    fn case_size(&self, e: &Element, branches: &[Measured]) -> Size {
        let (columns, head, w, _) = self.case_columns(e, branches);
        let h = columns.iter().map(|(_, s)| s.h).max().unwrap_or(0);
        Size { w, h: head + h }
    }

    /// For, while and repeat loops: the text above the body, or below it (repeat).
    fn loop_size(&self, e: &Element, branches: &[Measured]) -> Size {
        let (n, tw) = text_of(self.m, e);
        let body = branches[0].size;
        Size { w: (tw + PADDING).max(body.w + PADDING), h: self.text_box(n) + body.h }
    }

    fn try_size(&self, e: &Element, branches: &[Measured]) -> Size {
        let (rows, w) = self.try_parts(e, branches);
        Size { w, h: rows.iter().sum::<i32>() + BAND }
    }

    /// Head height, the head's minimum width (the condition fits into the triangle) and the
    /// branches' sizes (of `branches`), at least as wide as their labels need.
    fn alternative_parts(&self, e: &Element, branches: &[Measured]) -> (i32, i32, Size, Size) {
        let (n, _) = text_of(self.m, e);
        let head = self.line() * n.max(1) as i32 + 2 * PADDING - 1;
        // Each line of the condition fits between the diagonals at its baseline (19 px below
        // the top for the first, a line further for each next), as Structorizer has it; the
        // drawing moves a line that would touch a diagonal clear of it (`condition_x`).
        let lines = e.text();
        let min_w = lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let depth = head + 1 - COND_BASELINE - self.line() * i as i32;
                let c = self.m.width(l, false);
                round_div(i64::from(c + PADDING) * i64::from(head + 1), i64::from(depth.max(1)))
            })
            .max()
            .unwrap_or(0);
        let (mut l, mut r) = (branches[0].size, branches[1].size);
        let (yes, no) = (self.m.width(self.labels.0, false), self.m.width(self.labels.1, false));
        // Structorizer's rule for its one-letter `T` and `F`, and columns wide enough that the
        // diagonals pass above the labels, which that rule does not ensure for a narrow column.
        l.w = l.w.max(2 * yes + 16).max(self.label_clearance(head, 10 + yes));
        r.w = r.w.max(no + 23).max(self.label_clearance(head, 16 + no) - 1);
        // Structorizer's width leaves a line its room across, which on a shallow diagonal
        // brings it within a fraction of a pixel of it (#118): widen the head, and with it the
        // `then` column, until every line keeps `COND_GAP` at right angles at its baseline.
        let mut w = min_w.max(l.w + r.w);
        let fits = |w: i32| {
            lines.iter().enumerate().all(|(i, line)| {
                let baseline = COND_BASELINE + self.line() * i as i32;
                let (lo, hi) =
                    condition_room(0, w, w - r.w - 1, head, baseline, self.m.width(line, false));
                lo <= hi
            })
        };
        while !fits(w) && w < min_w.max(l.w + r.w) + 4 * head {
            w += 1;
        }
        let min_w = if w > l.w + r.w { w } else { min_w };
        (head, min_w, l, r)
    }

    /// The width a branch column of an alternative needs so that its diagonal clears the label
    /// at the column's outer side: `inset` is the room from the outer line to the label's inner
    /// end. The diagonal is nearest at the top of the label, `LABEL_BASELINE` plus the font's
    /// cap height above the head's bottom line.
    fn label_clearance(&self, head: i32, inset: i32) -> i32 {
        let top = LABEL_BASELINE + self.line() * 3 / 4;
        let free = i64::from((head - top).max(1));
        let need = i64::from(inset + LABEL_GAP) * i64::from(head);
        ((need + free - 1) / free) as i32
    }

    /// The shown branches with their natural column sizes (from `branches`), the head's
    /// height, the total width and whether a default column is shown.
    fn case_columns(
        &self,
        e: &Element,
        branches: &[Measured],
    ) -> (Vec<(usize, Size)>, i32, i32, bool) {
        let (discriminator, labels, default) = case_parts(e);
        let shown = if default { e.branches.len() } else { e.branches.len().saturating_sub(1) };
        let columns: Vec<(usize, Size)> = (0..shown)
            .map(|i| {
                let mut s = branches[i].size;
                let label = labels.get(i).map_or(0, |l| self.m.width(l, false));
                s.w = s.w.max(label + PADDING / 2);
                (i, s)
            })
            .collect();
        let head = 2 * self.line() + 2 * PADDING;
        let sum: i32 = columns.iter().map(|(_, s)| s.w).sum();
        let w = sum.max(self.m.width(&discriminator, false) + PADDING);
        (columns, head, w, default)
    }

    /// Label row and body heights of a try element in order (its bodies' of `branches`), and
    /// its width.
    fn try_parts(&self, e: &Element, branches: &[Measured]) -> (Vec<i32>, i32) {
        let label = self.text_box(1);
        let (body, catch) = (branches[0].size, branches[1].size);
        let variable = e.text().first().cloned().unwrap_or_default();
        let catch_label = self.m.width(&format!("{CATCH_LABEL} {variable}"), false);
        let mut rows = vec![label, body.h, label, catch.h];
        let mut w = (body.w + 2 * TRY_INDENT)
            .max(catch.w + CATCH_INDENT + TRY_INDENT)
            .max(catch_label + 30);
        if !e.branches[2].elements.is_empty() {
            let finally = branches[2].size;
            rows.extend([label, finally.h]);
            w = w.max(finally.w + 2 * TRY_INDENT);
        }
        (rows, w)
    }

    // ---- placing ----

    /// `seq` (measured as `m`) in `rect`.
    fn place_sequence(
        &self,
        seq: &Sequence,
        m: &Measured,
        rect: Rect,
        path: &[usize],
        rotate: bool,
    ) -> SeqBox {
        let mut elements = Vec::new();
        let mut y = rect.y;
        let count = seq.elements.len();
        for (i, (e, m)) in seq.elements.iter().zip(&m.parts).enumerate() {
            let h = if i + 1 == count { rect.bottom() - y } else { m.size.h };
            let mut p = path.to_vec();
            p.push(i);
            let rect = Rect::new(rect.x, y, rect.w, h);
            elements.push(self.place_element(e, m, rect, p, rotate && count == 1));
            y += h;
        }
        SeqBox { rect, elements }
    }

    /// Branch `b` of the element at `path` (whose branches are measured as `m`) in `rect`.
    fn branch(&self, e: &Element, m: &Measured, rect: Rect, path: &[usize], b: usize) -> SeqBox {
        let mut p = path.to_vec();
        p.push(b);
        self.place_sequence(&e.branches[b], &m.parts[b], rect, &p, false)
    }

    fn place_element(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: Path,
        rotate: bool,
    ) -> ElementBox {
        let mut branches = Vec::new();
        let b = &mut branches;
        let shape = match e.kind {
            ElementKind::Instruction | ElementKind::Call | ElementKind::Jump => {
                // Turned only where that makes it narrower (as measured).
                let s = self.plain_size(e);
                Shape::Plain { rotated: rotate && s.h < s.w }
            }
            ElementKind::Alternative => self.place_alternative(e, m, r, &path, b),
            ElementKind::Case => self.place_case(e, m, r, &path, b),
            ElementKind::For | ElementKind::While => self.place_head_loop(e, m, r, &path, b),
            ElementKind::Repeat => self.place_repeat(e, m, r, &path, b),
            ElementKind::Forever => self.place_forever(e, m, r, &path, b),
            ElementKind::Try => self.place_try(e, m, r, &path, b),
            ElementKind::Parallel => self.place_parallel(e, m, r, &path, b),
        };
        ElementBox { path, kind: e.kind, rect: r, shape, branches }
    }

    #[inline(never)]
    fn place_alternative(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: &[usize],
        b: &mut Vec<SeqBox>,
    ) -> Shape {
        let (head, _, _, right) = self.alternative_parts(e, &m.parts);
        let split = r.right() - right.w - 1;
        let h = r.h - head;
        b.push(self.branch(e, m, Rect::new(r.x, r.y + head, split - r.x, h), path, 0));
        let rect = Rect::new(split, r.y + head, r.right() - split, h);
        b.push(self.branch(e, m, rect, path, 1));
        Shape::Alternative { head, split }
    }

    #[inline(never)]
    fn place_case(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: &[usize],
        b: &mut Vec<SeqBox>,
    ) -> Shape {
        let (columns, head, _, default) = self.case_columns(e, &m.parts);
        let rotate = e.branches.len() > ROTATE_ABOVE;
        let mut x = r.x;
        let mut lefts = Vec::new();
        for (k, (i, s)) in columns.iter().enumerate() {
            let w = if k + 1 == columns.len() { r.right() - x } else { s.w };
            lefts.push(x);
            let mut p = path.to_vec();
            p.push(*i);
            let rect = Rect::new(x, r.y + head, w, r.h - head);
            b.push(self.place_sequence(&e.branches[*i], &m.parts[*i], rect, &p, rotate));
            x += w;
        }
        let apex = if default { *lefts.last().unwrap_or(&r.x) } else { r.right() };
        Shape::Case { head, columns: lefts, apex, default }
    }

    /// For and while loops: the text above the body.
    #[inline(never)]
    fn place_head_loop(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: &[usize],
        b: &mut Vec<SeqBox>,
    ) -> Shape {
        let (n, _) = text_of(self.m, e);
        let head = self.text_box(n);
        let rect = Rect::new(r.x + BAR, r.y + head - 1, r.w - BAR, r.h - head + 1);
        b.push(self.branch(e, m, rect, path, 0));
        Shape::Head { head: head - 1 }
    }

    #[inline(never)]
    fn place_repeat(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: &[usize],
        b: &mut Vec<SeqBox>,
    ) -> Shape {
        let (n, _) = text_of(self.m, e);
        let foot = r.bottom() - self.text_box(n);
        let rect = Rect::new(r.x + BAR, r.y, r.w - BAR, foot - r.y);
        b.push(self.branch(e, m, rect, path, 0));
        Shape::Foot { foot }
    }

    #[inline(never)]
    fn place_forever(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: &[usize],
        b: &mut Vec<SeqBox>,
    ) -> Shape {
        let rect = Rect::new(r.x + BAR, r.y + BAR, r.w - BAR, r.h - BAR - BAND);
        b.push(self.branch(e, m, rect, path, 0));
        Shape::Forever
    }

    #[inline(never)]
    fn place_try(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: &[usize],
        b: &mut Vec<SeqBox>,
    ) -> Shape {
        let (heights, natural) = self.try_parts(e, &m.parts);
        // Spare height goes to the bottom band. Given more width, the bodies end a pixel closer
        // to the right line.
        let right = if r.w > natural { TRY_INDENT - 1 } else { TRY_INDENT };
        let mut y = r.y;
        let mut rows = Vec::new();
        for k in 0..heights.len() / 2 {
            rows.push(y);
            y += heights[2 * k];
            let h = heights[2 * k + 1];
            // Bodies in order: try, catch (indented further), finally.
            let left = if k == 1 { CATCH_INDENT } else { TRY_INDENT };
            let rect = Rect::new(r.x + left, y, r.w - left - right, h);
            b.push(self.branch(e, m, rect, path, k));
            y += h;
        }
        Shape::Try { rows, band: y }
    }

    #[inline(never)]
    fn place_parallel(
        &self,
        e: &Element,
        m: &Measured,
        r: Rect,
        path: &[usize],
        b: &mut Vec<SeqBox>,
    ) -> Shape {
        let mut x = r.x;
        let mut lefts = Vec::new();
        for (i, s) in m.parts.iter().enumerate() {
            let w = if i + 1 == m.parts.len() { r.right() - x } else { s.size.w };
            lefts.push(x);
            let rect = Rect::new(x, r.y + BAND, w, r.h - 2 * BAND);
            b.push(self.branch(e, m, rect, path, i));
            x += w;
        }
        Shape::Parallel { columns: lefts }
    }
}

/// The labels of try elements (Structorizer's defaults).
pub const TRY_LABEL: &str = "try";
pub const CATCH_LABEL: &str = "catch";
pub const FINALLY_LABEL: &str = "finally";
/// The caption of the include list.
pub const INCLUDES_LABEL: &str = "Included diagrams:";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::create::{lines, test_diagram};
    use crate::model::Element;

    fn first(d: &Diagram) -> ElementBox {
        Layout::of(d, Metrics::linux()).body.elements[0].clone()
    }

    #[test]
    fn clicks_and_drops_find_their_place() {
        let mut alt = Element::alternative(&lines(&["c"]));
        alt.branches[0] = Sequence::new(vec![Element::instruction(&lines(&["x"]))]);
        let d = test_diagram(vec![Element::instruction(&lines(&["a"])), alt]);
        let l = Layout::of(&d, Metrics::linux());
        let a = l.element(&[0]).unwrap().rect;
        let x = l.element(&[1, 0, 0]).unwrap().rect;
        let f = l.sequence(&[1, 1]).unwrap().rect;
        assert_eq!(l.hit(a.x + 2, a.y + 2), Some(Selection::element(&[0])));
        assert_eq!(l.hit(x.x + 2, x.y + 2), Some(Selection::element(&[1, 0, 0])));
        assert_eq!(l.hit(f.x + 2, f.y + 2), Some(Selection::Empty(vec![1, 1])));
        assert_eq!(l.hit(2, 2), Some(Selection::Root));
        assert_eq!(l.hit(-5, 2), None);
        assert_eq!(l.slot_at(a.x + 2, a.y + 2), Some(Slot { seq: vec![], index: 0 }));
        assert_eq!(l.slot_at(a.x + 2, a.bottom() - 2), Some(Slot { seq: vec![], index: 1 }));
        assert_eq!(l.slot_at(x.x + 2, x.bottom() - 2), Some(Slot { seq: vec![1, 0], index: 1 }));
        assert_eq!(l.slot_at(f.x + 2, f.y + 2), Some(Slot { seq: vec![1, 1], index: 0 }));
        assert_eq!(l.slot_at(2, l.size.1 - 2), Some(Slot { seq: vec![], index: 2 }));
    }

    #[test]
    fn an_empty_finally_lies_in_the_bottom_band() {
        let mut t = Element::try_block("ex");
        t.branches[0] = Sequence::new(vec![Element::instruction(&lines(&["x"]))]);
        let l = Layout::of(&test_diagram(vec![t]), Metrics::linux());
        let e = l.element(&[0]).unwrap().rect;
        let band = l.hidden_finally(&[0, 2]).unwrap();
        assert_eq!((band.x, band.right(), band.bottom()), (e.x + 20, e.right() - 20, e.bottom()));
        assert!(band.h > 0);
        assert_eq!(l.slot_at(band.x + 2, band.y + 2), Some(Slot { seq: vec![0, 2], index: 0 }));
        // A click into the band selects the empty finally, ready for pasting into it.
        let finally = Selection::Empty(vec![0, 2]);
        assert_eq!(l.hit(band.x + 2, band.y + 2), Some(finally.clone()));
        assert!(finally.is_valid(&test_diagram(vec![Element::try_block("ex")])));
        // Outside the band the try's own places stay.
        assert_eq!(l.slot_at(e.x + 2, e.bottom() - 2), Some(Slot { seq: vec![], index: 1 }));
        assert_eq!(l.hit(e.x + 2, e.bottom() - 2), Some(Selection::element(&[0])));
        assert_eq!(l.hidden_finally(&[0, 1]), None);
        // A finally with elements is drawn and has its own box.
        let mut t = Element::try_block("ex");
        t.branches[2] = Sequence::new(vec![Element::instruction(&lines(&["y"]))]);
        let l = Layout::of(&test_diagram(vec![t]), Metrics::linux());
        assert_eq!(l.hidden_finally(&[0, 2]), None);
        assert!(l.sequence(&[0, 2]).is_some());
    }

    #[test]
    fn turned_calls_are_placed_as_measured() {
        // Two short lines: a call is 56 wide and 46 high, so with many branches it is turned.
        // Only its text turns: its bars keep their room across, so Structorizer's export
        // draws it 66 wide (two lines of 13, padding, 20 for the bars), a jump 43 and an
        // instruction 33 for one line.
        let mut case =
            Element::case(&lines(&["c", "1", "2", "3", "4", "5", "6", "7", "8", "9", "%"]));
        case.branches[0] = Sequence::new(vec![Element::call(&lines(&["ab", "cd"]))]);
        case.branches[1] = Sequence::new(vec![Element::jump(&lines(&["leave"]))]);
        case.branches[2] = Sequence::new(vec![Element::instruction(&lines(&["w <- 6"]))]);
        let l = Layout::of(&test_diagram(vec![case]), Metrics::linux());
        let call = l.element(&[0, 0, 0]).unwrap();
        assert_eq!(call.shape, Shape::Plain { rotated: true });
        assert_eq!(call.rect.w, 66);
        assert_eq!(l.element(&[0, 1, 0]).unwrap().rect.w, 43);
        assert_eq!(l.element(&[0, 2, 0]).unwrap().rect.w, 33);
    }

    #[test]
    fn instructions_are_their_text_and_padding() {
        let d = test_diagram(vec![Element::instruction(&lines(&["hello world", "x"]))]);
        let e = first(&d);
        assert_eq!((e.rect.w, e.rect.h), (64 + 20, 20 + 2 * 13));
    }

    #[test]
    fn a_long_condition_widens_the_head_to_fit_the_triangle() {
        // 120 px of condition: round((120 + 20) * 53 / 34) = 218, as Structorizer draws it.
        let mut alt = Element::alternative(&lines(&["xxxxxxxxxxxxxxxxxxxx"]));
        alt.branches[1].fit_color();
        let e = first(&test_diagram(vec![alt]));
        assert_eq!(e.rect.w, 218);
        assert_eq!(e.shape, Shape::Alternative { head: 52, split: 20 + 218 - 40 - 1 });
    }

    #[test]
    fn case_elements_turn_simple_branches_only_when_that_is_narrower() {
        let labels: Vec<String> = std::iter::once("x".to_owned())
            .chain((1..9).map(|k| k.to_string()))
            .chain(std::iter::once("default".to_owned()))
            .collect();
        let mut wide = Element::case(&labels);
        let mut narrow = Element::case(&labels);
        for b in &mut wide.branches {
            b.elements.push(Element::instruction(&lines(&["xxxx"])));
            b.fit_color();
        }
        for b in &mut narrow.branches {
            b.elements.push(Element::instruction(&lines(&["a"])));
            b.fit_color();
        }
        let turned = |e: &ElementBox| {
            e.branches.iter().all(|b| b.elements[0].shape == Shape::Plain { rotated: true })
        };
        assert!(turned(&first(&test_diagram(vec![wide]))));
        assert!(!turned(&first(&test_diagram(vec![narrow]))));
    }

    #[test]
    fn spare_height_goes_to_the_last_element() {
        let mut alt = Element::alternative(&lines(&["c"]));
        alt.branches[0].elements.push(Element::instruction(&lines(&["a"])));
        alt.branches[0].fit_color();
        for t in ["b", "c", "d"] {
            alt.branches[1].elements.push(Element::instruction(&lines(&[t])));
        }
        alt.branches[1].fit_color();
        let e = first(&test_diagram(vec![alt]));
        assert_eq!(e.branches[0].elements[0].rect.h, 3 * 33);
    }
}
