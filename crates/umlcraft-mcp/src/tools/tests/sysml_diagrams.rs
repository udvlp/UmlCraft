//! SysML's diagrams of blocks and those it takes from UML.

use super::*;

/// Runs example `n` of the skill's reference, call for call.
fn example(host: &mut Headless, n: usize) -> Vec<Value> {
    let reference = include_str!("../../../skills/uml-modeling/references/sysml-block-diagrams.md");
    let example = reference.split("```json").nth(n).unwrap().split("```").next().unwrap();
    let example: Value = serde_json::from_str(example).unwrap();
    build(host, example["calls"].clone())
}

fn has(host: &mut Headless, diagram: &Value, texts: &[&str]) {
    let svg = drawn_svg(host, diagram);
    for text in texts {
        assert!(svg.contains(text), "{text}: {svg}");
    }
}

#[test]
fn activities_are_drawn_as_the_skill_shows() {
    let mut host = Headless::new();
    let r = example(&mut host, 1);
    let texts = [
        ">act<",
        "[activity] Brake [Brake]",
        "allocate",
        "controlOperator",
        "overwrite",
        "{rate=50/s}",
        "{probability=0.9}",
        "{probability=0.1}",
        "continuous",
    ];
    has(&mut host, &r[0]["diagram"], &texts);
    assert!(host.document().model().check().is_ok());
    // Only what flows has a rate, and only flows a probability.
    let partition = &r[1]["element"];
    for key in ["rate", "probability"] {
        refusal(&mut host, "update_element", json!({ "id": partition, key: "1" }));
    }
}

#[test]
fn diagrams_taken_from_uml_get_sysmls_header() {
    let mut host = Headless::new();
    for (kind, header) in [
        ("use_case", "[package] [D]"),
        ("state_machine", "[stateMachine] D [D]"),
        ("activity", "[activity] D [D]"),
    ] {
        let d = run(&mut host, "create_diagram", json!({ "kind": kind, "name": "D" }));
        let d = d["diagram"].clone();
        assert!(!drawn_svg(&mut host, &d).contains(header), "{kind} is UML's");
        run(&mut host, "update_element", json!({ "id": d, "sysml": true }));
        has(&mut host, &d, &[header]);
        run(&mut host, "update_element", json!({ "id": d, "sysml": false }));
        assert!(!drawn_svg(&mut host, &d).contains(header), "{kind} is UML's again");
    }
    // A sequence diagram's frame comes with its first lifeline.
    let d =
        run(&mut host, "create_diagram", json!({ "kind": "sequence", "name": "D", "sysml": true }));
    let d = d["diagram"].clone();
    run(&mut host, "create_element", json!({ "diagram": d, "tool": "lifeline", "name": "a" }));
    has(&mut host, &d, &[">sd<", "[interaction] D [D]"]);
    // The frame is as wide as its header, however little is in it.
    let scene = drawn(&mut host, &d);
    let frame = scene.nodes.iter().find(|n| matches!(n.figure, scene::Figure::Frame { .. }));
    let frame = frame.expect("a frame");
    let scene::Figure::Frame { tab } = frame.figure else { unreachable!() };
    assert!(tab.right() < frame.rect.right());
    refusal(&mut host, "create_diagram", json!({ "kind": "class", "name": "C", "sysml": true }));
}

#[test]
fn block_diagrams_are_drawn_as_the_skill_shows() {
    let mut host = Headless::new();
    let r = example(&mut host, 2);
    has(
        &mut host,
        &r[0]["diagram"],
        &[">bdd<", "[package] [Vehicle]", "constraints", "{F = m * a}", "parameters", ">m<"],
    );
    has(&mut host, &r[7]["diagram"], &[">ibd<", "[block] Car [Drive]", "engine : Engine"]);
    has(
        &mut host,
        &r[12]["diagram"],
        &[">par<", "[block] Car [Motion]", "law : Newton", "{F = m * a}", "equal"],
    );
    // Parts belong to the block whose inside is drawn.
    let model = host.document().model();
    let element = |i: usize| model.get(id(&r[i]["element"]).parse().unwrap()).unwrap();
    for part in [8, 10, 13, 14] {
        assert_eq!(element(part).owner(), Some(element(1).id()));
    }
    assert!(model.check().is_ok());
}
