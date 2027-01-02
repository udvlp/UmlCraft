use pretty_assertions::assert_eq;
use umlcraft_model::{
    ActivityEdgeProps, ActivityNodeKind, ActivityNodeProps, ClassifierProps, DiagramKind,
    DiagramProps, DirectedProps, Document, ElementData, ElementKind, Id, Model, OperationProps,
    ParameterProps, PseudostateKind, PseudostateProps, Rect, StateProps, TransitionProps, Tx,
    TypeRef,
};

use super::{Finding, Rule, Severity, check, location};

fn doc() -> Document {
    Document::new(Model::new("m"))
}

fn add(tx: &mut Tx<'_>, owner: Id, name: &str, kind: ElementKind) -> Id {
    tx.create(owner, ElementData::new(name, kind)).unwrap()
}

fn abstract_class() -> ElementKind {
    ElementKind::Class(ClassifierProps { is_abstract: true, ..ClassifierProps::default() })
}

fn abstract_operation() -> ElementKind {
    ElementKind::Operation(OperationProps { is_abstract: true, ..OperationProps::default() })
}

fn text(t: &str) -> Option<TypeRef> {
    Some(TypeRef::Text(t.to_owned()))
}

fn node(kind: ActivityNodeKind) -> ElementKind {
    ElementKind::ActivityNode(ActivityNodeProps { node: kind, ..ActivityNodeProps::default() })
}

fn flow(source: Id, target: Id, guard: &str) -> ElementKind {
    ElementKind::ActivityEdge(ActivityEdgeProps {
        guard: guard.to_owned(),
        ..ActivityEdgeProps::new(source, target)
    })
}

fn pseudostate(kind: PseudostateKind) -> ElementKind {
    ElementKind::Pseudostate(PseudostateProps { pseudostate: kind })
}

fn transition(source: Id, target: Id, guard: &str) -> ElementKind {
    ElementKind::Transition(TransitionProps {
        source,
        target,
        trigger: String::new(),
        guard: guard.to_owned(),
        effect: String::new(),
    })
}

fn state() -> ElementKind {
    ElementKind::State(StateProps::default())
}

/// The findings as `(rule, element)`, leaving out hints unless `hints`.
fn found(doc: &Document, hints: bool) -> Vec<(Rule, Id)> {
    check(doc.model())
        .into_iter()
        .filter(|f| hints || f.severity() != Severity::Hint)
        .map(|f| (f.rule, f.element))
        .collect()
}

#[test]
fn an_empty_model_has_no_findings() {
    assert_eq!(check(doc().model()), Vec::<Finding>::new());
}

#[test]
fn names_are_missing_or_used_twice() {
    let mut doc = doc();
    let root = doc.model().root();
    let (unnamed, second, op) = doc
        .edit("t", |tx| {
            let unnamed = add(tx, root, "", ElementKind::class());
            add(tx, root, "Order", ElementKind::class());
            let second = add(tx, root, "Order", ElementKind::interface());
            // A package and a diagram may share a name with a class: only the class and the
            // interface clash.
            add(tx, root, "Shop", ElementKind::Package);
            add(tx, root, "Shop", ElementKind::Diagram(DiagramProps::new(DiagramKind::Class)));
            let op = add(tx, unnamed, "", ElementKind::operation(None));
            Ok((unnamed, second, op))
        })
        .unwrap();
    assert_eq!(
        found(&doc, false),
        vec![(Rule::DuplicateName, second), (Rule::MissingName, unnamed), (Rule::MissingName, op)]
    );
    let finding = check(doc.model()).into_iter().find(|f| f.element == second).unwrap();
    assert_eq!(finding.message(doc.model()), "interface `Order` is not the only one in `m`");
    assert_eq!(check(doc.model())[1].message(doc.model()), "class has no name");
}

#[test]
fn operations_clash_by_name_and_parameter_types() {
    let mut doc = doc();
    let root = doc.model().root();
    let twice = doc
        .edit("t", |tx| {
            let class = add(tx, root, "Shop", ElementKind::class());
            let param = |t| {
                ElementKind::Parameter(ParameterProps { type_ref: text(t), ..Default::default() })
            };
            let a = add(tx, class, "buy", ElementKind::operation(None));
            add(tx, a, "n", param("int"));
            // Overloaded: same name, another parameter type.
            let b = add(tx, class, "buy", ElementKind::operation(None));
            add(tx, b, "s", param("String"));
            let twice = add(tx, class, "buy", ElementKind::operation(None));
            add(tx, twice, "count", param("int"));
            Ok(twice)
        })
        .unwrap();
    assert_eq!(found(&doc, false), vec![(Rule::DuplicateOperation, twice)]);
}

#[test]
fn abstract_operations_need_an_abstract_class_or_an_implementation() {
    let mut doc = doc();
    let root = doc.model().root();
    let (shape, area, circle, draw, square) = doc
        .edit("t", |tx| {
            let shape = add(tx, root, "Shape", abstract_class());
            let area = add(tx, shape, "area", abstract_operation());
            let drawable = add(tx, root, "Drawable", ElementKind::interface());
            let draw = add(tx, drawable, "draw", ElementKind::operation(None));
            let circle = add(tx, root, "Circle", ElementKind::class());
            add(tx, root, "", ElementKind::generalization(circle, shape));
            let realization = DirectedProps { client: shape, supplier: drawable };
            add(tx, root, "", ElementKind::Realization(realization));
            // Implements both through its own operations: no finding.
            let square = add(tx, root, "Square", ElementKind::class());
            add(tx, root, "", ElementKind::generalization(square, shape));
            add(tx, square, "area", ElementKind::operation(None));
            add(tx, square, "draw", ElementKind::operation(None));
            Ok((shape, area, circle, draw, square))
        })
        .unwrap();
    let findings: Vec<Finding> =
        check(doc.model()).into_iter().filter(|f| f.severity() == Severity::Error).collect();
    assert_eq!(
        findings,
        vec![
            Finding::with(Rule::UnimplementedOperation, circle, area),
            Finding::with(Rule::UnimplementedOperation, circle, draw),
        ]
    );
    assert_eq!(
        findings[1].message(doc.model()),
        "class `Circle` does not implement operation `draw` of `Drawable`"
    );
    // Shape itself may leave them open; once it is concrete, its abstract operation is wrong.
    doc.edit("t", |tx| tx.update(shape, |d| d.kind = ElementKind::class())).unwrap();
    let errors: Vec<(Rule, Id)> = check(doc.model())
        .into_iter()
        .filter(|f| f.severity() == Severity::Error)
        .map(|f| (f.rule, f.element))
        .collect();
    assert!(errors.contains(&(Rule::AbstractOperation, area)), "{errors:?}");
    assert!(errors.contains(&(Rule::UnimplementedOperation, shape)), "{errors:?}");
    assert!(!errors.iter().any(|&(_, e)| e == square), "{errors:?}");
}

#[test]
fn types_written_as_text_name_classes_of_the_model() {
    let mut doc = doc();
    let root = doc.model().root();
    let (order, attribute) = doc
        .edit("t", |tx| {
            let order = add(tx, root, "Order", ElementKind::class());
            let shop = add(tx, root, "Shop", ElementKind::class());
            let attribute = add(tx, shop, "orders", ElementKind::attribute(text("Order")));
            add(tx, shop, "count", ElementKind::attribute(text("int")));
            add(tx, shop, "first", ElementKind::attribute(Some(TypeRef::Element(order))));
            Ok((order, attribute))
        })
        .unwrap();
    let findings = check(doc.model());
    assert_eq!(findings, vec![Finding::with(Rule::TypeAsText, attribute, order)]);
    assert_eq!(
        findings[0].message(doc.model()),
        "the type `Order` of attribute `orders` is text, not the class of the model"
    );
}

#[test]
fn hints_name_untyped_attributes_empty_enumerations_and_lowercase_names() {
    let mut doc = doc();
    let root = doc.model().root();
    let (shop, attribute, colour) = doc
        .edit("t", |tx| {
            let shop = add(tx, root, "shop", ElementKind::class());
            let attribute = add(tx, shop, "name", ElementKind::attribute(None));
            let colour = add(tx, root, "Colour", ElementKind::Enumeration(Default::default()));
            Ok((shop, attribute, colour))
        })
        .unwrap();
    assert_eq!(
        found(&doc, true),
        vec![
            (Rule::LowercaseName, shop),
            (Rule::MissingType, attribute),
            (Rule::EmptyEnumeration, colour),
        ]
    );
}

#[test]
fn actors_and_use_cases_without_relationships_and_classes_on_no_diagram() {
    let mut doc = doc();
    let root = doc.model().root();
    let (customer, buy, admin, hidden) = doc
        .edit("t", |tx| {
            let customer = add(tx, root, "Customer", ElementKind::actor());
            let buy = add(tx, root, "Buy", ElementKind::use_case());
            let admin = add(tx, root, "Admin", ElementKind::actor());
            let report = add(tx, root, "Report", ElementKind::use_case());
            add(tx, root, "", ElementKind::association(customer, buy));
            let diagram = add(
                tx,
                root,
                "Use cases",
                ElementKind::Diagram(DiagramProps::new(DiagramKind::UseCase)),
            );
            for shown in [customer, buy, admin, report] {
                tx.add_node(diagram, Some(shown), Rect::new(0.0, 0.0, 80.0, 40.0))?;
            }
            let hidden = add(tx, root, "Hidden", ElementKind::class());
            Ok((customer, buy, admin, hidden))
        })
        .unwrap();
    let hints = found(&doc, true);
    let report = doc.model().children_named(doc.model().root(), "Report")[0];
    assert_eq!(
        hints,
        vec![(Rule::Unconnected, admin), (Rule::Unconnected, report), (Rule::NotOnDiagram, hidden)]
    );
    assert!(!hints.iter().any(|&(_, e)| e == customer || e == buy));
}

#[test]
fn activities_start_somewhere_reach_every_node_and_guard_decisions() {
    let mut doc = doc();
    let root = doc.model().root();
    let (lost, unguarded) = doc
        .edit("t", |tx| {
            let a = add(tx, root, "Order", ElementKind::Activity);
            let start = add(tx, a, "", node(ActivityNodeKind::Initial));
            let check = add(tx, a, "Check", node(ActivityNodeKind::Action));
            let decide = add(tx, a, "", node(ActivityNodeKind::Decision));
            let ship = add(tx, a, "Ship", node(ActivityNodeKind::Action));
            let cancel = add(tx, a, "Cancel", node(ActivityNodeKind::Action));
            let end = add(tx, a, "", node(ActivityNodeKind::ActivityFinal));
            let lost = add(tx, a, "Archive", node(ActivityNodeKind::Action));
            // A flow through a pin counts for its action.
            let pin = add(tx, check, "order", node(ActivityNodeKind::InputPin));
            add(tx, a, "", flow(start, pin, ""));
            add(tx, a, "", flow(check, decide, ""));
            add(tx, a, "", flow(decide, ship, "paid"));
            let unguarded = add(tx, a, "", flow(decide, cancel, ""));
            add(tx, a, "", flow(ship, end, ""));
            add(tx, a, "", flow(cancel, end, ""));
            add(tx, a, "", flow(lost, end, ""));
            Ok((lost, unguarded))
        })
        .unwrap();
    assert_eq!(
        found(&doc, false),
        vec![(Rule::Unreachable, lost), (Rule::MissingGuard, unguarded)]
    );

    let mut doc = self::doc();
    let root = doc.model().root();
    let activity = doc
        .edit("t", |tx| {
            let a = add(tx, root, "Order", ElementKind::Activity);
            add(tx, a, "Check", node(ActivityNodeKind::Action));
            Ok(a)
        })
        .unwrap();
    assert_eq!(found(&doc, false), vec![(Rule::NoInitialNode, activity)]);
    assert_eq!(check(doc.model())[0].message(doc.model()), "activity `Order` has no initial node");
}

#[test]
fn state_machines_reach_states_also_through_composite_states() {
    let mut doc = doc();
    let root = doc.model().root();
    let (lost, unguarded) = doc
        .edit("t", |tx| {
            let m = add(tx, root, "Door", ElementKind::StateMachine);
            let start = add(tx, m, "", pseudostate(PseudostateKind::Initial));
            let closed = add(tx, m, "Closed", state());
            // Entering Open enters its substates; leaving Open leaves them too.
            let open = add(tx, m, "Open", state());
            let inner = add(tx, open, "", pseudostate(PseudostateKind::Initial));
            let ajar = add(tx, open, "Ajar", state());
            let wide = add(tx, open, "Wide", state());
            let choice = add(tx, m, "", pseudostate(PseudostateKind::Choice));
            let locked = add(tx, m, "Locked", state());
            let lost = add(tx, m, "Broken", state());
            add(tx, m, "", transition(start, closed, ""));
            add(tx, m, "", transition(closed, open, ""));
            add(tx, m, "", transition(inner, ajar, ""));
            add(tx, m, "", transition(ajar, wide, ""));
            add(tx, m, "", transition(open, choice, ""));
            add(tx, m, "", transition(choice, closed, "[key]"));
            let unguarded = add(tx, m, "", transition(choice, locked, ""));
            add(tx, m, "", transition(lost, closed, ""));
            Ok((lost, unguarded))
        })
        .unwrap();
    assert_eq!(
        found(&doc, false),
        vec![(Rule::Unreachable, lost), (Rule::MissingGuard, unguarded)]
    );

    let mut doc = self::doc();
    let root = doc.model().root();
    let machine = doc
        .edit("t", |tx| {
            let m = add(tx, root, "Door", ElementKind::StateMachine);
            add(tx, m, "Closed", state());
            Ok(m)
        })
        .unwrap();
    assert_eq!(found(&doc, false), vec![(Rule::NoInitialNode, machine)]);
}

#[test]
fn findings_come_errors_first_and_say_where_their_element_is() {
    let mut doc = doc();
    let root = doc.model().root();
    let attribute = doc
        .edit("t", |tx| {
            let shop = add(tx, root, "Shop", ElementKind::Package);
            let class = add(tx, shop, "Order", ElementKind::class());
            let attribute = add(tx, class, "id", ElementKind::attribute(None));
            add(tx, class, "", ElementKind::operation(None));
            add(tx, shop, "Order", ElementKind::class());
            Ok(attribute)
        })
        .unwrap();
    let severities: Vec<Severity> = check(doc.model()).iter().map(Finding::severity).collect();
    assert_eq!(severities, vec![Severity::Error, Severity::Warning, Severity::Hint]);
    assert_eq!(location(doc.model(), attribute), "Shop::Order");
    assert!(Rule::ALL.iter().all(|r| !r.code().is_empty()));
}
