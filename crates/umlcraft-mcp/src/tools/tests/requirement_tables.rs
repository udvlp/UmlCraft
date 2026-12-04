//! Requirement tables: the requirements of a package in rows, computed from the model.

use super::*;

/// The skill's example: a table listing what a requirement diagram made, in the order and with
/// the columns asked for, whose rows can be selected and which offers no tools.
#[test]
fn a_requirement_table_lists_the_requirements() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "requirement", "name": "Shop" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "Checkout" } },
            { "tool": "update_element", "arguments": { "id": "$1.element", "identifier": "REQ-2", "text": "Customers can pay." } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "Catalog" } },
            { "tool": "update_element", "arguments": { "id": "$3.element", "identifier": "REQ-1", "text": "Customers can browse." } },
            { "tool": "create_diagram", "arguments": { "kind": "requirement_table", "name": "Shop requirements", "table_order": "id" } }
        ]),
    );
    let table = &r[5]["diagram"];
    let reply = run(&mut host, "get_diagram", json!({ "diagram": table }));
    let ids: Vec<&str> = reply["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["identifier"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["REQ-1", "REQ-2"]);
    assert_eq!(reply["element_tools"], json!([]));
    let svg = drawn_svg(&mut host, table);
    for text in ["REQ-1", "Catalog", "Customers can pay."] {
        assert!(svg.contains(text), "{text}: {svg}");
    }

    run(
        &mut host,
        "update_element",
        json!({ "id": table, "table_columns": ["id", "text"], "table_order": "name_descending" }),
    );
    let reply = run(&mut host, "get_diagram", json!({ "diagram": table }));
    let names: Vec<&str> =
        reply["rows"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Checkout", "Catalog"]);
    assert!(!drawn_svg(&mut host, table).contains(">Catalog<"));

    // A row is the requirement itself.
    run(&mut host, "open_diagram", json!({ "diagram": table }));
    let selected = run(&mut host, "select", json!({ "ids": [r[1]["element"]] }));
    assert_eq!(selected["selection"], json!([r[1]["element"]]));
    assert!(
        refusal(&mut host, "update_element", json!({ "id": r[0]["diagram"], "levels": 2 }))
            .contains("only requirement tables")
    );
}
