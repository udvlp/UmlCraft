//! CRUD matrices: functions in rows against data in columns, with what each function creates,
//! reads, updates or deletes.
//!
//! A matrix keeps no presentations. Its axes are in [`CrudMatrixProps`]; the letters are the
//! model's ([`ElementKind::CrudAccess`]). Each row is a node whose id and element are its
//! function's (or the group's diagram), so a click selects the function; each cell of a row is
//! one of its texts, of role [`RowRole::Crud`] and element the column's data, edited in place.
//! Group and total cells sum up the cells they stand for and are drawn grey, as in Astah.
//! Unlike Astah, column headers are written across, and each column is as wide as its header.

use std::collections::HashMap;

use umlcraft_model::{
    Color, Crud, CrudAccessProps, CrudGroup, CrudMatrixProps, DiagramKind, ElementKind, Id, Model,
    Rect, Tx,
};

use crate::scene::{Figure, LabelAlign, NodeShape, Row, RowRole, Scene, TextMeasure};

pub const ORIGIN: f32 = 20.0;
pub const ROW_HEIGHT: f32 = 20.0;
pub const FONT_SIZE: f32 = 12.0;
/// Space between a cell's border and its text.
pub const PAD: f32 = 5.0;
/// How far the rows and columns of a group are indented below its header.
pub const INDENT: f32 = 12.0;
/// The narrowest column, wide enough for `CRUD`.
pub const MIN_COLUMN: f32 = 44.0;
pub const FUNCTION_HEADER: Color = Color::rgb(0xFA, 0xFA, 0xD2);
pub const FUNCTION_TOTAL: Color = Color::rgb(0xEE, 0xE6, 0xAA);
pub const DATA_HEADER: Color = Color::rgb(0xE0, 0xFF, 0xFF);
pub const DATA_TOTAL: Color = Color::rgb(0xAD, 0xD8, 0xE6);
pub const COMPUTED: Color = Color::rgb(0xDC, 0xDC, 0xDC);

/// The settings of `diagram` if it is a CRUD matrix.
pub fn props(model: &Model, diagram: Id) -> Option<&CrudMatrixProps> {
    match model.get(diagram)?.kind() {
        ElementKind::Diagram(p) if p.diagram == DiagramKind::CrudMatrix => Some(&p.crud),
        _ => None,
    }
}

/// Changes the axes and settings of the CRUD matrix `diagram`.
pub fn set_props(
    tx: &mut Tx<'_>,
    diagram: Id,
    f: impl FnOnce(&mut CrudMatrixProps),
) -> umlcraft_model::Result<()> {
    tx.update(diagram, |data| {
        if let ElementKind::Diagram(p) = &mut data.kind {
            f(&mut p.crud);
        }
    })
}

/// What a line of the matrix stands for, a row or a column alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// The header of a group, its diagram, summing up the members.
    Group { diagram: Id, members: Vec<Id> },
    /// One function or one piece of data.
    Member { id: Id, grouped: bool },
    /// The sum of all members.
    Total,
}

impl Line {
    /// The functions or data the line sums up.
    pub fn covers<'a>(&'a self, all: &'a [Id]) -> &'a [Id] {
        match self {
            Self::Group { members, .. } => members,
            Self::Member { id, .. } => std::slice::from_ref(id),
            Self::Total => all,
        }
    }

    pub fn is_member(&self) -> bool {
        matches!(self, Self::Member { .. })
    }

    /// The element the line stands for: the group's diagram or the member; none for the total.
    pub fn element(&self) -> Option<Id> {
        match self {
            Self::Group { diagram, .. } => Some(*diagram),
            Self::Member { id, .. } => Some(*id),
            Self::Total => None,
        }
    }
}

/// The lines of one axis, in order, and all members on it.
pub fn lines(
    model: &Model,
    groups: &[CrudGroup],
    show_groups: bool,
    show_total: bool,
    fits: fn(&ElementKind) -> bool,
) -> (Vec<Line>, Vec<Id>) {
    let mut lines = Vec::new();
    let mut all = Vec::new();
    for group in groups {
        let members: Vec<Id> = group
            .members
            .iter()
            .copied()
            .filter(|&m| model.get(m).is_some_and(|e| fits(e.kind())))
            .collect();
        let header = group.diagram.filter(|&d| show_groups && model.contains(d));
        if let Some(diagram) = header {
            lines.push(Line::Group { diagram, members: members.clone() });
        }
        for &id in &members {
            lines.push(Line::Member { id, grouped: header.is_some() });
            if !all.contains(&id) {
                all.push(id);
            }
        }
    }
    if show_total {
        lines.push(Line::Total);
    }
    (lines, all)
}

/// What every function does with every piece of data, as the model says.
pub fn accesses(model: &Model) -> HashMap<(Id, Id), Crud> {
    let mut map = HashMap::new();
    for e in model.elements() {
        if let ElementKind::CrudAccess(p) = e.kind() {
            let entry: &mut Crud = map.entry((p.function, p.data)).or_default();
            *entry = entry.union(p.access);
        }
    }
    map
}

/// The CRUD access elements of `function` on `data`: usually one or none, but an import may
/// bring several, which the matrix shows together.
fn accesses_of(model: &Model, function: Id, data: Id) -> impl Iterator<Item = Id> + '_ {
    model.elements().filter_map(move |e| match e.kind() {
        ElementKind::CrudAccess(p) if p.function == function && p.data == data => Some(e.id()),
        _ => None,
    })
}

/// The CRUD access element of `function` on `data`, if there is one.
pub fn access_of(model: &Model, function: Id, data: Id) -> Option<Id> {
    accesses_of(model, function, data).next()
}

/// Sets what `function` does with `data`: makes, changes or (for nothing) deletes its access.
/// Further accesses of the same pair go, so the cell shows `access` alone.
pub fn set_access(
    tx: &mut Tx<'_>,
    function: Id,
    data: Id,
    access: Crud,
) -> umlcraft_model::Result<()> {
    let found: Vec<Id> = accesses_of(tx.model(), function, data).collect();
    for &extra in found.iter().skip(1) {
        tx.delete(extra)?;
    }
    match found.first().copied() {
        Some(id) if access.is_empty() => tx.delete(id),
        Some(id) => tx.update(id, |d| {
            if let ElementKind::CrudAccess(p) = &mut d.kind {
                p.access = access;
            }
        }),
        None if access.is_empty() => Ok(()),
        None => {
            // In the function's package, as Astah keeps it.
            let model = tx.model();
            let owner = model
                .ancestors(function)
                .into_iter()
                .find(|&a| {
                    model.get(a).is_some_and(|e| {
                        matches!(e.kind(), ElementKind::Package | ElementKind::Model)
                    })
                })
                .unwrap_or(model.root());
            let kind = ElementKind::CrudAccess(CrudAccessProps { function, data, access });
            tx.create(owner, umlcraft_model::ElementData::new("", kind)).map(|_| ())
        }
    }
}

/// Puts `id` on the axes of `props`: a use case, activity, flowchart or data flow diagram as a
/// group of rows with the functions it shows, an ER or class diagram as a group of columns
/// with its data, a function or piece of data on its own at the end of its axis. Returns
/// whether it went on; what is there already or fits neither axis does not.
pub fn add_to_axes(model: &Model, props: &mut CrudMatrixProps, id: Id) -> bool {
    let Some(e) = model.get(id) else { return false };
    let on_axes = props.references().any(|r| r == id);
    if on_axes {
        return false;
    }
    let shown = |fits: fn(&ElementKind) -> bool| -> Vec<Id> {
        let mut members = Vec::new();
        for p in model.view(id).map(|v| v.presentations()).unwrap_or_default() {
            if let Some(m) = p.element
                && model.get(m).is_some_and(|m| fits(m.kind()))
                && !members.contains(&m)
            {
                members.push(m);
            }
        }
        members
    };
    let (axis, group) = match e.kind() {
        ElementKind::Diagram(d) => match d.diagram {
            DiagramKind::EntityRelationship | DiagramKind::Class => (
                &mut props.columns,
                CrudGroup { diagram: Some(id), members: shown(ElementKind::is_crud_data) },
            ),
            DiagramKind::UseCase
            | DiagramKind::Activity
            | DiagramKind::Flowchart
            | DiagramKind::DataFlow => (
                &mut props.rows,
                CrudGroup { diagram: Some(id), members: shown(ElementKind::is_crud_function) },
            ),
            _ => return false,
        },
        k if k.is_crud_function() => (&mut props.rows, CrudGroup::default()),
        k if k.is_crud_data() => (&mut props.columns, CrudGroup::default()),
        _ => return false,
    };
    if group.diagram.is_some() {
        axis.push(group);
        return true;
    }
    match axis.last_mut() {
        Some(last) if last.diagram.is_none() => last.members.push(id),
        _ => axis.push(CrudGroup { diagram: None, members: vec![id] }),
    }
    true
}

/// Takes `id` off the axes of `props`: a group's diagram with its whole group, a member alone.
/// Returns whether anything changed.
pub fn remove_from_axes(props: &mut CrudMatrixProps, id: Id) -> bool {
    let groups = props.rows.len() + props.columns.len();
    props.rows.retain(|g| g.diagram != Some(id));
    props.columns.retain(|g| g.diagram != Some(id));
    let dropped = props.rows.len() + props.columns.len() != groups;
    let unlinked = props.unlink(id);
    props.rows.retain(|g| g.diagram.is_some() || !g.members.is_empty());
    props.columns.retain(|g| g.diagram.is_some() || !g.members.is_empty());
    dropped || unlinked
}

/// How a function is named in its row: a data flow process with its number before it.
fn function_label(model: &Model, id: Id, process_ids: bool) -> String {
    let Some(e) = model.get(id) else { return String::new() };
    match e.kind() {
        ElementKind::DfdProcess(p) if process_ids && !p.identifier.is_empty() => {
            format!("{} {}", p.identifier, e.name())
        }
        _ => e.name().to_owned(),
    }
}

/// How data is named in its column: an ER entity by its physical name if asked.
fn data_label(model: &Model, id: Id, physical: bool) -> String {
    let Some(e) = model.get(id) else { return String::new() };
    match e.kind() {
        ElementKind::ErEntity(p) if physical && !p.physical_name.is_empty() => {
            p.physical_name.clone()
        }
        _ => e.name().to_owned(),
    }
}

/// The label of a line on either axis.
fn label(model: &Model, line: &Line, member: &dyn Fn(Id) -> String) -> String {
    match line {
        Line::Group { diagram, .. } => model.get(*diagram).map(|d| d.name().to_owned()),
        Line::Member { id, .. } => Some(member(*id)),
        Line::Total => Some("Total".to_owned()),
    }
    .unwrap_or_default()
}

fn line_id(diagram: Id, line: &Line, salt: u128) -> Id {
    line.element().unwrap_or_else(|| synthetic(diagram, salt))
}

/// An id of the matrix's own for a node no element stands behind (totals, colored cells),
/// the same each time the scene is built.
fn synthetic(diagram: Id, salt: u128) -> Id {
    Id::from_u128(diagram.as_uuid().as_u128() ^ (salt.wrapping_add(1) << 64))
}

/// The matrix of `diagram` as nodes: colored cells first, then the header row with a node per
/// column, then a node per row lying over the cells.
pub fn scene(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Scene {
    let Some(props) = props(model, diagram) else { return Scene::empty() };
    let (rows, functions) = lines(
        model,
        &props.rows,
        props.row_groups,
        props.row_totals,
        ElementKind::is_crud_function,
    );
    let (columns, data) = lines(
        model,
        &props.columns,
        props.column_groups,
        props.column_totals,
        ElementKind::is_crud_data,
    );
    let accesses = accesses(model);
    let width = |text: &str| measure.width(text, FONT_SIZE, false);
    let function = |id| function_label(model, id, props.process_ids);
    let datum = |id| data_label(model, id, props.physical_names);
    let row_labels: Vec<String> = rows.iter().map(|l| label(model, l, &function)).collect();
    let column_labels: Vec<String> = columns.iter().map(|l| label(model, l, &datum)).collect();
    let indent = |line: &Line| match line {
        Line::Member { grouped: true, .. } => INDENT,
        _ => 0.0,
    };
    let first = rows
        .iter()
        .zip(&row_labels)
        .map(|(l, t)| width(t) + indent(l) + 2.0 * PAD)
        .fold(120.0_f32, f32::max);
    let widths: Vec<f32> =
        column_labels.iter().map(|t| (width(t) + 2.0 * PAD).max(MIN_COLUMN)).collect();
    let total_width = first + widths.iter().sum::<f32>();
    let lefts: Vec<f32> = widths
        .iter()
        .scan(ORIGIN + first, |x, w| {
            let left = *x;
            *x += w;
            Some(left)
        })
        .collect();
    let mut salt = 0u128;
    let mut next_id = || {
        salt += 1;
        synthetic(diagram, 1000 + salt)
    };
    let mut cells = Vec::new();
    let mut nodes = Vec::new();
    // The corner: the matrix itself.
    nodes.push(NodeShape {
        id: diagram,
        element: None,
        rect: Rect::new(ORIGIN, ORIGIN, first, ROW_HEIGHT),
        figure: Figure::TableRow { separators: Vec::new(), see_through: false },
        rows: Vec::new(),
        fill: None,
        stroke: None,
    });
    for (i, (line, text)) in columns.iter().zip(&column_labels).enumerate() {
        let rect = Rect::new(lefts[i], ORIGIN, widths[i], ROW_HEIGHT);
        let element = line.element();
        let role = if line.is_member() { RowRole::Name } else { RowRole::Stereotype };
        let text = cell_text(text.clone(), rect, LabelAlign::Center, role, element, measure);
        nodes.push(NodeShape {
            id: line_id(diagram, line, 1),
            element,
            rect,
            figure: Figure::TableRow { separators: Vec::new(), see_through: false },
            rows: vec![text],
            fill: Some(if matches!(line, Line::Total) { DATA_TOTAL } else { DATA_HEADER }),
            stroke: None,
        });
    }
    let separators: Vec<f32> = lefts.clone();
    let mut y = ORIGIN + ROW_HEIGHT;
    for (r, (line, text)) in rows.iter().zip(&row_labels).enumerate() {
        let rect = Rect::new(ORIGIN, y, total_width, ROW_HEIGHT);
        let header = Rect::new(ORIGIN, y, first, ROW_HEIGHT);
        let header_fill =
            if matches!(line, Line::Total) { FUNCTION_TOTAL } else { FUNCTION_HEADER };
        cells.push(colored(next_id(), header, header_fill));
        let element = line.element();
        let role = if line.is_member() { RowRole::Name } else { RowRole::Stereotype };
        let indented = Rect::new(header.x + indent(line), y, first - indent(line), ROW_HEIGHT);
        let mut texts =
            vec![cell_text(text.clone(), indented, LabelAlign::Left, role, element, measure)];
        for (c, column) in columns.iter().enumerate() {
            let cell = Rect::new(lefts[c], y, widths[c], ROW_HEIGHT);
            let value = line
                .covers(&functions)
                .iter()
                .flat_map(|&f| column.covers(&data).iter().map(move |&d| (f, d)))
                .filter_map(|pair| accesses.get(&pair).copied())
                .fold(Crud::default(), Crud::union);
            let leaf = line.is_member() && column.is_member();
            if !leaf {
                cells.push(colored(next_id(), cell, COMPUTED));
            }
            let (role, element) = match column {
                Line::Member { id, .. } if leaf => (RowRole::Crud, Some(*id)),
                _ => (RowRole::Stereotype, None),
            };
            texts.push(cell_text(
                value.to_string(),
                cell,
                LabelAlign::Center,
                role,
                element,
                measure,
            ));
        }
        nodes.push(NodeShape {
            id: line_id(diagram, line, 2 + r as u128),
            element,
            rect,
            figure: Figure::TableRow { separators: separators.clone(), see_through: true },
            rows: texts,
            fill: None,
            stroke: None,
        });
        y += ROW_HEIGHT;
    }
    cells.extend(nodes);
    Scene { nodes: cells, edges: Vec::new(), sequence: None }
}

fn colored(id: Id, rect: Rect, fill: Color) -> NodeShape {
    NodeShape {
        id,
        element: None,
        rect,
        figure: Figure::TableRow { separators: Vec::new(), see_through: false },
        rows: Vec::new(),
        fill: Some(fill),
        stroke: None,
    }
}

/// A line of text in `cell`, vertically centered, kept [`PAD`] off its sides. A cell's text
/// spans the whole cell, so that a click anywhere in it edits it.
fn cell_text(
    text: String,
    cell: Rect,
    align: LabelAlign,
    role: RowRole,
    element: Option<Id>,
    measure: &dyn TextMeasure,
) -> Row {
    let height = crate::scene::line_height(FONT_SIZE);
    let top = cell.y + (cell.height - height) / 2.0;
    let rect = match align {
        LabelAlign::Center => Rect::new(cell.x, top, cell.width, height),
        _ => {
            let width = measure.width(&text, FONT_SIZE, false);
            Rect::new(cell.x + PAD, top, width.min(cell.width - PAD), height)
        }
    };
    Row {
        text,
        rect,
        size: FONT_SIZE,
        bold: false,
        italic: false,
        underline: false,
        align,
        role,
        element,
        hinted: false,
        color: None,
    }
}

/// The scene's leaf cells and their letters, for clients that read the matrix.
pub fn cells(model: &Model, diagram: Id) -> Vec<(Id, Id, Crud)> {
    let Some(props) = props(model, diagram) else { return Vec::new() };
    let (_, functions) = lines(model, &props.rows, false, false, ElementKind::is_crud_function);
    let (_, data) = lines(model, &props.columns, false, false, ElementKind::is_crud_data);
    let accesses = accesses(model);
    functions
        .iter()
        .flat_map(|&f| data.iter().map(move |&d| (f, d)))
        .filter_map(|(f, d)| accesses.get(&(f, d)).map(|&c| (f, d, c)))
        .filter(|(_, _, c)| !c.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use umlcraft_model::{Document, ElementData, ErEntityProps};

    use super::*;
    use crate::scene::ApproxMeasure;

    #[test]
    fn cells_sum_up_into_groups_and_totals() {
        let mut doc = Document::new(Model::new("p"));
        let root = doc.model().root();
        let mut ids = Vec::new();
        doc.edit("crud", |tx| {
            let cases = tx.create(
                root,
                ElementData::new("Cases", ElementKind::diagram(DiagramKind::UseCase)),
            )?;
            let order =
                tx.create(root, ElementData::new("Place order", ElementKind::use_case()))?;
            let pay = tx.create(root, ElementData::new("Pay", ElementKind::use_case()))?;
            tx.add_node(cases, Some(order), Rect::new(0.0, 0.0, 100.0, 50.0))?;
            tx.add_node(cases, Some(pay), Rect::new(0.0, 100.0, 100.0, 50.0))?;
            let customer = tx.create(
                root,
                ElementData::new("Customer", ElementKind::ErEntity(ErEntityProps::default())),
            )?;
            let matrix = tx.create(
                root,
                ElementData::new("CRUD", ElementKind::diagram(DiagramKind::CrudMatrix)),
            )?;
            set_access(tx, order, customer, Crud::parse("R"))?;
            set_access(tx, pay, customer, Crud::parse("U"))?;
            let model = tx.model().clone();
            set_props(tx, matrix, |p| {
                assert!(add_to_axes(&model, p, cases));
                assert!(add_to_axes(&model, p, customer));
                assert!(!add_to_axes(&model, p, customer));
            })?;
            ids = vec![matrix, order, pay, customer];
            Ok(())
        })
        .unwrap();
        let [matrix, order, pay, customer] = ids[..] else { unreachable!() };
        let model = doc.model();
        let props = props(model, matrix).unwrap();
        assert_eq!(props.rows[0].members, [order, pay]);
        assert_eq!(props.columns[0].members, [customer]);
        let scene = scene(model, matrix, &ApproxMeasure);
        let row = |id: Id| scene.nodes.iter().rev().find(|n| n.id == id).unwrap();
        let texts = |n: &NodeShape| n.rows.iter().map(|r| r.text.clone()).collect::<Vec<_>>();
        // Columns: Customer, Total. The group row sums up its members, the total all.
        assert_eq!(texts(row(order)), ["Place order", "R", "R"]);
        assert_eq!(texts(row(pay)), ["Pay", "U", "U"]);
        let total = scene.nodes.last().unwrap();
        assert_eq!(texts(total), ["Total", "RU", "RU"]);
        assert_eq!(cells(model, matrix).len(), 2);
        let cases = props.rows[0].diagram.unwrap();

        // Clearing a cell deletes the access.
        doc.edit("clear", |tx| set_access(tx, order, customer, Crud::default())).unwrap();
        assert_eq!(access_of(doc.model(), order, customer), None);
        assert_eq!(cells(doc.model(), matrix).len(), 1);
        // Taking a group's diagram off takes its rows along.
        doc.edit("remove", |tx| set_props(tx, matrix, |p| assert!(remove_from_axes(p, cases))))
            .unwrap();
        assert!(super::props(doc.model(), matrix).unwrap().rows.is_empty());
    }

    #[test]
    fn setting_a_cell_replaces_every_access_of_its_pair() {
        // An import may bring two accesses for one function and data, `C` and `R`.
        let mut doc = Document::new(Model::new("p"));
        let root = doc.model().root();
        let mut ids = Vec::new();
        doc.edit("crud", |tx| {
            let order = tx.create(root, ElementData::new("Order", ElementKind::use_case()))?;
            let customer = tx.create(
                root,
                ElementData::new("Customer", ElementKind::ErEntity(ErEntityProps::default())),
            )?;
            for letters in ["C", "R"] {
                let kind = ElementKind::CrudAccess(CrudAccessProps {
                    function: order,
                    data: customer,
                    access: Crud::parse(letters),
                });
                tx.create(root, umlcraft_model::ElementData::new("", kind))?;
            }
            ids = vec![order, customer];
            Ok(())
        })
        .unwrap();
        let [order, customer] = ids[..] else { unreachable!() };
        let shown = |doc: &Document| accesses(doc.model()).get(&(order, customer)).copied();
        assert_eq!(shown(&doc), Some(Crud::parse("CR")));
        doc.edit("set", |tx| set_access(tx, order, customer, Crud::parse("C"))).unwrap();
        assert_eq!(shown(&doc), Some(Crud::parse("C")));
        doc.edit("clear", |tx| set_access(tx, order, customer, Crud::default())).unwrap();
        assert_eq!(shown(&doc), None);
    }
}
