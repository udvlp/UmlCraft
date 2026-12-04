//! CRUD matrices: use cases against entities, with what each does with each.

use super::*;

/// The skill's example: a matrix of a use case diagram against an ER diagram, a cell set and
/// read back, the group and total cells summing up.
#[test]
fn a_crud_matrix_sums_up_its_cells() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "use_case", "name": "Shop" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "useCase", "name": "Order" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "useCase", "name": "Pay" } },
            { "tool": "create_diagram", "arguments": { "kind": "entity_relationship", "name": "Tables" } },
            { "tool": "create_element", "arguments": { "diagram": "$3.diagram", "tool": "erEntity", "name": "Customer" } },
            { "tool": "create_element", "arguments": { "diagram": "$3.diagram", "tool": "erEntity", "name": "Invoice" } },
            { "tool": "create_diagram", "arguments": { "kind": "crud_matrix", "name": "CRUD", "add_to_axes": ["$0.diagram", "$3.diagram"] } },
            { "tool": "update_element", "arguments": { "id": "$6.diagram", "cells": [
                { "function": "$1.element", "data": "$4.element", "access": "R" },
                { "function": "$2.element", "data": "$5.element", "access": "cu" }
            ] } }
        ]),
    );
    let matrix = &r[6]["diagram"];
    let reply = run(&mut host, "get_diagram", json!({ "diagram": matrix }));
    assert_eq!(reply["rows"][0]["members"].as_array().unwrap().len(), 2);
    assert_eq!(reply["columns"][0]["name"], "Tables");
    assert_eq!(reply["cells"].as_array().unwrap().len(), 2);
    assert_eq!(reply["cells"][1]["access"], "CU");
    let svg = drawn_svg(&mut host, matrix);
    for text in ["Order", "Customer", "Total", ">CRU<"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }

    // A row goes off the axes; the use case stays in the model.
    run(
        &mut host,
        "update_element",
        json!({ "id": matrix, "remove_from_axes": [r[2]["element"]], "row_totals": false }),
    );
    let reply = run(&mut host, "get_diagram", json!({ "diagram": matrix }));
    assert_eq!(reply["rows"][0]["members"].as_array().unwrap().len(), 1);
    assert!(host.document().model().contains(r[2]["element"].diagram()));
    assert!(!drawn_svg(&mut host, matrix).contains(">CRU<"));
    assert!(
        refusal(&mut host, "update_element", json!({ "id": r[0]["diagram"], "row_totals": true }))
            .contains("only CRUD matrices")
    );
    assert!(refusal(
        &mut host,
        "update_element",
        json!({ "id": matrix, "cells": [{ "function": r[4]["element"], "data": r[1]["element"], "access": "R" }] })
    )
    .contains("no use case"));
}
