//! `stateDiagram-v2`: states (composite ones with what they hold), `[*]` as the initial and
//! final state of each level, choices, forks and joins, transitions with their labels,
//! descriptions, notes, `direction`. Concurrent regions (`--`) are not read: their states end
//! up in the composite state side by side.

use std::collections::HashMap;

use serde_json::json;

use crate::text::{is_id, keyword, label, split_unquoted};
use crate::{Out, element, lit};

const STYLING: [&str; 5] = ["classDef", "class", "style", "accTitle", "accDescr"];

struct State {
    name: String,
    tool: &'static str,
    /// The composite state it lies in.
    parent: Option<usize>,
    /// Descriptions (`Id : text`), shown as what the state does.
    descriptions: Vec<String>,
}

#[derive(Default)]
struct States {
    list: Vec<State>,
    index: HashMap<String, usize>,
}

impl States {
    /// The state `id` in `scope`: `[*]` is the scope's initial state as a source and its final
    /// state as a target.
    fn get(&mut self, id: &str, scope: Option<usize>, target: bool) -> usize {
        let id = id.split(":::").next().unwrap_or_default().trim();
        let (key, name, tool) = if id == "[*]" {
            let tool = if target { "finalState" } else { "initialPseudostate" };
            (format!("[*]{tool}{scope:?}"), String::new(), tool)
        } else {
            (id.to_owned(), id.to_owned(), "state")
        };
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        self.list.push(State { name, tool, parent: scope, descriptions: Vec::new() });
        self.index.insert(key, self.list.len() - 1);
        self.list.len() - 1
    }
}

pub(crate) fn build(lines: &[(usize, &str)], out: &mut Out) {
    let mut states = States::default();
    let mut transitions: Vec<(usize, usize, String)> = Vec::new();
    let mut notes: Vec<(usize, String)> = Vec::new();
    let mut direction = "right";
    let mut scopes: Vec<usize> = Vec::new();
    let mut lines = lines.iter();
    while let Some(&(n, raw)) = lines.next() {
        let line = raw.trim().trim_end_matches(';').trim();
        let scope = scopes.last().copied();
        let word = line.split_whitespace().next().unwrap_or_default();
        if line == "}" {
            scopes.pop();
        } else if STYLING.contains(&word) || word == "title" || line.starts_with("hide empty") {
        } else if let Some(d) = keyword(line, "direction") {
            direction = if matches!(d, "TB" | "TD" | "BT") { "down" } else { "right" };
        } else if line == "--" {
            out.skip(n, line);
        } else if let Some(rest) = keyword(line, "note") {
            // `note left of A : text` or the lines up to `end note`.
            let place = ["left of", "right of", "over"]
                .iter()
                .find_map(|p| rest.strip_prefix(p).map(str::trim));
            let Some(place) = place else {
                out.skip(n, line);
                continue;
            };
            let (id, text) = match place.split_once(':') {
                Some((id, text)) => (id.trim(), label(text)),
                None => {
                    let mut text = Vec::new();
                    for &(_, l) in lines.by_ref() {
                        if l.trim() == "end note" {
                            break;
                        }
                        text.push(l.trim());
                    }
                    (place, text.join("\n"))
                }
            };
            if is_id(id) {
                notes.push((states.get(id, scope, false), text));
            } else {
                out.skip(n, line);
            }
        } else if let Some(rest) = keyword(line, "state") {
            let opens = rest.ends_with('{');
            let rest = rest.trim_end_matches('{').trim();
            // `state "Long name" as Id`, `state Id as "Long name"`, `state Id <<choice>>`.
            let (rest, stereotype) = match rest.find("<<") {
                Some(at) => (rest[..at].trim(), rest[at..].trim()),
                None => (rest, ""),
            };
            let (id, name) = match rest.split_once(" as ") {
                Some((a, b)) if a.trim().starts_with('"') => (b.trim(), Some(label(a))),
                Some((a, b)) => (a.trim(), Some(label(b))),
                None => (rest, None),
            };
            if !is_id(id) {
                out.skip(n, line);
                continue;
            }
            let state = states.get(id, scope, false);
            if let Some(name) = name {
                states.list[state].name = name;
            }
            match stereotype {
                "<<choice>>" => states.list[state].tool = "choice",
                "<<fork>>" => states.list[state].tool = "forkPseudostate",
                "<<join>>" => states.list[state].tool = "joinPseudostate",
                "" => {}
                _ => out.skip(n, line),
            }
            if opens {
                scopes.push(state);
            }
        } else if let Some(at) = line.find("-->") {
            let (source, rest) = (line[..at].trim(), &line[at + 3..]);
            let (target, text) = match split_unquoted(rest, ':') {
                Some((target, text)) => (target.trim(), label(text)),
                None => (rest.trim(), String::new()),
            };
            if !is_id(source) && source != "[*]" || !is_id(target) && target != "[*]" {
                out.skip(n, line);
                continue;
            }
            let (s, t) = (states.get(source, scope, false), states.get(target, scope, true));
            transitions.push((s, t, text));
        } else if let Some((id, text)) = line.split_once(':')
            && is_id(id.trim())
        {
            let state = states.get(id.trim(), scope, false);
            states.list[state].descriptions.push(label(text));
        } else if is_id(line) {
            states.get(line, scope, false);
        } else {
            out.skip(n, line);
        }
    }
    emit(out, &states.list, &transitions, &notes, direction);
}

fn emit(
    out: &mut Out,
    states: &[State],
    transitions: &[(usize, usize, String)],
    notes: &[(usize, String)],
    direction: &str,
) {
    out.create_diagram("state_machine", json!({ "simple_states": true }));
    let diagram = out.diagram();
    // Top-level states are drawn with their tool; those in a composite state are made in it
    // and then shown, in front of it.
    let mut made: Vec<usize> = Vec::with_capacity(states.len());
    for state in states {
        let name = lit(&state.name);
        let call = match state.parent {
            None => out.call(
                "create_element",
                json!({ "diagram": diagram, "tool": state.tool, "name": name }),
            ),
            Some(parent) => {
                let owner = element(made[parent]);
                let call = out.call(
                    "create_model_element",
                    json!({ "owner": owner, "tool": state.tool, "name": name }),
                );
                out.call("show_element", json!({ "diagram": diagram, "element": element(call) }));
                call
            }
        };
        made.push(call);
    }
    for (state, &call) in states.iter().zip(&made) {
        for text in &state.descriptions {
            out.call("add_member", json!({ "owner": element(call), "text": lit(text) }));
        }
    }
    for (source, target, text) in transitions {
        let mut args = json!({
            "diagram": diagram,
            "tool": "transition",
            "source": element(made[*source]),
            "target": element(made[*target]),
        });
        if !text.is_empty() {
            args["name"] = json!(lit(text));
        }
        out.call("connect", args);
    }
    for (state, text) in notes {
        let note = out.call(
            "create_element",
            json!({ "diagram": diagram, "tool": "comment", "name": lit(text) }),
        );
        out.call(
            "connect",
            json!({
                "diagram": diagram,
                "tool": "noteAnchor",
                "source": element(note),
                "target": element(made[*state]),
            }),
        );
    }
    out.call("arrange_diagram", json!({ "diagram": diagram, "direction": direction }));
}
