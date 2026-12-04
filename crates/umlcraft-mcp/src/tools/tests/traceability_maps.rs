//! Traceability maps: what an element depends on and what depends on it.

use super::*;

/// The skill's example: a requirement satisfied by a class and verified by a test case, the
/// class realizing an interface; the map of the class shows both sides.
#[test]
fn a_traceability_map_follows_the_relationships() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "requirement", "name": "Reqs" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "Fast checkout" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "testCase", "name": "Checkout under load" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "verify", "source": "$2.element", "target": "$1.element" } },
            { "tool": "create_diagram", "arguments": { "kind": "class", "name": "Shop" } },
            { "tool": "create_element", "arguments": { "diagram": "$4.diagram", "tool": "class", "name": "Cart" } },
            { "tool": "create_element", "arguments": { "diagram": "$4.diagram", "tool": "interface", "name": "Checkout" } },
            { "tool": "connect", "arguments": { "diagram": "$4.diagram", "tool": "realization", "source": "$5.element", "target": "$6.element" } },
            { "tool": "show_element", "arguments": { "diagram": "$0.diagram", "element": "$5.element" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "satisfy", "source": "$5.element", "target": "$1.element" } },
            { "tool": "create_diagram", "arguments": { "kind": "traceability_map", "name": "Cart trace", "root": "$5.element" } }
        ]),
    );
    let map = &r[10]["diagram"];
    let reply = run(&mut host, "get_diagram", json!({ "diagram": map }));
    let topics = reply["topics"].as_array().unwrap();
    let topic = |name: &str| topics.iter().find(|t| t["name"] == name).cloned();
    assert_eq!(topics[0]["name"], "Cart");
    assert_eq!(topic("Checkout").unwrap()["side"], "depends_on");
    assert_eq!(topic("Fast checkout").unwrap()["relation"], "satisfy");
    assert_eq!(topic("Fast checkout").unwrap()["side"], "depends_on");
    // What depends on the class's requirement is no business of the class's map.
    assert!(topic("Checkout under load").is_none());
    // From the requirement: the class satisfying it and the test case verifying it.
    run(&mut host, "update_element", json!({ "id": map, "root": r[1]["element"], "depth": 2 }));
    let reply = run(&mut host, "get_diagram", json!({ "diagram": map }));
    let topics = reply["topics"].as_array().unwrap();
    let test = topics.iter().find(|t| t["name"] == "Checkout under load").unwrap();
    assert_eq!(test["side"], "depended_on_by");
    assert_eq!(test["level"], 1);
    assert_eq!(test["relation"], "verify");
    // The class's interface is what the class depends on, not what depends on the requirement.
    assert!(!topics.iter().any(|t| t["name"] == "Checkout"));
    let svg = drawn_svg(&mut host, map);
    for text in ["Cart", "Checkout under load", "Fast checkout", "satisfy", "verify"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }
    assert!(
        refusal(&mut host, "update_element", json!({ "id": map, "root": r[4]["diagram"] }))
            .contains("cannot start at")
    );
    assert!(
        refusal(&mut host, "update_element", json!({ "id": r[4]["diagram"], "depth": 2 }))
            .contains("only traceability maps")
    );
}
