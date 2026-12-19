//! `flowchart` (and `graph`): nodes with their shapes as the shapes of UmlCraft's flowcharts,
//! links with their labels, chains (`A --> B --> C`) and `&`. Subgraphs are not drawn: their
//! nodes are.

use std::collections::HashMap;

use serde_json::json;

use crate::text::{keyword, label};
use crate::{Out, element, lit};

const STYLING: [&str; 7] =
    ["classDef", "class", "style", "linkStyle", "click", "accTitle", "accDescr"];

/// A node's flowchart tool and text.
type Shape = (&'static str, String);

struct Node {
    text: String,
    tool: &'static str,
}

struct Link {
    source: usize,
    target: usize,
    text: String,
}

#[derive(Default)]
struct Graph {
    nodes: Vec<Node>,
    index: HashMap<String, usize>,
    links: Vec<Link>,
}

impl Graph {
    /// The node `id`; a shape given again replaces the one before, as in Mermaid.
    fn node(&mut self, id: &str, shape: Option<Shape>) -> usize {
        let i = match self.index.get(id) {
            Some(&i) => i,
            None => {
                self.nodes.push(Node { text: id.to_owned(), tool: "flowProcess" });
                self.index.insert(id.to_owned(), self.nodes.len() - 1);
                self.nodes.len() - 1
            }
        };
        if let Some((tool, text)) = shape {
            self.nodes[i] = Node { text, tool };
        }
        i
    }
}

pub(crate) fn build(header: &str, lines: &[(usize, &str)], out: &mut Out) {
    let mut direction = match header.split_whitespace().nth(1).map(|d| d.trim_end_matches(';')) {
        Some("LR" | "RL") => "right",
        _ => "down",
    };
    let mut graph = Graph::default();
    for &(n, raw) in lines {
        for statement in raw.split(';') {
            let line = statement.trim();
            let word = line.split_whitespace().next().unwrap_or_default();
            if line.is_empty() || STYLING.contains(&word) || word == "title" || line == "end" {
            } else if let Some(d) = keyword(line, "direction") {
                // Inside a subgraph it is the subgraph's; the first one before any is the chart's.
                if graph.nodes.is_empty() {
                    direction = if matches!(d, "LR" | "RL") { "right" } else { "down" };
                }
            } else if keyword(line, "subgraph").is_some() || !statement_of(line, &mut graph) {
                // A subgraph's nodes are read, the box around them is not.
                out.skip(n, line);
            }
        }
    }
    emit(out, &graph, direction);
}

fn emit(out: &mut Out, graph: &Graph, direction: &str) {
    out.create_diagram("flowchart", json!({}));
    let diagram = out.diagram();
    let made: Vec<usize> = graph
        .nodes
        .iter()
        .map(|node| {
            let mut args = json!({ "diagram": diagram, "tool": node.tool });
            if !matches!(node.tool, "initialNode" | "activityFinal") {
                args["name"] = json!(lit(&node.text));
            }
            out.call("create_element", args)
        })
        .collect();
    for link in &graph.links {
        let mut args = json!({
            "diagram": diagram,
            "tool": "flow",
            "source": element(made[link.source]),
            "target": element(made[link.target]),
        });
        if !link.text.is_empty() {
            args["name"] = json!(lit(&link.text));
        }
        out.call("connect", args);
    }
    out.call("arrange_diagram", json!({ "diagram": diagram, "direction": direction }));
}

/// Reads a statement of nodes and links into `graph`; false if it is none.
fn statement_of(line: &str, graph: &mut Graph) -> bool {
    let Some((mut sources, mut rest)) = nodes(line, graph) else { return false };
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return true;
        }
        let Some((text, visible, after)) = link(rest) else { return false };
        let Some((targets, after)) = nodes(after, graph) else { return false };
        // `~~~` only places nodes.
        if visible {
            for &source in &sources {
                for &target in &targets {
                    graph.links.push(Link { source, target, text: text.clone() });
                }
            }
        }
        sources = targets;
        rest = after;
    }
}

/// A group of nodes, `A & B[text]`, and what follows it.
fn nodes<'a>(text: &'a str, graph: &mut Graph) -> Option<(Vec<usize>, &'a str)> {
    let mut group = Vec::new();
    let mut rest = text.trim_start();
    loop {
        let (id, shape, after) = node(rest)?;
        group.push(graph.node(id, shape));
        rest = after.trim_start();
        match rest.strip_prefix('&') {
            Some(after) => rest = after.trim_start(),
            None => return Some((group, rest)),
        }
    }
}

/// A node, `id` with its shape and text if given, and what follows it.
fn node(text: &str) -> Option<(&str, Option<Shape>, &str)> {
    let end = text
        .char_indices()
        .find(|&(i, c)| {
            c.is_whitespace()
                || "[({>&;@".contains(c)
                || ["--", "-.", "==", "~~"].iter().any(|op| text[i..].starts_with(op))
        })
        .map_or(text.len(), |(i, _)| i);
    let id = &text[..end];
    if id.is_empty() {
        return None;
    }
    let rest = &text[end..];
    // `A:::style` keeps its id.
    let (shape, after) = shape(rest).map_or((None, rest), |(s, a)| (Some(s), a));
    let after = match after.strip_prefix(":::") {
        Some(style) => style.trim_start_matches(|c: char| !c.is_whitespace() && c != '&'),
        None => after,
    };
    let id = id.split(":::").next().unwrap_or(id);
    Some((id, shape, after))
}

/// The shape opening `text` (`[…]`, `(…)`, `{…}`, …) as a flowchart tool and its text.
fn shape(text: &str) -> Option<(Shape, &str)> {
    const SHAPES: [(&str, &str, &str); 15] = [
        ("(((", ")))", "activityFinal"),
        ("((", "))", "activityConnector"),
        ("([", "])", "action"),
        ("[[", "]]", "flowPredefinedProcess"),
        ("[(", ")]", "flowDatabase"),
        ("[/", "/]", "flowData"),
        ("[\\", "\\]", "flowData"),
        ("[/", "\\]", "flowManualOperation"),
        ("[\\", "/]", "flowManualOperation"),
        ("{{", "}}", "flowPreparation"),
        ("{", "}", "flowDecision"),
        ("(", ")", "action"),
        ("[", "]", "flowProcess"),
        (">", "]", "flowProcess"),
        ("@{", "}", "@"),
    ];
    for (open, close, tool) in SHAPES {
        let Some(inner) = text.strip_prefix(open) else { continue };
        // A quoted text may hold the closing brackets.
        let body_end = if inner.trim_start().starts_with('"') {
            let start = inner.find('"')? + 1;
            let quote = inner[start..].find('"')? + start;
            quote + 1 + inner[quote + 1..].find(close)?
        } else {
            match inner.find(close) {
                Some(i) => i,
                None => continue,
            }
        };
        let body = &inner[..body_end];
        let after = &inner[body_end + close.len()..];
        if tool == "@" {
            return Some((expanded(body), after));
        }
        return Some(((tool, label(body)), after));
    }
    None
}

/// The shape of Mermaid's expanded syntax, `A@{ shape: cyl, label: "Data" }`.
fn expanded(body: &str) -> Shape {
    let field = |key: &str| {
        body.split(',').find_map(|part| {
            let (k, v) = part.split_once(':')?;
            (k.trim() == key).then(|| label(v))
        })
    };
    let tool = match field("shape").as_deref() {
        Some("rounded" | "stadium" | "pill" | "terminal" | "event") => "action",
        Some("subproc" | "subprocess" | "fr-rect" | "framed-rectangle") => "flowPredefinedProcess",
        Some("cyl" | "db" | "database" | "cylinder") => "flowDatabase",
        Some("diam" | "diamond" | "decision" | "question") => "flowDecision",
        Some("hex" | "hexagon" | "prepare") => "flowPreparation",
        Some("lean-r" | "lean-l" | "in-out" | "out-in" | "lean-right" | "lean-left") => "flowData",
        Some("trap-b" | "trap-t" | "manual" | "priority") => "flowManualOperation",
        Some("doc" | "document" | "docs" | "documents") => "flowDocument",
        Some("sl-rect" | "manual-input") => "flowManualInput",
        Some("circle" | "circ" | "sm-circ" | "start" | "small-circle") => "initialNode",
        Some("dbl-circ" | "double-circle" | "fr-circ" | "stop" | "f-circ") => "activityFinal",
        Some("display" | "curv-trap") => "flowDisplay",
        Some("card" | "notch-rect") => "flowCard",
        _ => "flowProcess",
    };
    (tool, field("label").unwrap_or_default())
}

/// A link at the start of `text`: its label, whether it is drawn (`~~~` is not), and what
/// follows it.
fn link(text: &str) -> Option<(String, bool, &str)> {
    let is_line = |c: char| matches!(c, '-' | '=' | '.' | '~');
    // An edge id, `A e1@--> B`.
    let text = match text.split_once("@") {
        Some((id, rest)) if !id.is_empty() && id.chars().all(char::is_alphanumeric) => rest,
        _ => text,
    };
    let start =
        text.strip_prefix(['<', 'x', 'o']).filter(|r| r.starts_with(is_line)).unwrap_or(text);
    let run = start.find(|c: char| !is_line(c)).unwrap_or(start.len());
    if run < 2 {
        return None;
    }
    let visible = !start[..run].contains('~');
    let mut rest = &start[run..];
    let mut text_label = String::new();
    match rest.strip_prefix(['>', 'x', 'o']) {
        Some(after) if !after.starts_with(|c: char| c.is_alphanumeric()) => rest = after,
        _ => {
            // `-- text -->`: the text, then the rest of the arrow.
            let lead = &start[..run];
            if rest.starts_with(char::is_whitespace) && matches!(lead, "--" | "==" | "-.") {
                let close = ["--", "==", ".-"].iter().filter_map(|op| rest.find(op)).min()?;
                text_label = label(&rest[..close]);
                let after = &rest[close..];
                let end = after.find(|c: char| !is_line(c)).unwrap_or(after.len());
                rest = &after[end..];
                rest = rest.strip_prefix(['>', 'x', 'o']).unwrap_or(rest);
            }
        }
    }
    if let Some(after) = rest.trim_start().strip_prefix('|') {
        let close = after.find('|')?;
        text_label = label(&after[..close]);
        rest = &after[close + 1..];
    }
    Some((text_label, visible, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Graph {
        let mut graph = Graph::default();
        assert!(statement_of(line, &mut graph), "{line}");
        graph
    }

    fn links(graph: &Graph) -> Vec<(&str, &str, &str)> {
        graph
            .links
            .iter()
            .map(|l| {
                let id = |i: usize| graph.index.iter().find(|(_, v)| **v == i).unwrap().0.as_str();
                (id(l.source), id(l.target), l.text.as_str())
            })
            .collect()
    }

    #[test]
    fn shapes_become_flowchart_tools() {
        let g = read("A[Start] --> B{Is it?} -->|Yes| C([Done])");
        let tools: Vec<(&str, &str)> = g.nodes.iter().map(|n| (n.tool, n.text.as_str())).collect();
        assert_eq!(
            tools,
            [("flowProcess", "Start"), ("flowDecision", "Is it?"), ("action", "Done")]
        );
        assert_eq!(links(&g), [("A", "B", ""), ("B", "C", "Yes")]);
        let g = read("db[(Database)] -- reads --> p[[Report]]");
        assert_eq!(g.nodes[0].tool, "flowDatabase");
        assert_eq!(g.nodes[1].tool, "flowPredefinedProcess");
        assert_eq!(links(&g), [("db", "p", "reads")]);
    }

    #[test]
    fn groups_link_every_node() {
        let g = read("a & b --> c & d");
        assert_eq!(links(&g), [("a", "c", ""), ("a", "d", ""), ("b", "c", ""), ("b", "d", "")]);
        let g = read("A -.-> B ==> C");
        assert_eq!(links(&g), [("A", "B", ""), ("B", "C", "")]);
        let g = read("x[\"a [b]\"]");
        assert_eq!(g.nodes[0].text, "a [b]");
    }
}
