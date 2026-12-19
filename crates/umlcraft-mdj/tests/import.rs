//! Imports StarUML projects written here in the shape StarUML saves them.

use serde_json::{Value, json};
use umlcraft_mdj::{Imported, MdjError, import_str};
use umlcraft_model::{
    Aggregation, DiagramKind, ElementKind, Id, LineShape, Model, Navigability, Point, Shape,
    TypeRef, Visibility,
};
use umlcraft_notation::{invariants, scene::ApproxMeasure};

fn r(id: &str) -> Value {
    json!({ "$ref": id })
}

fn import(project: Value) -> Imported {
    let imported = import_str(&project.to_string()).unwrap();
    let broken = invariants::check(&imported.model, &ApproxMeasure);
    assert!(broken.is_empty(), "{broken:#?}");
    imported
}

fn named(model: &Model, name: &str) -> Id {
    let found: Vec<Id> = model.elements().filter(|e| e.name() == name).map(|e| e.id()).collect();
    assert_eq!(found.len(), 1, "{name}");
    found[0]
}

fn kind<'m>(model: &'m Model, name: &str) -> &'m ElementKind {
    model.get(named(model, name)).unwrap().kind()
}

fn class(id: &str, parent: &str, name: &str, extra: Value) -> Value {
    let mut class = json!({ "_type": "UMLClass", "_id": id, "_parent": r(parent), "name": name });
    class.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    class
}

fn box_view(
    t: &str,
    id: &str,
    model: &str,
    (left, top, width, height): (i32, i32, i32, i32),
) -> Value {
    json!({ "_type": t, "_id": id, "model": r(model), "left": left, "top": top, "width": width, "height": height })
}

fn line(t: &str, id: &str, model: Option<&str>, tail: &str, head: &str, points: &str) -> Value {
    let mut view = json!({ "_type": t, "_id": id, "tail": r(tail), "head": r(head), "points": points, "lineStyle": 1 });
    if let Some(model) = model {
        view["model"] = r(model);
    }
    view
}

fn project(elements: Value) -> Value {
    json!({
        "_type": "Project", "_id": "P", "name": "Library",
        "ownedElements": [{ "_type": "UMLModel", "_id": "M", "_parent": r("P"), "name": "Model", "ownedElements": elements }]
    })
}

#[test]
fn classes_bring_their_members_and_relationships() {
    let imported = import(project(json!([
        class("A", "M", "Item", json!({
            "isAbstract": true,
            "attributes": [
                { "_type": "UMLAttribute", "_id": "A1", "name": "title", "visibility": "protected", "type": "String", "multiplicity": "0..1" },
                { "_type": "UMLAttribute", "_id": "A2", "name": "count", "type": "int", "isStatic": true, "defaultValue": "0" }
            ],
            "operations": [{
                "_type": "UMLOperation", "_id": "O1", "name": "lend",
                "parameters": [
                    { "_type": "UMLParameter", "_id": "O1a", "name": "to", "type": r("B") },
                    { "_type": "UMLParameter", "_id": "O1r", "type": "boolean", "direction": "return" }
                ]
            }],
            "ownedElements": [{ "_type": "UMLConstraint", "_id": "K", "specification": "count >= 0" }]
        })),
        class("B", "M", "Member", json!({
            "ownedElements": [
                { "_type": "UMLGeneralization", "_id": "G", "source": r("B"), "target": r("C") },
                { "_type": "UMLAssociation", "_id": "S", "name": "borrows",
                  "end1": { "_type": "UMLAssociationEnd", "_id": "S1", "reference": r("B"), "aggregation": "shared", "multiplicity": "1" },
                  "end2": { "_type": "UMLAssociationEnd", "_id": "S2", "reference": r("A"), "name": "items", "navigable": "navigable", "multiplicity": "*" } }
            ]
        })),
        class("C", "M", "Person", json!({ "stereotype": "entity" })),
        { "_type": "UMLEnumeration", "_id": "E", "name": "State", "literals": [
            { "_type": "UMLEnumerationLiteral", "_id": "E1", "name": "FREE" },
            { "_type": "UMLEnumerationLiteral", "_id": "E2", "name": "LENT" }
        ] },
        json!({ "_type": "UMLClassDiagram", "_id": "D", "name": "Domain", "ownedViews": [
            box_view("UMLClassView", "vA", "A", (0, 0, 200, 120)),
            box_view("UMLClassView", "vB", "B", (400, 0, 150, 80)),
            box_view("UMLClassView", "vC", "C", (400, 200, 150, 80)),
            line("UMLAssociationView", "vS", Some("S"), "vB", "vA", "399:40;201:40"),
            line("UMLGeneralizationView", "vG", Some("G"), "vB", "vC", "475:81;475:199"),
            { "_type": "UMLNoteView", "_id": "vN", "left": 100, "top": 200, "width": 120, "height": 40, "text": "Lent for 4 weeks" },
            line("UMLNoteLinkView", "vL", None, "vN", "vA", "160:199;100:121")
        ] }),
    ])));
    let model = &imported.model;
    // The one UMLModel is the root.
    assert_eq!(model.get(model.root()).unwrap().name(), "Library");
    assert_eq!(model.get(named(model, "Item")).unwrap().owner(), Some(model.root()));
    assert!(matches!(kind(model, "Item"), ElementKind::Class(c) if c.is_abstract));
    let title = model.get(named(model, "title")).unwrap();
    assert_eq!(title.data().visibility, Visibility::Protected);
    let ElementKind::Attribute(count) = kind(model, "count") else { panic!() };
    assert!(count.is_static);
    assert_eq!(count.default_value, "0");
    let ElementKind::Parameter(to) = kind(model, "to") else { panic!() };
    assert_eq!(to.type_ref, Some(TypeRef::Element(named(model, "Member"))));
    let ElementKind::Operation(lend) = kind(model, "lend") else { panic!() };
    assert_eq!(lend.return_type, Some(TypeRef::Text("boolean".into())));
    assert_eq!(model.get(named(model, "Item")).unwrap().data().constraints, ["count >= 0"]);
    assert_eq!(model.get(named(model, "Person")).unwrap().data().stereotypes, ["entity"]);
    assert!(matches!(kind(model, "FREE"), ElementKind::EnumerationLiteral));

    let ElementKind::Association(borrows) = kind(model, "borrows") else { panic!() };
    assert_eq!(borrows.ends[0].participant, named(model, "Member"));
    assert_eq!(borrows.ends[0].aggregation, Aggregation::Shared);
    assert_eq!(borrows.ends[1].role, "items");
    assert_eq!(borrows.ends[1].navigability, Navigability::Navigable);
    assert_eq!(borrows.ends[1].multiplicity.unwrap().to_string(), "*");

    let diagram = named(model, "Domain");
    let view = model.view(diagram).unwrap();
    let box_of = |name: &str| {
        let element = named(model, name);
        view.presentations().iter().find(|p| p.element == Some(element)).unwrap()
    };
    // Moved to start at the margin.
    assert_eq!(box_of("Item").bounds().unwrap().x, 20.0);
    assert_eq!(box_of("Item").bounds().unwrap().y, 20.0);
    let Shape::Edge { source, target, .. } = &box_of("borrows").shape else { panic!() };
    assert_eq!((*source, *target), (box_of("Member").id, box_of("Item").id));
    let comments: Vec<_> =
        model.elements().filter(|e| matches!(e.kind(), ElementKind::Comment(_))).collect();
    let [comment] = comments[..] else { panic!("{comments:?}") };
    let ElementKind::Comment(note) = comment.kind() else { panic!() };
    assert_eq!(note.body, "Lent for 4 weeks");
    assert_eq!(note.annotated, [named(model, "Item")]);
    assert_eq!(view.presentations().len(), 7);
    assert!(imported.skipped.is_empty() && imported.failed.is_empty());
    assert_eq!(imported.lost_presentations, 0);
}

#[test]
fn use_cases_bring_actors_subjects_includes_and_extends() {
    let imported = import(project(json!([
        { "_type": "UMLActor", "_id": "A", "name": "Member", "ownedElements": [
            { "_type": "UMLAssociation", "_id": "S",
              "end1": { "_type": "UMLAssociationEnd", "_id": "S1", "reference": r("A") },
              "end2": { "_type": "UMLAssociationEnd", "_id": "S2", "reference": r("U") } }
        ] },
        { "_type": "UMLUseCase", "_id": "U", "name": "Borrow", "extensionPoints": [
            { "_type": "UMLExtensionPoint", "_id": "X", "name": "no card" }
        ], "ownedElements": [
            { "_type": "UMLInclude", "_id": "I", "source": r("U"), "target": r("V") }
        ] },
        { "_type": "UMLUseCase", "_id": "V", "name": "Check card" },
        { "_type": "UMLUseCase", "_id": "W", "name": "Get card", "ownedElements": [
            { "_type": "UMLExtend", "_id": "Y", "source": r("W"), "target": r("U"), "extensionLocations": [r("X")] }
        ] },
        { "_type": "UMLUseCaseSubject", "_id": "B", "name": "Lending" },
        { "_type": "UMLUseCaseDiagram", "_id": "D", "name": "Use cases", "ownedViews": [
            box_view("UMLUseCaseSubjectView", "vB", "B", (150, 20, 300, 400)),
            box_view("UMLActorView", "vA", "A", (40, 100, 60, 80)),
            box_view("UMLUseCaseView", "vU", "U", (200, 60, 160, 50)),
            box_view("UMLUseCaseView", "vV", "V", (200, 200, 160, 50)),
            box_view("UMLUseCaseView", "vW", "W", (200, 320, 160, 50)),
            line("UMLAssociationView", "vS", Some("S"), "vA", "vU", "101:130;199:90"),
            line("UMLIncludeView", "vI", Some("I"), "vU", "vV", "280:111;280:199"),
            line("UMLExtendView", "vY", Some("Y"), "vW", "vU", "250:319;250:111")
        ] },
    ])));
    let model = &imported.model;
    let ElementKind::Include(include) =
        model.elements().map(|e| e.kind()).find(|k| matches!(k, ElementKind::Include(_))).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (include.including, include.addition),
        (named(model, "Borrow"), named(model, "Check card"))
    );
    let ElementKind::Extend(extend) =
        model.elements().map(|e| e.kind()).find(|k| matches!(k, ElementKind::Extend(_))).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (extend.extension, extend.extended),
        (named(model, "Get card"), named(model, "Borrow"))
    );
    assert_eq!(extend.extension_points, [named(model, "no card")]);
    assert!(matches!(kind(model, "Lending"), ElementKind::SystemBoundary));
    let diagram = named(model, "Use cases");
    let ElementKind::Diagram(props) = kind(model, "Use cases") else { panic!() };
    assert_eq!(props.diagram, DiagramKind::UseCase);
    let view = model.view(diagram).unwrap();
    assert_eq!(view.presentations().len(), 8);
    // The boundary lies behind the use cases.
    assert_eq!(view.presentations()[0].element, Some(named(model, "Lending")));
    assert_eq!(imported.lost_presentations, 0);
}

#[test]
fn what_umlcraft_cannot_show_is_counted() {
    let imported = import(project(json!([
        class("A", "M", "Order", json!({ "ownedElements": [
            { "_type": "UMLStateMachine", "_id": "SM", "name": "States", "ownedElements": [
                { "_type": "UMLStatechartDiagram", "_id": "SD", "name": "States" }
            ] }
        ] })),
        { "_type": "UMLCollaboration", "_id": "C", "name": "Collaboration1", "ownedElements": [
            { "_type": "UMLInteraction", "_id": "I", "name": "Interaction1", "ownedElements": [
                { "_type": "UMLSequenceDiagram", "_id": "SQ", "name": "Ordering" }
            ] }
        ] },
    ])));
    let skipped: Vec<(&str, usize)> =
        imported.skipped.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    assert_eq!(
        skipped,
        [
            ("UMLCollaboration", 1),
            ("UMLSequenceDiagram", 1),
            ("UMLStateMachine", 1),
            ("UMLStatechartDiagram", 1)
        ]
    );
}

#[test]
fn several_models_become_packages() {
    let imported = import(json!({
        "_type": "Project", "_id": "P", "name": "Untitled",
        "ownedElements": [
            { "_type": "UMLModel", "_id": "M1", "name": "Analysis" },
            { "_type": "UMLModel", "_id": "M2", "name": "Design", "ownedElements": [
                { "_type": "UMLPackage", "_id": "K", "name": "orders" }
            ] }
        ]
    }));
    let model = &imported.model;
    assert!(matches!(kind(model, "Analysis"), ElementKind::Package));
    assert_eq!(model.get(named(model, "orders")).unwrap().owner(), Some(named(model, "Design")));
}

#[test]
fn older_files_write_navigability_as_a_flag() {
    let imported = import(project(json!([
        class("A", "M", "A", json!({})),
        class(
            "B",
            "M",
            "B",
            json!({ "ownedElements": [
            { "_type": "UMLAssociation", "_id": "S", "name": "ab",
              "end1": { "_type": "UMLAssociationEnd", "_id": "S1", "reference": r("A"), "navigable": false },
              "end2": { "_type": "UMLAssociationEnd", "_id": "S2", "reference": r("B") } }
        ] })
        ),
    ])));
    let ElementKind::Association(ab) = kind(&imported.model, "ab") else { panic!() };
    assert_eq!(ab.ends[0].navigability, Navigability::NonNavigable);
    assert_eq!(ab.ends[1].navigability, Navigability::Navigable);
}

#[test]
fn right_angled_lines_keep_where_they_meet_their_boxes() {
    let mut route = line(
        "UMLGeneralizationView",
        "vG",
        Some("G"),
        "vB",
        "vA",
        "275:200;275:150;100:150;100:101",
    );
    route["lineStyle"] = json!(0);
    let imported = import(project(json!([
        class("A", "M", "Base", json!({})),
        class(
            "B",
            "M",
            "Derived",
            json!({ "ownedElements": [
            { "_type": "UMLGeneralization", "_id": "G", "source": r("B"), "target": r("A") }
        ] })
        ),
        json!({ "_type": "UMLClassDiagram", "_id": "D", "name": "Main", "ownedViews": [
            box_view("UMLClassView", "vA", "A", (20, 20, 160, 80)),
            box_view("UMLClassView", "vB", "B", (200, 200, 150, 80)),
            route
        ] }),
    ])));
    let model = &imported.model;
    let view = model.view(named(model, "Main")).unwrap();
    let edge = view.presentations().iter().find(|p| matches!(p.shape, Shape::Edge { .. })).unwrap();
    assert_eq!(edge.style.line_shape, LineShape::RightAngle);
    let Shape::Edge { waypoints, source_anchor, target_anchor, .. } = &edge.shape else { panic!() };
    assert_eq!(waypoints, &[Point::new(275.0, 150.0), Point::new(100.0, 150.0)]);
    assert_eq!(*source_anchor, Some(Point::new(0.5, 0.0)));
    assert_eq!(*target_anchor, Some(Point::new(0.5, 1.0)));
}

#[test]
fn other_json_is_refused() {
    assert!(matches!(import_str("{\"_type\": \"UMLModel\"}"), Err(MdjError::NoProject)));
    assert!(matches!(import_str("not json"), Err(MdjError::Json(_))));
}

/// StarUML projects of one's own: every `.mdj` in the folder `UMLCRAFT_MDJ_DIR` imports and
/// keeps the rules every edit keeps.
#[test]
fn projects_in_a_folder_import() {
    let Some(folder) = std::env::var_os("UMLCRAFT_MDJ_DIR") else { return };
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdj")) {
            continue;
        }
        let imported = umlcraft_mdj::import(&path).unwrap();
        let broken = invariants::check(&imported.model, &ApproxMeasure);
        println!(
            "{}: {} elements, skipped {:?}, failed {:?}, lost {}",
            path.display(),
            imported.model.elements().count(),
            imported.skipped,
            imported.failed,
            imported.lost_presentations
        );
        assert!(broken.is_empty(), "{}: {broken:#?}", path.display());
    }
}
