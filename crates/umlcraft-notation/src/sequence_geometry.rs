//! The geometry of a sequence diagram, as stored with its presentations: lifelines with where
//! their lines start and end, activation bars with their extents, messages, frames, state
//! invariants, terminations and constraints. [`crate::sequence`] draws from it and
//! [`crate::sequence_edit`] edits by it, so that both see the same lifelines and bars.

use std::collections::HashMap;

use umlcraft_model::{
    ElementKind, Id, MessageGate, MessageSort, Model, Point, Rect, Result, Shape,
    StateInvariantProps, TerminationProps, View,
};

use crate::scene::{HeadIcon, line_height};
use crate::sequence::{BAR, SELF_DROP};

/// A lifeline presentation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lane {
    pub id: Id,
    /// The lifeline it shows.
    pub lifeline: Id,
    /// The head as stored: a box or the bounds of an icon.
    pub head: Rect,
    pub icon: HeadIcon,
    /// How far below the head its line starts: by the lines of the name after the first below
    /// a box head (which grows by them), by the whole name below an icon.
    pub below: f32,
    pub length: f32,
    pub destroyed: bool,
}

impl Lane {
    /// Where the dashed line starts.
    pub fn line_top(&self) -> f32 {
        self.head.bottom() + self.below
    }

    /// Where the dashed line ends.
    pub fn bottom(&self) -> f32 {
        self.line_top() + self.length
    }

    pub fn center(&self) -> f32 {
        self.head.center().x
    }

    /// The head as drawn: a box reaches down to where the line starts, below a name on several
    /// lines.
    pub fn drawn_head(&self) -> Rect {
        match self.icon {
            HeadIcon::Box => {
                Rect::new(self.head.x, self.head.y, self.head.width, self.line_top() - self.head.y)
            }
            _ => self.head,
        }
    }

    /// Where a message meets this lifeline at `bar` (none: at its line), coming from the right
    /// side with `from_right`.
    pub fn side(&self, bar: Option<Bar>, from_right: bool) -> f32 {
        match bar {
            Some(b) if from_right => b.right(),
            Some(b) => b.left,
            None => self.center(),
        }
    }
}

/// How far below a lifeline's head its line starts, for a name on `lines` lines and a head
/// drawn as `icon`: below a box head by the lines after the first, below an icon by all of them.
pub(crate) fn name_below(lines: usize, icon: HeadIcon) -> f32 {
    let h = line_height(12.0);
    let more = h * lines.saturating_sub(1) as f32;
    match icon {
        HeadIcon::Box => more,
        _ => h + more,
    }
}

/// Whether the open end of a found or lost message at `x` lies on a side of the diagram
/// `frame`: a gate there has no dot and stays when its lifeline moves.
pub(crate) fn on_frame(frame: Option<Rect>, x: f32) -> bool {
    frame.is_some_and(|f| (x - f.x).abs() < 1.5 || (x - f.right()).abs() < 1.5)
}

/// An activation bar on the lifeline presentation `lane`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bar {
    pub id: Id,
    pub lane: Id,
    pub top: f32,
    pub bottom: f32,
    /// Its x: from its lifeline and from how many bars on it it lies within, its `level`.
    pub left: f32,
    pub width: f32,
    pub level: usize,
}

impl Bar {
    pub fn right(&self) -> f32 {
        self.left + self.width
    }

    /// Whether something on `lane` at `y` lies on this bar.
    pub fn holds(&self, lane: Id, y: f32) -> bool {
        lane == self.lane && self.top - 0.5 <= y && y <= self.bottom + 0.5
    }
}

/// A message presentation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Msg {
    pub id: Id,
    pub element: Option<Id>,
    pub source: Id,
    pub target: Id,
    pub y: f32,
    pub end_y: Option<f32>,
    /// The x of the open end of a found or lost message.
    pub gate_x: Option<f32>,
    /// A message to self: how far right of its lifeline it turns, if placed by hand.
    pub loop_x: Option<f32>,
    /// Its label's offset, if placed by hand.
    pub label: Option<Point>,
    pub sort: MessageSort,
    pub gate: MessageGate,
}

impl Msg {
    pub fn end(&self) -> f32 {
        self.end_y.unwrap_or(self.y)
    }

    /// Found or lost: drawn to or from a gate beside the lifeline.
    pub fn gated(&self) -> bool {
        self.gate_x.is_some()
    }

    /// Where the drawn line ends lowest: a message to self without an end of its own (a reply)
    /// still loops down by [`SELF_DROP`].
    pub fn drawn_end(&self) -> f32 {
        if self.source == self.target && self.end_y.is_none() && !self.gated() {
            self.y + SELF_DROP
        } else {
            self.end()
        }
    }

    /// Whether this message starts `bar`: the bar is on its target, starting where it ends.
    pub fn starts(&self, bar: &Bar) -> bool {
        bar.lane == self.target && (bar.top - self.end()).abs() < 0.5
    }
}

/// A combined fragment or interaction use.
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub id: Id,
    pub element: Id,
    pub rect: Rect,
    /// The heights of the operand lines.
    pub separators: Vec<f32>,
}

impl Frame {
    /// Whether (`x`, `y`) lies inside the frame, below its top line.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let r = self.rect;
        r.y < y && y < r.bottom() && r.x <= x && x <= r.right()
    }

    /// The operand (counted from the top) that (`x`, `y`) lies in, if inside the frame.
    pub fn operand_at(&self, x: f32, y: f32) -> Option<usize> {
        self.contains(x, y).then(|| self.separators.iter().filter(|&&s| s < y).count())
    }

    /// Whether `x` lies between the frame's sides: a lifeline there runs through it.
    pub fn spans(&self, x: f32) -> bool {
        self.rect.x <= x && x <= self.rect.right()
    }
}

/// A state invariant or a termination on the lifeline presentation `lane`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mark {
    pub id: Id,
    pub element: Id,
    pub lane: Id,
    pub rect: Rect,
    pub termination: bool,
}

impl Mark {
    /// Where it lies on its lifeline: an invariant's top, a cross's center.
    pub fn y(&self) -> f32 {
        if self.termination { self.rect.center().y } else { self.rect.y }
    }
}

/// The node of a duration or time constraint.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Constraint {
    pub id: Id,
    pub element: Id,
    pub rect: Rect,
    /// Its label's offset from its usual place, if moved by hand.
    pub label: Option<Point>,
}

/// The stored geometry of a sequence diagram.
#[derive(Default)]
pub(crate) struct Geometry {
    /// Lifeline presentations showing a lifeline.
    pub lanes: Vec<Lane>,
    /// Bars in the order of their presentations.
    pub bars: Vec<Bar>,
    pub messages: Vec<Msg>,
    /// Combined fragments and interaction uses.
    pub frames: Vec<Frame>,
    /// The diagram frame.
    pub diagram_frame: Option<(Id, Rect)>,
    pub notes: Vec<Rect>,
    /// State invariants and terminations.
    pub marks: Vec<Mark>,
    /// Duration and time constraints.
    pub constraints: Vec<Constraint>,
    /// The indices in `bars` of the bars on each lane.
    on_lane: HashMap<Id, Vec<usize>>,
}

impl Geometry {
    /// The geometry of `diagram` as stored.
    pub fn read(model: &Model, diagram: Id) -> Result<Self> {
        Ok(Self::of(model, diagram, model.view_of(diagram)?))
    }

    /// The geometry `view` gives `diagram`.
    pub fn of(model: &Model, diagram: Id, view: &View) -> Self {
        let mut g = Geometry::default();
        for p in view.presentations() {
            match &p.shape {
                Shape::Lifeline { head, length, destroyed } => {
                    let Some(lifeline) = p.element else { continue };
                    let icon = if p.style.iconic {
                        crate::sequence::head_icon(model, lifeline)
                    } else {
                        HeadIcon::Box
                    };
                    let lines = crate::sequence::lifeline_text(model, lifeline, &p.style)
                        .map_or(1, |text| crate::scene::text_lines(&text).len());
                    g.lanes.push(Lane {
                        id: p.id,
                        lifeline,
                        head: *head,
                        icon,
                        below: name_below(lines, icon),
                        length: *length,
                        destroyed: *destroyed,
                    });
                }
                Shape::Activation { lifeline, top, height, width } => g.bars.push(Bar {
                    id: p.id,
                    lane: *lifeline,
                    top: *top,
                    bottom: top + height,
                    left: 0.0,
                    width: width.unwrap_or(BAR),
                    level: 0,
                }),
                Shape::Message { source, target, y, end_y, gate_x, loop_x, labels } => {
                    let props = p.element.and_then(|e| model.get(e)).and_then(|e| match e.kind() {
                        ElementKind::Message(m) => Some(m),
                        _ => None,
                    });
                    g.messages.push(Msg {
                        id: p.id,
                        element: p.element,
                        source: *source,
                        target: *target,
                        y: *y,
                        end_y: *end_y,
                        gate_x: *gate_x,
                        loop_x: *loop_x,
                        label: labels.name,
                        sort: props.map(|m| m.sort).unwrap_or_default(),
                        gate: props.map_or(MessageGate::None, |m| m.gate),
                    });
                }
                Shape::Fragment { bounds, separators, .. } => {
                    if let Some(element) = p.element {
                        g.frames.push(Frame {
                            id: p.id,
                            element,
                            rect: *bounds,
                            separators: separators.iter().map(|s| bounds.y + s).collect(),
                        });
                    }
                }
                Shape::Node { bounds, .. } if p.element == Some(diagram) => {
                    g.diagram_frame = Some((p.id, *bounds));
                }
                Shape::Node { bounds, .. } => {
                    let element = p.element.and_then(|e| model.get(e));
                    match element.map(|e| e.kind()) {
                        Some(ElementKind::InteractionUse(_)) => g.frames.push(Frame {
                            id: p.id,
                            element: p.element.expect("matched"),
                            rect: *bounds,
                            separators: Vec::new(),
                        }),
                        Some(
                            ElementKind::StateInvariant(StateInvariantProps { lifeline })
                            | ElementKind::Termination(TerminationProps { lifeline }),
                        ) => {
                            if let Some(lane) = crate::sequence_edit::lane_of(view, *lifeline) {
                                g.marks.push(Mark {
                                    id: p.id,
                                    element: p.element.expect("matched"),
                                    lane,
                                    rect: *bounds,
                                    termination: matches!(
                                        element.map(|e| e.kind()),
                                        Some(ElementKind::Termination(_))
                                    ),
                                });
                            }
                        }
                        Some(
                            ElementKind::DurationConstraint(_) | ElementKind::TimeConstraint(_),
                        ) => {
                            g.constraints.push(Constraint {
                                id: p.id,
                                element: p.element.expect("matched"),
                                rect: *bounds,
                                label: p.style.name_offset,
                            });
                        }
                        _ => g.notes.push(*bounds),
                    }
                }
                // Free texts, pictures and lines stay where they are, as in Astah.
                Shape::Edge { .. }
                | Shape::Arrow { .. }
                | Shape::Text { .. }
                | Shape::Image { .. }
                | Shape::Topic { .. }
                | Shape::TimingMessage { .. }
                | Shape::TimingSpan { .. }
                | Shape::TimingMark { .. }
                | Shape::Line { .. } => {}
            }
        }
        g.place_bars();
        g
    }

    /// Lanes with their bars, the bars placed.
    #[cfg(test)]
    pub fn of_lanes(lanes: Vec<(Lane, Vec<Bar>)>) -> Self {
        let (lanes, bars): (Vec<Lane>, Vec<Vec<Bar>>) = lanes.into_iter().unzip();
        let bars = bars.into_iter().flatten().collect();
        let mut g = Geometry { lanes, bars, ..Geometry::default() };
        g.place_bars();
        g
    }

    /// Puts the heads of lanes where `heads` says (as a drag shows them before it ends), with
    /// the bars on them.
    pub fn move_heads(&mut self, heads: &HashMap<Id, Rect>) {
        for lane in &mut self.lanes {
            if let Some(&head) = heads.get(&lane.id) {
                lane.head = head;
            }
        }
        self.place_bars();
    }

    /// Gives each bar its level and x: from the top down, longer bars first, a bar lies within
    /// those above it that reach as far down, and sits one bar's width further right for each.
    fn place_bars(&mut self) {
        let mut order: Vec<usize> = (0..self.bars.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.bars[a], &self.bars[b]);
            a.top.total_cmp(&b.top).then(b.bottom.total_cmp(&a.bottom))
        });
        self.on_lane.clear();
        for i in order {
            let Bar { lane, top, bottom, width, .. } = self.bars[i];
            let placed = self.on_lane.entry(lane).or_default();
            let level = placed
                .iter()
                .filter(|&&j| self.bars[j].top <= top && bottom <= self.bars[j].bottom);
            let level = level.count();
            placed.push(i);
            let center = self.lanes.iter().find(|l| l.id == lane).map_or(0.0, |l| l.center());
            let bar = &mut self.bars[i];
            bar.level = level;
            bar.left = center - width / 2.0 + level as f32 * BAR;
        }
        for indices in self.on_lane.values_mut() {
            indices.sort_unstable();
        }
    }

    pub fn lane(&self, id: Id) -> Option<&Lane> {
        self.lanes.iter().find(|l| l.id == id)
    }

    /// The x of the line of `lane`.
    pub fn center(&self, lane: Id) -> Option<f32> {
        self.lane(lane).map(Lane::center)
    }

    /// The lifeline whose line runs at `x`: under its head, the nearest one.
    pub fn lane_at(&self, x: f32) -> Option<&Lane> {
        self.lanes
            .iter()
            .filter(|l| l.head.x - 0.5 <= x && x <= l.head.right() + 0.5)
            .min_by(|a, b| (a.center() - x).abs().total_cmp(&(b.center() - x).abs()))
    }

    /// The bars on `lane`, in the order of their presentations.
    pub fn bars_on(&self, lane: Id) -> impl Iterator<Item = &Bar> + '_ {
        self.on_lane.get(&lane).into_iter().flatten().map(|&i| &self.bars[i])
    }

    /// The innermost bar on `lane` at `y`.
    pub fn bar_at(&self, lane: Id, y: f32) -> Option<Bar> {
        self.bar_at_but(lane, y, None)
    }

    /// The innermost bar on `lane` at `y`, leaving out `except`: the one within most others, of
    /// two as deep the lower starting one.
    pub fn bar_at_but(&self, lane: Id, y: f32, except: Option<Id>) -> Option<Bar> {
        self.bars_on(lane).filter(|b| b.holds(lane, y) && Some(b.id) != except).copied().max_by(
            |a, b| {
                a.level
                    .cmp(&b.level)
                    .then(a.top.total_cmp(&b.top))
                    .then(b.bottom.total_cmp(&a.bottom))
            },
        )
    }

    /// The bar on `lane` that a message arriving at `y` starts, if any: the innermost.
    pub fn bar_starting(&self, lane: Id, y: f32) -> Option<Bar> {
        self.bars_on(lane).filter(|b| (b.top - y).abs() < 0.5).max_by_key(|b| b.level).copied()
    }

    /// The cross that ends `lane` without a destroy message, if any.
    pub fn termination(&self, lane: Id) -> Option<&Mark> {
        self.marks.iter().find(|m| m.termination && m.lane == lane)
    }

    /// The state invariants on `lane`.
    pub fn invariants(&self, lane: Id) -> impl Iterator<Item = &Mark> {
        self.marks.iter().filter(move |m| !m.termination && m.lane == lane)
    }

    /// The message presentation showing the message `element`, if this diagram shows it.
    pub fn message_of(&self, element: Id) -> Option<&Msg> {
        self.messages.iter().find(|m| m.element == Some(element))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(id: u128, top: f32, bottom: f32) -> Bar {
        let lane = Id::from_u128(1);
        Bar { id: Id::from_u128(id), lane, top, bottom, left: 0.0, width: BAR, level: 0 }
    }

    fn geometry(bars: Vec<Bar>) -> Geometry {
        let lane = Lane {
            id: Id::from_u128(1),
            lifeline: Id::from_u128(2),
            head: Rect::new(60.0, 40.0, 80.0, 30.0),
            icon: HeadIcon::Box,
            below: 0.0,
            length: 300.0,
            destroyed: false,
        };
        Geometry::of_lanes(vec![(lane, bars)])
    }

    #[test]
    fn bars_within_others_sit_further_right_and_are_found_first() {
        let lane = Id::from_u128(1);
        // Listed inner first: the order of the presentations does not matter.
        let g = geometry(vec![bar(11, 120.0, 150.0), bar(10, 100.0, 200.0), bar(12, 160.0, 250.0)]);
        let left = |id: u128| g.bars.iter().find(|b| b.id == Id::from_u128(id)).unwrap().left;
        assert_eq!((left(10), left(11), left(12)), (95.0, 105.0, 95.0));
        assert_eq!(g.bar_at(lane, 130.0).map(|b| b.id), Some(Id::from_u128(11)));
        assert_eq!(g.bar_at(lane, 110.0).map(|b| b.id), Some(Id::from_u128(10)));
        // Where two overlap without nesting, the lower starting one.
        assert_eq!(g.bar_at(lane, 180.0).map(|b| b.id), Some(Id::from_u128(12)));
        let but = g.bar_at_but(lane, 130.0, Some(Id::from_u128(11)));
        assert_eq!(but.map(|b| b.id), Some(Id::from_u128(10)));
        assert_eq!(g.bar_starting(lane, 120.0).map(|b| b.id), Some(Id::from_u128(11)));
        assert!(g.bar_at(lane, 260.0).is_none());
    }

    #[test]
    fn a_name_on_more_lines_moves_the_line_down() {
        let h = line_height(12.0);
        assert_eq!(name_below(1, HeadIcon::Box), 0.0);
        assert_eq!(name_below(2, HeadIcon::Box), h);
        assert_eq!(name_below(1, HeadIcon::Actor), h);
        assert_eq!(name_below(3, HeadIcon::Actor), 3.0 * h);
    }
}
