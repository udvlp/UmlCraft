//! `requirementDiagram`: requirements and the elements that satisfy or verify them, drawn as
//! SysML does. A requirement keeps its `id` as identifier and its `text`; a kind other than
//! `requirement` (`functionalRequirement`, `designConstraint`, …) becomes its stereotype, and
//! `risk` and `verifymethod`, which UmlCraft does not model, its documentation. An `element`
//! that verifies a requirement and satisfies or refines none becomes a test case, any other a
//! class in the diagram's package; its `type` and `docref` go into its documentation. Each
//! relationship runs as in Mermaid, from the source to the destination, which is also SysML's
//! direction. A relationship SysML does not allow between its ends (an element that `copies` a
//! requirement, say) is skipped.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::text::label;
use crate::{Out, element, lit};

/// Mermaid's kinds of requirements.
const REQUIREMENTS: [&str; 6] = [
    "requirement",
    "functionalRequirement",
    "interfaceRequirement",
    "performanceRequirement",
    "physicalRequirement",
    "designConstraint",
];

/// Mermaid's relationships and the tools that draw them.
const RELATIONSHIPS: [(&str, &str); 7] = [
    ("contains", "containment"),
    ("copies", "copyReqt"),
    ("derives", "deriveReqt"),
    ("satisfies", "satisfy"),
    ("verifies", "verify"),
    ("refines", "refine"),
    ("traces", "trace"),
];

struct Node {
    name: String,
    /// The Mermaid kind, `element` for an element.
    kind: String,
    /// The fields of its block, by their names in lower case.
    fields: Vec<(String, String)>,
}

impl Node {
    fn field(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|(k, v)| k == key && !v.is_empty()).map(|(_, v)| v.as_str())
    }
}

struct Relationship {
    source: usize,
    tool: &'static str,
    target: usize,
    /// Where it is written, for [`Out::skip`].
    line: (usize, String),
}

/// What a node becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Made {
    Requirement,
    TestCase,
    Class,
}

impl Made {
    /// Whether SysML allows a relationship drawn by `tool` from `self` to `target`.
    fn accepts(self, tool: &str, target: Made) -> bool {
        target == Made::Requirement
            && match tool {
                "verify" => self == Made::TestCase,
                "satisfy" | "refine" => self != Made::TestCase,
                _ => self == Made::Requirement,
            }
    }
}

#[derive(Default)]
struct Nodes {
    list: Vec<Node>,
    index: HashMap<String, usize>,
}

impl Nodes {
    /// The node named `name`, made a requirement if it is new.
    fn get(&mut self, name: &str) -> usize {
        let name = label(name);
        if let Some(&i) = self.index.get(&name) {
            return i;
        }
        let kind = "requirement".to_owned();
        self.list.push(Node { name: name.clone(), kind, fields: Vec::new() });
        self.index.insert(name, self.list.len() - 1);
        self.list.len() - 1
    }
}

pub(crate) fn build(lines: &[(usize, &str)], out: &mut Out) {
    let mut nodes = Nodes::default();
    let mut relationships = Vec::new();
    let mut body: Option<usize> = None;
    for &(n, raw) in lines {
        let line = raw.trim();
        if let Some(node) = body {
            if line == "}" {
                body = None;
            } else if let Some((key, value)) = line.split_once(':') {
                let value = label(value.trim());
                nodes.list[node].fields.push((key.trim().to_lowercase(), value));
            } else if !line.is_empty() {
                out.skip(n, line);
            }
            continue;
        }
        let word = line.split_whitespace().next().unwrap_or_default();
        if ["title", "direction", "style", "classDef", "class", "accTitle", "accDescr"]
            .contains(&word)
        {
        } else if let Some(head) = line.strip_suffix('{') {
            let (kind, name) = head.trim().split_once(char::is_whitespace).unwrap_or((head, ""));
            if (REQUIREMENTS.contains(&kind) || kind == "element") && !name.trim().is_empty() {
                // `name:::class` styles the box.
                let name = name.split(":::").next().unwrap_or_default();
                let node = nodes.get(name.trim());
                nodes.list[node].kind = kind.to_owned();
                body = Some(node);
            } else {
                out.skip(n, line);
            }
        } else if let Some((source, tool, target)) = relationship(line) {
            let (source, target) = (nodes.get(source), nodes.get(target));
            let line = (n, line.to_owned());
            relationships.push(Relationship { source, tool, target, line });
        } else {
            out.skip(n, line);
        }
    }
    emit(out, &nodes.list, &relationships);
}

/// `a - satisfies -> b` or `b <- satisfies - a`: source, tool, target.
fn relationship(line: &str) -> Option<(&str, &'static str, &str)> {
    let (source, kind, target) = if let Some((left, target)) = line.split_once("->") {
        let (source, kind) = left.rsplit_once('-')?;
        (source, kind, target)
    } else {
        let (target, right) = line.split_once("<-")?;
        let (kind, source) = right.split_once('-')?;
        (source, kind, target)
    };
    let kind = kind.trim();
    let tool = RELATIONSHIPS.iter().find(|(k, _)| *k == kind).map(|(_, tool)| *tool)?;
    let (source, target) = (source.trim(), target.trim());
    (!source.is_empty() && !target.is_empty()).then_some((source, tool, target))
}

fn emit(out: &mut Out, nodes: &[Node], relationships: &[Relationship]) {
    let kinds: Vec<Made> = (0..nodes.len())
        .map(|i| {
            if nodes[i].kind != "element" {
                return Made::Requirement;
            }
            let from = |tools: &[&str]| {
                relationships.iter().any(|r| r.source == i && tools.contains(&r.tool))
            };
            if from(&["verify"]) && !from(&["satisfy", "refine"]) {
                Made::TestCase
            } else {
                Made::Class
            }
        })
        .collect();
    out.create_diagram("requirement", json!({}));
    let diagram = out.diagram();
    let owner = out.owner().to_owned();
    let made: Vec<usize> = nodes
        .iter()
        .zip(&kinds)
        .map(|(node, kind)| {
            let name = lit(&node.name);
            let tool = match kind {
                Made::Requirement => "requirement",
                Made::TestCase => "testCase",
                Made::Class => {
                    let made = out.call(
                        "create_model_element",
                        json!({ "owner": owner, "tool": "class", "name": name }),
                    );
                    let shown = json!({ "diagram": diagram, "element": element(made) });
                    out.call("show_element", shown);
                    return made;
                }
            };
            out.call("create_element", json!({ "diagram": diagram, "tool": tool, "name": name }))
        })
        .collect();
    for (node, &call) in nodes.iter().zip(&made) {
        let mut update = serde_json::Map::new();
        let notes: Vec<String> = if node.kind == "element" {
            ["type", "docref"]
                .iter()
                .filter_map(|key| node.field(key).map(|value| format!("{key}: {value}")))
                .collect()
        } else {
            if let Some(id) = node.field("id") {
                update.insert("identifier".into(), json!(lit(id)));
            }
            if let Some(text) = node.field("text") {
                update.insert("text".into(), json!(lit(text)));
            }
            if node.kind != "requirement" {
                update.insert("stereotypes".into(), json!([lit(&node.kind)]));
            }
            ["risk", "verifymethod"]
                .iter()
                .filter_map(|key| node.field(key).map(|value| format!("{key}: {value}")))
                .collect()
        };
        if !notes.is_empty() {
            update.insert("documentation".into(), json!(lit(&notes.join("\n"))));
        }
        if !update.is_empty() {
            update.insert("id".into(), json!(element(call)));
            out.call("update_element", Value::Object(update));
        }
    }
    for r in relationships {
        if !kinds[r.source].accepts(r.tool, kinds[r.target]) {
            out.skip(r.line.0, &r.line.1);
            continue;
        }
        out.call(
            "connect",
            json!({
                "diagram": diagram,
                "tool": r.tool,
                "source": element(made[r.source]),
                "target": element(made[r.target]),
            }),
        );
    }
    out.call("arrange_diagram", json!({ "diagram": diagram }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relationships_read_both_ways() {
        assert_eq!(relationship("a - satisfies -> b"), Some(("a", "satisfy", "b")));
        assert_eq!(relationship("b <- copies - a"), Some(("a", "copyReqt", "b")));
        assert_eq!(relationship("req-contains->other"), Some(("req", "containment", "other")));
        assert_eq!(relationship("a - likes -> b"), None);
        assert_eq!(relationship("a --> b"), None);
    }

    #[test]
    fn sysml_decides_which_ends_a_relationship_takes() {
        use Made::*;
        assert!(TestCase.accepts("verify", Requirement));
        assert!(!Class.accepts("verify", Requirement));
        assert!(Class.accepts("satisfy", Requirement));
        assert!(!Class.accepts("copyReqt", Requirement));
        assert!(Requirement.accepts("containment", Requirement));
        assert!(!Requirement.accepts("trace", Class));
    }
}
