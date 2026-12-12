//! Mind maps: topics branching off a central topic, floating topics and links.

use super::*;

/// The skill's example: a central topic with main topics on both sides, a subtopic, a
/// floating topic and a link, read back and drawn.
#[test]
fn a_mind_map_lays_out_its_topics() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "mind_map", "name": "Release" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Features" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Risks", "side": "left" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Export", "parent": "$1.element" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Ideas", "floating": true, "x": 100, "y": 600 } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "topicLink", "source": "$3.element", "target": "$2.element" } }
        ]),
    );
    let map = &r[0]["diagram"];
    let central = &r[0]["central"];
    let reply = run(&mut host, "get_diagram", json!({ "diagram": map }));
    let nodes = reply["nodes"].as_array().unwrap();
    let node = |name: &str| nodes.iter().find(|n| n["name"] == name).unwrap().clone();
    assert_eq!(node("Release")["central"], true);
    assert_eq!(&node("Release")["presentation"], central);
    assert_eq!(node("Features")["side"], "right");
    assert_eq!(node("Risks")["side"], "left");
    assert_eq!(node("Export")["level"], 2);
    assert_eq!(node("Ideas")["floating"], true);
    // Main topics stand 40 beside the central topic, subtopics 20 beside their parent.
    let x = |n: &Value, k: &str| n["bounds"][k].as_f64().unwrap();
    let (c, f, e, risks) = (node("Release"), node("Features"), node("Export"), node("Risks"));
    assert!((x(&f, "x") - (x(&c, "x") + x(&c, "width") + 40.0)).abs() < 0.01);
    assert!((x(&e, "x") - (x(&f, "x") + x(&f, "width") + 20.0)).abs() < 0.01);
    assert!((x(&risks, "x") + x(&risks, "width") - (x(&c, "x") - 40.0)).abs() < 0.01);
    assert_eq!(x(&node("Ideas"), "x"), 100.0);
    assert_eq!(reply["lines"][0]["kind"], "topicLink");
    assert!(reply["element_tools"].as_array().unwrap().contains(&json!("topic")));
    let svg = drawn_svg(&mut host, map);
    for text in ["Release", "Features", "Risks", "Export", "Ideas"] {
        assert!(svg.contains(text), "{text}: {svg}");
    }

    // Folding hides the subtopic; moving a topic takes its subtopics along.
    run(
        &mut host,
        "update_element",
        json!({ "id": r[1]["element"], "folded": true, "cloud": true }),
    );
    let reply = run(&mut host, "get_diagram", json!({ "diagram": map }));
    let nodes = reply["nodes"].as_array().unwrap();
    let export = nodes.iter().find(|n| n["name"] == "Export").unwrap();
    assert_eq!(export["hidden"], true);
    assert!(!drawn_svg(&mut host, map).contains("Export"));
    run(
        &mut host,
        "update_element",
        json!({ "id": r[1]["element"], "parent": r[2]["element"], "folded": false }),
    );
    let reply = run(&mut host, "get_diagram", json!({ "diagram": map }));
    let nodes = reply["nodes"].as_array().unwrap();
    let export = nodes.iter().find(|n| n["name"] == "Export").unwrap();
    assert_eq!(export["level"], 3);
    assert_eq!(export["side"], "left");

    // The central topic stays; a topic goes with its subtopics.
    assert!(refusal(&mut host, "delete_element", json!({ "id": central })).contains("central"));
    run(&mut host, "delete_element", json!({ "id": r[2]["element"] }));
    let reply = run(&mut host, "get_diagram", json!({ "diagram": map }));
    let names: Vec<&str> =
        reply["nodes"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect();
    assert_eq!(names, ["Release", "Ideas"]);
}

/// `create_element` sets folding, cloud and color as `update_element` does, on floating topics
/// too.
#[test]
fn a_new_topic_takes_folding_cloud_and_color() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "mind_map", "name": "Release" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Features", "folded": true, "cloud": true, "color": "#336699" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Ideas", "floating": true, "x": 100, "y": 600, "folded": true, "cloud": true, "color": "#996633" } }
        ]),
    );
    let reply = run(&mut host, "get_diagram", json!({ "diagram": r[0]["diagram"] }));
    let nodes = reply["nodes"].as_array().unwrap();
    let node = |name: &str| nodes.iter().find(|n| n["name"] == name).unwrap().clone();
    for name in ["Features", "Ideas"] {
        assert_eq!(node(name)["folded"], true, "{name}");
        assert_eq!(node(name)["cloud"], true, "{name}");
    }
    assert_eq!(node("Features")["color"], "#336699");
    let model = host.document().model();
    let view = model.view(r[0]["diagram"].diagram()).unwrap();
    let ideas = view.get(r[2]["element"].diagram()).unwrap();
    assert_eq!(ideas.style.stroke.map(|c| c.to_string()).as_deref(), Some("#996633"));
}

/// A topic's place (`parent`, `index`, `side`, `floating`) on another element, such as a
/// comment on the mind map, is refused, as its looks are, not ignored.
#[test]
fn topic_places_are_for_topics_only() {
    let mut host = Headless::new();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "mind_map", "name": "Release" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Features" } }
        ]),
    );
    let d = r[0]["diagram"].clone();
    let comment = json!({ "diagram": d, "tool": "comment", "name": "A", "side": "left" });
    let why = refusal(&mut host, "create_element", comment);
    assert!(why.contains("side"), "{why}");
    let comment =
        run(&mut host, "create_element", json!({ "diagram": d, "tool": "comment", "name": "A" }));
    for (key, value) in [
        ("parent", r[1]["element"].clone()),
        ("index", json!(0)),
        ("side", json!("left")),
        ("floating", json!(true)),
    ] {
        let mut args = json!({ "id": comment["element"] });
        args[key] = value;
        let why = refusal(&mut host, "update_element", args);
        assert!(why.contains(key), "{why}");
    }
}
