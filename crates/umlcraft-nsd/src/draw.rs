//! What a laid-out diagram draws: filled areas, 1 px lines and texts, in whole pixels.
//!
//! Colours are roles (`Ink`) except the colours of elements and branches, which the diagram
//! sets: a painter draws lines, texts and the background in its theme, an export black on
//! white as Structorizer does. Fills come first, then lines, then texts.

use crate::create::Keywords;
use crate::layout::{
    CASE_LABELS, CATCH_LABEL, COND_BASELINE, ElementBox, FINALLY_LABEL, INCLUDES, INCLUDES_LABEL,
    LABEL_BASELINE, Layout, PADDING, Rect, SeqBox, Shape, TRY_LABEL, case_parts, condition_room,
};
use crate::metrics::Metrics;
use crate::model::{Color, Diagram, Element, ElementKind, RootKind, RootStyle, Sequence};

/// A point in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Px {
    pub x: i32,
    pub y: i32,
}

pub fn px(x: i32, y: i32) -> Px {
    Px { x, y }
}

/// What a primitive is painted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// Lines and texts: black in exports.
    Line,
    /// The diagram's background: white in exports.
    Background,
    /// The head of an unframed diagram: Structorizer's grey.
    Head,
    /// The marker of elements with a comment.
    Comment,
    /// The hatching of disabled elements: [`HATCH_TILE`] repeated from the image's origin, in
    /// [`HATCH`].
    Hatch,
    /// The frame of the include list.
    Includes,
    /// An element's or branch head's own colour.
    Fill(Color),
}

/// The colour of the hatching of disabled elements.
pub const HATCH: Color = Color([0x40, 0x40, 0x40]);
/// The pixels of one 5 × 10 tile of the hatching: a line falling two pixels per pixel.
pub const HATCH_TILE: [(i32, i32); 9] =
    [(0, 9), (1, 7), (1, 8), (2, 5), (2, 6), (3, 3), (3, 4), (4, 1), (4, 2)];
/// The colour of the include list's frame.
pub const INCLUDES_FRAME: Color = Color([0x80, 0x80, 0x80]);

/// Structorizer's grey of comment markers and unframed heads.
pub const GREY: Color = Color([0xc0, 0xc0, 0xc0]);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Primitive {
    /// A filled area without border.
    Area { points: Vec<Px>, ink: Ink },
    /// A straight line of 1 px between pixel centres, both ends included.
    Line { from: Px, to: Px, ink: Ink },
    /// A text from its left end on its baseline; `upwards` turns it by 90° (rotated case
    /// branches), reading from bottom to top. `small` texts are those of the include list.
    Text { at: Px, text: String, bold: bool, upwards: bool, small: bool },
    /// The outline of a frame with rounded corners (subroutine diagrams).
    RoundFrame { area: (Px, Px), radius: i32 },
}

fn rect_area(r: Rect) -> Vec<Px> {
    vec![px(r.x, r.y), px(r.right(), r.y), px(r.right(), r.bottom()), px(r.x, r.bottom())]
}

/// Everything the diagram draws, in painting order.
pub fn draw(diagram: &Diagram, layout: &Layout, m: &Metrics) -> Vec<Primitive> {
    let labels = Keywords::of(diagram).branch_labels();
    let mut d = Drawing { m, labels, fills: Vec::new(), lines: Vec::new(), texts: Vec::new() };
    d.frame(diagram, layout);
    d.sequence(&diagram.children, &layout.body);
    let mut all = d.fills;
    all.append(&mut d.lines);
    all.append(&mut d.texts);
    all
}

struct Drawing<'a> {
    m: &'a Metrics,
    /// The labels of an alternative's branches (`T` and `F`, or `ja` and `nein`).
    labels: (&'static str, &'static str),
    fills: Vec<Primitive>,
    lines: Vec<Primitive>,
    texts: Vec<Primitive>,
}

impl Drawing<'_> {
    fn fill(&mut self, points: Vec<Px>, ink: Ink) {
        self.fills.push(Primitive::Area { points, ink });
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.lines.push(Primitive::Line { from: px(x0, y0), to: px(x1, y1), ink: Ink::Line });
    }

    fn outline(&mut self, r: Rect) {
        self.line(r.x, r.y, r.right(), r.y);
        self.line(r.x, r.bottom(), r.right(), r.bottom());
        self.line(r.x, r.y, r.x, r.bottom());
        self.line(r.right(), r.y, r.right(), r.bottom());
    }

    fn text(&mut self, x: i32, baseline: i32, text: &str, bold: bool) {
        if !text.is_empty() {
            self.texts.push(Primitive::Text {
                at: px(x, baseline),
                text: text.to_owned(),
                bold,
                upwards: false,
                small: false,
            });
        }
    }

    /// Where the line `i` of the condition of the alternative `r` (with `head` and `split`)
    /// starts: at `x`, Structorizer's place for all lines, unless that would bring it within
    /// `COND_GAP` of a diagonal; then as near to `x` as stays clear of both (a multi-line
    /// condition over columns of very different widths, #113, or a shallow diagonal, #118).
    /// Clear down to the bottom of its descenders where the head is wide enough, else as far
    /// below its baseline as it is; the head is made wide enough for the baseline.
    fn condition_x(&self, line: &str, i: usize, x: i32, r: Rect, head: i32, split: i32) -> i32 {
        let w = self.m.width(line, false);
        let baseline = COND_BASELINE + self.m.line() * i as i32;
        let room = |depth: i32| condition_room(r.x, r.right(), split, head, depth, w);
        for depth in (baseline..=baseline + self.m.line() / 4).rev() {
            let (lo, hi) = room(depth);
            if lo <= hi {
                return x.clamp(lo, hi);
            }
        }
        let (lo, hi) = room(baseline);
        (lo + hi) / 2
    }

    /// Lines of text from `x`, the first baseline at `y`.
    fn lines_at(&mut self, lines: &[String], x: i32, y: i32) {
        for (i, l) in lines.iter().enumerate() {
            self.text(x, y + self.m.line() * i as i32, l, false);
        }
    }

    fn frame(&mut self, diagram: &Diagram, layout: &Layout) {
        let (w, h) = layout.size;
        let kind = diagram.kind();
        let outline = match kind {
            RootKind::Program => rect_area(Rect::new(0, 0, w, h)),
            RootKind::Sub => rounded(Rect::new(0, 0, w, h), 10),
            RootKind::Includable => {
                // Unframed diagrams cut their corners less.
                let c = if diagram.style() == RootStyle::Abbr { 10 } else { 14 };
                vec![px(c, 0), px(w, 0), px(w, h - c), px(w - c, h), px(0, h), px(0, c)]
            }
        };
        self.fill(outline.clone(), Ink::Background);
        if !diagram.comment().iter().all(String::is_empty) {
            self.fill(rect_area(Rect::new(2, 2, 2, h - 3)), Ink::Comment);
        }
        let title = diagram.text();
        if diagram.style() == RootStyle::Abbr {
            self.fill(rect_area(Rect::new(0, 0, w, layout.header - 1)), Ink::Head);
            if kind != RootKind::Program {
                let bottom = layout.body.rect.bottom() + 1;
                self.fill(rect_area(Rect::new(0, bottom, w, h - bottom)), Ink::Head);
                self.line(0, bottom, w, bottom);
            }
            self.line(0, layout.header - 1, w, layout.header - 1);
            for (i, l) in title.iter().enumerate() {
                self.text(10, 10 + self.m.title_line() * (i as i32 + 1), l, true);
            }
        } else {
            let top = layout.header - PADDING - self.m.title_line() * title.len().max(1) as i32;
            for (i, l) in title.iter().enumerate() {
                self.text(PADDING, top + self.m.title_line() * (i as i32 + 1), l, true);
            }
        }
        if kind == RootKind::Sub {
            self.lines.push(Primitive::RoundFrame { area: (px(0, 0), px(w, h)), radius: 13 });
        } else {
            for pair in outline.windows(2) {
                self.line(pair[0].x, pair[0].y, pair[1].x, pair[1].y);
            }
            let (last, first) = (outline[outline.len() - 1], outline[0]);
            self.line(last.x, last.y, first.x, first.y);
        }
        if let Some(list) = diagram.header("includeList").filter(|l| !l.is_empty()) {
            let small = self.m.includes();
            let (top, height) = (INCLUDES.0, small.height);
            let (l, r, b) = (PADDING, w - PADDING, top + height);
            for (x0, y0, x1, y1) in [
                (l, top, r - 5, top),
                (r - 5, top, r, top + 5),
                (r, top + 5, r, b - 5),
                (r, b - 5, r - 5, b),
                (r - 5, b, l, b),
                (l, b, l, top),
            ] {
                self.lines.push(Primitive::Line {
                    from: px(x0, y0),
                    to: px(x1, y1),
                    ink: Ink::Includes,
                });
            }
            let names = list.split(',').map(str::trim).collect::<Vec<_>>().join(", ");
            for (i, t) in [INCLUDES_LABEL.to_owned(), names].into_iter().enumerate() {
                self.texts.push(Primitive::Text {
                    at: px(l + 10, top + small.baseline + small.line * i as i32),
                    text: t,
                    bold: false,
                    upwards: false,
                    small: true,
                });
            }
        }
    }

    fn sequence(&mut self, seq: &Sequence, b: &SeqBox) {
        if b.elements.is_empty() {
            self.outline(b.rect);
            let w = self.m.width("\u{2205}", false);
            let x = b.rect.x + (b.rect.w - w) / 2;
            let y = b.rect.y + (b.rect.h + self.m.line()) / 2 - 1;
            self.text(x, y, "\u{2205}", false);
            return;
        }
        for (i, eb) in b.elements.iter().enumerate() {
            self.element(&seq.elements[i], eb);
        }
    }

    fn element(&mut self, e: &Element, b: &ElementBox) {
        self.shape(e, b);
        // Shown branches come first and in order (a case hides only its last).
        for (k, sb) in b.branches.iter().enumerate() {
            self.sequence(&e.branches[k], sb);
        }
        self.marks(e, b);
    }

    /// The element's own fill, lines and texts, without its branches. Kept apart from
    /// [`Self::element`], which recurses, so that each level of nesting costs a small frame.
    #[inline(never)]
    fn shape(&mut self, e: &Element, b: &ElementBox) {
        let r = b.rect;
        self.fill(rect_area(r), Ink::Fill(e.color()));
        // Every shape has its box's outline as its first line (fills are kept apart).
        self.outline(r);
        let text = e.text();
        match &b.shape {
            Shape::Plain { rotated } => {
                let x = match e.kind {
                    ElementKind::Call | ElementKind::Jump => r.x + PADDING,
                    _ => r.x + PADDING / 2,
                };
                if *rotated {
                    for (i, l) in text.iter().enumerate() {
                        self.texts.push(Primitive::Text {
                            at: px(x + 13 + self.m.line() * i as i32, r.bottom() - 10),
                            text: l.clone(),
                            bold: false,
                            upwards: true,
                            small: false,
                        });
                    }
                } else {
                    self.lines_at(&text, x, r.y + PADDING / 2 + self.m.line());
                }
                match e.kind {
                    ElementKind::Call => {
                        // Structorizer puts the right bar of a turned call one further out.
                        let right = r.right() - if *rotated { 9 } else { 10 };
                        self.line(r.x + 10, r.y, r.x + 10, r.bottom());
                        self.line(right, r.y, right, r.bottom());
                    }
                    ElementKind::Jump => {
                        let mid = r.y + r.h / 2;
                        self.line(r.x + 10, r.y, r.x, mid);
                        self.line(r.x, mid, r.x + 10, r.bottom());
                    }
                    _ => {}
                }
            }
            Shape::Alternative { head, split } => {
                let hy = r.y + head;
                let colors = e.branch_colors();
                for (i, tri) in [
                    vec![px(r.x, r.y), px(*split, hy), px(r.x, hy)],
                    vec![px(r.right(), r.y), px(r.right(), hy), px(*split, hy)],
                ]
                .into_iter()
                .enumerate()
                {
                    if let Some(Some(c)) = colors.get(i) {
                        self.fill(tri, Ink::Fill(*c));
                    }
                }
                self.line(r.x, hy, r.right(), hy);
                self.line(r.x, r.y, *split, hy);
                self.line(*split, hy, r.right(), r.y);
                self.line(*split, hy - 1, *split, r.bottom());
                let tw = self.m.max_width(&text, false);
                let x = ((0.3224 * f64::from(r.w) + 0.3584 * f64::from(split - r.x)
                    - 0.5315 * f64::from(tw)
                    + 5.83)
                    .round()) as i32;
                for (i, line) in text.iter().enumerate() {
                    let at = self.condition_x(line, i, r.x + x, r, *head, *split);
                    self.text(at, r.y + COND_BASELINE + self.m.line() * i as i32, line, false);
                }
                let (yes, no) = self.labels;
                self.text(r.x + 10, hy - LABEL_BASELINE, yes, false);
                let fw = self.m.width(no, false);
                self.text(r.right() - 16 - fw, hy - LABEL_BASELINE, no, false);
            }
            Shape::Case { head, columns, apex, default } => {
                let hy = r.y + head;
                let dy = hy - CASE_LABELS;
                let colors = e.branch_colors();
                self.line(r.x, hy, r.right(), hy);
                self.line(r.x, r.y, *apex, dy);
                if *default {
                    self.line(*apex, dy, r.right(), r.y);
                    self.line(*apex, dy, *apex, hy);
                }
                let (discriminator, lines, _) = case_parts(e);
                for (k, &x) in columns.iter().enumerate() {
                    let right = columns.get(k + 1).copied().unwrap_or(r.right());
                    if k > 0 && (k + 1 < columns.len() || !*default) {
                        // From the bottom up to the diagonal.
                        let run = i64::from(*apex - r.x).max(1);
                        let y = r.y
                            + ((i64::from(x - r.x) * i64::from(dy - r.y) + run - 1) / run) as i32;
                        self.line(x, y, x, hy);
                    }
                    if let Some(Some(c)) = colors.get(k) {
                        let diagonal = |at: i32| {
                            if at <= *apex {
                                r.y + (at - r.x) * (dy - r.y) / (*apex - r.x).max(1)
                            } else {
                                dy - (at - *apex) * (dy - r.y) / (r.right() - *apex).max(1)
                            }
                        };
                        let area = if *default && k + 1 == columns.len() {
                            vec![px(x, dy), px(right, r.y), px(right, hy), px(x, hy)]
                        } else {
                            vec![
                                px(x, diagonal(x)),
                                px(right, diagonal(right)),
                                px(right, hy),
                                px(x, hy),
                            ]
                        };
                        self.fill(area, Ink::Fill(*c));
                    }
                    if let Some(label) = lines.get(k) {
                        let lw = self.m.width(label, false);
                        let lx = x + (right - x - lw) / 2;
                        self.text(lx, hy - 5, label, false);
                    }
                }
                let dw = self.m.width(&discriminator, false);
                let centre = (r.w + (*apex - r.x)) / 3 + 10;
                self.text(r.x + centre - dw / 2, r.y + 19, &discriminator, false);
            }
            Shape::Head { head } => {
                self.line(r.x + 19, r.y + head, r.right(), r.y + head);
                self.lines_at(&text, r.x + PADDING / 2, r.y + PADDING / 2 + self.m.line());
            }
            Shape::Foot { foot } => {
                self.line(r.x + 19, *foot, r.right(), *foot);
                self.lines_at(&text, r.x + PADDING / 2, foot + PADDING / 2 + self.m.line());
            }
            Shape::Forever => {}
            Shape::Try { rows, .. } => {
                let variable = text.first().cloned().unwrap_or_default();
                let labels = [
                    TRY_LABEL.to_owned(),
                    format!("{CATCH_LABEL} {variable}"),
                    FINALLY_LABEL.to_owned(),
                ];
                for (k, y) in rows.iter().enumerate() {
                    self.text(
                        r.x + PADDING / 2,
                        y + PADDING / 2 + self.m.line(),
                        &labels[k],
                        false,
                    );
                }
                if let Some(catch) = b.branches.get(1) {
                    let body = catch.rect;
                    let mid = body.y + body.h / 2;
                    self.line(r.x + 20, body.y, r.x + 40, mid);
                    self.line(r.x + 40, mid, r.x + 20, body.bottom());
                }
            }
            Shape::Parallel { columns } => {
                let (top, bottom) = (r.y + 20, r.bottom() - 20);
                self.line(r.x, top, r.right(), top);
                self.line(r.x, bottom, r.right(), bottom);
                self.line(r.x, top, r.x + 20, r.y);
                self.line(r.right() - 20, r.y, r.right(), top);
                self.line(r.x, bottom, r.x + 20, r.bottom());
                self.line(r.right() - 20, r.bottom(), r.right(), bottom);
                for &x in columns.iter().skip(1) {
                    self.line(x, top, x, bottom);
                }
            }
        }
    }

    /// The comment bar and the hatching of a disabled element, drawn over its branches.
    #[inline(never)]
    fn marks(&mut self, e: &Element, b: &ElementBox) {
        let r = b.rect;
        if !e.comment().iter().all(String::is_empty) {
            // A grey bar inside the left line: along the head of forking elements, along the
            // bands of parallel ones, else the whole height.
            let bar = |from: i32, to: i32| Rect::new(r.x + 2, from + 2, 2, to - from - 3);
            let bars = match &b.shape {
                Shape::Alternative { head, .. } | Shape::Case { head, .. } => {
                    vec![bar(r.y, r.y + head)]
                }
                Shape::Parallel { .. } => {
                    vec![bar(r.y, r.y + 20), bar(r.bottom() - 20, r.bottom())]
                }
                _ => vec![bar(r.y, r.bottom())],
            };
            for area in bars {
                self.fill(rect_area(area), Ink::Comment);
            }
        }
        if e.disabled() {
            // After the fills of the branches, so that it covers them too.
            self.fill(rect_area(r), Ink::Hatch);
        }
    }
}

/// An outline with rounded corners as a polygon.
fn rounded(r: Rect, radius: i32) -> Vec<Px> {
    let mut points = Vec::new();
    let corners = [
        (r.right() - radius, r.y + radius, -90.0),
        (r.right() - radius, r.bottom() - radius, 0.0),
        (r.x + radius, r.bottom() - radius, 90.0),
        (r.x + radius, r.y + radius, 180.0),
    ];
    for (cx, cy, start) in corners {
        for step in 0..=6 {
            let a = (start + 15.0 * f64::from(step)).to_radians();
            points.push(px(
                cx + (f64::from(radius) * a.cos()).round() as i32,
                cy + (f64::from(radius) * a.sin()).round() as i32,
            ));
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::create::{lines, test_diagram};
    use crate::layout::COND_GAP;

    /// The labels an alternative's branches are drawn with, for diagrams in `keywords`.
    fn branch_labels(keywords: Option<Keywords>) -> Vec<String> {
        let mut d = test_diagram(vec![Element::alternative(&lines(&["x > 0?"]))]);
        if let Some(k) = keywords {
            d.set_keywords(k);
        }
        let m = Metrics::linux();
        let layout = Layout::of(&d, m);
        draw(&d, &layout, m)
            .into_iter()
            .filter_map(|p| match p {
                Primitive::Text { text, .. } if !["t", "x > 0?", "∅"].contains(&text.as_str()) => {
                    Some(text)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_diagonals_pass_above_ja_and_nein() {
        let m = Metrics::linux();
        for condition in [vec!["x > 0?"], vec!["x > 0 und y > 0", "oder z > 0?"]] {
            // Empty branches: both columns as narrow as their labels allow.
            let mut d = test_diagram(vec![Element::alternative(&lines(&condition))]);
            d.set_keywords(Keywords::by_code("de").unwrap());
            let layout = Layout::of(&d, m);
            let b = layout.element(&[0]).unwrap();
            let Shape::Alternative { head, split } = b.shape else { panic!() };
            let r = b.rect;
            let hy = r.y + head;
            // The labels' top, where the diagonals come nearest.
            let top = LABEL_BASELINE + m.line() * 3 / 4;
            let left = split - (split - r.x) * top / head;
            let right = split + (r.right() - split) * top / head;
            assert!(r.x + 10 + m.width("ja", false) < left, "{condition:?}");
            assert!(right < r.right() - 16 - m.width("nein", false), "{condition:?}");
            assert!(hy > r.y);
        }
    }

    /// What of the alternative at `path` touches one of its diagonals: a line of its condition
    /// that comes nearer than `COND_GAP` to one, at right angles, down to its baseline (#118),
    /// or a branch label.
    fn touching_diagonals(d: &Diagram, m: &Metrics, path: &[usize]) -> Vec<String> {
        let layout = Layout::of(d, m);
        let b = layout.element(path).unwrap();
        let Shape::Alternative { head, split } = b.shape else { panic!("{path:?}") };
        let r = b.rect;
        // Where the diagonals are at height `y`, in pixels from the left.
        let left =
            |y: i32| f64::from(r.x) + f64::from(split - r.x) * f64::from(y - r.y) / f64::from(head);
        let right = |y: i32| {
            f64::from(r.right())
                - f64::from(r.right() - split) * f64::from(y - r.y) / f64::from(head)
        };
        let primitives = draw(d, &layout, m);
        let text_at = |text: &str, baseline: i32| {
            primitives.iter().find_map(|p| match p {
                Primitive::Text { at, text: t, .. } if t == text && at.y == baseline => Some(at.x),
                _ => None,
            })
        };
        let mut touching: Vec<String> = Vec::new();
        let e = crate::path::element(d, path).unwrap();
        for (i, line) in e.text().iter().enumerate() {
            let baseline = r.y + COND_BASELINE + m.line() * i as i32;
            let x = text_at(line, baseline).unwrap();
            let w = m.width(line, false);
            // A horizontal distance to a diagonal that runs `run` across the head, at right
            // angles to it.
            let across =
                |d: f64, run: i32| d / (1.0 + (f64::from(run) / f64::from(head)).powi(2)).sqrt();
            let gap = f64::from(COND_GAP) - 1e-9;
            if across(f64::from(x) - left(baseline), split - r.x) < gap
                || across(right(baseline) - f64::from(x + w), r.right() - split) < gap
            {
                touching.push(line.to_string());
            }
        }
        let (yes, no) = Keywords::of(d).branch_labels();
        let hy = r.y + head;
        let top = hy - LABEL_BASELINE - m.line() * 3 / 4;
        if f64::from(r.x + 10 + m.width(yes, false)) >= left(top) {
            touching.push(yes.to_owned());
        }
        if f64::from(r.right() - 16 - m.width(no, false)) <= right(top) {
            touching.push(no.to_owned());
        }
        touching
    }

    /// An alternative with `then` and `otherwise` as its branches.
    fn alternative(condition: &[&str], then: Element, otherwise: Element) -> Element {
        let mut alt = Element::alternative(&lines(condition));
        alt.branches = vec![Sequence::new(vec![then]), Sequence::new(vec![otherwise])];
        alt
    }

    /// A condition of three lines over a wide `then` branch, and alternatives nested in the
    /// `then` branch with narrow `else` columns, stay clear of the diagonals (#113).
    #[test]
    fn conditions_and_labels_stay_clear_of_the_diagonals() {
        let ret = |t: &str| Element::jump(&lines(&[t]));
        let dash = || Element::instruction(&lines(&["–"]));
        let three = alternative(
            &["b.day = day and", "start < b.start + b.length and", "b.start < start + length?"],
            ret("return false"),
            dash(),
        );
        // Its German wording, whose last line came within a pixel of the left diagonal (#118).
        let drei = alternative(
            &[
                "b.getTag() = tag und",
                "beginn < b.getBeginn() + b.getDauer() und",
                "b.getBeginn() < beginn + dauer?",
            ],
            ret("Rückgabe false"),
            dash(),
        );
        let innermost = alternative(&["c < a + b?"], ret("return false"), dash());
        let inner = alternative(&["b < c + 10?"], innermost, dash());
        let nested = alternative(&["a = 1?"], inner, dash());
        for m in [Metrics::linux(), Metrics::windows()] {
            for keywords in [Keywords::english(), Keywords::by_code("de").unwrap()] {
                for alt in [&three, &drei] {
                    let mut d = test_diagram(vec![alt.clone()]);
                    d.set_keywords(keywords);
                    let touching = touching_diagonals(&d, m, &[0]);
                    assert!(touching.is_empty(), "{}: {touching:?}", keywords.code());
                    // In a loop, as in the issue: a narrower column.
                    let mut l = Element::while_loop(&lines(&["solange b in buchungen"]));
                    l.branches = vec![Sequence::new(vec![alt.clone()])];
                    let mut d = test_diagram(vec![l]);
                    d.set_keywords(keywords);
                    let touching = touching_diagonals(&d, m, &[0, 0, 0]);
                    assert!(touching.is_empty(), "{} in a loop: {touching:?}", keywords.code());
                }
                let mut d = test_diagram(vec![nested.clone()]);
                d.set_keywords(keywords);
                for path in [&[0][..], &[0, 0, 0], &[0, 0, 0, 0, 0]] {
                    let touching = touching_diagonals(&d, m, path);
                    assert!(touching.is_empty(), "{} {path:?}: {touching:?}", keywords.code());
                }
            }
        }
    }

    #[test]
    fn german_diagrams_label_their_branches_ja_and_nein() {
        assert_eq!(branch_labels(None), ["T", "F"]);
        assert_eq!(branch_labels(Some(Keywords::english())), ["T", "F"]);
        assert_eq!(branch_labels(Some(Keywords::by_code("de").unwrap())), ["ja", "nein"]);
    }

    /// A case with so many branches that its plain elements are turned.
    fn turned(e: Element) -> (Rect, Vec<Primitive>) {
        let mut case =
            Element::case(&lines(&["c", "1", "2", "3", "4", "5", "6", "7", "8", "9", "%"]));
        case.branches[0] = Sequence::new(vec![e]);
        let d = test_diagram(vec![case]);
        let m = Metrics::linux();
        let layout = Layout::of(&d, m);
        let b = layout.element(&[0, 0, 0]).unwrap();
        assert_eq!(b.shape, Shape::Plain { rotated: true });
        (b.rect, draw(&d, &layout, m))
    }

    fn texts(primitives: &[Primitive]) -> Vec<(Px, &str)> {
        primitives
            .iter()
            .filter_map(|p| match p {
                Primitive::Text { at, text, upwards: true, .. } => Some((*at, text.as_str())),
                _ => None,
            })
            .collect()
    }

    fn has_line(primitives: &[Primitive], from: Px, to: Px) -> bool {
        primitives
            .iter()
            .any(|p| matches!(p, Primitive::Line { from: f, to: t, .. } if *f == from && *t == to))
    }

    #[test]
    fn a_turned_call_keeps_its_bars_upright_and_its_text_between_them() {
        let (r, drawn) = turned(Element::call(&lines(&["ab", "cd"])));
        // As Structorizer draws it: only the text is turned; the bars stand 10 inside the
        // sides, and the text lies between them.
        assert!(has_line(&drawn, px(r.x + 10, r.y), px(r.x + 10, r.bottom())));
        assert!(has_line(&drawn, px(r.right() - 9, r.y), px(r.right() - 9, r.bottom())));
        let shown = texts(&drawn);
        let last = shown.iter().filter(|(_, t)| *t != "c").map(|(at, _)| at.x).max().unwrap();
        assert!(last + 3 < r.right() - 9, "{last} {r:?}");
    }

    #[test]
    fn a_turned_jump_points_left() {
        let (r, drawn) = turned(Element::jump(&lines(&["leave"])));
        let mid = r.y + r.h / 2;
        assert!(has_line(&drawn, px(r.x + 10, r.y), px(r.x, mid)));
        assert!(has_line(&drawn, px(r.x, mid), px(r.x + 10, r.bottom())));
    }
}
