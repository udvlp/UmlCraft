//! `mindmap`: topics by their indentation, the first one the central topic. Shapes, icons and
//! classes are not read.

use serde_json::json;

use crate::text::label;
use crate::{Out, element, lit};

pub(crate) fn build(lines: &[(usize, &str)], out: &mut Out) {
    out.create_diagram("mind_map", json!({}));
    let diagram = out.diagram();
    let central = format!("${}.central", out.diagram);
    // The topics above the one being read: their indentation and the call that made them
    // (`None`: the central topic).
    let mut path: Vec<(usize, Option<usize>)> = Vec::new();
    for &(_, raw) in lines {
        let trimmed = raw.trim();
        if trimmed.starts_with("::icon(") || trimmed.starts_with(":::") {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        let text = topic(trimmed);
        if path.is_empty() {
            out.call("update_element", json!({ "id": central, "name": lit(&text) }));
            path.push((indent, None));
            continue;
        }
        while path.len() > 1 && path.last().is_some_and(|&(i, _)| i >= indent) {
            path.pop();
        }
        let mut args = json!({ "diagram": diagram, "tool": "topic", "name": lit(&text) });
        if let Some(Some(parent)) = path.last().map(|&(_, call)| call) {
            args["parent"] = json!(element(parent));
        }
        let call = out.call("create_element", args);
        path.push((indent, Some(call)));
    }
}

/// A topic's text: `id[text]`, `id((text))`, `id))text((`, … or the line itself.
fn topic(line: &str) -> String {
    let line = line.split(":::").next().unwrap_or(line).trim();
    for (open, close) in
        [("((", "))"), ("))", "(("), ("{{", "}}"), ("[", "]"), ("(", ")"), (")", "(")]
    {
        if let Some(at) = line.find(open)
            && line.ends_with(close)
            && at + open.len() <= line.len() - close.len()
        {
            return label(&line[at + open.len()..line.len() - close.len()]);
        }
    }
    label(line)
}

#[cfg(test)]
mod tests {
    use super::topic;

    #[test]
    fn topics_lose_their_shapes() {
        assert_eq!(topic("root((Mind map))"), "Mind map");
        assert_eq!(topic("id))Bang(("), "Bang");
        assert_eq!(topic("Research"), "Research");
        assert_eq!(topic("a[\"Pros and cons\"]"), "Pros and cons");
    }
}
