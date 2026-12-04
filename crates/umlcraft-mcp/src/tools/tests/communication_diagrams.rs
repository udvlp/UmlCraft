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
