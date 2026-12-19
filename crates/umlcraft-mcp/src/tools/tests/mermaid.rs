//! `import_mermaid` with an example of each kind of diagram it reads. With the environment
//! variable `UMLCRAFT_MERMAID_PNG` set to a folder, the diagrams are also drawn there.

use super::*;

pub(super) const CLASS: &str = r#"---
title: Animals
---
classDiagram
    direction TB
    Animal <|-- Duck
    Animal <|-- Fish
    Animal "1" o-- "*" Pond : lives in
    Animal : +int age
    Animal : +String gender
    Animal: +isMammal() bool
    Animal: +mate()
    class Duck{
        +String beakColor
        +swim()
        +quack()
    }
    class Fish{
        -int sizeInFeet
        -canEat()
    }
    class Swimmer {
        <<interface>>
        +swim()*
    }
    Duck ..|> Swimmer
    class Color {
        <<enumeration>>
        RED
        GREEN
    }
    Duck --> Color
    note for Duck "can fly<br>can swim"
    style Duck fill:#f9f
    Bar ()-- Foo
"#;

const STATE: &str = "stateDiagram-v2
    [*] --> Still
    Still --> [*]
    Still --> Moving : push
    Moving --> Still
    Moving --> Crash
    Crash --> [*]
    state Moving {
        [*] --> Slow
        Slow --> Fast : speed up
        Fast --> Slow
    }
    state check <<choice>>
    Crash --> check
    check --> Still : if repaired
    note right of Crash : expensive
";

pub(super) const SEQUENCE: &str = "sequenceDiagram
    autonumber
    participant A as Alice
    actor B as Bob
    A->>+B: hello(name)
    B-->>-A: hi
    alt is sick
        B->>A: Not so good
    else is well
        B->>A: Feeling fresh
        loop every minute
            A->>B: ping
        end
    end
    opt extra
        A-)B: bye
    end
    Note right of B: done
";

const ER: &str = r#"erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE-ITEM : contains
    CUSTOMER }|..|{ DELIVERY-ADDRESS : uses
    CUSTOMER {
        int id PK
        string name "full name"
    }
    ORDER {
        int number PK
        int customerId FK
    }
"#;

const FLOWCHART: &str = "flowchart LR
    A([Start]) --> B{Is it?}
    B -->|Yes| C[OK]
    C --> D[[Rethink]]
    D --> B
    B -- No ----> E[(Log)]
    subgraph one
        E --> F>End]
    end
    classDef green fill:#9f6
";

const MINDMAP: &str = "mindmap
  root((mindmap))
    Origins
      Long history
      ::icon(fa fa-book)
      Popularisation
    Research
      On effectiveness
";

fn import(host: &mut Headless, text: &str) -> Value {
    run(host, "import_mermaid", json!({ "text": text }))
}

fn draw(host: &mut Headless, reply: &Value) {
    let Some(dir) = std::env::var_os("UMLCRAFT_MERMAID_PNG") else { return };
    for d in reply["diagrams"].as_array().unwrap() {
        let image =
            call(host, &Access::default(), "render_diagram", &json!({ "diagram": d["diagram"] }));
        if let Content::Image(png) = &image.content[0] {
            let (kind, name) = (d["kind"].as_str().unwrap(), d["name"].as_str().unwrap());
            let file = std::path::Path::new(&dir).join(format!("{kind}-{name}.png"));
            std::fs::write(file, png).unwrap();
        }
    }
}

/// The names of what diagram `d` shows, by kind.
fn shown(host: &mut Headless, d: &Value) -> Value {
    run(host, "get_diagram", json!({ "diagram": d["diagram"] }))
}

fn names(diagram: &Value, key: &str, kind: &str) -> Vec<String> {
    diagram[key]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == kind)
        .map(|n| n["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn find(model: &Model, name: &str) -> Option<Id> {
    model.elements().find(|e| e.name() == name && e.kind().as_diagram().is_none()).map(|e| e.id())
}

fn checked(host: &Headless) {
    let problems =
        umlcraft_notation::invariants::check(host.document().model(), &ApproxMeasureForTests);
    assert!(problems.is_empty(), "{problems:?}");
}

use umlcraft_notation::scene::ApproxMeasure as ApproxMeasureForTests;

#[test]
fn class_diagrams_bring_members_relations_and_notes() {
    let mut host = Headless::new();
    let reply = import(&mut host, CLASS);
    draw(&mut host, &reply);
    assert_eq!(reply["failed"], json!([]), "{reply}");
    let skipped: Vec<&str> =
        reply["skipped"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["Bar ()-- Foo"]);
    let d = &reply["diagrams"][0];
    assert_eq!(d["name"], "Animals");
    let diagram = shown(&mut host, d);
    assert_eq!(names(&diagram, "nodes", "class"), ["Animal", "Duck", "Fish", "Pond"]);
    assert_eq!(names(&diagram, "nodes", "interface"), ["Swimmer"]);
    assert_eq!(names(&diagram, "nodes", "enumeration"), ["Color"]);
    let kinds: Vec<&str> =
        diagram["lines"].as_array().unwrap().iter().map(|l| l["kind"].as_str().unwrap()).collect();
    let count = |k: &str| kinds.iter().filter(|&&x| x == k).count();
    assert_eq!(
        (count("generalization"), count("association"), count("realization")),
        (2, 2, 1),
        "{kinds:?}"
    );
    let model = host.document().model();
    let duck = find(model, "Duck").unwrap();
    let members: Vec<String> =
        model.children(duck).iter().map(|&m| member::member_text(model, m)).collect();
    assert_eq!(members, ["+ beakColor : String", "+ swim()", "+ quack()"]);
    checked(&host);
}

#[test]
fn state_machines_nest_their_composite_states() {
    let mut host = Headless::new();
    let reply = import(&mut host, STATE);
    draw(&mut host, &reply);
    assert_eq!(reply["failed"], json!([]), "{reply}");
    assert_eq!(reply["skipped"], json!([]), "{reply}");
    let model = host.document().model();
    let moving = find(model, "Moving").unwrap();
    let inner: Vec<&str> = model
        .children(moving)
        .iter()
        .filter_map(|&c| model.get(c))
        .map(|e| e.name())
        .filter(|n| !n.is_empty())
        .collect();
    assert_eq!(inner, ["Slow", "Fast"]);
    let diagram = shown(&mut host, &reply["diagrams"][0]);
    // A substate is drawn in front of its composite state.
    let order: Vec<&str> =
        diagram["nodes"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect();
    let at = |n: &str| order.iter().position(|&o| o == n).unwrap();
    assert!(at("Moving") < at("Slow") && at("Moving") < at("Fast"), "{order:?}");
    checked(&host);
}

#[test]
fn sequence_diagrams_put_messages_into_their_operands() {
    let mut host = Headless::new();
    let reply = import(&mut host, SEQUENCE);
    draw(&mut host, &reply);
    assert_eq!(reply["failed"], json!([]), "{reply}");
    let diagram = shown(&mut host, &reply["diagrams"][0]);
    let fragments: Vec<Value> = diagram["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "combinedFragment")
        .cloned()
        .collect();
    assert_eq!(fragments.len(), 3, "{diagram}");
    let model = host.document().model();
    // The `else` operand holds its message and the loop.
    let alt = model
        .elements()
        .find(|e| matches!(e.kind(), ElementKind::CombinedFragment(p) if p.operator == InteractionOperator::Alt))
        .unwrap();
    let operands = model.children(alt.id());
    assert_eq!(operands.len(), 2);
    let held = |o: Id| -> Vec<String> {
        model
            .children(o)
            .iter()
            .filter_map(|&c| model.get(c))
            .map(|e| e.kind().type_name().to_owned())
            .collect()
    };
    assert_eq!(held(operands[0]), ["message"], "{:?}", held(operands[0]));
    assert_eq!(held(operands[1]), ["message", "combinedFragment"], "{:?}", held(operands[1]));
    checked(&host);
}

#[test]
fn er_diagrams_draw_crows_feet() {
    let mut host = Headless::new();
    let reply = import(&mut host, ER);
    draw(&mut host, &reply);
    assert_eq!(reply["failed"], json!([]), "{reply}");
    let diagram = shown(&mut host, &reply["diagrams"][0]);
    assert_eq!(
        names(&diagram, "nodes", "erEntity"),
        ["CUSTOMER", "ORDER", "LINE-ITEM", "DELIVERY-ADDRESS"]
    );
    checked(&host);
}

#[test]
fn flowcharts_keep_shapes_and_labels() {
    let mut host = Headless::new();
    let reply = import(&mut host, FLOWCHART);
    draw(&mut host, &reply);
    assert_eq!(reply["failed"], json!([]), "{reply}");
    let skipped: Vec<&str> =
        reply["skipped"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["subgraph one"]);
    let diagram = shown(&mut host, &reply["diagrams"][0]);
    assert_eq!(diagram["lines"].as_array().unwrap().len(), 6, "{diagram}");
    checked(&host);
}

#[test]
fn mind_maps_follow_the_indentation() {
    let mut host = Headless::new();
    let reply = import(&mut host, MINDMAP);
    draw(&mut host, &reply);
    assert_eq!(reply["failed"], json!([]), "{reply}");
    let diagram = shown(&mut host, &reply["diagrams"][0]);
    let nodes = diagram["nodes"].as_array().unwrap();
    let level = |name: &str| nodes.iter().find(|n| n["name"] == name).unwrap()["level"].clone();
    assert_eq!(nodes.iter().find(|n| n["central"] == true).unwrap()["name"], "mindmap");
    assert_eq!(
        (level("Origins"), level("Long history"), level("Research")),
        (json!(1), json!(2), json!(1))
    );
    checked(&host);
}

#[test]
fn markdown_brings_each_block_and_one_undo_takes_all() {
    let mut host = Headless::new();
    let text = format!("# Notes\n\n```mermaid\n{CLASS}```\n\nText.\n\n```mermaid\n{MINDMAP}```\n");
    let reply = import(&mut host, &text);
    assert_eq!(reply["diagrams"].as_array().unwrap().len(), 2, "{reply}");
    // The lines are counted in the Markdown file.
    assert_eq!(reply["skipped"][0]["line"], 38, "{reply}");
    run(&mut host, "undo", json!({}));
    assert_eq!(find(host.document().model(), "Animal"), None);
    let refused = refusal(&mut host, "import_mermaid", json!({ "text": "pie\n  \"a\" : 1" }));
    assert!(refused.contains("pie"), "{refused}");
}

const REQUIREMENTS: &str = r#"requirementDiagram

    requirement test_req {
    id: 1
    text: the test text.
    risk: high
    verifymethod: test
    }

    functionalRequirement test_req2 {
    id: 1.1
    text: the second test text.
    risk: low
    verifymethod: inspection
    }

    designConstraint test_req6 {
    id: 1.5
    text: the sixth test text.
    risk: medium
    verifymethod: analysis
    }

    element test_entity {
    type: simulation
    }

    element test_entity2 {
    type: word doc
    docRef: reqs/test_entity
    }

    test_entity - satisfies -> test_req2
    test_req - traces -> test_req2
    test_req - contains -> test_req6
    test_entity2 - verifies -> test_req
    test_req <- copies - test_entity2
"#;

#[test]
fn requirement_diagrams_keep_ids_texts_and_relations() {
    let mut host = Headless::new();
    let reply = import(&mut host, REQUIREMENTS);
    draw(&mut host, &reply);
    assert_eq!(reply["failed"], json!([]), "{reply}");
    // SysML copies only requirements.
    assert_eq!(
        reply["skipped"],
        json!([{ "line": 37, "text": "test_req <- copies - test_entity2" }])
    );
    let diagram = shown(&mut host, &reply["diagrams"][0]);
    assert_eq!(names(&diagram, "nodes", "requirement"), ["test_req", "test_req2", "test_req6"]);
    assert_eq!(names(&diagram, "nodes", "testCase"), ["test_entity2"]);
    assert_eq!(names(&diagram, "nodes", "class"), ["test_entity"]);
    let model = host.document().model();
    let req = model.get(find(model, "test_req2").unwrap()).unwrap();
    let ElementKind::Requirement(props) = req.kind() else { panic!("{req:?}") };
    assert_eq!((props.identifier.as_str(), props.text.as_str()), ("1.1", "the second test text."));
    assert_eq!(req.data().stereotypes, ["functionalRequirement"]);
    assert_eq!(req.data().documentation, "risk: low\nverifymethod: inspection");
    // `contains` moves the contained requirement into its container.
    let six = model.get(find(model, "test_req6").unwrap()).unwrap();
    assert_eq!(six.owner(), find(model, "test_req"));
    let entity = model.get(find(model, "test_entity2").unwrap()).unwrap();
    assert_eq!(entity.data().documentation, "type: word doc\ndocref: reqs/test_entity");
    let lines = diagram["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 4, "{lines:?}");
    checked(&host);
}
