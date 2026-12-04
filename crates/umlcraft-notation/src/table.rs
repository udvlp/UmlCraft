//! Requirement tables: the requirements of a package in rows of identifier, name and text.
//!
//! A table keeps no presentations. Its rows are computed from the model each time the scene is
//! built, so a new requirement shows up and a deleted one goes away by itself. Each row is a
//! node whose id and element are the requirement's: selecting a row selects the requirement.
//! Sizes follow Astah's table: columns 150, 200 and 350 wide, a 20 px header on grey, rows 16 px
//! a line plus 4.

use std::cmp::Ordering;

use umlcraft_model::{
    Color, DiagramKind, ElementKind, Id, Model, Rect, RequirementTableProps, TableOrder,
};

use crate::scene::{Figure, LabelAlign, NodeShape, Row, RowRole, Scene, TextMeasure};

/// Where the table's top left corner is.
pub const ORIGIN: f32 = 20.0;
pub const ID_WIDTH: f32 = 150.0;
pub const NAME_WIDTH: f32 = 200.0;
pub const TEXT_WIDTH: f32 = 350.0;
pub const HEADER_HEIGHT: f32 = 20.0;
/// Height of a line of text in a row; a row is this per line plus [`ROW_PAD`].
pub const LINE: f32 = 16.0;
pub const ROW_PAD: f32 = 4.0;
/// Space between a cell's border and its text.
pub const CELL_PAD: f32 = 3.0;
/// How far a requirement nested in another is indented in the name column, per level, when the
/// table follows the model's structure.
pub const INDENT: f32 = 12.0;
pub const FONT_SIZE: f32 = 12.0;
/// Astah's header fill.
pub const HEADER_FILL: Color = Color::rgb(0xC0, 0xC0, 0xC0);

/// A column of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Id,
    Name,
    Text,
}

impl Column {
    pub fn width(self) -> f32 {
        match self {
            Self::Id => ID_WIDTH,
            Self::Name => NAME_WIDTH,
            Self::Text => TEXT_WIDTH,
        }
    }

    /// The header's text, in English as Astah writes it.
    pub fn title(self) -> &'static str {
        match self {
            Self::Id => "ID",
            Self::Name => "Name",
            Self::Text => "Text",
        }
    }

    fn role(self) -> RowRole {
        match self {
            Self::Id => RowRole::RequirementId,
            Self::Name => RowRole::Name,
            Self::Text => RowRole::RequirementText,
        }
    }
}

/// The settings of `diagram` if it is a requirement table.
pub fn props(model: &Model, diagram: Id) -> Option<RequirementTableProps> {
    match model.get(diagram)?.kind() {
        ElementKind::Diagram(p) if p.diagram == DiagramKind::RequirementTable => {
            Some(p.requirement_table)
        }
        _ => None,
    }
}

/// Changes the settings of the requirement table `diagram`.
pub fn set_props(
    tx: &mut umlcraft_model::Tx<'_>,
    diagram: Id,
    f: impl FnOnce(&mut RequirementTableProps),
) -> umlcraft_model::Result<()> {
    tx.update(diagram, |data| {
        if let ElementKind::Diagram(p) = &mut data.kind {
            f(&mut p.requirement_table);
        }
    })
}

/// The columns shown, left to right.
pub fn columns(props: &RequirementTableProps) -> Vec<Column> {
    [(props.show_id, Column::Id), (props.show_name, Column::Name), (props.show_text, Column::Text)]
        .into_iter()
        .filter_map(|(shown, c)| shown.then_some(c))
        .collect()
}

/// The requirements `diagram` lists, in its order, each with how deep it is nested in other
/// requirements.
pub fn requirements(model: &Model, diagram: Id) -> Vec<(Id, usize)> {
    let Some(props) = props(model, diagram) else { return Vec::new() };
    let Some(owner) = model.get(diagram).and_then(|d| d.owner()) else { return Vec::new() };
    let mut rows = Vec::new();
    collect(model, owner, 0, &props, &mut rows);
    let key = |id: Id| -> (String, String) {
        let e = model.get(id);
        let name = e.map(|e| e.name().to_owned()).unwrap_or_default();
        let (identifier, text) = match e.map(|e| e.kind()) {
            Some(ElementKind::Requirement(p)) => (p.identifier.clone(), p.text.clone()),
            _ => Default::default(),
        };
        match props.order {
            TableOrder::IdAscending | TableOrder::IdDescending => (identifier, name),
            TableOrder::TextAscending | TableOrder::TextDescending => (text, name),
            _ => (name, identifier),
        }
    };
    let compare = |a: &(Id, usize), b: &(Id, usize)| -> Ordering { key(a.0).cmp(&key(b.0)) };
    match props.order {
        TableOrder::Structure => {}
        TableOrder::IdAscending | TableOrder::NameAscending | TableOrder::TextAscending => {
            rows.sort_by(compare)
        }
        TableOrder::IdDescending | TableOrder::NameDescending | TableOrder::TextDescending => {
            rows.sort_by(|a, b| compare(b, a))
        }
    }
    rows
}

fn collect(
    model: &Model,
    owner: Id,
    depth: usize,
    props: &RequirementTableProps,
    rows: &mut Vec<(Id, usize)>,
) {
    for &child in model.children(owner) {
        let Some(e) = model.get(child) else { continue };
        match e.kind() {
            ElementKind::Requirement(_) => {
                rows.push((child, depth));
                if props.levels.is_none_or(|n| depth + 1 < usize::from(n)) {
                    collect(model, child, depth + 1, props, rows);
                }
            }
            ElementKind::Package if props.subpackages && depth == 0 => {
                collect(model, child, 0, props, rows);
            }
            _ => {}
        }
    }
}

/// The table of `diagram` as nodes: the header, then a row per requirement.
pub fn scene(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Scene {
    let Some(props) = props(model, diagram) else { return Scene::empty() };
    let columns = columns(&props);
    let width: f32 = columns.iter().map(|c| c.width()).sum();
    let separators = |x0: f32| -> Vec<f32> {
        let mut x = x0;
        columns
            .iter()
            .take(columns.len().saturating_sub(1))
            .map(|c| {
                x += c.width();
                x
            })
            .collect()
    };
    let mut nodes = Vec::new();
    // The header: the diagram's own node, so a click on it shows the table's settings.
    let header = Rect::new(ORIGIN, ORIGIN, width, HEADER_HEIGHT);
    let mut x = ORIGIN;
    let header_rows = columns
        .iter()
        .map(|c| {
            let cell = Rect::new(x, ORIGIN, c.width(), HEADER_HEIGHT);
            x += c.width();
            text_row(c.title().into(), cell, LabelAlign::Center, RowRole::Stereotype, None, measure)
        })
        .collect();
    nodes.push(NodeShape {
        id: diagram,
        element: None,
        rect: header,
        figure: Figure::TableRow { separators: Vec::new(), see_through: false },
        rows: header_rows,
        fill: Some(HEADER_FILL),
        stroke: None,
    });
    let structure = props.order == TableOrder::Structure;
    let mut y = header.bottom();
    for (id, depth) in requirements(model, diagram) {
        let Some(e) = model.get(id) else { continue };
        let ElementKind::Requirement(p) = e.kind() else { continue };
        let indent = if structure { INDENT * depth as f32 } else { 0.0 };
        let cells: Vec<(Column, Vec<String>, f32)> = columns
            .iter()
            .map(|&c| {
                let (text, indent) = match c {
                    Column::Id => (p.identifier.as_str(), 0.0),
                    Column::Name => (e.name(), indent),
                    Column::Text => (p.text.as_str(), 0.0),
                };
                let room = c.width() - 2.0 * CELL_PAD - indent;
                let lines = match c {
                    Column::Text => crate::dfd::wrap(text, room, measure),
                    _ => vec![text.to_owned()],
                };
                (c, lines, indent)
            })
            .collect();
        let lines = cells.iter().map(|(_, l, _)| l.len()).max().unwrap_or(1).max(1);
        let height = LINE * lines as f32 + ROW_PAD;
        let rect = Rect::new(ORIGIN, y, width, height);
        let mut rows = Vec::new();
        let mut x = ORIGIN;
        for (column, texts, indent) in cells {
            let cell = Rect::new(x + indent, y, column.width() - indent, height);
            x += column.width();
            if column == Column::Text {
                // The text starts at the top, a line under the next.
                for (i, line) in texts.into_iter().enumerate() {
                    let top = y + ROW_PAD / 2.0 + LINE * i as f32;
                    let line_rect = Rect::new(cell.x, top, cell.width, LINE);
                    rows.push(text_row(
                        line,
                        line_rect,
                        LabelAlign::Left,
                        column.role(),
                        Some(id),
                        measure,
                    ));
                }
            } else {
                let text = texts.into_iter().next().unwrap_or_default();
                rows.push(text_row(text, cell, LabelAlign::Left, column.role(), Some(id), measure));
            }
        }
        nodes.push(NodeShape {
            id,
            element: Some(id),
            rect,
            figure: Figure::TableRow { separators: separators(ORIGIN), see_through: false },
            rows,
            fill: None,
            stroke: None,
        });
        y += height;
    }
    // The header's column lines run through the rows below too; the header draws its own.
    if let Some(first) = nodes.first_mut() {
        first.figure = Figure::TableRow { separators: separators(ORIGIN), see_through: false };
    }
    Scene { nodes, edges: Vec::new(), sequence: None }
}

/// A line of text in `cell`, vertically centered, kept [`CELL_PAD`] off its sides.
fn text_row(
    text: String,
    cell: Rect,
    align: LabelAlign,
    role: RowRole,
    element: Option<Id>,
    measure: &dyn TextMeasure,
) -> Row {
    let height = crate::scene::line_height(FONT_SIZE);
    let width = measure.width(&text, FONT_SIZE, false);
    let top = cell.y + (cell.height - height) / 2.0;
    let x = match align {
        LabelAlign::Left => cell.x + CELL_PAD,
        LabelAlign::Center => cell.x + (cell.width - width) / 2.0,
        LabelAlign::Right => cell.right() - CELL_PAD - width,
    };
    Row {
        text,
        rect: Rect::new(x, top, width, height),
        size: FONT_SIZE,
        bold: false,
        italic: false,
        underline: false,
        align: LabelAlign::Left,
        role,
        element,
        hinted: false,
        color: None,
    }
}

#[cfg(test)]
mod tests {
    use umlcraft_model::{Document, ElementData, RequirementProps, TableOrder};

    use super::*;
    use crate::scene::ApproxMeasure;

    fn requirement(identifier: &str, text: &str) -> ElementKind {
        ElementKind::Requirement(RequirementProps {
            identifier: identifier.into(),
            text: text.into(),
        })
    }

    #[test]
    fn rows_follow_the_package_and_order() {
        let mut doc = Document::new(Model::new("p"));
        let root = doc.model().root();
        let mut table = None;
        let mut nested = None;
        doc.edit("t", |tx| {
            let pkg = tx.create(root, ElementData::new("Reqs", ElementKind::Package))?;
            let b = tx.create(pkg, ElementData::new("Brakes", requirement("S2", "Stop.")))?;
            nested = Some(tx.create(b, ElementData::new("ABS", requirement("S2.1", "")))?);
            tx.create(pkg, ElementData::new("Adhesion", requirement("S1", "Grip")))?;
            let sub = tx.create(pkg, ElementData::new("More", ElementKind::Package))?;
            tx.create(sub, ElementData::new("Lights", requirement("L1", "")))?;
            table = Some(tx.create(
                pkg,
                ElementData::new("T", ElementKind::diagram(DiagramKind::RequirementTable)),
            )?);
            Ok(())
        })
        .unwrap();
        let (table, nested) = (table.unwrap(), nested.unwrap());
        let model = doc.model();
        let names = |model: &Model| -> Vec<String> {
            requirements(model, table)
                .into_iter()
                .map(|(id, _)| model.get(id).unwrap().name().to_owned())
                .collect()
        };
        assert_eq!(names(model), ["Brakes", "ABS", "Adhesion", "Lights"]);
        assert!(requirements(model, table).contains(&(nested, 1)));

        let set = |doc: &mut Document, f: &dyn Fn(&mut RequirementTableProps)| {
            doc.edit("t", |tx| set_props(tx, table, f)).unwrap();
        };
        set(&mut doc, &|p| p.order = TableOrder::IdAscending);
        assert_eq!(names(doc.model()), ["Lights", "Adhesion", "Brakes", "ABS"]);
        set(&mut doc, &|p| {
            p.subpackages = false;
            p.levels = Some(1);
        });
        assert_eq!(names(doc.model()), ["Adhesion", "Brakes"]);

        let scene = scene(doc.model(), table, &ApproxMeasure);
        // The header and two rows, each row a node of its requirement.
        assert_eq!(scene.nodes.len(), 3);
        assert_eq!(scene.nodes[1].element, scene.nodes[1].id.into());
        assert_eq!(scene.nodes[0].rect.width, ID_WIDTH + NAME_WIDTH + TEXT_WIDTH);
    }

    #[test]
    fn long_texts_make_rows_taller() {
        let mut doc = Document::new(Model::new("p"));
        let root = doc.model().root();
        let mut table = None;
        doc.edit("t", |tx| {
            let long = "The vehicle shall stop within forty meters from a speed of one hundred \
                        kilometers an hour on a dry road, and within sixty on a wet one.";
            tx.create(root, ElementData::new("Stop", requirement("S1", long)))?;
            table = Some(tx.create(
                root,
                ElementData::new("T", ElementKind::diagram(DiagramKind::RequirementTable)),
            )?);
            Ok(())
        })
        .unwrap();
        let scene = scene(doc.model(), table.unwrap(), &ApproxMeasure);
        let row = &scene.nodes[1];
        let lines = row.rows.iter().filter(|r| r.role == RowRole::RequirementText).count();
        assert!(lines > 1);
        assert_eq!(row.rect.height, LINE * lines as f32 + ROW_PAD);
    }
}
