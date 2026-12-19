//! Mermaid diagrams (<https://mermaid.js.org>) for UmlCraft: the text read as calls of
//! UmlCraft's MCP tools (`create_diagram`, `create_element`, `add_member`, `connect`, …), which
//! `umlcraft-mcp` runs as one batch, one undo step. Going through the tools, an import is built
//! the way an MCP client builds a diagram, checked as theirs are, and laid out afterwards by
//! `arrange_diagram`; Mermaid's own layout is not kept, as Mermaid has none in its text.
//!
//! Read are class, state, sequence, entity relationship and requirement diagrams, flowcharts and
//! mind maps, from a file of Mermaid code or from the `mermaid` code blocks of a Markdown file.
//! What a reader does not understand is left out and listed in [`Import::skipped`]; styling
//! (`classDef`, `style`, `click`, …) is left out silently.

use serde_json::{Value, json};

mod class;
mod er;
mod flowchart;
mod mindmap;
mod requirement;
mod sequence;
mod state;
mod text;

/// The kinds of Mermaid diagram read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Class,
    State,
    Sequence,
    EntityRelationship,
    Flowchart,
    MindMap,
    Requirement,
}

/// A diagram of an import: its kind, name, and the call that creates it (whose reply has its
/// id as `diagram`).
#[derive(Clone, Debug, PartialEq)]
pub struct Diagram {
    pub kind: Kind,
    pub name: String,
    pub call: usize,
}

/// A statement left out, by its line in the text (from 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub line: usize,
    pub text: String,
}

/// What [`translate`] makes of a text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Import {
    pub diagrams: Vec<Diagram>,
    /// The tool calls, `{"tool": …, "arguments": …}`, as `batch` takes them: a string
    /// `$<index>.<field>` stands for a field of an earlier call's reply.
    pub calls: Vec<Value>,
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("no Mermaid diagram found")]
    Empty,
    /// The diagram type, as its first word gives it (`gantt`, `pie`, …).
    #[error("Mermaid `{0}` diagrams cannot be imported")]
    Unsupported(String),
}

/// Reads `text`, Mermaid code or Markdown with `mermaid` code blocks, as calls that make its
/// diagrams in the package `owner` (an id). A diagram without a title is called `name`.
/// Diagram types UmlCraft has no counterpart for fail the whole text.
pub fn translate(text: &str, owner: &str, name: &str) -> Result<Import, Error> {
    let mut import = Import::default();
    let blocks = blocks(text);
    if blocks.iter().all(|b| b.iter().all(|(_, l)| text::is_blank(l))) {
        return Err(Error::Empty);
    }
    for block in blocks {
        let (title, lines) = front_matter(&block);
        let mut lines = lines.into_iter().filter(|(_, l)| !text::is_blank(l));
        let Some((_, header)) = lines.next() else { continue };
        let rest: Vec<(usize, &str)> = lines.collect();
        let keyword = header.split_whitespace().next().unwrap_or_default().trim_end_matches(';');
        let kind = match keyword {
            "classDiagram" | "classDiagram-v2" => Kind::Class,
            "stateDiagram" | "stateDiagram-v2" => Kind::State,
            "sequenceDiagram" => Kind::Sequence,
            "erDiagram" => Kind::EntityRelationship,
            "flowchart" | "flowchart-elk" | "graph" => Kind::Flowchart,
            "mindmap" => Kind::MindMap,
            "requirementDiagram" => Kind::Requirement,
            other => return Err(Error::Unsupported(other.to_owned())),
        };
        // A `title` statement names the diagram as the front matter does.
        let titled = rest.iter().find_map(|(_, l)| text::keyword(l.trim(), "title"));
        let name = title.or(titled.map(text::label)).unwrap_or_else(|| name.to_owned());
        let mut out = Out {
            calls: &mut import.calls,
            skipped: &mut import.skipped,
            diagram: 0,
            owner,
            name: &name,
        };
        match kind {
            Kind::Class => class::build(header, &rest, &mut out),
            Kind::State => state::build(&rest, &mut out),
            Kind::Sequence => sequence::build(&rest, &mut out),
            Kind::EntityRelationship => er::build(&rest, &mut out),
            Kind::Flowchart => flowchart::build(header, &rest, &mut out),
            Kind::MindMap => mindmap::build(&rest, &mut out),
            Kind::Requirement => requirement::build(&rest, &mut out),
        }
        let call = out.diagram;
        import.diagrams.push(Diagram { kind, name, call });
    }
    if import.diagrams.is_empty() {
        return Err(Error::Empty);
    }
    Ok(import)
}

/// The Mermaid code of `text`, by line number: its ```` ```mermaid ```` (or `:::mermaid`) blocks
/// if it has any, else all of it.
fn blocks(text: &str) -> Vec<Vec<(usize, &str)>> {
    let lines: Vec<(usize, &str)> = text.lines().enumerate().map(|(i, l)| (i + 1, l)).collect();
    let opens = |l: &str| {
        let l = l.trim();
        ["```mermaid", "~~~mermaid", ":::mermaid"].iter().any(|f| l.starts_with(f))
    };
    if !lines.iter().any(|(_, l)| opens(l)) {
        return vec![lines];
    }
    let mut blocks = Vec::new();
    let mut current: Option<Vec<(usize, &str)>> = None;
    for (n, l) in lines {
        match &mut current {
            None if opens(l) => current = Some(Vec::new()),
            None => {}
            Some(block) => {
                let t = l.trim();
                if t == "```" || t == "~~~" || t == ":::" {
                    blocks.extend(current.take());
                } else {
                    block.push((n, l));
                }
            }
        }
    }
    blocks.extend(current);
    blocks
}

/// The title of a block's front matter (`---` … `---`) and the lines after it, without
/// comments (`%% …`) and directives (`%%{init: …}%%`).
fn front_matter<'a>(lines: &[(usize, &'a str)]) -> (Option<String>, Vec<(usize, &'a str)>) {
    let mut rest = lines.iter().copied().skip_while(|(_, l)| l.trim().is_empty()).peekable();
    let mut title = None;
    if rest.peek().is_some_and(|(_, l)| l.trim() == "---") {
        rest.next();
        for (_, l) in rest.by_ref() {
            let l = l.trim();
            if l == "---" {
                break;
            }
            if let Some(t) = l.strip_prefix("title:") {
                title = Some(text::label(t));
            }
        }
    }
    (title, rest.filter(|(_, l)| !l.trim_start().starts_with("%%")).collect())
}

/// Where the calls of one diagram go.
pub(crate) struct Out<'a> {
    calls: &'a mut Vec<Value>,
    skipped: &'a mut Vec<Skipped>,
    /// The call that creates the diagram.
    diagram: usize,
    owner: &'a str,
    name: &'a str,
}

impl Out<'_> {
    /// Adds a call; returns its index.
    pub(crate) fn call(&mut self, tool: &str, arguments: Value) -> usize {
        self.calls.push(json!({ "tool": tool, "arguments": arguments }));
        self.calls.len() - 1
    }

    /// Creates the diagram, of `kind` with the settings `extra` (an object).
    pub(crate) fn create_diagram(&mut self, kind: &str, extra: Value) {
        let mut arguments = json!({ "kind": kind, "name": lit(self.name), "owner": self.owner });
        if let (Some(args), Value::Object(extra)) = (arguments.as_object_mut(), extra) {
            args.extend(extra);
        }
        self.diagram = self.call("create_diagram", arguments);
    }

    /// The diagram, as a reference.
    pub(crate) fn diagram(&self) -> String {
        format!("${}.diagram", self.diagram)
    }

    pub(crate) fn owner(&self) -> &str {
        self.owner
    }

    pub(crate) fn skip(&mut self, line: usize, text: &str) {
        self.skipped.push(Skipped { line, text: text.trim().to_owned() });
    }
}

/// The element a call created, as a reference.
pub(crate) fn element(call: usize) -> String {
    format!("${call}.element")
}

/// `text` as a string argument of a batch, where a leading `$` would start a reference.
pub(crate) fn lit(text: &str) -> String {
    if text.starts_with('$') { format!("${text}") } else { text.to_owned() }
}
