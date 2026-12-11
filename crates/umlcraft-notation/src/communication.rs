//! Communication diagrams: the lifelines of an interaction drawn as boxes, links between them,
//! and the messages as numbered arrows beside the links they run along.
//!
//! A message's sequence number follows from the interaction: messages without an activator are
//! numbered 1, 2, 3 in the interaction's order, and those a message's handling sends continue
//! its number (`2.1`, `2.2`); where activators make a cycle, its first message counts as one
//! without an activator. Each arrow is 40 long, parallel to its link and 20 to the left of
//! the way it points, its label 45 to that side of the link, as Astah draws them.

use std::collections::{HashMap, HashSet};

use umlcraft_model::{
    DiagramKind, ElementData, ElementKind, Id, MessageSort, Model, ModelError, Point, Presentation,
    Rect, Refusal, Result, Shape, Style, Tx, View,
};

use crate::scene::{
    EdgeLabel, EdgeShape, EndMarker, Figure, HeadIcon, LABEL_HEIGHT, LabelAlign, LineStyle, Row,
    TextMeasure,
};

/// How far an arrow lies beside its link, and half its length.
pub const ARROW_OFFSET: f32 = 20.0;
const ARROW_HALF: f32 = 20.0;
/// How far a message's label lies beside its link.
const LABEL_OFFSET: f32 = 45.0;
/// Room a lifeline's box keeps on either side of its name, and its smallest size.
const BOX_PADDING: f32 = 10.0;
const MIN_BOX: (f32, f32) = (40.0, 30.0);
/// The size of a new lifeline's box.
pub const NEW_BOX: (f32, f32) = (100.0, 30.0);

pub fn is_communication(model: &Model, diagram: Id) -> bool {
    model.diagram_kind(diagram) == Some(DiagramKind::Communication)
}

/// The sequence numbers of the messages of `interaction`, by message.
pub fn numbers(model: &Model, interaction: Id) -> HashMap<Id, String> {
    let messages: Vec<(Id, Option<Id>)> = model
        .children(interaction)
        .iter()
        .filter_map(|&c| match model.get(c).map(|e| e.kind()) {
            Some(ElementKind::Message(p)) => Some((c, p.activator)),
            _ => None,
        })
        .collect();
    let parents = parents(&messages);
    let mut numbers = HashMap::new();
    fn assign(
        parent: Option<Id>,
        prefix: &str,
        messages: &[(Id, Option<Id>)],
        parents: &HashMap<Id, Option<Id>>,
        numbers: &mut HashMap<Id, String>,
    ) {
        let children = messages.iter().filter(|m| parents[&m.0] == parent);
        for (i, &(id, _)) in children.enumerate() {
            let number =
                if prefix.is_empty() { (i + 1).to_string() } else { format!("{prefix}.{}", i + 1) };
            assign(Some(id), &number, messages, parents, numbers);
            numbers.insert(id, number);
        }
    }
    assign(None, "", &messages, &parents, &mut numbers);
    numbers
}

/// Each message's parent in the numbering: its activator if that is one of `messages`. In a
/// cycle of activators, the cycle's first message in the interaction's order counts as sent
/// without one, so every message gets a number and they make a forest.
fn parents(messages: &[(Id, Option<Id>)]) -> HashMap<Id, Option<Id>> {
    let order: HashMap<Id, usize> = messages.iter().enumerate().map(|(i, m)| (m.0, i)).collect();
    let mut parents: HashMap<Id, Option<Id>> =
        messages.iter().map(|&(id, a)| (id, a.filter(|a| order.contains_key(a)))).collect();
    // Messages known to lead up to one sent without an activator.
    let mut rooted: HashSet<Id> = HashSet::new();
    for &(start, _) in messages {
        let mut path = Vec::new();
        let mut at = Some(start);
        // Each message has one parent, so a walk ends at a root, at a message known to reach
        // one, or runs into its own path: then the cycle is the path from there on.
        while let Some(id) = at.filter(|id| !rooted.contains(id)) {
            if let Some(from) = path.iter().position(|&p| p == id) {
                let first = path[from..].iter().copied().min_by_key(|p| order[p]);
                parents.insert(first.expect("a cycle has a message"), None);
                break;
            }
            path.push(id);
            at = parents[&id];
        }
        rooted.extend(path);
    }
    parents
}

/// A message's label: its number, guard and call, `2.1: [ok] save(order)`.
pub fn label(model: &Model, message: Id, number: Option<&str>) -> String {
    let text = crate::sequence::message_text(model, message);
    let guard = match model.get(message).map(|e| e.kind()) {
        Some(ElementKind::Message(p)) if !p.guard.trim().is_empty() => format!("[{}] ", p.guard),
        _ => String::new(),
    };
    match number {
        Some(n) => format!("{n}: {guard}{text}").trim_end().to_owned(),
        None => format!("{guard}{text}").trim_end().to_owned(),
    }
}

/// The point at `ratio` of the length of `points` and the unit vector of the segment it lies
/// on.
fn along(points: &[Point], ratio: f32) -> Option<(Point, Point)> {
    let segments: Vec<(Point, Point, f32)> = points
        .windows(2)
        .map(|w| (w[0], w[1], w[0].distance(w[1])))
        .filter(|s| s.2 > 0.0)
        .collect();
    let total: f32 = segments.iter().map(|s| s.2).sum();
    let mut left = total * ratio.clamp(0.0, 1.0);
    for (i, &(a, b, len)) in segments.iter().enumerate() {
        if left <= len || i == segments.len() - 1 {
            let t = (left / len).clamp(0.0, 1.0);
            let d = Point::new((b.x - a.x) / len, (b.y - a.y) / len);
            return Some((Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), d));
        }
        left -= len;
    }
    None
}

/// The arrows of the messages on communication diagram `diagram`, beside the `edges` already
/// built for its links.
pub fn arrows(
    model: &Model,
    diagram: Id,
    view: &View,
    edges: &[EdgeShape],
    measure: &dyn TextMeasure,
) -> Vec<EdgeShape> {
    let Some(interaction) = model.get(diagram).and_then(|d| d.owner()) else { return Vec::new() };
    let numbers = numbers(model, interaction);
    let element_of = |presentation: Id| view.get(presentation).and_then(|p| p.element);
    let mut arrows = Vec::new();
    for p in view.presentations() {
        let Shape::Arrow { link, ratio, backward, labels } = &p.shape else { continue };
        let Some(message) = p.element else { continue };
        let Some(ElementKind::Message(m)) = model.get(message).map(|e| e.kind()) else { continue };
        let Some(line) = edges.iter().find(|e| e.id == *link) else { continue };
        let Some((source, target)) = view.get(*link).and_then(|l| l.endpoints()) else {
            continue;
        };
        let Some((at, d)) = along(&line.points, *ratio) else { continue };
        // The ratio counts from the link's source; the arrow points the way the message goes.
        let forward = if source == target { !backward } else { element_of(source) == Some(m.from) };
        let d = if forward { d } else { Point::new(-d.x, -d.y) };
        let n = Point::new(d.y, -d.x);
        let beside = |by: f32, ahead: f32| {
            Point::new(at.x + by * n.x + ahead * d.x, at.y + by * n.y + ahead * d.y)
        };
        let points = vec![beside(ARROW_OFFSET, -ARROW_HALF), beside(ARROW_OFFSET, ARROW_HALF)];
        let text = label(model, message, numbers.get(&message).map(String::as_str));
        let label = match labels.name {
            Some(top_left) => EdgeLabel::new(text, top_left, LabelAlign::Left),
            None => {
                let c = beside(LABEL_OFFSET, 0.0);
                let top = c.y - LABEL_HEIGHT / 2.0;
                let align = if n.y.abs() >= n.x.abs() {
                    LabelAlign::Center
                } else if n.x > 0.0 {
                    LabelAlign::Left
                } else {
                    LabelAlign::Right
                };
                let mut label = EdgeLabel::new(text, Point::new(c.x, top), align);
                // Astah centers by Java's whole-pixel width.
                if align == LabelAlign::Center {
                    let exact = measure.width(&label.text, crate::scene::FONT_SIZE, false);
                    let rounded =
                        measure.rounded_width(&label.text, crate::scene::FONT_SIZE, false);
                    label.anchor.x -= (rounded - exact).max(0.0) / 2.0;
                }
                label
            }
        };
        let (line, target_marker) = match m.sort {
            MessageSort::Asynchronous => (LineStyle::Solid, EndMarker::OpenArrow),
            MessageSort::Reply => (LineStyle::Dashed, EndMarker::OpenArrow),
            _ => (LineStyle::Solid, EndMarker::FilledArrow),
        };
        arrows.push(EdgeShape {
            line,
            target_marker,
            labels: vec![label],
            fixed: true,
            stroke: p.style.stroke,
            ..EdgeShape::new(p.id, points, [Rect::default(); 2])
        });
    }
    arrows
}

/// A lifeline of a communication diagram: a box with `name : Type` centered in it, which grows
/// to hold the name, or the icon of the class it stands for with the name below.
pub(crate) fn layout_lifeline(
    model: &Model,
    lifeline: Id,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let icon =
        if style.iconic { crate::sequence::head_icon(model, lifeline) } else { HeadIcon::Box };
    let mut head = bounds;
    if icon == HeadIcon::Box {
        let (_, rows) = crate::sequence::lifeline_rows(model, lifeline, style, head, icon, measure);
        let widest = rows.iter().map(|r| r.rect.width).fold(0.0, f32::max);
        let lines = rows.len().max(1) as f32;
        head.width = head.width.max(widest + 2.0 * BOX_PADDING).max(MIN_BOX.0);
        head.height = head.height.max(MIN_BOX.1 + LABEL_HEIGHT * (lines - 1.0));
    }
    let (_, mut rows) = crate::sequence::lifeline_rows(model, lifeline, style, head, icon, measure);
    // A box's name block centered in it.
    if icon == HeadIcon::Box && !rows.is_empty() {
        let block = rows.iter().map(|r| r.rect.height).sum::<f32>();
        let shift = head.center().y - block / 2.0 - rows[0].rect.y;
        rows.iter_mut().for_each(|r| r.rect.y += shift);
    }
    let figure = Figure::Lifeline { head, icon, line: (head.bottom(), head.bottom()) };
    (head, figure, rows)
}

/// The link presentation joining lifeline presentations `a` and `b` on the diagram, if any.
fn link_between(model: &Model, view: &View, a: Id, b: Id) -> Option<Id> {
    view.presentations().iter().find_map(|p| {
        let Shape::Edge { source, target, .. } = p.shape else { return None };
        let link = p.element.and_then(|e| model.get(e)).map(|e| e.kind());
        let joins = (source, target) == (a, b) || (source, target) == (b, a);
        (joins && matches!(link, Some(ElementKind::Link(_)))).then_some(p.id)
    })
}

/// Where on its link a new arrow goes: the middle, then on either side of what is there.
fn free_ratio(taken: usize) -> f32 {
    const RATIOS: [f32; 7] = [0.5, 0.3, 0.7, 0.2, 0.8, 0.4, 0.6];
    RATIOS[taken % RATIOS.len()]
}

/// Sends a message of `sort` from lifeline presentation `source` to `target` along the link
/// between them, which is drawn first where there is none. The message comes last in the
/// interaction. Returns the arrow's presentation.
pub fn connect_message(
    tx: &mut Tx<'_>,
    diagram: Id,
    sort: MessageSort,
    source: Id,
    target: Id,
) -> Result<Id> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let (s, t) =
        (crate::palette::element_of(view, source)?, crate::palette::element_of(view, target)?);
    let (sk, tk) = (model.element(s)?.kind(), model.element(t)?.kind());
    if !matches!((sk, tk), (ElementKind::Lifeline(_), ElementKind::Lifeline(_))) {
        let (from, to) = (sk.type_name(), tk.type_name());
        return Err(ModelError::Refused(Refusal::CannotConnect { tool: "message", from, to }));
    }
    let interaction = model.element(diagram)?.owner().ok_or(ModelError::Root)?;
    let link = match link_between(model, view, source, target) {
        Some(link) => link,
        None => {
            let waypoints = match view.get(source).and_then(|p| p.bounds()) {
                Some(bounds) if source == target => {
                    let slot = crate::scene::loop_slot_on(view, source, bounds);
                    crate::scene::self_loop_at(bounds, slot)
                }
                _ => Vec::new(),
            };
            let element = tx.create(interaction, ElementData::new("", ElementKind::link(s, t)))?;
            tx.add_edge(diagram, Some(element), source, target, waypoints)?
        }
    };
    let model = tx.model();
    let view = model.view_of(diagram)?;
    // Arrows on the same link pointing the same way.
    let taken = view
        .presentations()
        .iter()
        .filter(|p| matches!(p.shape, Shape::Arrow { link: l, .. } if l == link))
        .filter(|p| {
            matches!(p.element.and_then(|e| model.get(e)).map(|e| e.kind()),
                Some(ElementKind::Message(m)) if m.from == s)
        })
        .count();
    let ratio = free_ratio(taken);
    let message = tx.create(interaction, ElementData::new("", ElementKind::message(sort, s, t)))?;
    let arrow = Presentation {
        id: Id::generate(),
        element: Some(message),
        shape: Shape::Arrow { link, ratio, backward: false, labels: Default::default() },
        style: Style::default(),
    };
    tx.add_presentation(diagram, arrow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use umlcraft_model::{Document, LifelineProps};

    #[test]
    fn messages_are_numbered_by_order_and_nesting() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let mut ids = Vec::new();
        doc.edit("x", |tx| {
            let i = tx.create(root, ElementData::new("i", ElementKind::Interaction))?;
            let a = tx.create(
                i,
                ElementData::new("a", ElementKind::Lifeline(LifelineProps::default())),
            )?;
            let b = tx.create(
                i,
                ElementData::new("b", ElementKind::Lifeline(LifelineProps::default())),
            )?;
            let message = |tx: &mut Tx<'_>, activator: Option<Id>| {
                let mut kind = ElementKind::message(MessageSort::Synchronous, a, b);
                if let ElementKind::Message(p) = &mut kind {
                    p.activator = activator;
                }
                tx.create(i, ElementData::new("m", kind))
            };
            let first = message(tx, None)?;
            let second = message(tx, None)?;
            let nested = message(tx, Some(second))?;
            let deeper = message(tx, Some(nested))?;
            let next = message(tx, Some(second))?;
            ids = vec![i, first, second, nested, deeper, next];
            Ok(())
        })
        .unwrap();
        let numbers = numbers(doc.model(), ids[0]);
        let of = |i: usize| numbers[&ids[i]].as_str();
        assert_eq!([of(1), of(2), of(3), of(4), of(5)], ["1", "2", "2.1", "2.1.1", "2.2"]);
    }

    #[test]
    fn messages_in_an_activator_cycle_are_numbered_from_the_first_of_them() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let mut ids = Vec::new();
        doc.edit("x", |tx| {
            let i = tx.create(root, ElementData::new("i", ElementKind::Interaction))?;
            let lifeline = ElementKind::Lifeline(LifelineProps::default());
            let a = tx.create(i, ElementData::new("a", lifeline.clone()))?;
            let b = tx.create(i, ElementData::new("b", lifeline))?;
            let mut message = || {
                tx.create(
                    i,
                    ElementData::new("m", ElementKind::message(MessageSort::Synchronous, a, b)),
                )
            };
            let first = message()?;
            let (x, y, own, z) = (message()?, message()?, message()?, message()?);
            // x and y activate each other, `own` itself, z is sent by y.
            for (m, activator) in [(x, y), (y, x), (own, own), (z, y)] {
                tx.update(m, |d| {
                    if let ElementKind::Message(p) = &mut d.kind {
                        p.activator = Some(activator);
                    }
                })?;
            }
            ids = vec![i, first, x, y, own, z];
            Ok(())
        })
        .unwrap();
        let numbers = numbers(doc.model(), ids[0]);
        let of = |i: usize| numbers.get(&ids[i]).map(String::as_str);
        assert_eq!(
            [of(1), of(2), of(3), of(4), of(5)],
            [Some("1"), Some("2"), Some("2.1"), Some("3"), Some("2.1.1")]
        );
    }

    #[test]
    fn a_point_along_a_line_and_its_direction() {
        let points = [Point::new(0.0, 0.0), Point::new(100.0, 0.0), Point::new(100.0, 100.0)];
        let (at, d) = along(&points, 0.75).unwrap();
        assert_eq!(at, Point::new(100.0, 50.0));
        assert_eq!(d, Point::new(0.0, 1.0));
    }
}
