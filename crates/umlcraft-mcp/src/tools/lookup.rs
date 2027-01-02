//! Finding diagrams, elements and palette tools, and making changes as the app makes them.

use super::*;

pub(super) const DIAGRAM_KINDS: [(&str, DiagramKind); 21] = [
    ("class", DiagramKind::Class),
    ("use_case", DiagramKind::UseCase),
    ("sequence", DiagramKind::Sequence),
    ("activity", DiagramKind::Activity),
    ("state_machine", DiagramKind::StateMachine),
    ("component", DiagramKind::Component),
    ("deployment", DiagramKind::Deployment),
    ("composite_structure", DiagramKind::CompositeStructure),
    ("entity_relationship", DiagramKind::EntityRelationship),
    ("requirement", DiagramKind::Requirement),
    ("flowchart", DiagramKind::Flowchart),
    ("communication", DiagramKind::Communication),
    ("data_flow", DiagramKind::DataFlow),
    ("requirement_table", DiagramKind::RequirementTable),
    ("crud_matrix", DiagramKind::CrudMatrix),
    ("mind_map", DiagramKind::MindMap),
    ("traceability_map", DiagramKind::TraceabilityMap),
    ("timing", DiagramKind::Timing),
    ("block_definition", DiagramKind::BlockDefinition),
    ("internal_block", DiagramKind::InternalBlock),
    ("parametric", DiagramKind::Parametric),
];

/// How requirement tables sort their rows, as `table_order` names them.
pub(super) const TABLE_ORDERS: [(&str, umlcraft_model::TableOrder); 7] = [
    ("structure", umlcraft_model::TableOrder::Structure),
    ("id", umlcraft_model::TableOrder::IdAscending),
    ("id_descending", umlcraft_model::TableOrder::IdDescending),
    ("name", umlcraft_model::TableOrder::NameAscending),
    ("name_descending", umlcraft_model::TableOrder::NameDescending),
    ("text", umlcraft_model::TableOrder::TextAscending),
    ("text_descending", umlcraft_model::TableOrder::TextDescending),
];

/// The notations of data flow diagrams, as `dfd_notation` names them.
pub(super) const DFD_NOTATIONS: [(&str, umlcraft_model::DfdNotation); 2] = [
    ("de_marco", umlcraft_model::DfdNotation::DeMarco),
    ("gane_sarson", umlcraft_model::DfdNotation::GaneSarson),
];

pub(super) fn diagram_key(kind: DiagramKind) -> &'static str {
    DIAGRAM_KINDS.iter().find(|(_, k)| *k == kind).map_or("class", |(key, _)| key)
}

/// The kind of the diagram `id` as the tools name it: an object diagram is a class diagram
/// whose palette starts with Object and Link.
pub(super) fn diagram_key_of(model: &Model, id: Id) -> &'static str {
    match model.get(id).map(|e| e.kind()) {
        Some(ElementKind::Diagram(p)) if p.objects => "object",
        Some(ElementKind::Diagram(p)) => diagram_key(p.diagram),
        _ => "class",
    }
}

pub(super) fn kind_name(model: &Model, id: Id) -> &'static str {
    model.get(id).map_or("", |e| e.kind().type_name())
}

pub(super) fn summary(model: &Model, id: Id) -> Value {
    let element = model.get(id);
    json!({
        "id": id,
        "kind": element.map_or("", |e| e.kind().type_name()),
        "name": element.map_or_else(String::new, |_| member::display_name(model, id)),
    })
}

/// The reply of a tool that made `id`: its summary, with the id also as `element`, the name
/// `create_element` and `connect` reply with, so that `$n.element` in a batch works after any
/// of them.
pub(super) fn created(model: &Model, id: Id) -> Value {
    let mut reply = summary(model, id);
    reply["element"] = json!(id);
    reply
}

/// `id` if it names a diagram, else an error.
pub(super) fn diagram_of(model: &Model, id: Id) -> Result<DiagramKind, String> {
    model
        .diagram_kind(id)
        .filter(|_| model.view(id).is_some())
        .ok_or_else(|| format!("{id} is not a diagram"))
}

/// The diagram `text` names, or with `structograms` also the structogram: its id, else its
/// name (a structogram's title, as `get_document` gives it), which only one of them may have.
pub(super) fn diagram_ref(model: &Model, text: &str, structograms: bool) -> Result<Id, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("an empty text names no diagram; give its id or name".into());
    }
    if let Ok(id) = Id::from_str(text) {
        return Ok(id);
    }
    let named: Vec<Id> = model
        .elements()
        .filter(|e| match e.kind().as_structogram() {
            Some(p) => structograms && p.structogram.text().join(" ").trim() == text,
            None => e.kind().as_diagram().is_some() && e.name().trim() == text,
        })
        .map(|e| e.id())
        .collect();
    let what = if structograms { "diagram or structogram" } else { "diagram" };
    match named[..] {
        [id] => Ok(id),
        [] => Err(format!(
            "`{text}` is neither an id nor the name of a {what}; `get_document` lists them"
        )),
        _ => {
            let ids: Vec<String> = named.iter().map(Id::to_string).collect();
            Err(format!("more than one {what} is named `{text}`; give one of {}", ids.join(", ")))
        }
    }
}

/// The diagram (with `structograms` also the structogram) given as `key`, by id or name
/// ([`diagram_ref`]).
pub(super) fn opt_diagram(
    model: &Model,
    args: &Value,
    key: &str,
    structograms: bool,
) -> Result<Option<Id>, String> {
    opt_str(args, key).map(|text| diagram_ref(model, text, structograms)).transpose()
}

/// The diagram given as `key`, else the one shown.
pub(super) fn diagram_arg(
    host: &dyn Host,
    args: &Value,
    key: &str,
) -> Result<(Id, DiagramKind), String> {
    let diagram = match opt_diagram(host.document().model(), args, key, false)? {
        Some(diagram) => diagram,
        None => host.active_diagram().ok_or("no diagram is shown; give `diagram`")?,
    };
    Ok((diagram, diagram_of(host.document().model(), diagram)?))
}

/// The presentation on `diagram` that `id` names: `id` itself, or the node (else the first
/// presentation) showing the element `id`.
pub(super) fn on_diagram(model: &Model, diagram: Id, id: Id) -> Result<Id, String> {
    let view = model.view(diagram).ok_or_else(|| format!("{diagram} is not a diagram"))?;
    if view.get(id).is_some() {
        return Ok(id);
    }
    // The rows of a requirement table are the requirements themselves, the rows and columns
    // of a CRUD matrix the elements on its axes.
    let listed = match model.diagram_kind(diagram) {
        Some(DiagramKind::RequirementTable) => {
            umlcraft_notation::table::requirements(model, diagram).iter().any(|&(r, _)| r == id)
        }
        Some(DiagramKind::CrudMatrix) => umlcraft_notation::crud::props(model, diagram)
            .is_some_and(|p| p.references().any(|r| r == id)),
        Some(DiagramKind::TraceabilityMap) => {
            umlcraft_notation::trace::entries(model, diagram).iter().any(|e| e.element == id)
        }
        _ => false,
    };
    if listed {
        return Ok(id);
    }
    let mut shown = view.presentations_of(id);
    let first = shown.next().map(|p| p.id);
    view.presentations_of(id).find(|p| p.bounds().is_some()).map(|p| p.id).or(first).ok_or_else(
        || {
            let what = model.get(id).map_or_else(
                || id.to_string(),
                |e| format!("{} {}", e.kind().type_name(), e.name()),
            );
            format!("{what} is not shown on this diagram; `show_element` puts it there")
        },
    )
}

/// The tools `diagram` offers: its kind's, an object diagram's, or those of an ER notation.
pub(super) fn tools_of(model: &Model, diagram: Id, kind: DiagramKind) -> Vec<Tool> {
    match model.get(diagram).map(|d| d.kind()) {
        Some(ElementKind::Diagram(p)) => palette::diagram_palette(p),
        _ => palette::palette(kind),
    }
}

/// The tool of `diagram`'s palette with `key`.
pub(super) fn diagram_tool(
    model: &Model,
    diagram: Id,
    kind: DiagramKind,
    key: &str,
) -> Result<Tool, String> {
    let tools = tools_of(model, diagram, kind);
    tools.iter().copied().find(|t| t.key() == key).ok_or_else(|| {
        let keys: Vec<&str> = tools.iter().map(|t| t.key()).filter(|k| *k != "select").collect();
        let mut message = format!(
            "a {} diagram has no tool `{key}`; it has: {}",
            diagram_key(kind),
            keys.join(", ")
        );
        if kind == DiagramKind::Sequence && key == "actor" {
            message.push_str(
                ". An actor takes part as a `lifeline` whose `classifier` is the actor \
                 (`create_model_element` makes one): it is drawn as a stick figure",
            );
        }
        message
    })
}

pub(super) fn node_tool(
    model: &Model,
    diagram: Id,
    kind: DiagramKind,
    key: &str,
) -> Result<NodeTool, String> {
    match diagram_tool(model, diagram, kind, key)? {
        Tool::Node(tool) => Ok(tool),
        _ => Err(format!("`{key}` draws no element; `connect` draws relationships")),
    }
}

pub(super) fn edge_tool(
    model: &Model,
    diagram: Id,
    kind: DiagramKind,
    key: &str,
) -> Result<EdgeTool, String> {
    match diagram_tool(model, diagram, kind, key)? {
        Tool::Edge(tool) => Ok(tool),
        _ => Err(format!("`{key}` draws no relationship; `create_element` draws elements")),
    }
}

/// A free place for a new node: right of what the diagram shows, or below it once that is wide.
pub(super) fn free_origin(model: &Model, diagram: Id) -> Point {
    let snap = |v: f32| (v / 10.0).round() * 10.0;
    match model.view(diagram).and_then(|v| v.content_bounds()) {
        None => Point::new(40.0, 40.0),
        Some(r) if r.right() < 1000.0 => Point::new(snap(r.right() + 60.0), snap(r.y.max(40.0))),
        Some(r) => Point::new(snap(r.x), snap(r.bottom() + 60.0)),
    }
}

/// Room kept inside a system boundary around its use cases, and between them.
pub(super) const BOUNDARY_PADDING: f32 = 20.0;

pub(super) const BOUNDARY_HEADER: f32 = 40.0;

pub(super) const USE_CASE_GAP: f32 = 40.0;

/// On a diagram with exactly one system boundary: that boundary's presentation and a free
/// place in it for a new use case, below the use cases it holds as they are drawn.
pub(super) fn spot_in_boundary(
    model: &Model,
    diagram: Id,
    measure: &dyn TextMeasure,
) -> Option<(Id, Point)> {
    let view = model.view(diagram)?;
    let kind_of = |p: &umlcraft_model::Presentation| p.element.and_then(|e| model.get(e));
    let mut boundaries = view
        .presentations()
        .iter()
        .filter(|p| kind_of(p).is_some_and(|e| matches!(e.kind(), ElementKind::SystemBoundary)));
    let boundary = boundaries.next()?;
    if boundaries.next().is_some() {
        return None;
    }
    let frame = boundary.bounds()?;
    let lowest = view
        .presentations()
        .iter()
        .filter(|p| kind_of(p).is_some_and(|e| matches!(e.kind(), ElementKind::UseCase(_))))
        .filter_map(|p| {
            let b = p.bounds()?;
            let size = scene::drawn_size(model, p, measure).unwrap_or(b.size());
            Some(Rect::new(b.x, b.y, size.width, size.height))
        })
        .filter(|r| frame.contains(r.center()))
        .map(|r| r.bottom())
        .reduce(f32::max);
    let y = lowest.map_or(frame.y + BOUNDARY_HEADER, |b| b + USE_CASE_GAP);
    Some((boundary.id, Point::new(frame.x + BOUNDARY_PADDING, y)))
}

pub(super) fn is_sequence(model: &Model, diagram: Id) -> bool {
    model.diagram_kind(diagram) == Some(DiagramKind::Sequence)
}

/// Where height `y` of the sequence diagram `diagram` lies: the interaction or operand there,
/// as dragging to it finds it.
pub(super) fn slot_at(
    host: &mut dyn Host,
    diagram: Id,
    y: f32,
) -> Option<umlcraft_notation::sequence::Slot> {
    let (doc, measure) = host.parts();
    let scene = scene::build(doc.model(), diagram, &Preview::default(), measure);
    scene.sequence.as_ref().and_then(|l| l.slot_at(y))
}

/// One undo step on the host's document.
pub(super) fn change<R>(
    host: &mut dyn Host,
    tool: &str,
    f: impl FnOnce(&mut Tx<'_>) -> umlcraft_model::Result<R>,
) -> Result<R, String> {
    let label = host.label(tool);
    let (doc, measure) = host.parts();
    edit::apply(doc, label, measure, f).map_err(model_error)
}

/// [`change`] for a change that measures text.
pub(super) fn change_measured<R>(
    host: &mut dyn Host,
    tool: &str,
    f: impl FnOnce(&mut Tx<'_>, &dyn TextMeasure) -> umlcraft_model::Result<R>,
) -> Result<R, String> {
    let label = host.label(tool);
    let (doc, measure) = host.parts();
    edit::apply(doc, label, measure, |tx| f(tx, measure)).map_err(model_error)
}
