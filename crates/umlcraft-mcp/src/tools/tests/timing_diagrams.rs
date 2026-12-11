//! Timing diagrams: lanes of lifelines with their states along a time axis, messages between
//! them and constraints on durations and points in time.

use super::*;

/// The skill's example: a user and a door with their states over eight ticks, a message
/// each way, a duration and a time constraint, read back and drawn.
fn door(host: &mut Headless) -> Vec<Value> {
    build(
        host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "timing", "name": "Door access", "ticks": 8, "unit": "s", "show_unit": true } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "user",
              "states": ["Idle", "Waiting", "Inside"],
              "timeline": [{ "tick": 0, "state": "Idle" }, { "tick": 1, "state": "Waiting" }, { "tick": 4, "state": "Inside" }] } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "door",
              "states": ["Locked", "Open"] } },
            { "tool": "update_element", "arguments": { "id": "$2.element",
              "timeline": [{ "tick": 0, "state": "Locked" }, { "tick": 2, "state": 1 }, { "tick": 6, "state": "Locked", "continuous": false }] } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "unlock(code)", "send": 1, "receive": 1.5 } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "reply", "source": "$2.presentation", "target": "$1.presentation", "name": "opened" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "durationConstraint", "source": "$2.element", "from": 2, "to": 6, "name": "{0..5 s}" } },
            { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "timeConstraint", "source": "$1.element", "at": 4, "name": "t" } }
        ]),
    )
}

#[test]
fn a_timing_diagram_shows_lanes_states_messages_and_constraints() {
    let mut host = Headless::new();
    let r = door(&mut host);
    let d = &r[0]["diagram"];
    assert_eq!(r[0]["ticks"].as_array().unwrap().len(), 8);
    assert_eq!(r[1]["states"], json!(["Idle", "Waiting", "Inside"]));
    assert_eq!(r[3]["timeline"][1], json!({ "tick": 2, "state": "Open" }));
    // A message without times goes to the next whole tick after the last one.
    assert_eq!((r[5]["send"].as_f64(), r[5]["receive"].as_f64()), (Some(2.0), Some(2.5)));
    assert_eq!(r[6]["kind"], "durationConstraint");

    let reply = run(&mut host, "get_diagram", json!({ "diagram": d }));
    assert_eq!(reply["kind"], "timing");
    assert_eq!(reply["ticks"], json!(["0", "1", "2", "3", "4", "5", "6", "7"]));
    assert_eq!(reply["unit"], "s");
    let lanes = reply["lanes"].as_array().unwrap();
    assert_eq!(lanes.len(), 2);
    assert_eq!(lanes[0]["name"], "user");
    assert_eq!(lanes[0]["presentation"], r[1]["presentation"]);
    assert_eq!(
        lanes[1]["timeline"],
        json!([
            { "tick": 0, "state": "Locked" }, { "tick": 2, "state": "Open" }, { "tick": 6, "state": "Locked" }
        ])
    );
    let messages = reply["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["name"], "unlock(code)");
    assert_eq!(messages[0]["from"], r[1]["element"]);
    assert_eq!(messages[0]["to"], r[2]["element"]);
    assert_eq!(messages[1]["sort"], "reply");
    assert_eq!(messages[1]["name"], "opened");
    let constraints = reply["constraints"].as_array().unwrap();
    assert_eq!(constraints[0]["text"], "0..5 s");
    assert_eq!(constraints[0]["lifeline"], r[2]["element"]);
    assert_eq!(
        (constraints[0]["from"].as_f64(), constraints[0]["to"].as_f64()),
        (Some(2.0), Some(6.0))
    );
    assert_eq!(constraints[1]["at"].as_f64(), Some(4.0));
    // Lanes are nodes one below the other, messages lines between them.
    let nodes = reply["nodes"].as_array().unwrap();
    let lane =
        |i: usize| nodes.iter().find(|n| n["presentation"] == lanes[i]["presentation"]).unwrap();
    let y = |n: &Value, k: &str| n["bounds"][k].as_f64().unwrap();
    assert!((y(lane(0), "y") + y(lane(0), "height") - y(lane(1), "y")).abs() < 0.01);
    assert_eq!(reply["lines"].as_array().unwrap().len(), 2);
    assert_eq!(reply["lines"][0]["source"], r[1]["presentation"]);
    assert!(reply["element_tools"].as_array().unwrap().contains(&json!("lifeline")));
    assert!(reply["relationship_tools"].as_array().unwrap().contains(&json!("timeConstraint")));
    let svg = drawn_svg(&mut host, d);
    for text in
        ["user", "door", "Waiting", "Locked", "unlock(code)", "opened", "{0..5 s}", "{t}", "3 s"]
    {
        assert!(svg.contains(text), "{text}: {svg}");
    }
    let arranged = run(&mut host, "arrange_diagram", json!({ "diagram": d }));
    assert_eq!(arranged["moved"], 0);
}

#[test]
fn timing_diagrams_change_states_times_and_ticks() {
    let mut host = Headless::new();
    let r = door(&mut host);
    let d = &r[0]["diagram"];
    // Renaming the door's states keeps the changes to the states that stay.
    let door = &r[2]["element"];
    let reply = run(&mut host, "update_element", json!({ "id": door, "states": ["Open", "Ajar"] }));
    assert_eq!(reply["timeline"], json!([{ "tick": 2, "state": "Open" }]));
    // A message moves by its element or its presentation.
    run(&mut host, "update_element", json!({ "id": r[4]["element"], "send": 0.5 }));
    let reply =
        run(&mut host, "update_element", json!({ "id": r[5]["presentation"], "receive": 3 }));
    assert_eq!(reply["receive"].as_f64(), Some(3.0));
    run(&mut host, "update_element", json!({ "id": r[6]["element"], "from": 1, "y": 200 }));
    run(&mut host, "update_element", json!({ "id": r[7]["presentation"], "at": 5.5 }));
    // The axis: labels replace the ticks; times stay.
    run(
        &mut host,
        "update_element",
        json!({ "id": d, "ticks": ["0", "t", "", "3", "4", "5", "6", "7", "8", "9"], "show_unit": false }),
    );
    let reply = run(&mut host, "get_diagram", json!({ "diagram": d }));
    assert_eq!(reply["ticks"][1], "t");
    assert_eq!(reply["show_unit"], false);
    let m = &reply["messages"];
    assert_eq!((m[0]["send"].as_f64(), m[1]["receive"].as_f64()), (Some(0.5), Some(3.0)));
    let c = &reply["constraints"];
    assert_eq!((c[0]["from"].as_f64(), c[0]["y"].as_f64()), (Some(1.0), Some(200.0)));
    assert_eq!(c[1]["at"].as_f64(), Some(5.5));
    // `[]` clears the timeline.
    let reply = run(&mut host, "update_element", json!({ "id": door, "timeline": [] }));
    assert_eq!(reply["timeline"], json!([]));

    // What does not fit is refused.
    let user = &r[1]["element"];
    let why = refusal(
        &mut host,
        "update_element",
        json!({ "id": user, "timeline": [{ "tick": 1, "state": "Asleep" }] }),
    );
    assert!(why.contains("Idle, Waiting, Inside"), "{why}");
    let why = refusal(
        &mut host,
        "update_element",
        json!({ "id": user, "timeline": [{ "tick": 10, "state": 0 }] }),
    );
    assert!(why.contains("10 ticks"), "{why}");
    let why = refusal(
        &mut host,
        "update_element",
        json!({ "id": r[4]["element"], "send": 2, "receive": 1 }),
    );
    assert!(why.contains("received after"), "{why}");
    let why = refusal(&mut host, "update_element", json!({ "id": r[4]["element"], "at": 2 }));
    assert!(why.contains("`send`, `receive`"), "{why}");
    let why = refusal(&mut host, "update_element", json!({ "id": d, "states": ["A"] }));
    assert!(why.contains("only lifelines"), "{why}");
    let why = refusal(
        &mut host,
        "connect",
        json!({ "diagram": d, "tool": "message", "source": user, "target": door, "send": 11 }),
    );
    assert!(why.contains("from 0 to 10"), "{why}");
    let why = refusal(
        &mut host,
        "connect",
        json!({ "diagram": d, "tool": "durationConstraint", "source": user, "from": 1 }),
    );
    assert!(why.contains("`from` and `to`"), "{why}");
    let why =
        refusal(&mut host, "create_element", json!({ "diagram": d, "tool": "lifeline", "x": 10 }));
    assert!(why.contains("lay themselves out"), "{why}");
    let classes = run(&mut host, "create_diagram", json!({ "kind": "class", "name": "C" }));
    let why = refusal(&mut host, "update_element", json!({ "id": classes["diagram"], "ticks": 4 }));
    assert!(why.contains("only timing diagrams"), "{why}");

    // A lifeline goes with its messages and constraints.
    run(&mut host, "delete_element", json!({ "id": door }));
    host.document().model().check().unwrap();
    let reply = run(&mut host, "get_diagram", json!({ "diagram": d }));
    assert_eq!(reply["lanes"].as_array().unwrap().len(), 1);
    assert_eq!(reply["messages"], json!([]));
    assert_eq!(reply["constraints"].as_array().unwrap().len(), 1);
}

/// A tick past the longest axis there can be is refused, also for a lifeline drawn on no
/// timing diagram, whose axis is unknown.
#[test]
fn timing_ticks_past_any_axis_are_refused() {
    let mut host = Headless::new();
    let r = door(&mut host);
    let user = &r[1]["element"];
    run(
        &mut host,
        "remove_from_diagram",
        json!({ "diagram": r[0]["diagram"], "id": r[1]["presentation"] }),
    );
    let max = umlcraft_model::timing::MAX_TICKS;
    for tick in [4_294_967_296_u64, u32::MAX as u64, max as u64] {
        let why = refusal(
            &mut host,
            "update_element",
            json!({ "id": user, "timeline": [{ "tick": tick, "state": 0 }] }),
        );
        assert!(why.contains(&format!("0 to {}", max - 1)), "{why}");
    }
    let reply = run(
        &mut host,
        "update_element",
        json!({ "id": user, "timeline": [{ "tick": max - 1, "state": 0 }] }),
    );
    assert_eq!(reply["timeline"], json!([{ "tick": max - 1, "state": "Idle" }]));
}

/// A lifeline standing for a class reads `name : Type`; one without name or type gets one.
#[test]
fn timing_lifelines_take_a_type_or_a_free_name() {
    let mut host = Headless::new();
    let root = host.document().model().root().to_string();
    let r = build(
        &mut host,
        json!([
            { "tool": "create_diagram", "arguments": { "kind": "timing", "name": "T", "ticks": ["a", "b", "c"] } },
            { "tool": "create_model_element", "arguments": { "owner": root, "tool": "class", "name": "Sensor" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "s", "classifier": "Sensor" } },
            { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline" } }
        ]),
    );
    assert_eq!(r[0]["ticks"], json!(["a", "b", "c"]));
    assert_eq!(r[2]["name"], "s : Sensor");
    assert_eq!(r[3]["name"], "Lifeline2");
}
