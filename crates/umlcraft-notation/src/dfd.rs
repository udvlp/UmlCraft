//! Data flow diagrams: processes, external entities, data stores and anchors, drawn in
//! DeMarco's or Gane and Sarson's notation as Astah draws them (measured in its SVG export).
//!
//! DeMarco: a process is a circle, its number centered above its name, which is broken into
//! lines as wide as the square inside the circle; an external entity is a box, a data store
//! lies between two lines. Gane and Sarson: a process is a box with rounded corners, its number
//! above a line, its name in the middle and its operation below a second line; an external
//! entity is two boxes one behind the other, a data store is open on the right with a cell for
//! its number. An anchor, where a flow leaves a detail diagram for the level above, is a small
//! black square in both. An external entity or data store shown a second time on a diagram is
//! marked as a copy.

use std::f32::consts::SQRT_2;

use umlcraft_model::{DfdNotation, DiagramKind, DiagramProps, ElementKind, Id, Model, Rect, Style};

use crate::draw::{Paint, Primitive};
use crate::scene::{
    FONT_SIZE, Figure, LabelAlign, LineStyle, NodeShape, Row, RowRole, TextMeasure, line_height,
};

/// The side of a new process.
pub const PROCESS_SIZE: f32 = 90.0;
/// The height of an external entity or data store: a line of text and 5 above and below.
pub const BOX_HEIGHT: f32 = 25.09375;
/// The side of an anchor's square.
pub const ANCHOR_SIZE: f32 = 10.0;
/// Room left of an external entity's or data store's name, and as much on its right.
const BOX_PAD: f32 = 10.0;
/// From the top of an external entity or data store to its name's baseline.
const BOX_BASELINE: f32 = 17.0;
/// DeMarco: from the top of a process's number to the top of its name.
const NUMBER_ABOVE: f32 = 20.09;
/// DeMarco: room a circle keeps above and below the text, together.
const CIRCLE_MARGIN: f32 = 24.0;
/// Gane and Sarson: the height of the number's and the operation's compartments.
const COMPARTMENT: f32 = 22.59;
/// Gane and Sarson: room left of a process's name and its number's top below the top.
const GS_PAD: f32 = 7.0;
const GS_NUMBER_TOP: f32 = 5.0;
/// Gane and Sarson: how far the front box of an external entity lies from the one behind.
pub const GS_SHADOW: f32 = 3.0;
/// Gane and Sarson: the width of a data store's cell for its number.
const GS_CELL: f32 = 10.0;
/// Gane and Sarson: where a copy's second line stands in a data store.
const GS_COPY_LINE: f32 = 7.0;

pub fn is_dfd(model: &Model, diagram: Id) -> bool {
    model.diagram_kind(diagram) == Some(DiagramKind::DataFlow)
}

/// The notation of the diagram element `kind`, DeMarco for anything but a data flow diagram.
pub fn notation_of(kind: &ElementKind) -> DfdNotation {
    match kind {
        ElementKind::Diagram(DiagramProps {
            diagram: DiagramKind::DataFlow, dfd_notation, ..
        }) => *dfd_notation,
        _ => DfdNotation::DeMarco,
    }
}

pub fn notation(model: &Model, diagram: Id) -> DfdNotation {
    model.get(diagram).map_or(DfdNotation::DeMarco, |d| notation_of(d.kind()))
}

/// Draws the data flow diagram `diagram` in `notation`.
pub fn set_notation(
    tx: &mut umlcraft_model::Tx<'_>,
    diagram: Id,
    notation: DfdNotation,
) -> umlcraft_model::Result<()> {
    tx.update(diagram, |data| {
        if let ElementKind::Diagram(p) = &mut data.kind {
            p.dfd_notation = notation;
        }
    })
}

/// What the node of a data flow diagram element looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DfdFigure {
    Process,
    ExternalEntity,
    DataStore,
    Anchor,
}

/// A row of text in the presentation's font, left-aligned from `x` with its top at `top`.
fn row(
    text: String,
    x: f32,
    top: f32,
    role: RowRole,
    element: Id,
    measure: &dyn TextMeasure,
) -> Row {
    let width = measure.width(&text, FONT_SIZE, false);
    Row {
        rect: Rect::new(x, top, width, line_height(FONT_SIZE)),
        text,
        size: FONT_SIZE,
        bold: false,
        italic: false,
        underline: false,
        align: LabelAlign::Left,
        role,
        element: Some(element),
        hinted: false,
        color: None,
    }
}

/// Breaks `text` into lines no wider than `max`, at spaces, and inside a word that is wider
/// than a line by itself, as Astah breaks the names of processes ("Withdraw" / "al").
pub fn wrap(text: &str, max: f32, measure: &dyn TextMeasure) -> Vec<String> {
    let width = |s: &str| measure.width(s, FONT_SIZE, false);
    let mut lines = Vec::new();
    for paragraph in crate::scene::text_lines(text) {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate =
                if current.is_empty() { word.to_owned() } else { format!("{current} {word}") };
            if width(&candidate) <= max {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            // The word alone; broken where it is wider than a line.
            for c in word.chars() {
                let longer = format!("{current}{c}");
                if !current.is_empty() && width(&longer) > max {
                    lines.push(std::mem::replace(&mut current, c.to_string()));
                } else {
                    current = longer;
                }
            }
        }
        lines.push(current);
    }
    lines
}

/// Lays out the node of a process, external entity, data store or anchor in `bounds`.
pub(crate) fn layout(
    e: &umlcraft_model::Element,
    style: &Style,
    bounds: Rect,
    notation: DfdNotation,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let id = e.id();
    let h = line_height(FONT_SIZE);
    match e.kind() {
        ElementKind::DfdProcess(p) if notation == DfdNotation::DeMarco => {
            // The text fits the square inside the circle; the circle grows until it does.
            let mut side = bounds.width.max(bounds.height).max(40.0);
            let mut lines = Vec::new();
            for _ in 0..3 {
                lines = wrap(e.name(), side / SQRT_2, measure);
                let number = if p.identifier.is_empty() { 0.0 } else { NUMBER_ABOVE };
                let needed = lines.len() as f32 * h + number + CIRCLE_MARGIN;
                if needed <= side {
                    break;
                }
                side = needed;
            }
            let r = Rect::new(bounds.x, bounds.y, side, side);
            let c = r.center();
            let left = c.x - side / (2.0 * SQRT_2);
            let top = c.y - lines.len() as f32 * h / 2.0;
            let mut rows: Vec<Row> = lines
                .into_iter()
                .enumerate()
                .map(|(i, l)| row(l, left, top + i as f32 * h, RowRole::Name, id, measure))
                .collect();
            if !p.identifier.is_empty() {
                let mut number = row(
                    p.identifier.clone(),
                    c.x,
                    top - NUMBER_ABOVE,
                    RowRole::Identifier,
                    id,
                    measure,
                );
                number.rect.x -= number.rect.width.ceil() / 2.0;
                rows.insert(0, number);
            }
            (r, Figure::Dfd(DfdFigure::Process, notation, false), rows)
        }
        ElementKind::DfdProcess(p) => {
            // Gane and Sarson: the name in the middle compartment, which grows to hold it.
            let width = bounds.width.max(60.0);
            let lines = wrap(e.name(), width - 2.0 * GS_PAD, measure);
            let needed = 2.0 * COMPARTMENT + lines.len() as f32 * h + GS_PAD;
            let r = Rect::new(bounds.x, bounds.y, width, bounds.height.max(needed));
            let middle = (r.y + COMPARTMENT + r.bottom() - COMPARTMENT) / 2.0;
            let top = middle - lines.len() as f32 * h / 2.0;
            let mut rows: Vec<Row> = lines
                .into_iter()
                .enumerate()
                .map(|(i, l)| row(l, r.x + GS_PAD, top + i as f32 * h, RowRole::Name, id, measure))
                .collect();
            if !p.identifier.is_empty() {
                let mut number = row(
                    p.identifier.clone(),
                    r.center().x,
                    r.y + GS_NUMBER_TOP,
                    RowRole::Identifier,
                    id,
                    measure,
                );
                number.rect.x -= number.rect.width.ceil() / 2.0;
                rows.insert(0, number);
            }
            if !p.operation.is_empty() {
                let top = r.bottom() - COMPARTMENT + GS_NUMBER_TOP;
                rows.push(row(
                    p.operation.clone(),
                    r.x + GS_PAD,
                    top,
                    RowRole::Operation,
                    id,
                    measure,
                ));
            }
            (r, Figure::Dfd(DfdFigure::Process, notation, false), rows)
        }
        ElementKind::ExternalEntity | ElementKind::DataStore => {
            let figure = if matches!(e.kind(), ElementKind::ExternalEntity) {
                DfdFigure::ExternalEntity
            } else {
                DfdFigure::DataStore
            };
            let lines = crate::scene::text_lines(e.name());
            let widest =
                lines.iter().map(|l| measure.width(l, FONT_SIZE, false)).fold(0.0, f32::max);
            let mut width = widest + 2.0 * BOX_PAD;
            let gs_store = figure == DfdFigure::DataStore && notation == DfdNotation::GaneSarson;
            if gs_store {
                width += GS_CELL;
            }
            let height = BOX_HEIGHT + h * lines.len().saturating_sub(1) as f32;
            // Sized to the name, as Astah sizes them; a box made larger by hand stays so.
            let r = if style.auto_size {
                Rect::new(bounds.x, bounds.y, width.max(40.0), height)
            } else {
                Rect::new(bounds.x, bounds.y, bounds.width.max(width), bounds.height.max(height))
            };
            let top = r.y + BOX_BASELINE - crate::draw::baseline(FONT_SIZE);
            let rows = lines
                .into_iter()
                .enumerate()
                .map(|(i, l)| {
                    let mut row =
                        row(l, r.x + BOX_PAD, top + i as f32 * h, RowRole::Name, id, measure);
                    if gs_store {
                        // Centered right of the cell.
                        row.rect.x = r.x + GS_CELL + (r.width - GS_CELL - row.rect.width) / 2.0;
                    }
                    row
                })
                .collect();
            (r, Figure::Dfd(figure, notation, false), rows)
        }
        _ => {
            let r = Rect::new(bounds.x, bounds.y, ANCHOR_SIZE, ANCHOR_SIZE);
            (r, Figure::Dfd(DfdFigure::Anchor, notation, false), Vec::new())
        }
    }
}

/// Marks each external entity and data store shown a second time or more on the diagram as a
/// copy, as Astah does.
pub(crate) fn mark_copies(nodes: &mut [NodeShape]) {
    let mut seen = std::collections::HashSet::new();
    for node in nodes {
        if let (Figure::Dfd(figure, _, copy), Some(e)) = (&mut node.figure, node.element)
            && matches!(figure, DfdFigure::ExternalEntity | DfdFigure::DataStore)
        {
            *copy = !seen.insert(e);
        }
    }
}

/// A copy's mark in DeMarco's notation: an asterisk at the bottom right corner.
pub(crate) fn copy_mark(r: Rect, element: Option<Id>, measure: &dyn TextMeasure) -> Row {
    let mut mark = Row {
        text: "*".into(),
        rect: Rect::new(r.right(), r.bottom(), 0.0, line_height(FONT_SIZE)),
        size: FONT_SIZE,
        bold: true,
        italic: false,
        underline: false,
        align: LabelAlign::Left,
        role: RowRole::Stereotype,
        element,
        hinted: false,
        color: None,
    };
    mark.rect.width = measure.width("*", FONT_SIZE, true);
    mark.rect.x = r.right() - mark.rect.width - 2.0;
    mark.rect.y = r.bottom() - crate::draw::baseline(FONT_SIZE) + 4.0;
    mark
}

/// The outline of a node, in drawing order.
pub(crate) fn outline(
    figure: DfdFigure,
    notation: DfdNotation,
    copy: bool,
    r: Rect,
) -> Vec<Primitive> {
    use umlcraft_model::Point;
    let thick = |a: Point, b: Point| Primitive::Polyline {
        points: vec![a, b],
        width: 2.0,
        style: LineStyle::Solid,
    };
    let thin = |a: Point, b: Point| Primitive::Polyline {
        points: vec![a, b],
        width: 1.0,
        style: LineStyle::Solid,
    };
    let frame = |rect: Rect, radius: f32| Primitive::Frame {
        rect,
        width: 2.0,
        radius,
        fill: Paint::Fill,
        border: Paint::Line,
        style: LineStyle::Solid,
    };
    let fill_only = Primitive::Frame {
        rect: r,
        width: 0.0,
        radius: 0.0,
        fill: Paint::Fill,
        border: Paint::None,
        style: LineStyle::Solid,
    };
    let (tl, tr) = (Point::new(r.x, r.y), Point::new(r.right(), r.y));
    let (bl, br) = (Point::new(r.x, r.bottom()), Point::new(r.right(), r.bottom()));
    match (figure, notation) {
        (DfdFigure::Process, DfdNotation::DeMarco) => vec![Primitive::Ellipse {
            center: r.center(),
            rx: r.width / 2.0,
            ry: r.height / 2.0,
            fill: Paint::Fill,
            width: 2.0,
        }],
        (DfdFigure::Process, DfdNotation::GaneSarson) => {
            let (upper, lower) = (r.y + COMPARTMENT, r.bottom() - COMPARTMENT);
            vec![
                frame(r, r.width / 20.0),
                thin(Point::new(r.x, upper), Point::new(r.right(), upper)),
                thin(Point::new(r.x, lower), Point::new(r.right(), lower)),
            ]
        }
        (DfdFigure::ExternalEntity, DfdNotation::DeMarco) => vec![frame(r, 0.0)],
        (DfdFigure::ExternalEntity, DfdNotation::GaneSarson) => {
            let (w, h) = (r.width - GS_SHADOW, r.height - GS_SHADOW);
            vec![
                frame(Rect::new(r.x, r.y, w, h), 0.0),
                frame(Rect::new(r.x + GS_SHADOW, r.y + GS_SHADOW, w, h), 0.0),
            ]
        }
        (DfdFigure::DataStore, DfdNotation::DeMarco) => {
            vec![fill_only, thick(tl, tr), thick(bl, br)]
        }
        (DfdFigure::DataStore, DfdNotation::GaneSarson) => {
            let cell = r.x + GS_CELL;
            let mut result = vec![
                fill_only,
                thick(tl, tr),
                thick(bl, br),
                thick(tl, bl),
                thick(Point::new(cell, r.y), Point::new(cell, r.bottom())),
            ];
            if copy {
                let x = r.x + GS_COPY_LINE;
                result.push(thick(Point::new(x, r.y), Point::new(x, r.bottom())));
            }
            result
        }
        (DfdFigure::Anchor, _) => vec![Primitive::Frame {
            rect: r,
            width: 1.0,
            radius: 0.0,
            fill: Paint::Line,
            border: Paint::Line,
            style: LineStyle::Solid,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{EdgeTool, NodeTool, connect, create_node, show_element};
    use crate::scene::{ApproxMeasure, EndMarker};
    use umlcraft_model::{Document, ElementData, Point};

    #[test]
    fn processes_stores_and_flows() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let at = |x: f32, y: f32| Point::new(x, y);
        let (d, store, flow, copy) = doc
            .edit("dfd", |tx| {
                let d = tx.create(
                    root,
                    ElementData::new("Context", ElementKind::diagram(DiagramKind::DataFlow)),
                )?;
                let (_, process) = create_node(tx, d, NodeTool::DfdProcess, at(200.0, 100.0), "P")?;
                let (_, entity) =
                    create_node(tx, d, NodeTool::ExternalEntity, at(20.0, 20.0), "Customer")?;
                let (store, node) =
                    create_node(tx, d, NodeTool::DataStore, at(200.0, 300.0), "Account")?;
                let flow = connect(tx, d, EdgeTool::DataFlow, entity, process)?;
                connect(tx, d, EdgeTool::DataFlow, process, node)?;
                // Data reaches a store only through a process.
                assert!(connect(tx, d, EdgeTool::DataFlow, entity, node).is_err());
                let copy = show_element(tx, d, store, at(400.0, 300.0))?;
                Ok((d, store, flow, copy))
            })
            .unwrap();
        let model = doc.model();
        model.check().unwrap();
        assert!(matches!(model.get(store).unwrap().kind(), ElementKind::DataStore));
        let scene = crate::scene::build(model, d, &Default::default(), &ApproxMeasure);
        let copied = scene.nodes.iter().find(|n| n.id == copy).unwrap();
        assert!(matches!(
            copied.figure,
            Figure::Dfd(DfdFigure::DataStore, DfdNotation::DeMarco, true)
        ));
        assert!(copied.rows.iter().any(|r| r.text == "*"));
        let edge = scene.edges.iter().find(|e| e.id == flow).unwrap();
        assert_eq!(edge.target_marker, EndMarker::OpenArrow);
        assert_eq!(edge.source_marker, EndMarker::None);
        // The store is as wide as its name and 10 on each side.
        let node = scene.nodes.iter().find(|n| n.element == Some(store)).unwrap();
        let name = node.rows.iter().find(|r| r.role == RowRole::Name).unwrap();
        assert!((node.rect.width - name.rect.width - 2.0 * BOX_PAD).abs() < 0.5);
    }

    #[test]
    fn a_circle_grows_to_hold_its_name() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let (d, node) = doc
            .edit("dfd", |tx| {
                let d = tx.create(
                    root,
                    ElementData::new("D", ElementKind::diagram(DiagramKind::DataFlow)),
                )?;
                let (_, node) =
                    create_node(tx, d, NodeTool::DfdProcess, Point::new(0.0, 0.0), "P")?;
                let process = tx.model().view(d).unwrap().get(node).unwrap().element.unwrap();
                tx.rename(process, "Withdrawal service of a saving account at the bank counter")?;
                Ok((d, node))
            })
            .unwrap();
        let scene = crate::scene::build(doc.model(), d, &Default::default(), &ApproxMeasure);
        let n = scene.nodes.iter().find(|n| n.id == node).unwrap();
        assert_eq!(n.rect.width, n.rect.height);
        let names: Vec<&Row> = n.rows.iter().filter(|r| r.role == RowRole::Name).collect();
        let block = names.len() as f32 * line_height(FONT_SIZE);
        assert!(n.rect.height >= block + CIRCLE_MARGIN - 0.01, "{} < {block}", n.rect.height);
        assert!(names.iter().all(|r| r.rect.width <= n.rect.width / SQRT_2 + 0.5));
    }

    #[test]
    fn long_words_break_inside() {
        let lines = wrap("Withdrawal", 40.0, &ApproxMeasure);
        assert!(lines.len() > 1, "{lines:?}");
        assert_eq!(lines.concat(), "Withdrawal");
        assert_eq!(wrap("Accept Withdrawal", 500.0, &ApproxMeasure), ["Accept Withdrawal"]);
        assert_eq!(wrap("", 50.0, &ApproxMeasure), [""]);
    }
}
