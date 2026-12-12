//! Communication diagrams: lifelines as boxes, links and numbered messages along them.

use super::*;

/// The example of the skill's reference, call for call: messages run along the links between
/// their lifelines (drawn where missing), numbered by order and by the message whose handling
/// sends them.
#[test]
fn a_communication_diagram_is_drawn_as_the_skill_shows() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "communication", "name": "Checkout" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "cart" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "order" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "stock" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "place()" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$2.element", "target": "$3.element", "name": "reserve(items)" } },
            { "tool": "update_element", "arguments": { "id": "$5.element", "activator": "$4.element" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "confirm()" } },
            { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
        ]),
    );
    let svg = drawn_svg(&mut host, &r[0]["diagram"]);
    for text in ["1: place()", "1.1: reserve(items)", "2: confirm()", "cart", "stock"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }
    // Two links: the second message from cart to order runs along the first one's.
    let model = host.document().model();
    let links = model.elements().filter(|e| matches!(e.kind(), ElementKind::Link(_))).count();
    assert_eq!(links, 2);
}

/// A message cannot be activated by itself, nor by a message it activates.
#[test]
fn an_activator_that_closes_a_cycle_is_refused() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "communication", "name": "C" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "a" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "b" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "one()" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$2.element", "target": "$1.element", "name": "two()" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "three()" } },
            { "tool": "update_element", "arguments": { "id": "$4.element", "activator": "$3.element" } },
            { "tool": "update_element", "arguments": { "id": "$5.element", "activator": "$4.element" } }
        ]),
    );
    let (one, three) = (&r[3]["element"], &r[5]["element"]);
    refusal(&mut host, "update_element", json!({ "id": one, "activator": one }));
    let why = refusal(&mut host, "update_element", json!({ "id": one, "activator": three }));
    assert!(why.contains("cycle"), "{why}");
    // Another activator, or none, is fine.
    run(&mut host, "update_element", json!({ "id": three, "activator": one }));
    run(&mut host, "update_element", json!({ "id": three, "activator": "" }));
}
