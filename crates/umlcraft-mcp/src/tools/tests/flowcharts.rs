//! Flowcharts: activity diagrams whose actions show flowchart symbols.

use super::*;
use umlcraft_model::FlowShape;
use umlcraft_notation::scene::Figure;

/// The example of the skill's reference, call for call: each step is an action with the
/// stereotype of its symbol, drawn as that symbol, and the decision's flows carry the answers.
#[test]
fn a_flowchart_is_drawn_as_the_skill_shows() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "flowchart", "name": "Login" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "initialNode" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "flowManualInput", "name": "Enter name and password" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "flowDecision", "name": "Valid?" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "flowDisplay", "name": "Show the start page" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$1.element", "target": "$2.element" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$2.element", "target": "$3.element" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$3.element", "target": "$4.element" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$3.element", "target": "$2.element" } },
            { "tool": "update_element", "arguments": { "id": "$7.element", "guard": "yes" } },
            { "tool": "update_element", "arguments": { "id": "$8.element", "guard": "no" } },
            { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
        ]),
    );
    let model = host.document().model();
    let input = model.get(id(&r[2]["element"]).parse().unwrap()).unwrap();
    assert_eq!(input.data().stereotypes, ["hand_inputting"]);
    let scene = drawn(&mut host, &r[0]["diagram"]);
    let figure = |reply: &Value| match scene
        .node(id(&reply["presentation"]).parse().unwrap())
        .unwrap()
        .figure
    {
        Figure::Flow(shape) => Some(shape),
        _ => None,
    };
    assert_eq!(figure(&r[2]), Some(FlowShape::ManualInput));
    assert_eq!(figure(&r[3]), Some(FlowShape::Decision));
    assert_eq!(figure(&r[4]), Some(FlowShape::Display));
    let svg = drawn_svg(&mut host, &r[0]["diagram"]);
    for text in ["[yes]", "[no]", "Valid?", "Enter name and"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }
}
