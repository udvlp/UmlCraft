//! SysML's block definition, internal block and parametric diagrams, and what it adds to UML's
//! use case, sequence, state machine and activity diagrams.
//!
//! SysML is a profile of UML, and so it is kept here: a block is a class marked «block», a
//! constraint block a class marked «constraint» whose constraints are its equations and whose
//! ports are its parameters, a value type a data type marked «valueType». Internal block and
//! parametric diagrams are composite structure diagrams ([`crate::composite`]) of blocks: parts,
//! value properties and constraint properties are attributes, binding connectors are connectors
//! marked «equal».

use umlcraft_model::{
    DiagramKind, Element, ElementData, ElementKind, Id, Model, ModelError, Rect, Result, Tx,
};

use crate::scene::{Figure, NodeShape, TextMeasure, colored};

pub const BLOCK: &str = "block";
pub const CONSTRAINT: &str = "constraint";
pub const VALUE_TYPE: &str = "valueType";
/// The stereotype of binding connectors: both ends have the same value.
pub const EQUAL: &str = "equal";

/// An action that starts and stops others while they run.
pub const CONTROL_OPERATOR: &str = "controlOperator";
/// A partition whose actions are allocated to the block it is named after.
pub const ALLOCATE: &str = "allocate";
/// Flows and object nodes whose objects come without a pause between them.
pub const CONTINUOUS: &str = "continuous";
/// Flows and object nodes whose objects come one at a time.
pub const DISCRETE: &str = "discrete";

/// The stereotypes written on the nodes and partitions of activity diagrams.
const ACTIVITY_STEREOTYPES: [&str; 7] =
    [CONTROL_OPERATOR, ALLOCATE, CONTINUOUS, DISCRETE, "noBuffer", "overwrite", "optional"];

/// The stereotypes of `e`, a node or partition of an activity diagram, that SysML writes on it,
/// joined; the others are not shown, as Astah has it.
pub(crate) fn activity_stereotypes(e: &Element) -> Option<String> {
    let shown: Vec<&str> = e
        .data()
        .stereotypes
        .iter()
        .map(String::as_str)
        .filter(|s| ACTIVITY_STEREOTYPES.contains(s))
        .collect();
    (!shown.is_empty()).then(|| shown.join(", "))
}

/// Where the frame (or the block) of a new diagram goes.
const FRAME: Rect = Rect::new(10.0, 10.0, 480.0, 300.0);

fn is_class_marked(e: &Element, stereotype: &str) -> bool {
    matches!(e.kind(), ElementKind::Class(_))
        && e.data().stereotypes.iter().any(|s| s == stereotype)
}

pub fn is_block(e: &Element) -> bool {
    is_class_marked(e, BLOCK)
}

pub fn is_constraint_block(e: &Element) -> bool {
    is_class_marked(e, CONSTRAINT)
}

/// Whether `part` is a property of a block or a constraint block, written as SysML does.
pub(crate) fn is_property(model: &Model, part: &Element) -> bool {
    part.owner().and_then(|o| model.get(o)).is_some_and(|o| is_block(o) || is_constraint_block(o))
}

/// The constraint block the part `part` is typed by, if it is a constraint property.
pub(crate) fn constraint_of(model: &Model, part: Id) -> Option<&Element> {
    crate::composite::part_type(model, part)
        .and_then(|t| model.get(t))
        .filter(|t| is_constraint_block(t))
}

/// The keyword in the frame of SysML's diagrams of `kind`.
fn keyword(kind: DiagramKind) -> Option<&'static str> {
    match kind {
        DiagramKind::BlockDefinition => Some("bdd"),
        DiagramKind::InternalBlock => Some("ibd"),
        DiagramKind::Parametric => Some("par"),
        DiagramKind::UseCase => Some("uc"),
        DiagramKind::Sequence => Some("sd"),
        DiagramKind::StateMachine => Some("stm"),
        DiagramKind::Activity => Some("act"),
        _ => None,
    }
}

/// Starts the new diagram `diagram`: with the block it belongs to, whose border is the frame of
/// an internal block or parametric diagram, else with a frame.
pub(crate) fn start(tx: &mut Tx<'_>, diagram: Id) -> Result<()> {
    let model = tx.model();
    let owner = model.element(diagram)?.owner().ok_or(ModelError::Root)?;
    let inside = crate::composite::is_composite(model, diagram)
        && crate::composite::is_structured(model.element(owner)?.kind());
    tx.add_node(diagram, Some(if inside { owner } else { diagram }), FRAME)?;
    Ok(())
}

/// Draws the use case, sequence, state machine or activity diagram `diagram` as SysML's or as
/// UML's again.
pub fn set_sysml(tx: &mut Tx<'_>, diagram: Id, on: bool) -> Result<()> {
    tx.update(diagram, |d| {
        if let ElementKind::Diagram(p) = &mut d.kind {
            p.sysml = on && p.diagram.has_sysml_form();
        }
    })?;
    add_frame(tx, diagram)
}

/// Adds the frame that holds SysML's header to `diagram` if it is one of SysML's and has none.
/// A sequence diagram gets its frame with its first lifeline.
pub fn add_frame(tx: &mut Tx<'_>, diagram: Id) -> Result<()> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    if header(model, diagram).is_none()
        || model.diagram_kind(diagram) == Some(DiagramKind::Sequence)
        || crate::activity::frame(view, diagram).is_some()
    {
        return Ok(());
    }
    match view.content_bounds() {
        Some(r) => crate::activity::add_frame(tx, diagram, r.center()).map(drop),
        None => tx.add_node(diagram, Some(diagram), FRAME).map(drop),
    }
}

/// SysML's header of the frame of `diagram`, if it is one of SysML's diagrams: its keyword and
/// `[block] Car [Name]`, the model itself left out.
pub(crate) fn header(model: &Model, diagram: Id) -> Option<(&'static str, String)> {
    let d = model.get(diagram)?;
    let ElementKind::Diagram(p) = d.kind() else { return None };
    if p.diagram.has_sysml_form() && !p.sysml {
        return None;
    }
    let keyword = keyword(p.diagram)?;
    let owner = model.get(d.owner()?)?;
    let what = match owner.kind() {
        _ if is_block(owner) => "block",
        _ if is_constraint_block(owner) => "constraintBlock",
        ElementKind::Package | ElementKind::Model => "package",
        ElementKind::Activity => "activity",
        ElementKind::Interaction => "interaction",
        ElementKind::StateMachine => "stateMachine",
        _ => "class",
    };
    let of = if owner.id() == model.root() { "" } else { owner.name() };
    let space = if of.is_empty() { "" } else { " " };
    Some((keyword, format!("[{what}] {of}{space}[{}]", d.name())))
}

/// The frame `rect` drawn as `figure`, at least as wide as its tab, which SysML's header makes
/// long.
pub(crate) fn around_tab(rect: Rect, figure: &Figure) -> Rect {
    match figure {
        Figure::Frame { tab } => {
            Rect::new(rect.x, rect.y, rect.width.max(tab.width + 20.0), rect.height)
        }
        _ => rect,
    }
}

/// Draws the block that an internal block or parametric diagram belongs to as the diagram's
/// frame, with SysML's header in its tab instead of a name of its own.
pub(crate) fn frame_block(
    model: &Model,
    diagram: Id,
    nodes: &mut [NodeShape],
    measure: &dyn TextMeasure,
) {
    let Some((keyword, name)) = header(model, diagram) else { return };
    let owner = model.get(diagram).and_then(|d| d.owner());
    let Some(node) = nodes
        .iter_mut()
        .find(|n| n.element == owner && matches!(n.figure, Figure::Structured { .. }))
    else {
        return;
    };
    let Some(block) = node.element else { return };
    let (figure, rows) =
        crate::sequence::frame_with_header(keyword, &name, node.rect, block, measure);
    node.rect = around_tab(node.rect, &figure);
    let Figure::Frame { tab } = figure else { return };
    node.figure = Figure::Structured { separator: tab.bottom(), tab: Some(tab) };
    let color = node.rows.iter().find_map(|r| r.color);
    let style = umlcraft_model::Style { font_color: color, ..Default::default() };
    node.rows = colored(rows, &style);
}

/// The constraint block a new constraint property in `block` is typed by: the first there is,
/// else a new one beside the block.
pub(crate) fn constraint_block_for(tx: &mut Tx<'_>, block: Id) -> Result<Id> {
    let model = tx.model();
    let existing = model
        .subtree(model.root())
        .into_iter()
        .find(|&e| e != block && model.get(e).is_some_and(is_constraint_block));
    if let Some(found) = existing {
        return Ok(found);
    }
    let above = model.element(block)?.owner().ok_or(ModelError::Root)?;
    let kind = ElementKind::class();
    let owner = crate::palette::owner_for(model, above, &kind).ok_or(ModelError::Root)?;
    let name = crate::palette::unique_name(model, owner, "ConstraintBlock");
    tx.create(owner, ElementData::new(name, kind).with_stereotype(CONSTRAINT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{self, EdgeTool, NodeTool};
    use crate::scene::{self, ApproxMeasure, Scene};
    use umlcraft_model::{Aggregation, Document, Point};

    fn create(doc: &mut Document, d: Id, tool: NodeTool, at: (f32, f32), name: &str) -> (Id, Id) {
        crate::edit::apply(doc, "create", &ApproxMeasure, |tx| {
            palette::create_node(tx, d, tool, Point::new(at.0, at.1), name)
        })
        .unwrap()
    }

    fn diagram(doc: &mut Document, owner: Id, kind: DiagramKind, name: &str) -> Id {
        doc.edit("d", |tx| crate::edit::create_diagram(tx, owner, kind, name)).unwrap()
    }

    fn texts(scene: &Scene, node: Id) -> Vec<String> {
        scene.node(node).unwrap().rows.iter().map(|r| r.text.clone()).collect()
    }

    fn draw(doc: &Document, d: Id) -> Scene {
        scene::build(doc.model(), d, &scene::Preview::default(), &ApproxMeasure)
    }

    #[test]
    fn a_block_definition_diagram_lists_equations_and_parameters() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let d = diagram(&mut doc, root, DiagramKind::BlockDefinition, "Vehicle");
        let (_, car) = create(&mut doc, d, NodeTool::Block, (40.0, 60.0), "Car");
        let (_, engine) = create(&mut doc, d, NodeTool::Block, (40.0, 300.0), "Engine");
        let (law, law_node) =
            create(&mut doc, d, NodeTool::ConstraintBlock, (400.0, 60.0), "Newton");
        let (_, mass) = create(&mut doc, d, NodeTool::ValueType, (400.0, 300.0), "kg");
        doc.edit("law", |tx| {
            tx.update(law, |d| d.constraints = vec!["F = m * a".into()])?;
            tx.create(law, ElementData::new("F", ElementKind::port(None)))
        })
        .unwrap();
        let edge = doc
            .edit("compose", |tx| palette::connect(tx, d, EdgeTool::Composition, car, engine))
            .unwrap();

        let scene = draw(&doc, d);
        assert!(texts(&scene, car)[0].contains("block"));
        assert_eq!(
            texts(&scene, law_node)[1..],
            ["Newton1", "constraints", "{F = m * a}", "parameters", "F"]
        );
        // SysML has no «dataType» above «valueType».
        let mass = texts(&scene, mass);
        assert!(mass[0].contains("valueType") && mass[1] == "kg1", "{mass:?}");
        let frame = scene.nodes.iter().find(|n| n.element == Some(d)).unwrap();
        let header: Vec<&str> = frame.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(header, ["bdd", "[package] [Vehicle]"]);

        let view = doc.model().view(d).unwrap();
        let association = view.get(edge).unwrap().element.unwrap();
        let ElementKind::Association(a) = doc.model().get(association).unwrap().kind() else {
            panic!("an association")
        };
        assert_eq!(a.ends[0].aggregation, Aggregation::Composite, "the whole is the source");
        assert_eq!(a.ends[1].aggregation, Aggregation::None);
    }

    #[test]
    fn a_parametric_diagram_binds_values_to_parameters() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let car =
            doc.edit("car", |tx| tx.create(root, NodeTool::Block.element_data("Car"))).unwrap();
        let d = diagram(&mut doc, car, DiagramKind::Parametric, "Motion");

        // The block's border is the frame.
        let scene = draw(&doc, d);
        let [frame] = &scene.nodes[..] else { panic!("only the block") };
        assert_eq!(frame.element, Some(car));
        assert!(matches!(frame.figure, Figure::Structured { tab: Some(_), .. }));
        assert_eq!(texts(&scene, frame.id), ["par", "[block] Car [Motion]"]);

        let (mass, mass_node) = create(&mut doc, d, NodeTool::ValueProperty, (40.0, 80.0), "mass");
        let (law, law_node) =
            create(&mut doc, d, NodeTool::ConstraintProperty, (260.0, 80.0), "law");
        assert_eq!(doc.model().get(mass).unwrap().owner(), Some(car));
        assert_eq!(doc.model().get(law).unwrap().owner(), Some(car));
        // A constraint property comes with a constraint block; the next one takes the same.
        let block = constraint_of(doc.model(), law).expect("typed").id();
        let (second, _) = create(&mut doc, d, NodeTool::ConstraintProperty, (260.0, 200.0), "law");
        assert_eq!(constraint_of(doc.model(), second).unwrap().id(), block);

        // A long equation makes the box grow, which keeps its parameters on its border.
        let left = doc.model().view(d).unwrap().get(law_node).unwrap().bounds().unwrap();
        let at = (left.right() - 7.0, left.y + 10.0);
        let (parameter, parameter_node) =
            create(&mut doc, d, NodeTool::ConstraintParameter, at, "m");
        assert_eq!(doc.model().get(parameter).unwrap().owner(), Some(block));
        let equation = "F = m * a + friction(v) * surface - drag(v, rho)";
        crate::edit::apply(&mut doc, "equation", &ApproxMeasure, |tx| {
            tx.update(block, |d| d.constraints = vec![equation.into()])
        })
        .unwrap();
        let scene = draw(&doc, d);
        let drawn = scene.node(law_node).unwrap();
        assert!(matches!(drawn.figure, Figure::Part { rounded: true }));
        assert!(matches!(scene.node(mass_node).unwrap().figure, Figure::Part { rounded: false }));
        assert!(drawn.rect.width > left.width);
        assert_eq!(texts(&scene, law_node)[1], format!("{{{equation}}}"));
        assert_eq!(texts(&scene, mass_node), ["mass1"], "no visibility");
        let parameter = scene.node(parameter_node).unwrap().rect.center();
        assert!((parameter.x - drawn.rect.right()).abs() < 1.0, "on the border");

        let edge = doc
            .edit("bind", |tx| {
                palette::connect(tx, d, EdgeTool::Binding, mass_node, parameter_node)
            })
            .unwrap();
        let binding = doc.model().view(d).unwrap().get(edge).unwrap().element.unwrap();
        let binding = doc.model().get(binding).unwrap();
        assert_eq!(binding.data().stereotypes, [EQUAL]);
        assert_eq!(binding.owner(), Some(car));
        assert!(doc.model().check().is_ok());
        assert_eq!(crate::invariants::check(doc.model(), &ApproxMeasure), Vec::<String>::new());
    }

    #[test]
    fn an_internal_block_diagram_of_a_package_has_a_frame_of_its_own() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let d = diagram(&mut doc, root, DiagramKind::InternalBlock, "Inside");
        let scene = draw(&doc, d);
        assert_eq!(texts(&scene, scene.nodes[0].id), ["ibd", "[package] [Inside]"]);
        let (block, node) = create(&mut doc, d, NodeTool::Block, (40.0, 60.0), "Car");
        let (part, _) = create(&mut doc, d, NodeTool::Part, (80.0, 120.0), "engine");
        assert_eq!(doc.model().get(part).unwrap().owner(), Some(block));
        let scene = draw(&doc, d);
        assert!(matches!(scene.node(node).unwrap().figure, Figure::Structured { tab: None, .. }));
    }
}
