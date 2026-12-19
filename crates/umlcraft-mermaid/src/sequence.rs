//! `sequenceDiagram`: participants and actors, messages (calls, replies, asynchronous, create
//! and destroy messages), `loop`, `opt`, `alt`/`else`, `par`/`and`, `critical`/`option` and
//! `break` as combined fragments, notes and `autonumber`. Activations are not read: UmlCraft
//! draws the bars from the calls and replies.

use std::collections::HashMap;

use serde_json::json;

use crate::text::{is_id, keyword, label, split_unquoted};
use crate::{Out, element, lit};

/// Statements that change only how the diagram looks.
const IGNORED: [&str; 8] =
    ["activate", "deactivate", "links", "link", "properties", "details", "accTitle", "accDescr"];

/// Mermaid's arrows, the longest first, and the tool each is drawn with.
const ARROWS: [(&str, &str); 10] = [
    ("<<-->>", "reply"),
    ("<<->>", "message"),
    ("-->>", "reply"),
    ("->>", "message"),
    ("--x", "reply"),
    ("-x", "asyncMessage"),
    ("--)", "asyncMessage"),
    ("-)", "asyncMessage"),
    ("-->", "reply"),
    ("->", "message"),
];

/// A `loop`, `alt`, … being read (`rect` and `box` only group, with no `operator`).
struct Block {
    operator: &'static str,
    guard: String,
    /// The messages and fragments of the operand being read, while the fragment is not made.
    items: Vec<String>,
    /// The fragment, made when its second operand starts, and the operand being read.
    fragment: Option<String>,
    operand: Option<String>,
    /// A second operand came before anything to put into the first: not drawn as a fragment.
    broken: bool,
}

struct Sequence<'o, 'a> {
    out: &'o mut Out<'a>,
    lifelines: HashMap<String, usize>,
    blocks: Vec<Block>,
    /// What the next message to a lifeline is: `createMessage` or `destroyMessage`.
    next: HashMap<String, &'static str>,
}

pub(crate) fn build(lines: &[(usize, &str)], out: &mut Out) {
    let numbers =
        lines.iter().any(|(_, l)| l.trim() == "autonumber" || l.trim().starts_with("autonumber "));
    out.create_diagram("sequence", json!({ "message_numbers": numbers }));
    let mut s =
        Sequence { out, lifelines: HashMap::new(), blocks: Vec::new(), next: HashMap::new() };
    for &(n, raw) in lines {
        let line = raw.trim().trim_end_matches(';').trim();
        let word = line.split_whitespace().next().unwrap_or_default();
        if IGNORED.contains(&word) || word == "title" || word == "autonumber" {
        } else if let Some(rest) = keyword(line, "participant").or_else(|| keyword(line, "actor")) {
            s.participant(rest, word == "actor");
        } else if let Some(rest) = keyword(line, "create") {
            let rest =
                keyword(rest, "participant").or_else(|| keyword(rest, "actor")).unwrap_or(rest);
            let id = s.participant(rest, false);
            s.next.insert(id, "createMessage");
        } else if let Some(id) = keyword(line, "destroy") {
            s.next.insert(id.trim().to_owned(), "destroyMessage");
        } else if let Some(rest) = keyword(line, "note").or_else(|| keyword(line, "Note")) {
            if !s.note(rest) {
                s.out.skip(n, line);
            }
        } else if let Some(guard) = ["loop", "opt", "alt", "par", "critical", "break"]
            .iter()
            .find_map(|op| keyword(line, op).map(|g| (*op, g)))
        {
            let operator = match guard.0 {
                "loop" => "loop",
                "opt" => "opt",
                "alt" => "alt",
                "par" => "par",
                "critical" => "critical",
                _ => "break",
            };
            s.blocks.push(Block::new(operator, guard.1));
        } else if keyword(line, "rect").is_some() || keyword(line, "box").is_some() {
            s.blocks.push(Block::new("", ""));
        } else if let Some(guard) = ["else", "and", "option"].iter().find_map(|w| keyword(line, w))
        {
            if !s.next_operand(guard) {
                s.out.skip(n, line);
            }
        } else if line == "end" {
            if !s.end() {
                s.out.skip(n, line);
            }
        } else if !s.message(line) {
            s.out.skip(n, line);
        }
    }
    while !s.blocks.is_empty() {
        s.end();
    }
}

impl Block {
    fn new(operator: &'static str, guard: &str) -> Self {
        Block {
            operator,
            guard: label(guard),
            items: Vec::new(),
            fragment: None,
            operand: None,
            broken: false,
        }
    }
}

impl Sequence<'_, '_> {
    /// Declares a participant, `A` or `A as Alice`; returns its id.
    fn participant(&mut self, text: &str, actor: bool) -> String {
        let text = text.split("@{").next().unwrap_or(text).trim();
        let (id, name) = match text.split_once(" as ") {
            Some((id, name)) => (id.trim(), label(name)),
            None => (text, label(text)),
        };
        self.lifeline(id, &name, actor);
        id.to_owned()
    }

    /// The call that made the lifeline `id`, made now if new.
    fn lifeline(&mut self, id: &str, name: &str, actor: bool) -> usize {
        if let Some(&call) = self.lifelines.get(id) {
            return call;
        }
        let diagram = self.out.diagram();
        let call = if actor {
            // An actor's lifeline stands for it and is drawn as a stick figure.
            let owner = self.out.owner().to_owned();
            let actor = self.out.call(
                "create_model_element",
                json!({ "owner": owner, "tool": "actor", "name": lit(name) }),
            );
            self.out.call(
                "create_element",
                json!({ "diagram": diagram, "tool": "lifeline", "name": "", "classifier": element(actor) }),
            )
        } else {
            self.out.call(
                "create_element",
                json!({ "diagram": diagram, "tool": "lifeline", "name": lit(name) }),
            )
        };
        self.lifelines.insert(id.to_owned(), call);
        call
    }

    /// `A->>B: text`; false if the line is none.
    fn message(&mut self, line: &str) -> bool {
        let found = line.char_indices().find_map(|(i, _)| {
            ARROWS.iter().find(|(arrow, _)| line[i..].starts_with(arrow)).map(|a| (i, *a))
        });
        let Some((at, (arrow, tool))) = found else { return false };
        let source = line[..at].trim();
        let rest = line[at + arrow.len()..].trim_start().trim_start_matches(['+', '-']);
        let (target, text) = match split_unquoted(rest, ':') {
            Some((target, text)) => (target.trim(), label(text)),
            None => (rest.trim(), String::new()),
        };
        if !is_id(source) || !is_id(target) {
            return false;
        }
        let source_call = self.lifeline(source, source, false);
        let target_call = self.lifeline(target, target, false);
        let tool = self.next.remove(target).unwrap_or(tool);
        let mut args = json!({
            "diagram": self.out.diagram(),
            "tool": tool,
            "source": element(source_call),
            "target": element(target_call),
        });
        if !text.is_empty() {
            args["name"] = json!(lit(&text));
        }
        if let Some(operand) = self.blocks.iter().rev().find_map(|b| b.operand.clone()) {
            args["operand"] = json!(operand);
        }
        let call = self.out.call("connect", args);
        // Mermaid's messages are texts: one without parentheses is drawn without them.
        if !text.is_empty() && !text.contains('(') && tool != "reply" {
            self.out.call("update_element", json!({ "id": element(call), "arguments": null }));
        }
        self.add_item(element(call));
        true
    }

    /// Adds a message or fragment to the innermost fragment being read.
    fn add_item(&mut self, item: String) {
        if let Some(block) = self.blocks.iter_mut().rev().find(|b| !b.operator.is_empty()) {
            block.items.push(item);
        }
    }

    /// `else`, `and`, `option`: the next operand of the innermost fragment.
    fn next_operand(&mut self, guard: &str) -> bool {
        let diagram = self.out.diagram();
        let Some(block) = self.blocks.iter_mut().rev().find(|b| !b.operator.is_empty()) else {
            return false;
        };
        if block.broken {
            return false;
        }
        let guard = match label(guard) {
            g if g.is_empty() && block.operator == "alt" => "else".to_owned(),
            g => g,
        };
        let operator = block.operator;
        match block.fragment.clone() {
            None if block.items.is_empty() => {
                block.broken = true;
                return false;
            }
            None => {
                let wrap = self.out.call(
                    "wrap_in_fragment",
                    json!({
                        "diagram": diagram,
                        "items": block.items,
                        "operator": operator,
                        "guard": lit(&block.guard),
                    }),
                );
                let operand = if operator == "alt" {
                    // An `alt` comes with its `else` operand.
                    let operand = format!("${wrap}.operands.1");
                    self.out.call("update_element", json!({ "id": operand, "guard": lit(&guard) }));
                    operand
                } else {
                    let added = self.out.call(
                        "add_operand",
                        json!({ "fragment": element(wrap), "guard": lit(&guard) }),
                    );
                    element(added)
                };
                let block = self.blocks.iter_mut().rev().find(|b| !b.operator.is_empty());
                if let Some(block) = block {
                    block.fragment = Some(element(wrap));
                    block.operand = Some(operand);
                    block.items.clear();
                }
            }
            Some(fragment) => {
                let added = self
                    .out
                    .call("add_operand", json!({ "fragment": fragment, "guard": lit(&guard) }));
                if let Some(block) = self.blocks.iter_mut().rev().find(|b| !b.operator.is_empty()) {
                    block.operand = Some(element(added));
                }
            }
        }
        true
    }

    /// `end`: the innermost block is complete.
    fn end(&mut self) -> bool {
        let Some(block) = self.blocks.pop() else { return false };
        if block.operator.is_empty() || block.broken {
            return true;
        }
        let fragment = match block.fragment {
            Some(fragment) => fragment,
            None if block.items.is_empty() => return false,
            None => {
                let wrap = self.out.call(
                    "wrap_in_fragment",
                    json!({
                        "diagram": self.out.diagram(),
                        "items": block.items,
                        "operator": block.operator,
                        "guard": lit(&block.guard),
                    }),
                );
                if block.operator == "alt" {
                    // A single case: without the `else` UmlCraft adds.
                    self.out.call("delete_element", json!({ "id": format!("${wrap}.operands.1") }));
                }
                element(wrap)
            }
        };
        self.add_item(fragment);
        true
    }

    /// `right of A: text`, `left of A: text`, `over A,B: text`; false if unreadable.
    fn note(&mut self, text: &str) -> bool {
        let Some((place, note)) = split_unquoted(text, ':') else { return false };
        let place = ["right of", "left of", "over"]
            .iter()
            .find_map(|p| place.trim().strip_prefix(p))
            .map(str::trim);
        let Some(first) = place.and_then(|p| p.split(',').next()).map(str::trim) else {
            return false;
        };
        if !is_id(first) {
            return false;
        }
        let lifeline = self.lifeline(first, first, false);
        let diagram = self.out.diagram();
        let note = self.out.call(
            "create_element",
            json!({ "diagram": diagram, "tool": "comment", "name": lit(&label(note)) }),
        );
        self.out.call(
            "connect",
            json!({
                "diagram": diagram,
                "tool": "noteAnchor",
                "source": element(note),
                "target": element(lifeline),
            }),
        );
        true
    }
}
