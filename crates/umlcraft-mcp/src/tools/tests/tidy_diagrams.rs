use std::collections::HashSet;

use super::*;

/// The nodes of `diagram` as drawn that tidying keeps apart: not the frame, nothing on a border,
/// nothing inside another one.
fn loose_nodes(host: &mut Headless, diagram: Id) -> Vec<(Id, Rect)> {
    let (doc, measure) = host.parts();
    let model = doc.model();
    let scene = scene::build(model, diagram, &Preview::default(), measure);
    let borne = composite::borne_nodes(model, diagram);
    let nodes: Vec<(Id, Rect)> = scene
        .nodes
        .iter()
        .filter(|n| {
            !borne.contains_key(&n.id)
                && !matches!(n.figure, Figure::Port { .. } | Figure::Frame { .. })
                && model.view(diagram).and_then(|v| v.get(n.id)).is_some_and(|p| {
                    p.element != Some(diagram) && matches!(p.shape, Shape::Node { .. })
                })
        })
        .map(|n| (n.id, n.rect))
        .collect();
    let inside: HashSet<Id> = nodes
        .iter()
        .flat_map(|&(c, _)| {
            scene::with_contents(model, &scene, &[c]).into_iter().filter(move |&i| i != c)
        })
        .collect();
    nodes.into_iter().filter(|(id, _)| !inside.contains(id)).collect()
}

fn overlaps(nodes: &[(Id, Rect)]) -> usize {
    let mut count = 0;
    for (i, (_, a)) in nodes.iter().enumerate() {
        for (_, b) in &nodes[i + 1..] {
            if a.x < b.right() - 0.5
                && b.x < a.right() - 0.5
                && a.y < b.bottom() - 0.5
                && b.y < a.bottom() - 0.5
            {
                count += 1;
            }
        }
    }
    count
}

/// Every diagram of the sample that can be tidied, as it comes and arranged: tidying it leaves
/// no node on top of another one that was not before, and tidying it again moves nothing.
#[test]
fn tidying_the_sample_overlaps_nothing_and_settles() {
    let mut host = Headless::new();
    run(&mut host, "new_document", json!({ "sample": true }));
    let diagrams: Vec<(Id, DiagramKind)> = {
        let model = host.document().model();
        model
            .views()
            .map(|(d, _)| d)
            .filter_map(|d| Some((d, model.diagram_kind(d)?)))
            .filter(|&(_, k)| tidy::can_tidy(k))
            .collect()
    };
    assert!(diagrams.len() > 10);
    for arranged in [false, true] {
        for &(d, kind) in &diagrams {
            if arranged && layout::can_arrange(kind) {
                run(&mut host, "arrange_diagram", json!({ "diagram": d.to_string() }));
            }
            let before = overlaps(&loose_nodes(&mut host, d));
            run(&mut host, "tidy_diagram", json!({ "diagram": d.to_string() }));
            let nodes = loose_nodes(&mut host, d);
            assert!(overlaps(&nodes) <= before, "{kind:?} arranged {arranged}");
            let again = run(&mut host, "tidy_diagram", json!({ "diagram": d.to_string() }));
            assert_eq!(again["moved"], 0, "{kind:?} arranged {arranged}");
        }
    }
}

/// Classes drawn a little off line up on the grid: Order and Customer by their tops, Order and
/// Item, joined by a line, by their left sides.
#[test]
fn tidying_lines_up_what_is_almost_lined_up() {
    let mut host = Headless::new();
    let d = run(&mut host, "create_diagram", json!({ "kind": "class", "name": "Shop" }));
    let d = id(&d["diagram"]);
    let mut nodes = Vec::new();
    for (name, x, y) in [("Order", 103.0, 97.0), ("Customer", 335.0, 104.0), ("Item", 110.0, 260.0)]
    {
        let c = run(
            &mut host,
            "create_element",
            json!({ "diagram": d, "tool": "class", "name": name }),
        );
        run(
            &mut host,
            "move_node",
            json!({ "diagram": d, "node": c["presentation"], "x": x, "y": y }),
        );
        nodes.push(id(&c["presentation"]));
    }
    run(
        &mut host,
        "connect",
        json!({ "diagram": d, "tool": "association", "source": nodes[0], "target": nodes[2] }),
    );
    run(&mut host, "tidy_diagram", json!({ "diagram": d }));
    let model = host.document().model();
    let view = model.view(Id::from_str(&d).unwrap()).unwrap();
    let r = |p: &str| view.get(Id::from_str(p).unwrap()).unwrap().bounds().unwrap();
    let (order, customer, item) = (r(&nodes[0]), r(&nodes[1]), r(&nodes[2]));
    // Order and Customer share their top; Item stands below Order, lined up on the left.
    assert_eq!(order.y, customer.y);
    assert_eq!(order.x, item.x, "{order:?} {item:?}");
    for v in [order.x, order.y, customer.x, customer.y] {
        assert_eq!(v % tidy::GRID, 0.0, "{order:?} {customer:?}");
    }
}
