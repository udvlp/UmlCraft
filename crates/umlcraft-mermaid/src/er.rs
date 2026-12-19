//! `erDiagram`: entities with their attributes and relationships, drawn in IE notation (crow's
//! feet), as Mermaid draws them. A relationship runs from the entity taken once to the one
//! taken many times, which gets the foreign key: attributes Mermaid marks `FK` are left out, the
//! line brings them. How many exactly (zero or one, one or more) is not kept. Mermaid's solid
//! line stands for an identifying relationship, but its own examples draw every relationship
//! so (`CUSTOMER ||--o{ ORDER`): solid and dashed lines are both read as non-identifying.

use std::collections::HashMap;

use serde_json::json;

use crate::text::{is_id, label, split_unquoted};
use crate::{Out, element, lit};

struct Entity {
    name: String,
    /// (name, type, primary key)
    attributes: Vec<(String, String, bool)>,
}

struct Relationship {
    left: usize,
    right: usize,
    /// Whether each end is taken many times.
    many: (bool, bool),
    label: String,
}

#[derive(Default)]
struct Entities {
    list: Vec<Entity>,
    index: HashMap<String, usize>,
}

impl Entities {
    fn get(&mut self, id: &str) -> usize {
        // `CUSTOMER["Customer"]` names the entity.
        let (id, name) = match id.split_once('[') {
            Some((id, name)) => (id.trim(), Some(label(name.trim_end_matches(']')))),
            None => (id.trim(), None),
        };
        let id = id.trim_matches('"');
        let i = match self.index.get(id) {
            Some(&i) => i,
            None => {
                self.list.push(Entity { name: id.to_owned(), attributes: Vec::new() });
                self.index.insert(id.to_owned(), self.list.len() - 1);
                self.list.len() - 1
            }
        };
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            self.list[i].name = name;
        }
        i
    }
}

pub(crate) fn build(lines: &[(usize, &str)], out: &mut Out) {
    let mut entities = Entities::default();
    let mut relationships = Vec::new();
    let mut body: Option<usize> = None;
    for &(n, raw) in lines {
        let line = raw.trim();
        if let Some(entity) = body {
            if line == "}" {
                body = None;
            } else if let Some(attribute) = attribute(line) {
                if let Some(attribute) = attribute {
                    entities.list[entity].attributes.push(attribute);
                }
            } else {
                out.skip(n, line);
            }
            continue;
        }
        let word = line.split_whitespace().next().unwrap_or_default();
        if ["title", "direction", "style", "classDef", "class", "accTitle", "accDescr"]
            .contains(&word)
        {
        } else if let Some(name) = line.strip_suffix('{') {
            if is_id(name.trim().split('[').next().unwrap_or_default()) {
                body = Some(entities.get(name));
            } else {
                out.skip(n, line);
            }
        } else if let Some(r) = relationship(line, &mut entities) {
            relationships.push(r);
        } else if is_id(line) {
            entities.get(line);
        } else {
            out.skip(n, line);
        }
    }
    emit(out, &entities.list, &relationships);
}

fn emit(out: &mut Out, entities: &[Entity], relationships: &[Relationship]) {
    out.create_diagram("entity_relationship", json!({ "notation": "ie" }));
    let diagram = out.diagram();
    let made: Vec<usize> = entities
        .iter()
        .map(|e| {
            out.call(
                "create_element",
                json!({ "diagram": diagram, "tool": "erEntity", "name": lit(&e.name) }),
            )
        })
        .collect();
    for (entity, &call) in entities.iter().zip(&made) {
        for (name, datatype, key) in &entity.attributes {
            let text =
                if datatype.is_empty() { name.clone() } else { format!("{name} : {datatype}") };
            out.call(
                "add_member",
                json!({ "owner": element(call), "text": lit(&text), "key": key }),
            );
        }
    }
    for r in relationships {
        // From the entity taken once to the one taken many times.
        let (parent, child) =
            if r.many.0 && !r.many.1 { (r.right, r.left) } else { (r.left, r.right) };
        let tool = match r.many {
            (true, true) => "erManyToMany",
            _ => "erNonIdentifying",
        };
        let mut args = json!({
            "diagram": diagram,
            "tool": tool,
            "source": element(made[parent]),
            "target": element(made[child]),
        });
        if !r.label.is_empty() {
            args["name"] = json!(lit(&r.label));
        }
        out.call("connect", args);
    }
    out.call("arrange_diagram", json!({ "diagram": diagram }));
}

/// `type name PK "comment"`: `None` if the line is none, `Some(None)` for a foreign key, which
/// the relationship's line brings.
#[allow(clippy::type_complexity)]
fn attribute(line: &str) -> Option<Option<(String, String, bool)>> {
    let line = split_unquoted(line, '"').map_or(line, |(before, _)| before);
    let mut words = line.split_whitespace();
    let datatype = words.next()?;
    let name = words.next()?;
    let keys: Vec<String> =
        words.flat_map(|w| w.split(',')).map(|k| k.trim().to_uppercase()).collect();
    if keys.iter().any(|k| k == "FK") {
        return Some(None);
    }
    let primary = keys.iter().any(|k| k == "PK");
    Some(Some((name.to_owned(), datatype.replace('~', ""), primary)))
}

/// `A ||--o{ B : label`.
fn relationship(line: &str, entities: &mut Entities) -> Option<Relationship> {
    let (body, text) = match split_unquoted(line, ':') {
        Some((body, text)) => (body.trim(), label(text)),
        None => (line, String::new()),
    };
    let mut words = body.split_whitespace();
    let (left, op, right) = (words.next()?, words.next()?, words.next()?);
    if words.next().is_some() || op.len() < 6 {
        return None;
    }
    let (left_end, rest) = op.split_at(2);
    let (line_kind, right_end) = rest.split_at(rest.len() - 2);
    if line_kind != "--" && line_kind != ".." {
        return None;
    }
    let many = |end: &str| match end {
        "}o" | "}|" | "o{" | "|{" => Some(true),
        "|o" | "||" | "o|" => Some(false),
        _ => None,
    };
    let many = (many(left_end)?, many(right_end)?);
    if !is_id(left) || !is_id(right) {
        return None;
    }
    Some(Relationship { left: entities.get(left), right: entities.get(right), many, label: text })
}
