//! Requirement diagrams (SysML): requirements, test cases and the relations between them.

use super::*;

/// The example of the skill's reference, call for call: identifiers and texts are set, the
/// contained requirement moves into its container, and the boxes grow to hold the text.
#[test]
fn a_requirement_diagram_is_drawn_as_the_skill_shows() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "requirement", "name": "Shop" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "Checkout" } },
            { "tool": "update_element", "arguments": { "id": "$1.element", "identifier": "REQ-1", "text": "Customers can pay for the items in their cart." } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "Card payment" } },
            { "tool": "update_element", "arguments": { "id": "$3.element", "identifier": "REQ-1.1", "text": "Customers can pay by credit card." } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "containment", "source": "$1.element", "target": "$3.element" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "testCase", "name": "Pay by card" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "verify", "source": "$6.element", "target": "$3.element" } },
            { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
        ]),
    );
    assert_eq!(r[2]["identifier"], "REQ-1");
    assert_eq!(r[2]["text"], "Customers can pay for the items in their cart.");
    let (checkout, card) = (id(&r[1]["element"]), id(&r[3]["element"]));
    let model = host.document().model();
    let card_id: Id = card.parse().unwrap();
    assert_eq!(model.get(card_id).unwrap().owner(), Some(checkout.parse().unwrap()));
    let verify = model.get(id(&r[7]["element"]).parse().unwrap()).unwrap();
    assert_eq!(verify.data().stereotypes, ["verify"]);
    let svg = drawn_svg(&mut host, &r[0]["diagram"]);
    for text in [">req<", "[package] [Shop]", "Id = REQ-1", "Id = REQ-1.1", "testCase", "verify"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }
    // The text is broken into lines: the box is higher than one of a short text.
    let scene = drawn(&mut host, &r[0]["diagram"]);
    let rect =
        |reply: &Value| scene.node(id(&reply["presentation"]).parse().unwrap()).unwrap().rect;
    let (checkout, test) = (rect(&r[1]), rect(&r[6]));
    assert!(checkout.height > test.height + 15.0, "{checkout:?} {test:?}");
}

/// Each relation runs as SysML has it; the other way round, or to what has no identifier, is
/// refused with a message.
#[test]
fn requirement_relations_keep_their_direction() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "requirement", "name": "R" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "A" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "testCase", "name": "T" } }
        ]),
    );
    let d = id(&r[0]["diagram"]);
    let (a, t) = (&r[1]["element"], &r[2]["element"]);
    let why = refusal(
        &mut host,
        "connect",
        json!({ "diagram": d, "tool": "verify", "source": a, "target": t }),
    );
    assert!(why.contains("verify"), "{why}");
    run(&mut host, "connect", json!({ "diagram": d, "tool": "verify", "source": t, "target": a }));
    let why = refusal(&mut host, "update_element", json!({ "id": t, "text": "x" }));
    assert!(why.contains("take `text`"), "{why}");
    let shown = run(&mut host, "update_element", json!({ "id": t, "identifier": " TC-1 " }));
    assert_eq!(shown["identifier"], "TC-1");
    let d = run(&mut host, "create_diagram", json!({ "kind": "class", "name": "C" }));
    let c = run(&mut host, "create_element", json!({ "diagram": d["diagram"], "tool": "class" }));
    let why =
        refusal(&mut host, "update_element", json!({ "id": c["element"], "identifier": "1" }));
    assert_eq!(why, "a class has no `identifier`");
}
