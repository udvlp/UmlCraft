//! Data flow diagrams: processes, external entities, data stores and the data between them.

use super::*;

/// The example of the skill's reference, call for call, then a detail diagram, Gane and
/// Sarson's notation and a flow that is refused.
#[test]
fn a_data_flow_diagram_is_drawn_as_the_skill_shows() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "data_flow", "name": "Withdrawal" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "externalEntity", "name": "Customer" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "dfdProcess", "name": "Check card" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "dfdProcess", "name": "Pay out" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "dataStore", "name": "Account" } },
            { "tool": "update_element", "arguments": { "id": "$2.element", "identifier": "1" } },
            { "tool": "update_element", "arguments": { "id": "$3.element", "identifier": "2" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$1.element", "target": "$2.element", "name": "Card, PIN" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$2.element", "target": "$3.element", "name": "Card OK" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$4.element", "target": "$3.element", "name": "Balance" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$3.element", "target": "$1.element", "name": "Money" } },
            { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } },
            { "tool": "create_diagram", "arguments": { "kind": "data_flow", "name": "1. Check card", "dfd_notation": "gane_sarson" } },
            { "tool": "update_element", "arguments": { "id": "$2.element", "detail": "$12.diagram", "operation": "ATM" } },
            { "tool": "update_element", "arguments": { "id": "$10.element", "both_ways": true } }
        ]),
    );
    let svg = drawn_svg(&mut host, &r[0]["diagram"]);
    for text in ["Customer", "Check card", "Account", "Card, PIN", "Money", ">1<", ">2<"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }
    assert_eq!(r[13]["detail"], r[12]["diagram"]);
    assert_eq!(r[13]["operation"], "ATM");
    assert_eq!(r[14]["both_ways"], true);
    let model = host.document().model();
    let detail = r[12]["diagram"].diagram();
    assert_eq!(
        umlcraft_notation::dfd::notation(model, detail),
        umlcraft_model::DfdNotation::GaneSarson
    );
    // Data reaches a store only through a process.
    let refused = refusal(
        &mut host,
        "connect",
        json!({ "diagram": r[0]["diagram"], "tool": "dataFlow", "source": r[1]["element"], "target": r[4]["element"] }),
    );
    assert!(!refused.is_empty());
}
