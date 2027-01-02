//! Sequence diagrams, drawn from the geometry stored with the presentations, the way Astah
//! stores and draws it:
//!
//! - The diagram frame is a node presentation of the diagram itself, with "sd" and the name in
//!   a tab at its top left.
//! - A lifeline ([`Shape::Lifeline`]) has a head, a box or an icon, and a dashed line of a stored
//!   length below it.
//! - Activation bars ([`Shape::Activation`]) hang on a lifeline with a stored top and height;
//!   their x follows from the lifeline and from how many bars on it they lie within.
//! - A message ([`Shape::Message`]) runs at a stored height between two lifelines; its ends
//!   meet the activation bars there. Messages are numbered by the bars they are sent from.
//! - Combined fragments and interaction uses are frames with stored bounds.
//!
//! The order of the interaction's children follows the heights.

use std::collections::{HashMap, HashSet};

use umlcraft_model::{
    ElementKind, Id, InteractionOperator, MessageGate, MessageSort, Model, ParameterDirection,
    Point, Rect, Shape, Style, View,
};

use crate::scene::{
    EdgeLabel, EdgeShape, EndMarker, FONT_SIZE, Figure, HeadIcon, LabelAlign, LineStyle, NodeShape,
    Row, RowRole, Scene, TextMeasure, line_height,
};
use crate::sequence_geometry::{Geometry, Lane as GeoLane, Msg};

/// Height of a lifeline's head box as Astah creates it.
pub const HEAD_HEIGHT: f32 = 30.0;
/// Width of a lifeline's head box as Astah creates it.
pub const HEAD_WIDTH: f32 = 110.0;
/// Width of an activation bar; a bar within another one sits one width further right.
pub const BAR: f32 = 10.0;
/// Radius of the dot at the open end of a found or lost message.
pub const GATE_DOT: f32 = 4.0;
/// The longest lines [`lifelines_only`] draws: two and a half meters in print, far beyond any
/// sheet of paper, so that a slip does not make an image nothing can open.
pub const MAX_LINE: f32 = 7200.0;
/// The line [`lifelines_only`] leaves a lifeline whose head stands below the end of the others.
const SHORTEST_LINE: f32 = 20.0;
/// The least room [`lifelines_only`] leaves between lines given a length and the frame's bottom.
const FRAME_GAP: f32 = 10.0;
/// How far a message to self loops out to the right of its bar.
const SELF_WIDTH: f32 = 40.0;
/// How far a message to self comes back below where it leaves.
pub const SELF_DROP: f32 = 20.0;
/// How far right a message that branches off another one runs before it turns.
const BRANCH_RUN: f32 = 20.0;
/// The top of a message's label above its line.
pub const LABEL_ABOVE: f32 = 21.05;
/// The top of a message's stereotype above the top of its label.
const STEREOTYPE_ABOVE: f32 = 16.55;
/// The label of a message to self is centered this far right of the loop.
const SELF_LABEL: f32 = 7.45;
/// The least room between the bar a message to self leaves and the left end of its label.
const SELF_GAP: f32 = 4.0;
/// Height of a frame's tab: one line of text and 10.
pub const TAB_HEIGHT: f32 = 25.093_75;
/// Texts in a tab start this far from the frame's left edge.
const TAB_INDENT: f32 = 10.0;
/// Below a node's top: the top of a text row whose baseline Astah puts 17 or 18 px down.
const ROW_17: f32 = 17.0 - 12.06;
const ROW_18: f32 = 18.0 - 12.06;
/// Edge labels have their baseline 13 below their top, rows 12.06.
const LABEL_TO_ROW: f32 = 13.0 - 12.06;
/// Room a guard keeps from the lifelines and bars beside it.
const GUARD_GAP: f32 = 4.0;
/// Room a message label keeps from a lifeline its line crosses and from a bar on it, where it
/// fits between two.
const LINE_GAP: f32 = 4.0;
/// What the arrowhead of a message takes of its line, with a little room: a label keeps off
/// it, or is lifted by [`HEAD_LIFT`] where the line is too short for that.
const HEAD_ROOM: f32 = 13.0;
const HEAD_LIFT: f32 = 3.0;

/// What the sequence layout adds to a scene besides nodes and edges.
#[derive(Clone, Debug, Default)]
pub struct SequenceLayout {
    pub lanes: Vec<Lane>,
    /// Where lifelines end in a cross.
    pub destructions: Vec<Point>,
    /// The dots at the open ends of found and lost messages.
    pub gates: Vec<Point>,
    /// Gaps where a message or fragment can go, in no particular order.
    pub slots: Vec<Slot>,
    /// Horizontal extent of the lifelines, e.g. for drawing an insertion line.
    pub left: f32,
    pub right: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    pub presentation: Id,
    pub lifeline: Id,
    pub center: f32,
}

/// A place in the interaction: before child `index` of `owner` (an interaction or operand),
/// drawn at height `y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub y: f32,
    pub owner: Id,
    pub index: usize,
}

impl SequenceLayout {
    /// The place at height `y`: in the interaction or operand of the nearest gap. Edits put
    /// things at `y` itself; the order of the interaction follows the heights.
    pub fn slot_at(&self, y: f32) -> Option<Slot> {
        self.slots
            .iter()
            .copied()
            .min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs()))
            .map(|slot| Slot { y, ..slot })
    }

    /// The lifelines left and right of `x`: what a new fragment placed there covers.
    pub fn lanes_around(&self, x: f32) -> Vec<Id> {
        let mut lanes = self.lanes.clone();
        lanes.sort_by(|a, b| a.center.total_cmp(&b.center));
        let n = lanes.len();
        let range = match lanes.iter().rposition(|l| l.center <= x) {
            None => 0..2,
            Some(i) if i + 1 >= n => i.saturating_sub(1)..i + 1,
            Some(i) => i..i + 2,
        };
        lanes[range.start.min(n)..range.end.min(n)].iter().map(|l| l.lifeline).collect()
    }
}

pub fn operator_keyword(operator: InteractionOperator) -> &'static str {
    use InteractionOperator as O;
    match operator {
        O::Alt => "alt",
        O::Opt => "opt",
        O::Loop => "loop",
        O::Par => "par",
        O::Break => "break",
        O::Critical => "critical",
        O::Neg => "neg",
        O::Assert => "assert",
        O::Strict => "strict",
        O::Seq => "seq",
        O::Ignore => "ignore",
        O::Consider => "consider",
    }
}

/// The label of an interaction use: its name, or else the name of the interaction it refers
/// to, with the arguments in parentheses.
pub fn interaction_use_text(model: &Model, id: Id) -> String {
    let Some(e) = model.get(id) else { return String::new() };
    let ElementKind::InteractionUse(p) = e.kind() else { return e.name().to_owned() };
    let referred = p.refers_to.and_then(|r| model.get(r)).map(|r| r.name());
    let name = if e.name().is_empty() { referred.unwrap_or_default() } else { e.name() };
    if p.arguments.trim().is_empty() { name.to_owned() } else { format!("{name}({})", p.arguments) }
}

/// A call written as `name(arguments)`: its name, and its arguments if it has parentheses.
pub fn split_call(text: &str) -> (&str, Option<&str>) {
    let text = text.trim();
    match text.split_once('(') {
        Some((name, rest)) => {
            let rest = rest.trim_end();
            (name.trim(), Some(rest.strip_suffix(')').unwrap_or(rest).trim()))
        }
        None => (text, None),
    }
}

/// Splits a call's label as typed, `name(arguments) : value`, into the call and the return
/// value after it, if one is given.
pub fn split_return(text: &str) -> (&str, Option<&str>) {
    let text = text.trim();
    let after = text.rfind(')').map_or(0, |i| i + 1);
    match text[after..].find(':') {
        Some(i) => (text[..after + i].trim_end(), Some(text[after + i + 1..].trim())),
        None => (text, None),
    }
}

/// The label of a message: `name(arguments)` for calls, the return value for replies.
pub fn message_text(model: &Model, message: Id) -> String {
    let (stereotype, text) = message_parts(model, message, &Style::default(), true, false);
    match stereotype {
        Some(s) => format!("{s} {text}").trim_end().to_owned(),
        None => text,
    }
}

/// A message's stereotypes (with «create» and «destroy» for those messages) and its text. Calls
/// show their arguments in parentheses, as Astah does, unless the presentation's `style` hides
/// them; a call without arguments shows the parameters of its operation instead. A reply shows
/// its name; with `reply_value`, its return value instead if it has one (on the diagram, Astah
/// shows that after the call). The stereotypes stand in guillemets with `guillemets`.
fn message_parts(
    model: &Model,
    message: Id,
    style: &Style,
    reply_value: bool,
    guillemets: bool,
) -> (Option<String>, String) {
    let parameters = !style.hide_parameters;
    let Some(e) = model.get(message) else { return (None, String::new()) };
    let ElementKind::Message(p) = e.kind() else { return (None, e.name().to_owned()) };
    let operation = p.operation.and_then(|o| model.get(o)).map(|o| o.name());
    let name = if e.name().is_empty() { operation.unwrap_or_default() } else { e.name() };
    let text = match p.sort {
        MessageSort::Reply if reply_value && !p.return_value.is_empty() => p.return_value.clone(),
        MessageSort::Reply => name.to_owned(),
        // A call without arguments shows the parameters of the operation it calls, as in
        // Astah: `findRegions(b:User)`, with the return type where shown: `… : List<Region>`.
        _ if parameters && p.arguments.is_empty() && p.operation.is_some() => {
            p.operation.map(|o| signature(model, o, name, style)).unwrap_or_default()
        }
        _ if parameters && !name.is_empty() => format!("{name}({})", p.arguments),
        _ => name.to_owned(),
    };
    let mut stereotypes = e.data().stereotypes.clone();
    let keyword = match p.sort {
        MessageSort::Create => Some("create"),
        MessageSort::Destroy => Some("destroy"),
        _ => None,
    };
    if let Some(keyword) = keyword
        && !stereotypes.iter().any(|s| s == keyword)
    {
        stereotypes.insert(0, keyword.to_owned());
    }
    let stereotype =
        (!stereotypes.is_empty()).then(|| crate::scene::stereotype_text(&stereotypes, guillemets));
    (stereotype, text)
}

/// `text` in lines no wider than `room`, broken at spaces and, as Astah does, after a colon
/// that a word follows (`erstelleHitzewarnungen(b:` | `Benutzer)`); a piece wider than `room`
/// stands on a line of its own.
fn break_lines(text: &str, room: f32, measure: &dyn TextMeasure) -> Vec<String> {
    // Each piece with what joins it to the one before: a space, or nothing after a colon.
    let mut pieces: Vec<(&str, &str)> = Vec::new();
    for (i, word) in text.split(' ').enumerate() {
        let mut join = if i == 0 { "" } else { " " };
        let mut rest = word;
        while let Some(at) = rest.find(':').filter(|&at| at + 1 < rest.len()) {
            pieces.push((join, &rest[..=at]));
            join = "";
            rest = &rest[at + 1..];
        }
        pieces.push((join, rest));
    }
    let mut lines: Vec<String> = Vec::new();
    for (join, piece) in pieces {
        match lines.last_mut() {
            Some(line)
                if crate::scene::label_width(&format!("{line}{join}{piece}"), measure) <= room =>
            {
                line.push_str(join);
                line.push_str(piece);
            }
            _ => lines.push(piece.to_owned()),
        }
    }
    lines
}

/// Leaves of a sequence diagram's scene only the lifelines, their heads and dashed lines, and
/// the diagram's frame, where they are: a template to draw the messages into by hand. With
/// `length` the lines get longer or shorter: all end at the same height, that far below where
/// the topmost one starts. The frame's bottom edge follows them, as far below the lowest line
/// as before.
pub fn lifelines_only(scene: &mut Scene, length: Option<f32>) {
    scene.nodes.retain(|n| matches!(n.figure, Figure::Lifeline { .. } | Figure::Frame { .. }));
    scene.edges.clear();
    if let Some(layout) = &mut scene.sequence {
        layout.destructions.clear();
        layout.gates.clear();
        layout.slots.clear();
    }
    let Some(length) = length else { return };
    let starts = scene.nodes.iter().filter_map(|n| match n.figure {
        Figure::Lifeline { line: (top, _), .. } => Some(top),
        _ => None,
    });
    let Some(first) = starts.reduce(f32::min) else { return };
    let lowest = |nodes: &[NodeShape]| {
        let ends = nodes.iter().filter_map(|n| match n.figure {
            Figure::Lifeline { line: (_, bottom), .. } => Some(bottom),
            _ => None,
        });
        ends.fold(f32::MIN, f32::max)
    };
    let before = lowest(&scene.nodes);
    for node in &mut scene.nodes {
        if let Figure::Lifeline { line: (top, bottom), .. } = &mut node.figure {
            *bottom = (first + length).max(*top + SHORTEST_LINE.min(length));
            node.rect.height = *bottom - node.rect.y;
        }
    }
    let after = lowest(&scene.nodes);
    for node in scene.nodes.iter_mut().filter(|n| matches!(n.figure, Figure::Frame { .. })) {
        let gap = (node.rect.bottom() - before).max(FRAME_GAP);
        node.rect.height = after + gap - node.rect.y;
    }
}

/// `name(p: Type, q: Type) : Result`, an operation called by a message without arguments.
fn signature(model: &Model, operation: Id, name: &str, style: &Style) -> String {
    let Some(o) = model.get(operation) else { return format!("{name}()") };
    let parameters: Vec<String> = o
        .children()
        .iter()
        .filter_map(|&c| model.get(c))
        .filter_map(|c| match c.kind() {
            ElementKind::Parameter(p) if p.direction != ParameterDirection::Return => {
                Some(match crate::member::type_label(model, &p.type_ref) {
                    Some(t) if !style.hide_parameter_types => format!("{}:{t}", c.name()),
                    _ => c.name().to_owned(),
                })
            }
            _ => None,
        })
        .collect();
    let mut text = format!("{name}({})", parameters.join(", "));
    if let ElementKind::Operation(p) = o.kind()
        && style.show_return_type
        && let Some(t) = crate::member::type_label(model, &p.return_type)
    {
        text.push_str(&format!(" : {t}"));
    }
    text
}

/// Lays out the sequence diagram `diagram`: gives lifelines, bars, frames and fragments their
/// figures and texts and returns the message edges.
pub(crate) fn arrange(
    model: &Model,
    diagram: Id,
    view: &View,
    nodes: &mut Vec<NodeShape>,
    measure: &dyn TextMeasure,
) -> (SequenceLayout, Vec<EdgeShape>) {
    let mut layout = SequenceLayout::default();
    // The heads where the nodes have them: a drag shows them moved before it ends.
    let heads: HashMap<Id, Rect> = nodes
        .iter()
        .filter(|n| matches!(view.get(n.id).map(|p| &p.shape), Some(Shape::Lifeline { .. })))
        .map(|n| (n.id, n.rect))
        .collect();
    let mut g = Geometry::of(model, diagram, view);
    g.move_heads(&heads);
    let (hide_numbers, flat_numbers, hide_returns) = match model.get(diagram).map(|d| d.kind()) {
        Some(ElementKind::Diagram(p)) => {
            (p.hide_message_numbers, p.flat_message_numbers, p.hide_return_values)
        }
        _ => (false, false, false),
    };

    // The guards that stand where the fragment puts them, by node and row: not moved by hand.
    let mut placed_guards: Vec<(Id, usize)> = Vec::new();
    for node in nodes.iter_mut() {
        let Some(p) = view.get(node.id) else { continue };
        match &p.shape {
            Shape::Lifeline { .. } => {
                let Some(lane) = g.lane(p.id).copied() else { continue };
                let (_, rows) =
                    lifeline_rows(model, lane.lifeline, &p.style, lane.head, lane.icon, measure);
                let head = lane.drawn_head();
                let (line_top, bottom) = (lane.line_top(), lane.bottom());
                node.rect = Rect::new(head.x, head.y, head.width, bottom - head.y);
                node.figure = Figure::Lifeline { head, icon: lane.icon, line: (line_top, bottom) };
                node.rows = rows;
                if lane.destroyed {
                    layout.destructions.push(Point::new(lane.center(), bottom));
                }
                let center = lane.center();
                layout.lanes.push(Lane { presentation: p.id, lifeline: lane.lifeline, center });
            }
            Shape::Node { .. } if p.element == Some(diagram) => {
                let name = match crate::sysml::header(model, diagram) {
                    Some((_, header)) => header,
                    None => model.get(diagram).map(|d| d.name().to_owned()).unwrap_or_default(),
                };
                (node.figure, node.rows) = diagram_frame(&name, node.rect, diagram, measure);
            }
            Shape::Fragment { separators, guards, .. } => {
                let Some(e) = p.element.and_then(|e| model.get(e)) else { continue };
                let ElementKind::CombinedFragment(props) = e.kind() else { continue };
                let operands = model.children(e.id()).to_vec();
                let r = node.rect;
                let separators: Vec<f32> = separators.iter().map(|s| r.y + s).collect();
                let guard_of = |operand: Id| match model.get(operand).map(|o| o.kind()) {
                    Some(ElementKind::InteractionOperand(o)) if !o.guard.trim().is_empty() => {
                        Some(format!("[{}]", o.guard))
                    }
                    _ => None,
                };
                // Astah writes the fragment's name (`loop : name`) and a loop's condition into
                // the tab.
                let in_tab = props.operator == InteractionOperator::Loop;
                let mut keyword = operator_keyword(props.operator).to_owned();
                if !e.name().trim().is_empty() {
                    keyword = format!("{keyword} : {}", e.name());
                }
                if let Some(guard) = operands.first().and_then(|&o| guard_of(o)).filter(|_| in_tab)
                {
                    keyword = format!("{keyword} {guard}");
                }
                let tab = tab(&keyword, r, measure);
                let mut rows = vec![tab_row(&keyword, r, ROW_17, e.id())];
                for (k, &operand) in operands.iter().enumerate() {
                    let Some(text) = guard_of(operand) else { continue };
                    if k == 0 && in_tab {
                        continue;
                    }
                    let top = if k == 0 {
                        tab.bottom()
                    } else {
                        separators.get(k - 1).copied().unwrap_or(r.bottom())
                    };
                    let by_hand = guards.get(k).copied().flatten();
                    if by_hand.is_none() {
                        placed_guards.push((node.id, rows.len()));
                    }
                    let moved = by_hand.unwrap_or_default();
                    let w = measure.width(&text, 12.0, false);
                    rows.push(Row {
                        rect: Rect::new(
                            r.x + TAB_INDENT + moved.x,
                            top + 2.0 + moved.y + LABEL_TO_ROW,
                            w,
                            line_height(12.0),
                        ),
                        ..plain_row(text, operand)
                    });
                }
                node.figure = Figure::Fragment { tab, separators, filled: false };
                node.rows = rows;
            }
            Shape::Node { .. }
                if matches!(
                    p.element.and_then(|e| model.get(e)).map(|e| e.kind()),
                    Some(ElementKind::InteractionUse(_))
                ) =>
            {
                let id = p.element.expect("matched above");
                let r = node.rect;
                let tab = tab("ref", r, measure);
                let text = interaction_use_text(model, id);
                let w = measure.rounded_width(&text, 12.0, false);
                let name = Row {
                    rect: Rect::new(
                        r.x + (r.width - w) / 2.0,
                        tab.bottom() + ROW_18,
                        w,
                        line_height(12.0),
                    ),
                    role: RowRole::Name,
                    ..plain_row(text, id)
                };
                node.figure = Figure::Fragment { tab, separators: Vec::new(), filled: true };
                node.rows = vec![tab_row("ref", r, ROW_18, id), name];
            }
            Shape::Node { .. } => {
                let Some(e) = p.element.and_then(|e| model.get(e)) else { continue };
                match e.kind() {
                    ElementKind::StateInvariant(_) => {
                        (node.rect, node.rows) = invariant(e.id(), e.name(), node.rect, measure);
                        node.figure = Figure::StateInvariant;
                    }
                    ElementKind::Termination(_) => {
                        node.figure = Figure::Termination;
                        node.rows = Vec::new();
                    }
                    ElementKind::DurationConstraint(c) => {
                        let y_of = |m: Id| {
                            view.presentations_of(m).find_map(|p| match p.shape {
                                Shape::Message { y, .. } => Some(y),
                                _ => None,
                            })
                        };
                        let r = node.rect;
                        let (top, bottom) = match (y_of(c.from), y_of(c.to)) {
                            (Some(a), Some(b)) => (a.min(b), a.max(b)),
                            _ => (r.y, r.bottom()),
                        };
                        let x = r.center().x;
                        node.figure = Figure::Duration { x, top, bottom };
                        let anchor = ConstraintAnchor::Duration { x, middle: (top + bottom) / 2.0 };
                        node.rows = constraint_row(e, anchor, p.style.name_offset, measure);
                        let line = Rect::new(x - BAR, top, 2.0 * BAR, bottom - top);
                        node.rect = node.rows.iter().fold(line, |a, row| a.union(&row.rect));
                    }
                    // Placed once the messages are laid out.
                    ElementKind::TimeConstraint(_) => {
                        node.figure =
                            Figure::TimeTick { from: node.rect.origin(), to: node.rect.origin() };
                        node.rows = Vec::new();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // Bars on the lifelines shown, with x from their lifeline and from the bars they lie within.
    let bars: HashMap<Id, crate::sequence_geometry::Bar> =
        g.bars.iter().filter(|b| g.lane(b.lane).is_some()).map(|b| (b.id, *b)).collect();
    for node in nodes.iter_mut() {
        if let Some(bar) = bars.get(&node.id) {
            node.rect = Rect::new(bar.left, bar.top, bar.width, bar.bottom - bar.top);
            node.figure = Figure::Activation;
            node.rows = Vec::new();
        }
    }
    // A guard keeps off the lifelines and bars that pass beneath it: it starts right of the
    // first lifeline it would run into, or of the next one that leaves it room.
    for (id, k) in placed_guards {
        let Some(node) = nodes.iter_mut().find(|n| n.id == id) else { continue };
        let frame = node.rect;
        let Some(row) = node.rows.get_mut(k) else { continue };
        let (top, bottom) = (row.rect.y - GUARD_GAP, row.rect.bottom() + GUARD_GAP);
        // What each lifeline inside the frame takes up at the guard's height, from the left.
        let mut taken: Vec<(f32, f32)> = g
            .lanes
            .iter()
            .filter(|l| frame.x < l.center() && l.center() < frame.right())
            .filter(|l| l.head.y < bottom)
            .map(|l| {
                let bars = g.bars_on(l.id).filter(|b| b.top < bottom && b.bottom > top);
                bars.fold((l.center(), l.center()), |(lo, hi), b| {
                    (lo.min(b.left), hi.max(b.right()))
                })
            })
            .collect();
        taken.sort_by(|a, b| a.0.total_cmp(&b.0));
        let width = row.rect.width;
        let clear =
            |x: f32| taken.iter().all(|&(l, r)| r + GUARD_GAP <= x || x + width + GUARD_GAP <= l);
        if clear(row.rect.x) {
            continue;
        }
        let starts: Vec<f32> = taken.iter().map(|&(_, r)| r + GUARD_GAP).collect();
        let fits = |x: &&f32| **x > row.rect.x && clear(**x) && **x + width <= frame.right();
        let first = starts.iter().find(|x| **x > row.rect.x);
        if let Some(&x) = starts.iter().find(fits).or(first) {
            row.rect.x = x;
        }
    }
    // Bars are not nodes of their own presentations' bounds; add those the scene left out.
    let present: HashSet<Id> = nodes.iter().map(|n| n.id).collect();
    for p in view.presentations() {
        if present.contains(&p.id) {
            continue;
        }
        let Some(bar) = bars.get(&p.id) else { continue };
        nodes.push(NodeShape {
            id: p.id,
            element: None,
            rect: Rect::new(bar.left, bar.top, bar.width, bar.bottom - bar.top),
            figure: Figure::Activation,
            rows: Vec::new(),
            fill: p.style.fill,
            stroke: None,
        });
    }
    // Keep the drawing order of the presentations: bars come right after what precedes them.
    // Combined fragments go on top, see-through: their frame, tab and text stay visible where
    // lifelines and bars cross them, and so do the lifelines and bars.
    let order: HashMap<Id, usize> =
        view.presentations().iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    nodes.sort_by_key(|n| {
        let combined = matches!(n.figure, Figure::Fragment { filled: false, .. });
        (combined, order.get(&n.id).copied().unwrap_or(usize::MAX))
    });

    // The messages between lifelines shown.
    let messages: Vec<Msg> = g
        .messages
        .iter()
        .filter(|m| g.lane(m.source).is_some() && g.lane(m.target).is_some())
        .copied()
        .collect();
    let numbers = if hide_numbers { HashMap::new() } else { numbers(&messages, &g, flat_numbers) };
    let returns = if hide_returns { HashMap::new() } else { returns(model, &messages, &g) };
    let plain = Style::default();
    let edges: Vec<EdgeShape> = messages
        .iter()
        .map(|m| {
            let label = Label { number: numbers.get(&m.id), returned: returns.get(&m.id) };
            let style = view.get(m.id).map_or(&plain, |p| &p.style);
            message_edge(model, m, style, &g, label, measure, &mut layout)
        })
        .collect();
    time_constraints(model, view, &edges, nodes, measure);

    layout.slots = slots(model, diagram, view);
    layout.left = g.lanes.iter().map(|l| l.head.x).reduce(f32::min).unwrap_or(0.0);
    layout.right = g.lanes.iter().map(|l| l.head.right()).reduce(f32::max).unwrap_or(0.0);
    (layout, edges)
}

/// A duration constraint's label: Astah centers it this far right of its line.
pub const DURATION_LABEL: f32 = 9.0;
/// A duration constraint's label starts no further left than this right of its line, so that a
/// label wider than Astah's `{d}` stays beside the arrow instead of crossing it.
pub const DURATION_GAP: f32 = 0.5;
/// Constraint labels are as high as Astah's edge labels and centered on their point.
pub const CONSTRAINT_LABEL: f32 = 15.093_75;
/// A state invariant's text: if it fits on one line, each of its lines centered, the first
/// baseline 15.52 below the top; otherwise lines 10 in from the left, the first baseline 14.58
/// below the top. One line per 15.09.
const INVARIANT_BASELINE: f32 = 15.52;
const INVARIANT_FIRST_BASELINE: f32 = 14.58;
const INVARIANT_PAD: f32 = 10.0;

/// `text` broken into lines as Java's `LineBreakMeasurer` breaks a state invariant for Astah:
/// at its line breaks (an empty line counts), then before a word that would make the line wider
/// than `room`; a word wider than `room` breaks between characters.
fn invariant_lines(text: &str, room: f32, measure: &dyn TextMeasure) -> Vec<String> {
    let fits = |s: &str| measure.width(s.trim_end(), FONT_SIZE, false) <= room;
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut rest = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        if rest.is_empty() {
            lines.push(String::new());
        }
        while !rest.is_empty() {
            // How far the line reaches at most: where the longest start of the rest that fits
            // ends, found without measuring the whole rest.
            let limit = longest_start(rest, fits);
            // Where a line may end: after a run of spaces, or at the end. As many words as fit.
            let ends = rest
                .char_indices()
                .zip(rest.chars().skip(1))
                .filter(|&((_, c), next)| c == ' ' && next != ' ')
                .map(|((i, _), _)| i + 1)
                .chain([rest.len()]);
            let end = ends.take_while(|&at| limit.is_some_and(|l| at <= l)).last();
            // A word wider than the line: as many characters as fit, at least one.
            let first = rest.char_indices().nth(1).map_or(rest.len(), |(i, _)| i);
            let end = end.unwrap_or(limit.unwrap_or(first));
            lines.push(rest[..end].trim_end().to_owned());
            rest = &rest[end..];
        }
    }
    lines
}

/// Where the longest start of `text` of at least one character that `fits` ends, as a byte
/// index; `None` where not even the first character fits. A longer start is never narrower
/// than a shorter one, so the length in characters doubles until a start no longer fits and
/// is then halved down to the last that does: only starts about as long as the result are
/// measured, never the whole of a long text.
fn longest_start(text: &str, fits: impl Fn(&str) -> bool) -> Option<usize> {
    // The ends of the starts of one, two, … characters, taken as far as needed.
    let mut chars = text.char_indices().skip(1).map(|(i, _)| i).chain([text.len()]);
    let mut ends: Vec<usize> = Vec::new();
    let mut end = |k: usize| -> Option<usize> {
        while ends.len() <= k {
            ends.push(chars.next()?);
        }
        Some(ends[k])
    };
    let first = end(0)?;
    if !fits(&text[..first]) {
        return None;
    }
    // `low` fits; `high` does not, or lies past the end.
    let (mut low, mut step) = (0, 1);
    let mut high = loop {
        let next = low + step;
        match end(next) {
            Some(at) if fits(&text[..at]) => {
                low = next;
                step *= 2;
            }
            _ => break next,
        }
    };
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        match end(middle) {
            Some(at) if fits(&text[..at]) => low = middle,
            _ => high = middle,
        }
    }
    end(low)
}

/// The height Astah gives a state invariant `width` wide that reads `text`.
pub fn invariant_height(text: &str, width: f32, measure: &dyn TextMeasure) -> f32 {
    let lines = invariant_lines(text, width - 2.0 * INVARIANT_PAD, measure);
    crate::sequence_edit::invariant_height(lines.len())
}

/// A state invariant in `r`: its condition broken into lines as wide as the box leaves room
/// for, and the box, grown to hold them. A condition as narrow as the room, without its line
/// breaks, has each of its lines centered; a wider one is left-aligned.
fn invariant(id: Id, text: &str, r: Rect, measure: &dyn TextMeasure) -> (Rect, Vec<Row>) {
    let room = r.width - 2.0 * INVARIANT_PAD;
    let lines = if text.is_empty() { Vec::new() } else { invariant_lines(text, room, measure) };
    let needed = crate::sequence_edit::invariant_height(lines.len());
    let rect = Rect::new(r.x, r.y, r.width, r.height.max(needed));
    let centered = measure.width(&text.replace(['\r', '\n'], ""), FONT_SIZE, false) <= room;
    let h = line_height(FONT_SIZE);
    let rows = lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            let w = measure.width(&line, FONT_SIZE, false);
            let below = i as f32 * crate::sequence_edit::INVARIANT_LINE;
            let (x, baseline) = if centered {
                (r.center().x - w / 2.0, r.y + INVARIANT_BASELINE + below)
            } else {
                (r.x + INVARIANT_PAD, r.y + INVARIANT_FIRST_BASELINE + below)
            };
            Row {
                rect: Rect::new(x, baseline - crate::draw::baseline(FONT_SIZE), w, h),
                role: RowRole::Name,
                ..plain_row(line, id)
            }
        })
        .collect();
    (rect, rows)
}

/// Where the label of a duration or time constraint goes by default.
#[derive(Clone, Copy, Debug)]
pub enum ConstraintAnchor {
    /// A duration's line at `x`, `middle` halfway down it: the label is centered 9 right of it,
    /// as Astah's, but never crosses the line.
    Duration { x: f32, middle: f32 },
    /// The end of a time constraint's line: the label starts there, or ends there when the line
    /// points left.
    Time { end: Point, left: bool },
}

/// The box of a constraint's label `width` wide: where `anchor` puts it, moved by `offset`
/// (placed by hand). It is as high as an edge label, centered on the anchor's height.
pub fn constraint_label_box(anchor: ConstraintAnchor, width: f32, offset: Option<Point>) -> Rect {
    let (left, y) = match anchor {
        ConstraintAnchor::Duration { x, middle } => {
            ((x + DURATION_LABEL - width / 2.0).max(x + DURATION_GAP), middle)
        }
        ConstraintAnchor::Time { end, left: false } => (end.x, end.y),
        ConstraintAnchor::Time { end, left: true } => (end.x - width, end.y),
    };
    let by = offset.unwrap_or_default();
    Rect::new(left + by.x, y - CONSTRAINT_LABEL / 2.0 + by.y, width, CONSTRAINT_LABEL)
}

/// The text of a constraint's label, `{constraint}`; none for an empty constraint.
pub fn constraint_text(e: &umlcraft_model::Element) -> Option<String> {
    (!e.name().trim().is_empty()).then(|| format!("{{{}}}", e.name()))
}

/// The label of a duration or time constraint `e` where `anchor` and `offset` put it.
fn constraint_row(
    e: &umlcraft_model::Element,
    anchor: ConstraintAnchor,
    offset: Option<Point>,
    measure: &dyn TextMeasure,
) -> Vec<Row> {
    let Some(text) = constraint_text(e) else { return Vec::new() };
    let w = measure.width(&text, FONT_SIZE, false);
    let label = constraint_label_box(anchor, w, offset);
    vec![Row {
        rect: Rect::new(label.x, label.y + LABEL_TO_ROW, w, line_height(FONT_SIZE)),
        role: RowRole::Name,
        ..plain_row(text, e.id())
    }]
}

/// Puts time constraints where Astah does: a line going on 30 beyond their message's
/// arrowhead, the label after its end.
fn time_constraints(
    model: &Model,
    view: &View,
    edges: &[EdgeShape],
    nodes: &mut [NodeShape],
    measure: &dyn TextMeasure,
) {
    for node in nodes.iter_mut() {
        let Some(e) = node.element.and_then(|e| model.get(e)) else { continue };
        let ElementKind::TimeConstraint(c) = e.kind() else { continue };
        let edge = view
            .presentations_of(c.message)
            .find(|p| matches!(p.shape, Shape::Message { .. }))
            .and_then(|p| edges.iter().find(|edge| edge.id == p.id));
        let Some(edge) = edge else { continue };
        let n = edge.points.len();
        let (tip, before) = (edge.points[n - 1], edge.points[n - 2]);
        let dir = if tip.x < before.x { -1.0 } else { 1.0 };
        let end = tip.offset(dir * crate::sequence_edit::TIME_TICK, 0.0);
        node.figure = Figure::TimeTick { from: tip, to: end };
        let anchor = ConstraintAnchor::Time { end, left: dir < 0.0 };
        let offset = view.get(node.id).and_then(|p| p.style.name_offset);
        node.rows = constraint_row(e, anchor, offset, measure);
        let line = Rect::from_corners(tip, end).inflate(BAR / 2.0);
        node.rect = node.rows.iter().fold(line, |a, row| a.union(&row.rect));
    }
}

/// The icon a lifeline drawn as an icon gets: an actor, or the robustness stereotype of the
/// class it represents.
pub(crate) fn head_icon(model: &Model, lifeline: Id) -> HeadIcon {
    let Some(ElementKind::Lifeline(p)) = model.get(lifeline).map(|e| e.kind()) else {
        return HeadIcon::Box;
    };
    p.represents.map_or(HeadIcon::Box, |r| type_icon(model, r))
}

/// The icon a lifeline standing for `represented` can be drawn as.
fn type_icon(model: &Model, represented: Id) -> HeadIcon {
    let Some(represented) = model.get(represented) else {
        return HeadIcon::Box;
    };
    if matches!(represented.kind(), ElementKind::Actor(_)) {
        return HeadIcon::Actor;
    }
    let stereotypes = &represented.data().stereotypes;
    let has = |s: &str| stereotypes.iter().any(|t| t.eq_ignore_ascii_case(s));
    if has("boundary") {
        HeadIcon::Boundary
    } else if has("control") {
        HeadIcon::Control
    } else if has("entity") {
        HeadIcon::Entity
    } else if has("actor") {
        HeadIcon::Actor
    } else {
        HeadIcon::Box
    }
}

/// Whether `lifeline` stands for something with an icon, an actor or a robustness class, so
/// that it can be drawn as that icon.
pub fn has_head_icon(model: &Model, lifeline: Id) -> bool {
    head_icon(model, lifeline) != HeadIcon::Box
}

/// Whether a lifeline standing for `represented` can be drawn as an icon.
pub fn type_has_icon(model: &Model, represented: Id) -> bool {
    type_icon(model, represented) != HeadIcon::Box
}

/// Whether `lifeline` stands for an actor, whose lifeline is drawn as a stick figure.
pub fn represents_actor(model: &Model, lifeline: Id) -> bool {
    head_icon(model, lifeline) == HeadIcon::Actor
}

/// The name a lifeline shows: `name : Type`, either of them hidden by `style`. None for
/// anything but a lifeline.
pub(crate) fn lifeline_text(model: &Model, lifeline: Id, style: &Style) -> Option<String> {
    let e = model.get(lifeline)?;
    let ElementKind::Lifeline(p) = e.kind() else { return None };
    // A bound class shows what it binds: `list : List<Order>`.
    let type_name = p.represents.filter(|&t| model.get(t).is_some() && !style.hide_instance_type);
    let name = if style.hide_instance_name { "" } else { e.name() };
    Some(match type_name {
        Some(t) => format!("{name} : {}", crate::member::display_name(model, t)),
        None => name.to_owned(),
    })
}

/// Where a lifeline's dashed line starts, and its name: inside a box head, below an icon.
/// Astah centers the name by its rounded width.
pub(crate) fn lifeline_rows(
    model: &Model,
    lifeline: Id,
    style: &Style,
    head: Rect,
    icon: HeadIcon,
    measure: &dyn TextMeasure,
) -> (f32, Vec<Row>) {
    let Some(text) = lifeline_text(model, lifeline, style) else {
        return (head.bottom(), Vec::new());
    };
    // On the lines it is written on, each centered; a box head grows for the lines after the
    // first, and the dashed line starts below them.
    let lines = crate::scene::text_lines(&text);
    let h = line_height(12.0);
    let line_top = head.bottom() + crate::sequence_geometry::name_below(lines.len(), icon);
    let row_top = match icon {
        HeadIcon::Box => head.y + ROW_17,
        _ => head.bottom() + LABEL_TO_ROW,
    };
    let rows = lines
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let w = measure.rounded_width(&text, 12.0, false);
            let left = head.center().x - w / 2.0;
            Row {
                rect: Rect::new(left, row_top + h * i as f32, w, h),
                role: RowRole::Name,
                ..plain_row(text, lifeline)
            }
        })
        .collect();
    (line_top, rows)
}

/// Room a lifeline's head keeps on either side of its name.
const HEAD_PADDING: f32 = 10.0;

/// The width the head box of `lifeline` needs for its name, [`HEAD_WIDTH`] at least, and the
/// text it shows; `None` for a lifeline drawn as an icon.
pub(crate) fn fitted_head(
    model: &Model,
    lifeline: Id,
    style: &Style,
    head: Rect,
    measure: &dyn TextMeasure,
) -> Option<(f32, String)> {
    if style.iconic {
        return None;
    }
    let (_, rows) = lifeline_rows(model, lifeline, style, head, HeadIcon::Box, measure);
    let widest = rows.iter().map(|r| r.rect.width).reduce(f32::max)?;
    let text = rows.into_iter().map(|r| r.text).collect::<Vec<_>>().join("\n");
    Some(((widest + 2.0 * HEAD_PADDING).max(HEAD_WIDTH), text))
}

fn plain_row(text: String, element: Id) -> Row {
    Row { role: RowRole::Member, element: Some(element), ..Row::plain(text, Rect::default(), 12.0) }
}

/// The tab of a fragment or interaction use: the keyword with 10 on either side.
fn tab(keyword: &str, r: Rect, measure: &dyn TextMeasure) -> Rect {
    // A loop's tab with its condition is 3 wider than others.
    let extra = if keyword.starts_with("loop [") { 3.0 } else { 0.0 };
    Rect::new(r.x, r.y, 2.0 * TAB_INDENT + wide(keyword, measure) + extra, TAB_HEIGHT)
}

/// The larger of a plain text's whole-pixel and exact width, by which Astah sizes tabs.
fn wide(text: &str, measure: &dyn TextMeasure) -> f32 {
    measure.astah_width(text, FONT_SIZE, false)
}

fn tab_row(keyword: &str, r: Rect, top: f32, element: Id) -> Row {
    Row {
        rect: Rect::new(r.x + TAB_INDENT, r.y + top, 40.0, line_height(12.0)),
        role: RowRole::Stereotype,
        hinted: true,
        ..plain_row(keyword.to_owned(), element)
    }
}

/// The frame around the diagram: "sd" in bold and the name in its tab. "sd" is 14 wide, the
/// name 3 apart from it.
fn diagram_frame(
    name: &str,
    r: Rect,
    diagram: Id,
    measure: &dyn TextMeasure,
) -> (Figure, Vec<Row>) {
    frame_with_header("sd", name, r, diagram, measure)
}

/// A diagram frame with `keyword` in bold and the name 3 apart from it in its tab.
pub(crate) fn frame_with_header(
    keyword: &str,
    name: &str,
    r: Rect,
    element: Id,
    measure: &dyn TextMeasure,
) -> (Figure, Vec<Row>) {
    let offset = TAB_INDENT + measure.width(keyword, 12.0, true) + 3.0;
    frame_with_tab(keyword, offset, name, r, element, measure)
}

/// A diagram frame with `keyword` in bold and the name `name_offset` from the left in its tab,
/// which ends 10 after the name. Astah writes "pkg" frames this way with the name at 33.
pub(crate) fn frame_with_tab(
    keyword: &str,
    name_offset: f32,
    name: &str,
    r: Rect,
    diagram: Id,
    measure: &dyn TextMeasure,
) -> (Figure, Vec<Row>) {
    let tab = Rect::new(r.x, r.y, name_offset + wide(name, measure) + TAB_INDENT, TAB_HEIGHT);
    let h = line_height(12.0);
    let kind = Row {
        rect: Rect::new(r.x + TAB_INDENT, r.y + ROW_18, measure.width(keyword, 12.0, true), h),
        bold: true,
        role: RowRole::Stereotype,
        element: None,
        ..plain_row(keyword.to_owned(), diagram)
    };
    let title = Row {
        rect: Rect::new(r.x + name_offset, r.y + ROW_18, measure.width(name, 12.0, false), h),
        role: RowRole::Name,
        ..plain_row(name.to_owned(), diagram)
    };
    (Figure::Frame { tab }, vec![kind, title])
}

/// Message numbers as Astah gives them: a message sent from a bar is numbered below the
/// message that started the bar ("2.1"), the others count from 1. Messages that branch off the
/// same point share a number with "-A", "-B" appended. Replies have none. `flat` counts all
/// calls from top to bottom instead.
fn numbers(messages: &[Msg], g: &Geometry, flat: bool) -> HashMap<Id, String> {
    let mut calls: Vec<&Msg> = messages.iter().filter(|m| m.sort != MessageSort::Reply).collect();
    calls.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.end().total_cmp(&b.end())));
    if flat {
        return calls.iter().enumerate().map(|(i, m)| (m.id, (i + 1).to_string())).collect();
    }
    // The bar each call starts; of two calls arriving at one bar's top, the first in order.
    let mut started: HashMap<Id, Id> = HashMap::new();
    for m in &calls {
        if let Some(bar) = g.bar_starting(m.target, m.end()) {
            started.entry(bar.id).or_insert(m.id);
        }
    }
    let mut parent_of: HashMap<Id, Option<Id>> = HashMap::new();
    for m in &calls {
        let parent = if m.gate == MessageGate::Found {
            None
        } else {
            let own = g.bar_starting(m.target, m.end()).map(|b| b.id);
            let from = g.bar_at_but(m.source, m.y, own.filter(|_| m.source == m.target));
            from.and_then(|b| started.get(&b.id).copied())
        };
        parent_of.insert(m.id, parent);
    }
    let mut numbers: HashMap<Id, String> = HashMap::new();
    let mut counts: HashMap<Option<Id>, usize> = HashMap::new();
    let mut i = 0;
    while i < calls.len() {
        // Calls leaving the same point at the same height branch; a message to self never does,
        // whichever of them comes first.
        let first = calls[i];
        let parent = parent_of[&first.id];
        let mut j = i + 1;
        while j < calls.len()
            && first.source != first.target
            && (calls[j].y - first.y).abs() < 0.5
            && calls[j].source == first.source
            && parent_of[&calls[j].id] == parent
            && calls[j].source != calls[j].target
        {
            j += 1;
        }
        let count = counts.entry(parent).or_insert(0);
        *count += 1;
        let base = match parent.and_then(|p| numbers.get(&p)) {
            Some(n) => format!("{}.{count}", n.split('-').next().unwrap_or(n)),
            None => count.to_string(),
        };
        for (k, m) in calls[i..j].iter().enumerate() {
            let number = if j - i > 1 {
                format!("{base}-{}", char::from(b'A' + (k as u8 % 26)))
            } else {
                base.clone()
            };
            numbers.insert(m.id, number);
        }
        i = j;
    }
    numbers
}

/// The return values shown, by message presentation: a call and the reply that answers it
/// (the one leaving the bar the call started) show the same value, the reply's or else the
/// call's own; a call without a reply shows its own.
fn returns(model: &Model, messages: &[Msg], g: &Geometry) -> HashMap<Id, String> {
    let own = |m: &Msg| match m.element.and_then(|e| model.get(e)).map(|e| e.kind()) {
        Some(ElementKind::Message(p)) if !p.return_value.trim().is_empty() => {
            Some(p.return_value.clone())
        }
        _ => None,
    };
    let mut returns = HashMap::new();
    for reply in messages.iter().filter(|m| m.sort == MessageSort::Reply) {
        let call = g.bar_at(reply.source, reply.y).and_then(|bar| {
            messages.iter().find(|m| {
                m.sort != MessageSort::Reply
                    && m.target == reply.source
                    && g.bar_starting(m.target, m.end()).is_some_and(|b| b.id == bar.id)
            })
        });
        let Some(value) = own(reply).or_else(|| call.and_then(own)) else { continue };
        if let Some(call) = call {
            returns.insert(call.id, value.clone());
        }
        returns.insert(reply.id, value);
    }
    for call in messages.iter().filter(|m| m.sort != MessageSort::Reply) {
        if !returns.contains_key(&call.id)
            && let Some(value) = own(call)
        {
            returns.insert(call.id, value);
        }
    }
    returns
}

/// What a message's label shows besides the message itself.
struct Label<'a> {
    number: Option<&'a String>,
    /// A call's return value, shown after it, or a reply's, shown as its text when the reply
    /// has no name.
    returned: Option<&'a String>,
}

/// Where a message label `width` wide goes centered on its line from `span.0` to `span.1`:
/// at `center`, or, where it would lie on a bar of a lifeline the line crosses (`bars`, from
/// left to right side), in the middle of the widest stretch of the line those bars leave free.
fn clear_of_bars(center: f32, width: f32, span: (f32, f32), bars: Vec<(f32, f32)>) -> f32 {
    let half = width / 2.0;
    if bars.iter().all(|&(l, r)| r <= center - half || l >= center + half) {
        return center;
    }
    free_stretches(span, bars)
        .into_iter()
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
        .map_or(center, |(l, r)| (l + r) / 2.0)
}

/// The stretches of `span` between `taken` ones, from left to right, some maybe empty or
/// reversed where taken ones overlap.
fn free_stretches(span: (f32, f32), mut taken: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    taken.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut free = Vec::new();
    let mut from = span.0;
    for (l, r) in taken {
        free.push((from, l));
        from = from.max(r);
    }
    free.push((from, span.1));
    free
}

/// Where a message label `width` wide goes on its line from `span.0` to `span.1` to keep off
/// `taken` (stretches of the line, from left to right side): at `center` where it is clear
/// there, else in the middle of the free stretch nearest to it that it fits into, toward
/// `source` if two are as near. None where it fits nowhere.
fn between(
    center: f32,
    width: f32,
    span: (f32, f32),
    source: f32,
    taken: Vec<(f32, f32)>,
) -> Option<f32> {
    let half = width / 2.0;
    if taken.iter().all(|&(l, r)| r <= center - half || l >= center + half) {
        return Some(center);
    }
    free_stretches(span, taken)
        .into_iter()
        .filter(|&(l, r)| r - l >= width)
        .map(|(l, r)| {
            let middle = (l + r) / 2.0;
            // Rounding can leave a stretch as wide as the label too narrow to move it in.
            let (least, most) = (l + half, r - half);
            (if least <= most { center.clamp(least, most) } else { middle }, middle)
        })
        .min_by(|(a, _), (b, _)| {
            let off = |x: &f32| ((x - center).abs() * 2.0).round();
            off(a).total_cmp(&off(b)).then((a - source).abs().total_cmp(&(b - source).abs()))
        })
        .map(|(_, middle)| middle)
}

fn message_edge(
    model: &Model,
    m: &Msg,
    style: &Style,
    g: &Geometry,
    label: Label<'_>,
    measure: &dyn TextMeasure,
    layout: &mut SequenceLayout,
) -> EdgeShape {
    let (Some(from), Some(to)) = (g.lane(m.source), g.lane(m.target)) else {
        unreachable!("only messages between lanes are drawn")
    };
    // The innermost bar on `lane` at `y`, or else the one starting there.
    let starting_or_at = |lane: Id, y: f32| g.bar_starting(lane, y).or_else(|| g.bar_at(lane, y));
    let (y0, y1) = (m.y, m.end());
    let points = match (m.gate, m.gate_x) {
        (MessageGate::Found, Some(gx)) => {
            let from_right = gx > to.center();
            let bar = starting_or_at(to.id, y0);
            vec![Point::new(gx, y0), Point::new(to.side(bar, from_right), y0)]
        }
        (MessageGate::Lost, Some(gx)) => {
            let right = gx >= from.center();
            let bar = g.bar_at(from.id, y0);
            vec![Point::new(from.side(bar, right), y0), Point::new(gx, y0)]
        }
        _ if m.source == m.target => {
            // Out of the outer bar's right side, down and back into the bar the call starts.
            let own = g.bar_starting(to.id, y1);
            let outer = g.bar_at_but(from.id, y0, own.map(|b| b.id));
            let start = from.side(outer, true);
            let y1 = if m.end_y.is_some() { y1 } else { y0 + SELF_DROP };
            let end = to.side(own.or_else(|| g.bar_at(to.id, y1)), true);
            let loop_x = match m.loop_x {
                Some(x) => (from.center() + x).max(start + BAR),
                None => start + SELF_WIDTH,
            };
            vec![
                Point::new(start, y0),
                Point::new(loop_x, y0),
                Point::new(loop_x, y1),
                Point::new(end, y1),
            ]
        }
        _ => {
            let right = to.center() >= from.center();
            let start = from.side(g.bar_at(from.id, y0), right);
            let end = if m.sort == MessageSort::Create {
                if right { to.head.x } else { to.head.right() }
            } else {
                to.side(starting_or_at(to.id, y1), !right)
            };
            if (y1 - y0).abs() > 0.5 {
                let turn = if right { start + BRANCH_RUN } else { start - BRANCH_RUN };
                vec![Point::new(start, y0), Point::new(turn, y1), Point::new(end, y1)]
            } else {
                vec![Point::new(start, y0), Point::new(end, y1)]
            }
        }
    };
    // A gate on the frame's border has no dot.
    if let Some(gx) = m.gate_x
        && !crate::sequence_geometry::on_frame(g.diagram_frame.map(|(_, f)| f), gx)
    {
        layout.gates.push(Point::new(gx, y0));
    }
    let (line, target_marker) = match m.sort {
        MessageSort::Synchronous | MessageSort::Destroy => {
            (LineStyle::Solid, EndMarker::FilledArrow)
        }
        MessageSort::Asynchronous => (LineStyle::Solid, EndMarker::OpenArrow),
        MessageSort::Reply | MessageSort::Create => (LineStyle::Dashed, EndMarker::OpenArrow),
    };

    let (stereotype, text) = m
        .element
        .map(|e| message_parts(model, e, style, false, measure.display().guillemets))
        .unwrap_or_default();
    let guard = match m.element.and_then(|e| model.get(e)).map(|e| e.kind()) {
        Some(ElementKind::Message(p)) if !p.guard.trim().is_empty() => format!("[{}] ", p.guard),
        _ => String::new(),
    };
    // A reply without a name of its own reads as the value it returns.
    let (text, returned) = match (m.sort, label.returned) {
        (MessageSort::Reply, Some(v)) if text.is_empty() => (v.clone(), String::new()),
        (MessageSort::Reply, _) | (_, None) => (text, String::new()),
        (_, Some(v)) => (text, format!(" : {v}")),
    };
    let text = match label.number {
        Some(n) => format!("{n}: {guard}{text}{returned}"),
        None => format!("{guard}{text}{returned}"),
    };
    let mut labels = Vec::new();
    let n = points.len();
    // A text written on several lines keeps its last line where a single line would be, the
    // others above it.
    let lines = crate::scene::text_lines(&text);
    let raised = line_height(FONT_SIZE) * (lines.len() - 1) as f32;
    let width = lines
        .iter()
        .chain(stereotype.as_ref())
        .map(|t| measure.width(t, FONT_SIZE, false))
        .fold(0.0, f32::max);
    let (label_top, center) = match m.label {
        Some(offset) => (y0 + offset.y, None),
        // Over the loop, but a long text no further left than where the loop leaves its bar:
        // the bar would run through it.
        None if m.source == m.target && m.gate == MessageGate::None => {
            let center = (points[1].x + SELF_LABEL).max(points[0].x + SELF_GAP + width / 2.0);
            (y0 - LABEL_ABOVE, Some(center))
        }
        None => {
            let (a, b) = (points[n - 2], points[n - 1]);
            let top = b.y - LABEL_ABOVE;
            let above = (if stereotype.is_some() { STEREOTYPE_ABOVE } else { 0.0 }) + raised;
            let span = (a.x.min(b.x), a.x.max(b.x));
            // The lifelines the line crosses, and their bars beside the label.
            let crossed: Vec<&GeoLane> = g
                .lanes
                .iter()
                .filter(|l| l.id != m.source && l.id != m.target)
                .filter(|l| span.0 < l.center() && l.center() < span.1)
                .collect();
            let bars: Vec<(f32, f32)> = crossed
                .iter()
                .flat_map(|l| g.bars_on(l.id))
                .filter(|b| b.top < top + line_height(FONT_SIZE) && b.bottom > top - above)
                .map(|b| (b.left, b.right()))
                .collect();
            // Off the lifelines the line crosses and off the arrowhead, where the label fits
            // between them; a label too long for that covers the lifelines, and goes up a
            // little where it reaches over the arrowhead.
            let crossed = crossed.iter().map(|l| (l.center() - LINE_GAP, l.center() + LINE_GAP));
            let head = if b.x >= a.x { (b.x - HEAD_ROOM, b.x) } else { (b.x, b.x + HEAD_ROOM) };
            let beside_bars = bars.iter().map(|&(l, r)| (l - LINE_GAP, r + LINE_GAP));
            let taken: Vec<(f32, f32)> = beside_bars.chain(crossed).chain([head]).collect();
            let middle = (a.x + b.x) / 2.0;
            match between(middle, width + 2.0, span, a.x, taken) {
                Some(center) => (top, Some(center)),
                None => {
                    let center = clear_of_bars(middle, width, span, bars);
                    let half = width / 2.0 + 1.0;
                    let over_head = center + half > head.0 && center - half < head.1;
                    (if over_head { top - HEAD_LIFT } else { top }, Some(center))
                }
            }
        }
    };
    let left_at = m.label.map(|offset| from.center() + offset.x);
    if !text.trim().is_empty() {
        let (x, align) = match (center, left_at) {
            (Some(x), _) => (x, LabelAlign::Center),
            (None, Some(x)) => (x, LabelAlign::Left),
            (None, None) => unreachable!("one of them is set"),
        };
        labels.push(EdgeLabel::new(text.clone(), Point::new(x, label_top), align));
    }
    // A text on several lines, and the label of a found message, which Astah breaks at spaces
    // where it would run past the lifeline it calls: the last line stays where the whole label
    // would be.
    if let Some(first) = labels.first().cloned() {
        // A label right of the lifeline has no room to keep: it stays as it is.
        let room = to.center() - first.anchor.x;
        let found = m.gate == MessageGate::Found && first.align == LabelAlign::Left && room > 0.0;
        let lines: Vec<String> = crate::scene::text_lines(&first.text)
            .into_iter()
            .flat_map(|line| if found { break_lines(&line, room, measure) } else { vec![line] })
            .collect();
        if lines.len() > 1 {
            let count = lines.len();
            labels.splice(
                0..1,
                lines.into_iter().enumerate().map(|(i, text)| EdgeLabel {
                    text,
                    anchor: first
                        .anchor
                        .offset(0.0, -(line_height(FONT_SIZE) * (count - 1 - i) as f32)),
                    ..first.clone()
                }),
            );
        }
    }
    if let Some(stereotype) = stereotype {
        let (x, above) = match (labels.first(), left_at) {
            // Centered over a label placed by hand.
            (Some(l), _) if l.align == LabelAlign::Left => {
                (l.anchor.x + crate::scene::label_width(&l.text, measure) / 2.0, STEREOTYPE_ABOVE)
            }
            // Without a text, in the label's place: where it was placed, or centered.
            (None, Some(x)) => (x, 0.0),
            (None, None) => (center.unwrap_or_default(), 0.0),
            _ => (center.unwrap_or_default(), STEREOTYPE_ABOVE),
        };
        let anchor = Point::new(x, label_top - above - raised);
        labels.push(EdgeLabel::new(stereotype, anchor, LabelAlign::Center));
    }
    // Astah centers a label's text by Java's whole-pixel width, mostly a little wider than the
    // exact one. (Labels placed by hand carry that from the import.)
    for label in labels.iter_mut().filter(|l| l.align == LabelAlign::Center) {
        let exact = measure.width(&label.text, FONT_SIZE, false);
        let rounded = measure.rounded_width(&label.text, FONT_SIZE, false);
        label.anchor.x -= (rounded - exact).max(0.0) / 2.0;
    }
    EdgeShape {
        line,
        target_marker,
        labels,
        fixed: true,
        ..EdgeShape::new(m.id, points, [Rect::default(); 2])
    }
}

/// Gaps between the items of the interaction and its operands, at the items' heights.
fn slots(model: &Model, diagram: Id, view: &View) -> Vec<Slot> {
    let mut slots = Vec::new();
    let Some(interaction) = model.get(diagram).and_then(|d| d.owner()) else { return slots };
    let top_of = |id: Id| -> Option<f32> {
        view.presentations_of(id).find_map(|p| match p.shape {
            Shape::Message { y, .. } => Some(y),
            Shape::Node { bounds, .. } | Shape::Fragment { bounds, .. } => Some(bounds.y),
            _ => None,
        })
    };
    let bottom = view
        .presentations()
        .iter()
        .filter_map(|p| match p.shape {
            Shape::Lifeline { head, length, .. } => Some(head.bottom() + length),
            _ => None,
        })
        .fold(0.0, f32::max);
    fn walk(
        model: &Model,
        owner: Id,
        top_of: &dyn Fn(Id) -> Option<f32>,
        bottom: f32,
        slots: &mut Vec<Slot>,
    ) {
        let children = model.children(owner);
        let mut last = None;
        for (index, &child) in children.iter().enumerate() {
            let Some(y) = top_of(child) else { continue };
            slots.push(Slot { y: y - 10.0, owner, index });
            last = Some(y);
            for &operand in model.children(child) {
                if matches!(
                    model.get(operand).map(|o| o.kind()),
                    Some(ElementKind::InteractionOperand(_))
                ) {
                    walk(model, operand, top_of, bottom, slots);
                }
            }
        }
        let end = last.map_or(bottom - 20.0, |y| y + 20.0);
        slots.push(Slot { y: end, owner, index: children.len() });
    }
    walk(model, interaction, &top_of, bottom, &mut slots);
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequence_geometry::Bar;

    #[test]
    fn labels_move_off_the_bars_their_line_crosses() {
        // Clear of the bar, the label stays in the middle.
        assert_eq!(clear_of_bars(300.0, 100.0, (100.0, 500.0), vec![(390.0, 400.0)]), 300.0);
        // On it, the label goes into the wider stretch the bar leaves free.
        assert_eq!(clear_of_bars(300.0, 100.0, (100.0, 500.0), vec![(280.0, 290.0)]), 395.0);
        assert_eq!(clear_of_bars(300.0, 100.0, (100.0, 500.0), vec![(310.0, 320.0)]), 205.0);
    }

    /// A free stretch exactly as wide as the label, where rounding puts the label's least center
    /// right of its greatest one: the label goes in the middle.
    #[test]
    fn a_label_as_wide_as_its_stretch_goes_in_the_middle() {
        let (l, width) = (0.1_f32, 2.1_f32);
        let r = l + width;
        assert!(l + width / 2.0 > r - width / 2.0, "the rounding this is about");
        let taken = vec![(-5.0, l), (r, 10.0)];
        assert_eq!(between(0.0, width, (l, r), l, taken), Some((l + r) / 2.0));
    }

    /// A lifeline presentation `id` with its line at `x` and the bars `bars` (id, top, bottom).
    fn lane(id: Id, x: f32, bars: &[(u128, f32, f32)]) -> (GeoLane, Vec<Bar>) {
        let lane = GeoLane {
            id,
            lifeline: id,
            head: Rect::new(x - 40.0, 40.0, 80.0, 40.0),
            icon: HeadIcon::Box,
            below: 0.0,
            length: 300.0,
            destroyed: false,
        };
        let bars = bars
            .iter()
            .map(|&(bar, top, bottom)| Bar {
                id: Id::from_u128(bar),
                lane: id,
                top,
                bottom,
                left: 0.0,
                width: BAR,
                level: 0,
            })
            .collect();
        (lane, bars)
    }

    fn msg(id: u128, source: Id, target: Id, y: f32, end_y: Option<f32>) -> Msg {
        Msg {
            id: Id::from_u128(id),
            element: None,
            source,
            target,
            y,
            end_y,
            gate_x: None,
            loop_x: None,
            label: None,
            sort: MessageSort::Synchronous,
            gate: MessageGate::None,
        }
    }

    #[test]
    fn numbers_take_the_first_call_into_a_bar_and_never_branch_a_message_to_self() {
        let (a, b, c) = (Id::from_u128(1), Id::from_u128(2), Id::from_u128(3));
        let g = Geometry::of_lanes(vec![
            lane(a, 100.0, &[(10, 100.0, 200.0), (11, 150.0, 175.0)]),
            lane(b, 300.0, &[(20, 100.0, 200.0)]),
            lane(c, 500.0, &[(30, 100.0, 150.0)]),
        ]);
        let messages = [
            // Two calls arrive at the top of b's bar; the first numbers what b sends from it.
            msg(100, a, b, 100.0, None),
            msg(101, c, b, 100.0, None),
            msg(102, b, c, 120.0, None),
            // A message to self beside a call from the same point: no "-A" / "-B".
            msg(103, a, b, 130.0, None),
            msg(104, a, a, 130.0, Some(150.0)),
        ];
        let numbers = numbers(&messages, &g, false);
        let number = |id: u128| numbers[&Id::from_u128(id)].clone();
        assert_eq!(number(102), "1.1");
        assert!(!number(103).contains('-') && !number(104).contains('-'), "{numbers:?}");
    }

    /// Every kind of thing a sequence diagram shows goes but the lifelines and the frame, which
    /// stay where they are, a lifeline created later too; the lines end where asked.
    #[test]
    fn a_template_keeps_only_the_lifelines_and_the_frame() {
        use crate::scene::{ApproxMeasure, Preview, build};
        let (doc, ids) = umlcraft_model::sample::order_system();
        let d = ids.sequence_diagram;
        let scene = || build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let lines = |scene: &Scene| -> Vec<(Id, Rect, (f32, f32))> {
            let of = |n: &NodeShape| match n.figure {
                Figure::Lifeline { head, line, .. } => Some((n.id, head, line)),
                _ => None,
            };
            scene.nodes.iter().filter_map(of).collect()
        };
        let frames = |scene: &Scene| -> Vec<Rect> {
            let frame = |n: &&NodeShape| matches!(n.figure, Figure::Frame { .. });
            scene.nodes.iter().filter(frame).map(|n| n.rect).collect()
        };
        let full = scene();
        let before = lines(&full);
        let frame = frames(&full);
        assert_eq!(frame.len(), 1);
        assert!(before.len() > 1 && full.nodes.len() > before.len() && !full.edges.is_empty());

        let mut plain = scene();
        lifelines_only(&mut plain, None);
        assert_eq!(lines(&plain), before);
        assert_eq!(frames(&plain), frame);
        assert_eq!(plain.nodes.len(), before.len() + 1);
        assert!(plain.edges.is_empty());

        // One lifeline's head further down, as a create message puts it.
        let mut long = scene();
        let late = before[1].0;
        for n in long.nodes.iter_mut().filter(|n| n.id == late) {
            if let Figure::Lifeline { head, line, .. } = &mut n.figure {
                (head.y, line.0, n.rect.y) = (head.y + 100.0, line.0 + 100.0, n.rect.y + 100.0);
            }
        }
        let heads: Vec<Rect> = lines(&long).iter().map(|l| l.1).collect();
        let first = before.iter().map(|l| l.2.0).fold(f32::MAX, f32::min);
        lifelines_only(&mut long, Some(700.0));
        assert_eq!(lines(&long).iter().map(|l| l.1).collect::<Vec<_>>(), heads);
        assert!(lines(&long).iter().all(|l| l.2.1 == first + 700.0));
        let lifelines = long.nodes.iter().filter(|n| matches!(n.figure, Figure::Lifeline { .. }));
        assert!(lifelines.map(|n| n.rect.bottom()).all(|b| b == first + 700.0));
        // The frame's bottom edge stays as far below the lines, the other edges where they are.
        let gap = frame[0].bottom() - before.iter().map(|l| l.2.1).fold(f32::MIN, f32::max);
        assert!(gap > FRAME_GAP, "{gap}");
        let framed = |scene: &Scene, end: f32| {
            let r = frames(scene)[0];
            assert_eq!((r.x, r.y, r.width), (frame[0].x, frame[0].y, frame[0].width));
            assert!((r.bottom() - end - gap).abs() < 0.01, "{r:?}, lines to {end}");
        };
        framed(&long, first + 700.0);
        // Lines that end above the late head leave it a short one.
        lifelines_only(&mut long, Some(50.0));
        for (id, _, (top, bottom)) in lines(&long) {
            let end = if id == late { top + SHORTEST_LINE } else { first + 50.0 };
            assert_eq!(bottom, end);
        }
        // Around the late one too.
        framed(&long, lines(&long).iter().map(|l| l.2.1).fold(f32::MIN, f32::max));
    }

    /// Measures as [`crate::scene::ApproxMeasure`] and counts the characters measured.
    struct Counting(std::cell::Cell<usize>);

    impl TextMeasure for Counting {
        fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
            self.0.set(self.0.get() + text.chars().count());
            crate::scene::ApproxMeasure.width(text, font_size, bold)
        }
    }

    /// The lines [`invariant_lines`] gives, found by trying every word end and then every
    /// character in turn.
    fn lines_one_by_one(text: &str, room: f32, measure: &dyn TextMeasure) -> Vec<String> {
        let fits = |s: &str| measure.width(s.trim_end(), FONT_SIZE, false) <= room;
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut rest = paragraph.strip_suffix('\r').unwrap_or(paragraph);
            if rest.is_empty() {
                lines.push(String::new());
            }
            while !rest.is_empty() {
                let ends = rest
                    .char_indices()
                    .zip(rest.chars().skip(1))
                    .filter(|&((_, c), next)| c == ' ' && next != ' ')
                    .map(|((i, _), _)| i + 1)
                    .chain([rest.len()]);
                let end = ends.take_while(|&at| fits(&rest[..at])).last().unwrap_or_else(|| {
                    let mut chars = rest.char_indices().skip(1).map(|(i, _)| i).chain([rest.len()]);
                    let first = chars.next().unwrap_or(rest.len());
                    chars.take_while(|&at| fits(&rest[..at])).last().unwrap_or(first)
                });
                lines.push(rest[..end].trim_end().to_owned());
                rest = &rest[end..];
            }
        }
        lines
    }

    #[test]
    fn invariants_break_after_words_or_between_characters() {
        let measure = crate::scene::ApproxMeasure;
        for room in [0.0, 8.0, 40.0, 75.0, 120.0, 300.0] {
            for text in [
                "ab cd ef gh ij kl",
                "abcdefghijklmnop qr",
                "ab\n\ncd  ef\r\nx",
                "a very long condition with words of every length, and a hash 0f3a9c1d2e7b",
                "Ünïcödé wörds änd ümläüts",
                "   leading and trailing   ",
            ] {
                assert_eq!(
                    invariant_lines(text, room, &measure),
                    lines_one_by_one(text, room, &measure),
                    "{text:?} in {room}"
                );
            }
        }
    }

    #[test]
    fn a_long_word_is_broken_without_measuring_the_rest_for_each_line() {
        let measure = Counting(std::cell::Cell::new(0));
        let room = crate::scene::ApproxMeasure.width("abcdefghij", FONT_SIZE, false);
        let text = "0123456789abcdef".repeat(250);
        let lines = invariant_lines(&text, room, &measure);
        assert_eq!(lines.concat(), text);
        assert!(lines.len() > 300, "{}", lines.len());
        // Each line measures starts about as long as itself a few times, not the 4,000
        // characters left.
        let per_line = measure.0.get() / lines.len();
        assert!(per_line < 200, "{per_line} characters measured per line");
    }
}
