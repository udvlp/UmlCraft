//! Timing diagrams (`DiagramKind::Timing`): the states of an interaction's lifelines along a
//! time axis, one lane per lifeline below the other, with the messages between them and
//! constraints on durations and points in time.
//!
//! The diagram stores the axis (`TimingProps`: tick labels and widths), each lifeline its
//! states and when it changes between them (`LifelineTiming`). The lanes are lifeline
//! presentations (`Shape::Node`) in view order; [`tidy`] keeps their stored bounds where
//! [`Layout`] puts them, so only their order and height are the user's. Messages
//! (`Shape::TimingMessage`), duration constraints (`Shape::TimingSpan`) and time constraints
//! (`Shape::TimingMark`) store times in ticks: 2.5 is halfway from the third tick to the
//! fourth.
//!
//! Measured in Astah: the frame at (10, 10), the first lane 40 below its top, a name column
//! of at least 40 and a column of state labels of at least 100 before the first tick, state
//! rows 20 apart, ticks 50 apart drawn 10 above and below the frame's bottom edge with their
//! labels below it. Astah writes the lifeline's name upwards in the name column; UmlCraft
//! writes it across, and the column grows to hold it.

use std::collections::HashMap;

use umlcraft_model::{
    DiagramKind, DurationConstraintProps, EdgeLabels, ElementData, ElementKind, Id, LifelineProps,
    LifelineTiming, MessageSort, Model, ModelError, Point, Presentation, Rect, Result, Shape,
    Style, Tick, TimeConstraintProps, TimingProps, Tx, View,
};

use crate::scene::{
    EdgeLabel, EdgeShape, EndMarker, Figure, LabelAlign, LineStyle, NodeShape, Row, RowRole,
    TextMeasure, line_height,
};

/// Where the frame's top left corner is.
pub const FRAME_AT: Point = Point::new(10.0, 10.0);
/// From the frame's top to the first lane.
const LANES_TOP: f32 = 40.0;
const NAME_MIN: f32 = 40.0;
const NAME_PAD: f32 = 20.0;
const LABELS_MIN: f32 = 100.0;
const LABEL_PAD: f32 = 20.0;
/// Between state rows, and above the first.
const ROW_GAP: f32 = 20.0;
pub const LANE_MIN: f32 = 40.0;
/// From the end of the axis to the frame's right edge, and from the last lane to its bottom.
const FRAME_RIGHT: f32 = 23.33;
const FRAME_BELOW: f32 = 26.34;
/// How far a tick reaches above and below the frame's bottom edge.
pub const TICK_HALF: f32 = 10.0;
/// A message's label: its center below the middle of the arrow.
const MESSAGE_LABEL_BELOW: f32 = 9.0;
/// A duration constraint's label: its center above the line.
const SPAN_LABEL_ABOVE: f32 = 9.0;
/// The bars at a duration constraint's ends.
pub const SPAN_BAR: f32 = 20.0;
/// A time constraint's line, as Astah draws a new one.
pub const MARK_OFFSET: Point = Point::new(21.67, -33.07);
const MARK_LABEL_ABOVE: f32 = 7.55;
const FONT: f32 = 12.0;

fn row_height() -> f32 {
    line_height(FONT)
}

/// The time axis of timing diagram `diagram`.
pub fn props(model: &Model, diagram: Id) -> Option<&TimingProps> {
    match model.get(diagram)?.kind() {
        ElementKind::Diagram(p) if p.diagram == DiagramKind::Timing => Some(&p.timing),
        _ => None,
    }
}

/// The states and changes of `lifeline`.
pub fn lifeline_timing(model: &Model, lifeline: Id) -> Option<&LifelineTiming> {
    match model.get(lifeline)?.kind() {
        ElementKind::Lifeline(p) => Some(&p.timing),
        _ => None,
    }
}

/// What a lane says in its name column: `name : Type`, `: Type` or the name alone.
pub fn lifeline_text(model: &Model, lifeline: Id) -> String {
    let Some(e) = model.get(lifeline) else { return String::new() };
    let represents = match e.kind() {
        ElementKind::Lifeline(p) => p.represents,
        _ => None,
    };
    let type_name = represents.and_then(|c| model.get(c)).map(|c| c.name());
    match type_name {
        Some(t) if e.name().is_empty() => format!(": {t}"),
        Some(t) => format!("{} : {t}", e.name()),
        None => e.name().to_owned(),
    }
}

/// The lane presentations of a timing diagram's view, top to bottom, with their lifelines.
pub fn lanes<'v>(model: &Model, view: &'v View) -> Vec<(&'v Presentation, Id)> {
    view.presentations()
        .iter()
        .filter(|p| matches!(p.shape, Shape::Node { .. }))
        .filter_map(|p| {
            let e = p.element?;
            matches!(model.get(e)?.kind(), ElementKind::Lifeline(_)).then_some((p, e))
        })
        .collect()
}

/// Where a timing diagram's parts are drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub frame: Rect,
    /// The ticks' x, left to right, and the distance from each to the next.
    pub ticks: Vec<f32>,
    pub widths: Vec<f32>,
    /// Where the axis ends: the first tick's x without ticks.
    pub end: f32,
    pub name_width: f32,
    pub label_width: f32,
    pub lanes: Vec<Lane>,
}

/// A lane: its lifeline's presentation, its bounds and the heights of its state lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub presentation: Id,
    pub lifeline: Id,
    pub rect: Rect,
    pub levels: Vec<f32>,
}

impl Layout {
    pub fn of(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Option<Self> {
        let props = props(model, diagram)?;
        let view = model.view(diagram)?;
        let lanes = lanes(model, view);
        let h = row_height();
        let mut name_width = NAME_MIN;
        let mut label_width = LABELS_MIN;
        for &(_, lifeline) in &lanes {
            let name = lifeline_text(model, lifeline);
            name_width = name_width.max(measure.width(&name, FONT, false) + NAME_PAD);
            for state in lifeline_timing(model, lifeline).map_or(&[][..], |t| &t.states) {
                label_width = label_width.max(measure.width(state, FONT, false) + LABEL_PAD);
            }
        }
        let first = FRAME_AT.x + name_width + label_width;
        let mut ticks = Vec::with_capacity(props.ticks.len());
        let mut widths = Vec::with_capacity(props.ticks.len());
        let mut x = first;
        for tick in &props.ticks {
            ticks.push(x);
            let w = f32::from(tick.width.max(1));
            widths.push(w);
            x += w;
        }
        let end = x;
        let mut top = FRAME_AT.y + LANES_TOP;
        let mut out = Vec::with_capacity(lanes.len());
        for (p, lifeline) in lanes {
            let n = lifeline_timing(model, lifeline).map_or(0, |t| t.states.len());
            let min = LANE_MIN.max(ROW_GAP + n as f32 * (h + ROW_GAP));
            let height = p.bounds().map_or(min, |b| b.height.max(min));
            let levels =
                (0..n).map(|i| top + ROW_GAP + i as f32 * (h + ROW_GAP) + h / 2.0).collect();
            out.push(Lane {
                presentation: p.id,
                lifeline,
                rect: Rect::new(FRAME_AT.x, top, 0.0, height),
                levels,
            });
            top += height;
        }
        let bottom = if out.is_empty() { top + LANE_MIN } else { top };
        let frame = Rect::new(
            FRAME_AT.x,
            FRAME_AT.y,
            end + FRAME_RIGHT - FRAME_AT.x,
            bottom + FRAME_BELOW - FRAME_AT.y,
        );
        for lane in &mut out {
            lane.rect.width = frame.width;
        }
        Some(Self { frame, ticks, widths, end, name_width, label_width, lanes: out })
    }

    /// The x of time `t` (in ticks).
    pub fn x_at(&self, t: f32) -> f32 {
        let Some(&first) = self.ticks.first() else { return self.end };
        if t <= 0.0 {
            return first;
        }
        let i = t.floor() as usize;
        match self.ticks.get(i) {
            Some(&x) => x + (t - i as f32) * self.widths[i],
            None => self.end,
        }
    }

    /// The time (in ticks) at `x`, between 0 and the number of ticks.
    pub fn time_at(&self, x: f32) -> f32 {
        for (i, (&tx, &w)) in self.ticks.iter().zip(&self.widths).enumerate() {
            if x < tx + w {
                return (i as f32 + (x - tx) / w).max(0.0);
            }
        }
        self.ticks.len() as f32
    }

    pub fn lane(&self, presentation: Id) -> Option<&Lane> {
        self.lanes.iter().find(|l| l.presentation == presentation)
    }

    pub fn lane_of(&self, lifeline: Id) -> Option<&Lane> {
        self.lanes.iter().find(|l| l.lifeline == lifeline)
    }

    /// The lane at height `y`.
    pub fn lane_at(&self, y: f32) -> Option<&Lane> {
        self.lanes.iter().find(|l| y >= l.rect.y && y < l.rect.bottom())
    }

    /// Under `p`: the lane, the tick whose interval holds `p` (if `p` is right of the first
    /// tick) and the state whose row is nearest (if any is within half a row step).
    pub fn cell_at(&self, p: Point) -> Option<(&Lane, Option<u32>, Option<u32>)> {
        let lane = self.lane_at(p.y)?;
        let first = self.ticks.first().copied().unwrap_or(self.end);
        let tick = (p.x >= first && p.x < self.end).then(|| self.time_at(p.x).floor() as u32);
        let step = row_height() + ROW_GAP;
        let state = lane
            .levels
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - p.y).abs().total_cmp(&(b.1 - p.y).abs()))
            .filter(|(_, y)| (*y - p.y).abs() <= step / 2.0)
            .map(|(i, _)| i as u32);
        Some((lane, tick, state))
    }

    /// The lifeline's state line on `lane`: one polyline through its changes.
    pub fn timeline(&self, lane: &Lane, timing: &LifelineTiming) -> Vec<Point> {
        let n = self.ticks.len() as u32;
        let changes: Vec<_> = timing
            .changes
            .iter()
            .filter(|c| c.tick < n && (c.state as usize) < lane.levels.len())
            .collect();
        let mut points: Vec<Point> = Vec::new();
        let mut push = |p: Point| {
            if points.last().is_none_or(|l| l.distance(p) > 0.01) {
                points.push(p);
            }
        };
        for (i, c) in changes.iter().enumerate() {
            let y = lane.levels[c.state as usize];
            let x0 = self.x_at(c.tick as f32);
            let next = changes.get(i + 1);
            let x1 = next.map_or(self.end, |n| self.x_at(n.tick as f32));
            push(Point::new(x0, y));
            match next {
                Some(n) if c.continuous => push(Point::new(x1, lane.levels[n.state as usize])),
                _ => push(Point::new(x1, y)),
            }
        }
        points
    }

    /// The height of the lifeline's state line on `lane` at time `t`, if it is known then.
    pub fn level_at(&self, lane: &Lane, timing: &LifelineTiming, t: f32) -> Option<f32> {
        let line = self.timeline(lane, timing);
        let x = self.x_at(t);
        let first = line.first()?;
        if x < first.x - 0.01 {
            return None;
        }
        // The last segment that reaches x; on a step, the level it steps to.
        line.windows(2).rev().find(|w| w[0].x <= x + 0.01 && w[1].x >= x - 0.01).map(|w| {
            let (a, b) = (w[0], w[1]);
            if (b.x - a.x).abs() < 0.01 { b.y } else { a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x) }
        })
    }

    /// Where a message's end on `lane` at time `t` is: on the state line, else the lane's middle.
    pub fn point_at(&self, model: &Model, lane: &Lane, t: f32) -> Point {
        let y = lifeline_timing(model, lane.lifeline)
            .and_then(|timing| self.level_at(lane, timing, t))
            .unwrap_or(lane.rect.center().y);
        Point::new(self.x_at(t), y)
    }
}

fn row(text: String, rect: Rect, element: Option<Id>, align: LabelAlign) -> Row {
    Row {
        text,
        rect,
        size: FONT,
        bold: false,
        italic: false,
        underline: false,
        align,
        role: RowRole::Name,
        element,
        hinted: false,
        color: None,
    }
}

/// What a message says on a timing diagram: `[guard] name(arguments)`, the parentheses only
/// with arguments, as in Astah.
fn message_text(model: &Model, message: Id) -> String {
    let Some(e) = model.get(message) else { return String::new() };
    let ElementKind::Message(m) = e.kind() else { return e.name().to_owned() };
    let guard = if m.guard.trim().is_empty() { String::new() } else { format!("[{}] ", m.guard) };
    let arguments =
        if m.arguments.trim().is_empty() { String::new() } else { format!("({})", m.arguments) };
    format!("{guard}{}{arguments}", e.name()).trim().to_owned()
}

/// A constraint's text in braces, or nothing without one.
fn braced(model: &Model, element: Option<Id>) -> String {
    let name = element.and_then(|e| model.get(e)).map_or("", |e| e.name()).trim();
    if name.is_empty() { String::new() } else { format!("{{{name}}}") }
}

/// Builds the timing diagram's lanes in `nodes` (the lifeline presentations' nodes, which
/// it lays out), adds the frame, the duration and time constraints, and returns the
/// messages' lines.
pub fn arrange(
    model: &Model,
    diagram: Id,
    view: &View,
    nodes: &mut Vec<NodeShape>,
    measure: &dyn TextMeasure,
) -> Vec<EdgeShape> {
    let Some(layout) = Layout::of(model, diagram, measure) else { return Vec::new() };
    let h = row_height();
    let lanes: HashMap<Id, &Lane> = layout.lanes.iter().map(|l| (l.presentation, l)).collect();
    for node in nodes.iter_mut() {
        let Some(lane) = lanes.get(&node.id) else { continue };
        let r = lane.rect;
        let name = Rect::new(r.x + 1.0, r.y, layout.name_width, r.height);
        let text = lifeline_text(model, lane.lifeline);
        let w = measure.width(&text, FONT, false);
        let mut rows = vec![row(
            text,
            Rect::new(name.center().x - w / 2.0, name.center().y - h / 2.0, w, h),
            Some(lane.lifeline),
            LabelAlign::Center,
        )];
        let timing = lifeline_timing(model, lane.lifeline);
        let labels_x = r.x + layout.name_width;
        for (state, &y) in timing.map_or(&[][..], |t| &t.states).iter().zip(&lane.levels) {
            let w = measure.width(state, FONT, false);
            let x = labels_x + (layout.label_width - w) / 2.0;
            rows.push(Row {
                role: RowRole::Member,
                ..row(state.clone(), Rect::new(x, y - h / 2.0, w, h), None, LabelAlign::Center)
            });
        }
        let line = timing.map_or_else(Vec::new, |t| layout.timeline(lane, t));
        node.rect = r;
        node.figure = Figure::TimingLane { name, line };
        node.rows = rows;
        node.stroke = view.get(node.id).and_then(|p| p.style.stroke);
    }
    // The frame, with the ticks of the axis below the lanes.
    let name = model.get(diagram).map_or("", |d| d.name());
    let (figure, mut rows) =
        crate::sequence::frame_with_tab("sd", 27.0, name, layout.frame, diagram, measure);
    let tab = match figure {
        Figure::Frame { tab } => tab,
        _ => Rect::default(),
    };
    let mut frame = layout.frame;
    frame.width = frame.width.max(tab.width + 20.0);
    let props = props(model, diagram);
    for (i, &x) in layout.ticks.iter().enumerate() {
        let text = props.map_or_else(String::new, |p| p.tick_text(i));
        if text.is_empty() {
            continue;
        }
        let w = measure.width(&text, FONT, false);
        rows.push(row(
            text,
            Rect::new(x - 5.0, frame.bottom() + TICK_HALF, w, h),
            None,
            LabelAlign::Left,
        ));
    }
    let mut separators: Vec<f32> = layout.lanes.iter().map(|l| l.rect.y).collect();
    separators.extend(layout.lanes.last().map(|l| l.rect.bottom()));
    nodes.insert(
        0,
        NodeShape {
            id: diagram,
            element: Some(diagram),
            rect: frame,
            figure: Figure::TimingFrame { tab, lanes: separators, ticks: layout.ticks.clone() },
            rows,
            fill: None,
            stroke: None,
        },
    );
    let mut edges = Vec::new();
    for p in view.presentations() {
        match &p.shape {
            Shape::TimingMessage { source, target, send, receive, labels } => {
                let (Some(a), Some(b)) = (lanes.get(source), lanes.get(target)) else { continue };
                let from = layout.point_at(model, a, *send);
                let to = layout.point_at(model, b, *receive);
                let sort = p.element.and_then(|e| model.get(e)).and_then(|e| match e.kind() {
                    ElementKind::Message(m) => Some(m.sort),
                    _ => None,
                });
                let (line, target_marker) = match sort {
                    Some(MessageSort::Asynchronous) => (LineStyle::Solid, EndMarker::OpenArrow),
                    Some(MessageSort::Reply) => (LineStyle::Dashed, EndMarker::OpenArrow),
                    _ => (LineStyle::Solid, EndMarker::FilledArrow),
                };
                let text = p.element.map(|m| message_text(model, m)).unwrap_or_default();
                let mid = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
                let label = match labels.name {
                    Some(top_left) => EdgeLabel::new(text, top_left, LabelAlign::Left),
                    None => EdgeLabel::new(
                        text,
                        Point::new(mid.x, mid.y + MESSAGE_LABEL_BELOW - h / 2.0),
                        LabelAlign::Center,
                    ),
                };
                edges.push(EdgeShape {
                    line,
                    target_marker,
                    labels: if label.text.is_empty() { Vec::new() } else { vec![label] },
                    fixed: true,
                    stroke: p.style.stroke,
                    ..EdgeShape::new(p.id, vec![from, to], [Rect::default(); 2])
                });
            }
            Shape::TimingSpan { from, to, y } => {
                let (left, right) = (layout.x_at(*from), layout.x_at(*to));
                let (left, right) = (left.min(right), left.max(right));
                let bar = Rect::new(left, y - SPAN_BAR / 2.0, right - left, SPAN_BAR);
                let text = braced(model, p.element);
                let w = measure.width(&text, FONT, false);
                let label =
                    Rect::new((left + right) / 2.0 - w / 2.0, y - SPAN_LABEL_ABOVE - h / 2.0, w, h);
                nodes.push(NodeShape {
                    id: p.id,
                    element: p.element,
                    rect: bar.union(&label),
                    figure: Figure::TimingSpan { y: *y, left, right },
                    rows: vec![row(text, label, p.element, LabelAlign::Center)],
                    fill: None,
                    stroke: p.style.stroke,
                });
            }
            Shape::TimingMark { lane, at, offset } => {
                let Some(lane) = lanes.get(lane) else { continue };
                let from = layout.point_at(model, lane, *at);
                let to = from.offset(offset.x, offset.y);
                let text = braced(model, p.element);
                let w = measure.width(&text, FONT, false);
                let label = Rect::new(to.x, to.y - MARK_LABEL_ABOVE - h / 2.0, w, h);
                nodes.push(NodeShape {
                    id: p.id,
                    element: p.element,
                    rect: Rect::from_corners(from, from)
                        .union(&Rect::from_corners(to, to))
                        .union(&label),
                    figure: Figure::TimeTick { from, to },
                    rows: vec![row(text, label, p.element, LabelAlign::Left)],
                    fill: None,
                    stroke: p.style.stroke,
                });
            }
            _ => {}
        }
    }
    edges
}

// ---------------------------------------------------------------------------------------
// Editing

/// The interaction a timing diagram shows.
pub fn interaction(model: &Model, diagram: Id) -> Option<Id> {
    model.get(diagram)?.owner()
}

/// Gives a new timing diagram its axis.
pub fn start(tx: &mut Tx<'_>, diagram: Id) -> Result<()> {
    set_props(tx, diagram, |p| *p = TimingProps::numbered(umlcraft_model::timing::NEW_TICKS))
}

/// Changes the time axis of `diagram`.
pub fn set_props(tx: &mut Tx<'_>, diagram: Id, f: impl FnOnce(&mut TimingProps)) -> Result<()> {
    tx.update(diagram, |data| {
        if let ElementKind::Diagram(p) = &mut data.kind {
            f(&mut p.timing);
            p.timing.ticks.truncate(umlcraft_model::timing::MAX_TICKS);
        }
    })
}

/// Changes the states and changes of `lifeline`.
pub fn set_timing(
    tx: &mut Tx<'_>,
    lifeline: Id,
    f: impl FnOnce(&mut LifelineTiming),
) -> Result<()> {
    tx.update(lifeline, |data| {
        if let ElementKind::Lifeline(p) = &mut data.kind {
            f(&mut p.timing);
            p.timing.normalize();
        }
    })
}

/// Gives `lifeline` the states `names`, top to bottom. Changes to a state that keeps its name
/// keep pointing at it; changes to a state no longer listed go.
pub fn set_states(tx: &mut Tx<'_>, lifeline: Id, names: Vec<String>) -> Result<()> {
    set_timing(tx, lifeline, |t| {
        let old = std::mem::take(&mut t.states);
        let index = |s: u32| -> Option<u32> {
            let name = old.get(s as usize)?;
            names.iter().position(|n| n == name).map(|i| i as u32)
        };
        t.changes.retain_mut(|c| match index(c.state) {
            Some(i) => {
                c.state = i;
                true
            }
            None => false,
        });
        t.states = names;
    })
}

/// Puts `lifeline` into state `state` from `tick` on.
pub fn set_state(
    tx: &mut Tx<'_>,
    lifeline: Id,
    tick: u32,
    state: u32,
    continuous: bool,
) -> Result<()> {
    set_timing(tx, lifeline, |t| t.set(tick, state, continuous))
}

/// Adds a lifeline named `name` (an instance of `represents`) to the timing diagram's
/// interaction and a lane for it below the others. Returns the lifeline and the lane.
pub fn add_lifeline(
    tx: &mut Tx<'_>,
    diagram: Id,
    name: &str,
    represents: Option<Id>,
) -> Result<(Id, Id)> {
    let owner = interaction(tx.model(), diagram).ok_or(ModelError::NotFound(diagram))?;
    let kind = ElementKind::Lifeline(LifelineProps { represents, ..Default::default() });
    let lifeline = tx.create(owner, ElementData::new(name, kind))?;
    let lane = add_lane(tx, diagram, lifeline)?;
    Ok((lifeline, lane))
}

/// Shows `lifeline` on the timing diagram in a lane below the others.
pub fn add_lane(tx: &mut Tx<'_>, diagram: Id, lifeline: Id) -> Result<Id> {
    let rect = Rect::new(FRAME_AT.x, FRAME_AT.y + LANES_TOP, 0.0, LANE_MIN);
    tx.add_node(diagram, Some(lifeline), rect)
}

/// Draws a message `name` from lane `source` to lane `target`, sent at `send` and received
/// at `receive` (in ticks). Returns the message.
#[allow(clippy::too_many_arguments)]
pub fn connect(
    tx: &mut Tx<'_>,
    diagram: Id,
    source: Id,
    target: Id,
    send: f32,
    receive: f32,
    sort: MessageSort,
    name: &str,
) -> Result<Id> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let lifeline = |lane: Id| view.get(lane).and_then(|p| p.element);
    let (Some(from), Some(to)) = (lifeline(source), lifeline(target)) else {
        return Err(ModelError::NotFound(source));
    };
    let owner = interaction(model, diagram).ok_or(ModelError::NotFound(diagram))?;
    let message = tx.create(owner, ElementData::new(name, ElementKind::message(sort, from, to)))?;
    tx.add_presentation(
        diagram,
        Presentation {
            id: Id::generate(),
            element: Some(message),
            shape: Shape::TimingMessage {
                source,
                target,
                send: send.max(0.0),
                receive: receive.max(0.0),
                labels: EdgeLabels::default(),
            },
            style: Style::default(),
        },
    )?;
    Ok(message)
}

/// Adds a duration constraint `text` on the lifeline of lane `lane` from time `from` to `to`,
/// drawn at height `y`. Returns the constraint.
pub fn add_duration(
    tx: &mut Tx<'_>,
    diagram: Id,
    lane: Id,
    from: f32,
    to: f32,
    y: f32,
    text: &str,
) -> Result<Id> {
    let model = tx.model();
    let lifeline = model.view_of(diagram)?.get(lane).and_then(|p| p.element);
    let lifeline = lifeline.ok_or(ModelError::NotFound(lane))?;
    let owner = interaction(model, diagram).ok_or(ModelError::NotFound(diagram))?;
    let kind =
        ElementKind::DurationConstraint(DurationConstraintProps { from: lifeline, to: lifeline });
    let constraint = tx.create(owner, ElementData::new(text, kind))?;
    let (from, to) = (from.min(to).max(0.0), from.max(to).max(0.0));
    tx.add_presentation(
        diagram,
        Presentation {
            id: Id::generate(),
            element: Some(constraint),
            shape: Shape::TimingSpan { from, to, y },
            style: Style::default(),
        },
    )?;
    Ok(constraint)
}

/// Adds a time constraint `text` on the lifeline of lane `lane` at time `at`. Returns the
/// constraint.
pub fn add_time_constraint(
    tx: &mut Tx<'_>,
    diagram: Id,
    lane: Id,
    at: f32,
    text: &str,
) -> Result<Id> {
    let model = tx.model();
    let lifeline = model.view_of(diagram)?.get(lane).and_then(|p| p.element);
    let lifeline = lifeline.ok_or(ModelError::NotFound(lane))?;
    let owner = interaction(model, diagram).ok_or(ModelError::NotFound(diagram))?;
    let kind = ElementKind::TimeConstraint(TimeConstraintProps { message: lifeline });
    let constraint = tx.create(owner, ElementData::new(text, kind))?;
    tx.add_presentation(
        diagram,
        Presentation {
            id: Id::generate(),
            element: Some(constraint),
            shape: Shape::TimingMark { lane, at: at.max(0.0), offset: MARK_OFFSET },
            style: Style::default(),
        },
    )?;
    Ok(constraint)
}

/// Inserts a tick labeled `label` before tick `index` (at the end past the last): the
/// lifelines' changes, messages and constraints from there on move one tick on. An axis of
/// [`MAX_TICKS`](umlcraft_model::timing::MAX_TICKS) ticks stays as it is.
pub fn insert_tick(tx: &mut Tx<'_>, diagram: Id, index: usize, label: &str) -> Result<()> {
    let n = props(tx.model(), diagram).map_or(0, |p| p.ticks.len());
    if n >= umlcraft_model::timing::MAX_TICKS {
        return Ok(());
    }
    let index = index.min(n);
    set_props(tx, diagram, |p| p.ticks.insert(index, Tick::new(label)))?;
    shift_times(tx, diagram, index as f32, 1.0, |t| t.insert_tick(index as u32))
}

/// Removes tick `index`: changes at it go, later ones and times after it move one back, and
/// times between it and the next tick go to where it was.
pub fn remove_tick(tx: &mut Tx<'_>, diagram: Id, index: usize) -> Result<()> {
    let n = props(tx.model(), diagram).map_or(0, |p| p.ticks.len());
    if index >= n {
        return Ok(());
    }
    set_props(tx, diagram, |p| {
        p.ticks.remove(index);
    })?;
    shift_times(tx, diagram, index as f32, -1.0, |t| t.remove_tick(index as u32))
}

/// Moves every time from `from` on by `by` ticks, though not before `from`, and lets `f`
/// adjust each lifeline's changes.
fn shift_times(
    tx: &mut Tx<'_>,
    diagram: Id,
    from: f32,
    by: f32,
    f: impl Fn(&mut LifelineTiming),
) -> Result<()> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let lifelines: Vec<Id> = lanes(model, view).iter().map(|&(_, l)| l).collect();
    let shift = |t: &mut f32| {
        if *t >= from {
            *t = (*t + by).max(from);
        }
    };
    let updates: Vec<(Id, Shape)> = view
        .presentations()
        .iter()
        .filter_map(|p| {
            let mut shape = p.shape.clone();
            match &mut shape {
                Shape::TimingMessage { send: a, receive: b, .. }
                | Shape::TimingSpan { from: a, to: b, .. } => {
                    shift(a);
                    shift(b);
                }
                Shape::TimingMark { at, .. } => shift(at),
                _ => return None,
            }
            (shape != p.shape).then_some((p.id, shape))
        })
        .collect();
    for (id, shape) in updates {
        tx.update_presentation(diagram, id, |p| p.shape = shape)?;
    }
    for lifeline in lifelines {
        set_timing(tx, lifeline, &f)?;
    }
    Ok(())
}

/// Moves the message, duration constraint or time constraint `presentation` by (`dx`, `dy`)
/// as drawn: messages and duration constraints along the axis (a duration also up and down),
/// a time constraint's label anywhere.
pub fn drag(
    tx: &mut Tx<'_>,
    diagram: Id,
    presentation: Id,
    dx: f32,
    dy: f32,
    measure: &dyn TextMeasure,
) -> Result<()> {
    let model = tx.model();
    let Some(layout) = Layout::of(model, diagram, measure) else { return Ok(()) };
    let moved = |t: f32| layout.time_at(layout.x_at(t) + dx);
    tx.update_presentation(diagram, presentation, |p| match &mut p.shape {
        Shape::TimingMessage { send, receive, .. } => {
            (*send, *receive) = (moved(*send), moved(*receive));
        }
        Shape::TimingSpan { from, to, y } => {
            (*from, *to) = (moved(*from), moved(*to));
            *y += dy;
        }
        Shape::TimingMark { offset, .. } => *offset = offset.offset(dx, dy),
        _ => {}
    })
}

/// Sets when the message `presentation` is sent and received.
pub fn set_message_times(
    tx: &mut Tx<'_>,
    diagram: Id,
    presentation: Id,
    send: Option<f32>,
    receive: Option<f32>,
) -> Result<()> {
    tx.update_presentation(diagram, presentation, |p| {
        if let Shape::TimingMessage { send: s, receive: r, .. } = &mut p.shape {
            if let Some(v) = send {
                *s = v.max(0.0);
            }
            if let Some(v) = receive {
                *r = v.max(0.0);
            }
        }
    })
}

/// Puts the lanes in the order of their stored heights after some of them were dragged:
/// a lane dropped above another goes before it.
pub fn after_drag(tx: &mut Tx<'_>, diagram: Id) -> Result<()> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let current: Vec<(Id, f32)> = lanes(model, view)
        .iter()
        .map(|(p, _)| (p.id, p.bounds().map_or(0.0, |b| b.center().y)))
        .collect();
    let mut sorted = current.clone();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
    if sorted.iter().map(|l| l.0).eq(current.iter().map(|l| l.0)) {
        return Ok(());
    }
    for (id, _) in sorted {
        tx.bring_to_front(diagram, id)?;
    }
    Ok(())
}

/// Keeps the stored bounds of the lanes of every timing diagram in `diagrams` where the
/// layout draws them, so that dragging and resizing start from what is shown.
pub fn tidy(tx: &mut Tx<'_>, diagrams: &[Id], measure: &dyn TextMeasure) -> Result<()> {
    for &diagram in diagrams {
        let Some(layout) = Layout::of(tx.model(), diagram, measure) else { continue };
        let view = tx.model().view_of(diagram)?;
        let changed: Vec<(Id, Rect)> = layout
            .lanes
            .iter()
            .filter(|l| view.get(l.presentation).and_then(|p| p.bounds()) != Some(l.rect))
            .map(|l| (l.presentation, l.rect))
            .collect();
        for (id, rect) in changed {
            tx.set_bounds(diagram, id, rect)?;
        }
    }
    Ok(())
}

/// The timing diagrams of `model`.
pub fn diagrams(model: &Model) -> Vec<Id> {
    model
        .elements()
        .filter(|e| matches!(e.kind(), ElementKind::Diagram(p) if p.diagram == DiagramKind::Timing))
        .map(|e| e.id())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::ApproxMeasure;
    use umlcraft_model::Document;

    fn sample() -> (Document, Id, Id, Id) {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let mut ids = (Id::generate(), Id::generate(), Id::generate());
        doc.edit("timing", |tx| {
            let diagram = crate::edit::create_diagram(tx, root, DiagramKind::Timing, "Access")?;
            let (user, lane_a) = add_lifeline(tx, diagram, "user", None)?;
            let (_, lane_b) = add_lifeline(tx, diagram, "door", None)?;
            set_states(tx, user, vec!["Idle".into(), "Waiting".into(), "Done".into()])?;
            set_state(tx, user, 0, 0, false)?;
            set_state(tx, user, 2, 1, false)?;
            set_state(tx, user, 5, 2, true)?;
            set_state(tx, user, 7, 0, false)?;
            ids = (diagram, lane_a, lane_b);
            Ok(())
        })
        .unwrap();
        (doc, ids.0, ids.1, ids.2)
    }

    #[test]
    fn lanes_stack_below_each_other_and_lines_follow_the_states() {
        let (doc, diagram, a, b) = sample();
        let layout = Layout::of(doc.model(), diagram, &ApproxMeasure).unwrap();
        assert_eq!(layout.ticks.len(), umlcraft_model::timing::NEW_TICKS);
        assert_eq!(layout.ticks[1] - layout.ticks[0], 50.0);
        let (la, lb) = (layout.lane(a).unwrap(), layout.lane(b).unwrap());
        assert_eq!(la.rect.y, FRAME_AT.y + LANES_TOP);
        assert_eq!(lb.rect.y, la.rect.bottom());
        assert_eq!(la.levels.len(), 3);
        let timing = lifeline_timing(doc.model(), la.lifeline).unwrap();
        let line = layout.timeline(la, timing);
        assert_eq!(line[0], Point::new(layout.ticks[0], la.levels[0]));
        // Halfway along the slope from tick 5 to tick 7.
        let mid = layout.level_at(la, timing, 6.0).unwrap();
        assert!((mid - (la.levels[2] + la.levels[0]) / 2.0).abs() < 0.01);
        assert_eq!(layout.level_at(la, timing, 3.5), Some(la.levels[1]));
        assert!((layout.time_at(layout.x_at(3.25)) - 3.25).abs() < 1e-4);
    }

    #[test]
    fn messages_and_constraints_are_drawn_and_move_with_the_ticks() {
        let (mut doc, diagram, a, b) = sample();
        crate::edit::apply(&mut doc, "draw", &ApproxMeasure, |tx| {
            connect(tx, diagram, a, b, 2.5, 3.0, MessageSort::Synchronous, "open")?;
            add_duration(tx, diagram, a, 2.0, 5.0, 200.0, "d..3*d")?;
            add_time_constraint(tx, diagram, a, 5.0, "t..t+3")?;
            Ok(())
        })
        .unwrap();
        // No sequence frame comes along with the constraints.
        let view = doc.model().view(diagram).unwrap();
        assert!(view.presentations().iter().all(|p| p.element != Some(diagram)));
        let scene = crate::scene::build(doc.model(), diagram, &Default::default(), &ApproxMeasure);
        assert!(scene.nodes.iter().any(|n| matches!(n.figure, Figure::TimingFrame { .. })));
        assert!(scene.nodes.iter().any(|n| n.rows.iter().any(|r| r.text == "{d..3*d}")));
        let message = scene.edges.iter().find(|e| e.labels.iter().any(|l| l.text == "open"));
        let message = message.expect("the message's line");
        let layout = Layout::of(doc.model(), diagram, &ApproxMeasure).unwrap();
        assert_eq!(message.points[0].x, layout.x_at(2.5));
        doc.edit("insert", |tx| insert_tick(tx, diagram, 1, "x")).unwrap();
        let view = doc.model().view(diagram).unwrap();
        let send = view.presentations().iter().find_map(|p| match p.shape {
            Shape::TimingMessage { send, .. } => Some(send),
            _ => None,
        });
        assert_eq!(send, Some(3.5));
        let user = lifeline_timing(doc.model(), layout.lane(a).unwrap().lifeline).unwrap();
        assert_eq!(user.changes.iter().map(|c| c.tick).collect::<Vec<_>>(), [0, 3, 6, 8]);
    }

    /// The times of the messages, duration and time constraints on `diagram`, in order.
    fn times(doc: &Document, diagram: Id) -> Vec<f32> {
        let view = doc.model().view(diagram).unwrap();
        view.presentations()
            .iter()
            .flat_map(|p| match p.shape {
                Shape::TimingMessage { send, receive, .. } => vec![send, receive],
                Shape::TimingSpan { from, to, .. } => vec![from, to],
                Shape::TimingMark { at, .. } => vec![at],
                _ => vec![],
            })
            .collect()
    }

    /// The ticks of the changes of the lifeline in lane `lane`.
    fn change_ticks(doc: &Document, diagram: Id, lane: Id) -> Vec<u32> {
        let model = doc.model();
        let lifeline = model.view(diagram).unwrap().get(lane).unwrap().element.unwrap();
        lifeline_timing(model, lifeline).unwrap().changes.iter().map(|c| c.tick).collect()
    }

    #[test]
    fn removing_a_tick_moves_later_times_one_tick_back() {
        let (mut doc, diagram, a, b) = sample();
        crate::edit::apply(&mut doc, "draw", &ApproxMeasure, |tx| {
            connect(tx, diagram, a, b, 2.5, 3.0, MessageSort::Synchronous, "open")?;
            connect(tx, diagram, a, b, 1.25, 1.75, MessageSort::Synchronous, "early")?;
            add_duration(tx, diagram, a, 2.0, 5.0, 200.0, "d")?;
            add_time_constraint(tx, diagram, a, 0.5, "t")?;
            Ok(())
        })
        .unwrap();
        doc.edit("remove", |tx| remove_tick(tx, diagram, 1)).unwrap();
        // Times in the removed tick's span go to where it was; later ones move one back.
        assert_eq!(times(&doc, diagram), [1.5, 2.0, 1.0, 1.0, 1.0, 4.0, 0.5]);
        assert_eq!(change_ticks(&doc, diagram, a), [0, 1, 4, 6]);
        let ticks = props(doc.model(), diagram).unwrap().ticks.len();
        assert_eq!(ticks, umlcraft_model::timing::NEW_TICKS - 1);
    }

    #[test]
    fn a_full_axis_takes_no_more_ticks() {
        let (mut doc, diagram, a, b) = sample();
        let max = umlcraft_model::timing::MAX_TICKS;
        crate::edit::apply(&mut doc, "draw", &ApproxMeasure, |tx| {
            set_props(tx, diagram, |p| *p = TimingProps::numbered(max))?;
            connect(tx, diagram, a, b, 2.5, 3.0, MessageSort::Synchronous, "open")?;
            Ok(())
        })
        .unwrap();
        doc.edit("insert", |tx| insert_tick(tx, diagram, 1, "x")).unwrap();
        let p = props(doc.model(), diagram).unwrap();
        assert_eq!((p.ticks.len(), p.ticks[1].label.as_str()), (max, "1"));
        assert_eq!(times(&doc, diagram), [2.5, 3.0]);
        assert_eq!(change_ticks(&doc, diagram, a), [0, 2, 5, 7]);
    }
}
