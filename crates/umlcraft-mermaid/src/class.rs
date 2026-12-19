//! `classDiagram`: classes with their members and annotations, relations with cardinalities
//! and labels, notes, `direction`.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::text::{generics, is_id, keyword, label, split_unquoted};
use crate::{Out, element, lit};

/// Statements that only style the drawing.
const STYLING: [&str; 8] =
    ["style", "classDef", "cssClass", "click", "link", "callback", "accTitle", "accDescr"];

#[derive(Default)]
struct Class {
    name: String,
    annotations: Vec<String>,
    members: Vec<String>,
}

struct Relation {
    left: usize,
    right: usize,
    /// The heads at the left and right end: `<|`, `|>`, `*`, `o`, `<`, `>` or "".
    heads: (&'static str, &'static str),
    dashed: bool,
    cardinalities: (String, String),
    label: String,
}

#[derive(Default)]
struct Classes {
    list: Vec<Class>,
    index: HashMap<String, usize>,
}

impl Classes {
    /// The class `name` (written with or without its generic type), declared if new.
    fn get(&mut self, name: &str) -> usize {
        let (id, generic) = match name.split_once('~') {
            Some((id, rest)) => (id, Some(rest)),
            None => (name, None),
        };
        let id = id.trim_matches('`');
        if let Some(&i) = self.index.get(id) {
            return i;
        }
        let name = match generic {
            Some(g) => generics(&format!("{id}~{g}")),
            None => id.to_owned(),
        };
        self.list.push(Class { name, ..Class::default() });
        self.index.insert(id.to_owned(), self.list.len() - 1);
        self.list.len() - 1
    }
}

pub(crate) fn build(header: &str, lines: &[(usize, &str)], out: &mut Out) {
    let mut classes = Classes::default();
    let mut relations = Vec::new();
    let mut notes: Vec<(String, Option<usize>)> = Vec::new();
    let mut direction = direction(header);
    // The class whose `{ … }` is open, and how many namespaces are.
    let mut body: Option<usize> = None;
    let mut namespaces = 0usize;
    for &(n, raw) in lines {
        let line = raw.trim();
        if let Some(class) = body {
            if line == "}" {
                body = None;
            } else if let Some(annotation) = annotation(line) {
                classes.list[class].annotations.push(annotation);
            } else {
                let member = line.trim_end_matches('}').trim();
                if !member.is_empty() {
                    classes.list[class].members.push(member.to_owned());
                }
                if line.ends_with('}') {
                    body = None;
                }
            }
            continue;
        }
        let word = line.split_whitespace().next().unwrap_or_default();
        if line == "}" && namespaces > 0 {
            namespaces -= 1;
        } else if STYLING.contains(&word) || word == "title" {
        } else if let Some(d) = keyword(line, "direction") {
            direction = direction_word(d);
        } else if let Some(rest) = keyword(line, "namespace") {
            // The classes are read; the namespace drawn around them is not.
            out.skip(n, line);
            if rest.ends_with('{') {
                namespaces += 1;
            }
        } else if let Some(rest) = keyword(line, "class") {
            let opens = rest.ends_with('{');
            let rest = rest.trim_end_matches('{').trim();
            // `class A["Label"]`, `class A~T~ <<interface>>`, `class A:::style`.
            let (rest, annotation) = match rest.find("<<") {
                Some(at) => (rest[..at].trim(), annotation(&rest[at..])),
                None => (rest, None),
            };
            let (rest, shown) = match rest.split_once('[') {
                Some((id, l)) => (id.trim(), Some(label(l.trim_end_matches(']')))),
                None => (rest, None),
            };
            let id = rest.split(":::").next().unwrap_or_default().trim();
            if !is_id(id.trim_matches('`')) {
                out.skip(n, line);
                continue;
            }
            let class = classes.get(id);
            if let Some(shown) = shown.filter(|s| !s.is_empty()) {
                classes.list[class].name = shown;
            }
            classes.list[class].annotations.extend(annotation);
            if opens {
                body = Some(class);
            }
        } else if line.starts_with("<<") {
            // `<<interface>> Shape`
            match line.split_once(">>") {
                Some((a, id)) if is_id(id.trim()) => {
                    let class = classes.get(id.trim());
                    classes.list[class].annotations.push(a[2..].trim().to_owned());
                }
                _ => out.skip(n, line),
            }
        } else if let Some(rest) = keyword(line, "note") {
            match keyword(rest, "for") {
                Some(rest) => match rest.split_once(char::is_whitespace) {
                    Some((id, text)) if is_id(id) => {
                        let class = classes.get(id);
                        notes.push((label(text), Some(class)));
                    }
                    _ => out.skip(n, line),
                },
                None => notes.push((label(rest), None)),
            }
        } else if let Some(relation) = relation(line, &mut classes) {
            match relation {
                Some(r) => relations.push(r),
                None => out.skip(n, line),
            }
        } else if let Some((id, member)) = line.split_once(':')
            && is_id(id.trim())
        {
            let class = classes.get(id.trim());
            if let Some(annotation) = annotation(member.trim()) {
                classes.list[class].annotations.push(annotation);
            } else {
                classes.list[class].members.push(member.trim().to_owned());
            }
        } else if is_id(line) {
            classes.get(line);
        } else {
            out.skip(n, line);
        }
    }
    emit(out, &classes.list, &relations, &notes, direction);
}

/// The calls that draw what was read.
fn emit(
    out: &mut Out,
    classes: &[Class],
    relations: &[Relation],
    notes: &[(String, Option<usize>)],
    direction: &str,
) {
    out.create_diagram("class", json!({}));
    let diagram = out.diagram();
    let mut made = Vec::with_capacity(classes.len());
    for class in classes {
        let lower: Vec<String> = class.annotations.iter().map(|a| a.to_lowercase()).collect();
        let tool = if lower.iter().any(|a| a == "interface") {
            "interface"
        } else if lower.iter().any(|a| a == "enumeration" || a == "enum") {
            "enumeration"
        } else {
            "class"
        };
        let mut args = json!({ "diagram": diagram, "tool": tool, "name": lit(&class.name) });
        if lower.iter().any(|a| a == "abstract") {
            args["abstract"] = json!(true);
        }
        made.push(out.call("create_element", args));
    }
    for (class, &call) in classes.iter().zip(&made) {
        let enumeration = class.annotations.iter().any(|a| {
            let a = a.to_lowercase();
            a == "enumeration" || a == "enum"
        });
        for m in &class.members {
            let text = if enumeration { label(m) } else { member(m) };
            if !text.is_empty() {
                out.call("add_member", json!({ "owner": element(call), "text": lit(&text) }));
            }
        }
        let stereotypes: Vec<&String> = class
            .annotations
            .iter()
            .filter(|a| {
                !["interface", "enumeration", "enum", "abstract"]
                    .contains(&a.to_lowercase().as_str())
            })
            .collect();
        if !stereotypes.is_empty() {
            out.call("update_element", json!({ "id": element(call), "stereotypes": stereotypes }));
        }
    }
    for r in relations {
        let (tool, source, target) = match r.heads {
            (_, "|>") => (if r.dashed { "realization" } else { "generalization" }, r.left, r.right),
            ("<|", _) => (if r.dashed { "realization" } else { "generalization" }, r.right, r.left),
            ("<", h) if r.dashed && h != ">" => ("dependency", r.right, r.left),
            _ if r.dashed => ("dependency", r.left, r.right),
            _ => ("association", r.left, r.right),
        };
        let mut args = json!({
            "diagram": diagram,
            "tool": tool,
            "source": element(made[source]),
            "target": element(made[target]),
        });
        if !r.label.is_empty() && tool != "generalization" && tool != "realization" {
            args["name"] = json!(lit(&r.label));
        }
        if tool == "association" {
            args["source_end"] = end(r.heads.0, &r.cardinalities.0);
            args["target_end"] = end(r.heads.1, &r.cardinalities.1);
        }
        out.call("connect", args);
    }
    for (text, class) in notes {
        let note = out.call(
            "create_element",
            json!({ "diagram": diagram, "tool": "comment", "name": lit(text) }),
        );
        if let Some(&class) = class.as_ref() {
            out.call(
                "connect",
                json!({
                    "diagram": diagram,
                    "tool": "noteAnchor",
                    "source": element(note),
                    "target": element(made[class]),
                }),
            );
        }
    }
    out.call("arrange_diagram", json!({ "diagram": diagram, "direction": direction }));
}

/// An association end: the diamond or arrow its head draws, and its multiplicity.
fn end(head: &str, cardinality: &str) -> Value {
    let mut end = Map::new();
    match head {
        "*" => drop(end.insert("aggregation".into(), json!("composite"))),
        "o" => drop(end.insert("aggregation".into(), json!("shared"))),
        "<" | ">" => drop(end.insert("navigability".into(), json!("navigable"))),
        _ => {}
    }
    if !cardinality.is_empty() {
        end.insert("multiplicity".into(), json!(cardinality));
    }
    Value::Object(end)
}

fn direction(header: &str) -> &'static str {
    header.split_whitespace().nth(1).map_or("down", direction_word)
}

fn direction_word(word: &str) -> &'static str {
    match word.trim().trim_end_matches(';') {
        "LR" | "RL" => "right",
        _ => "down",
    }
}

/// `<<interface>>` as `interface`.
fn annotation(text: &str) -> Option<String> {
    let inner = text.trim().strip_prefix("<<")?.split_once(">>")?.0.trim();
    (!inner.is_empty()).then(|| inner.to_owned())
}

/// A relation between two classes: `None` if the line is none, `Some(None)` if it is one that
/// cannot be drawn (a lollipop interface).
fn relation(line: &str, classes: &mut Classes) -> Option<Option<Relation>> {
    let (body, label) = match split_unquoted(line, ':') {
        Some((body, text)) => (body, label(text)),
        None => (line, String::new()),
    };
    let at = ["--", ".."].iter().filter_map(|op| find_unquoted(body, op)).min()?;
    let dashed = &body[at..at + 2] == "..";
    let (before, after) = (&body[..at], &body[at + 2..]);
    if before.trim_end().ends_with("()") || after.trim_start().starts_with("()") {
        return Some(None);
    }
    let right_head = ["|>", "*", ">"].into_iter().find(|h| after.starts_with(h)).or_else(|| {
        let o = after.strip_prefix('o')?;
        o.starts_with(|c: char| c.is_whitespace() || c == '"').then_some("o")
    });
    let after = &after[right_head.map_or(0, str::len)..];
    let left_head = ["<|", "*", "<"].into_iter().find(|h| before.ends_with(h)).or_else(|| {
        let o = before.strip_suffix('o')?;
        (o.is_empty() || o.ends_with(|c: char| c.is_whitespace() || c == '"')).then_some("o")
    });
    let before = &before[..before.len() - left_head.map_or(0, str::len)];
    let (left, left_card) = match before.trim_end().strip_suffix('"') {
        Some(rest) => {
            let open = rest.rfind('"')?;
            (&rest[..open], rest[open + 1..].trim())
        }
        None => (before, ""),
    };
    let (right, right_card) = match after.trim_start().strip_prefix('"') {
        Some(rest) => {
            let close = rest.find('"')?;
            (&rest[close + 1..], rest[..close].trim())
        }
        None => (after, ""),
    };
    let (left, right) = (left.trim(), right.trim());
    if !is_id(left.trim_matches('`')) || !is_id(right.trim_matches('`')) {
        return None;
    }
    Some(Some(Relation {
        left: classes.get(left),
        right: classes.get(right),
        heads: (left_head.unwrap_or(""), right_head.unwrap_or("")),
        dashed,
        cardinalities: (left_card.to_owned(), right_card.to_owned()),
        label,
    }))
}

fn find_unquoted(text: &str, pattern: &str) -> Option<usize> {
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && text[i..].starts_with(pattern) {
            return Some(i);
        }
    }
    None
}

/// A member as Mermaid writes it (`+String name`, `+deposit(amount) bool`, `count$`) as UML
/// writes it in a class box (`+ name : String`, `+ deposit(amount) : bool`, `count {static}`).
pub(crate) fn member(text: &str) -> String {
    let flag = |c: char| if c == '$' { " {static}" } else { " {abstract}" };
    let mut t = generics(text.trim());
    let mut flags = String::new();
    // `$` static and `*` abstract stand at the end, or right after the parentheses.
    while let Some(c) = t.trim_end().chars().last().filter(|c| matches!(c, '$' | '*')) {
        flags.push_str(flag(c));
        t = t.trim_end()[..t.trim_end().len() - 1].to_owned();
    }
    if let Some(close) = t.rfind(')') {
        let rest = t[close + 1..].trim_start().to_owned();
        if let Some(c) = rest.chars().next().filter(|c| matches!(c, '$' | '*')) {
            flags.push_str(flag(c));
            t = format!("{} {}", &t[..=close], &rest[1..]);
        }
    }
    let t = t.trim();
    let (visibility, t) = match t.chars().next() {
        Some(c @ ('+' | '-' | '#' | '~')) => (format!("{c} "), t[1..].trim_start()),
        _ => (String::new(), t),
    };
    let body = match (t.find('('), t.rfind(')')) {
        (Some(open), Some(close)) if open < close => {
            let name = t[..open].trim();
            let params: Vec<String> = t[open + 1..close]
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(typed)
                .collect();
            let ret = t[close + 1..].trim().trim_start_matches(':').trim();
            let ret = if ret.is_empty() { String::new() } else { format!(" : {ret}") };
            format!("{name}({}){ret}", params.join(", "))
        }
        _ => match t.split_once('=') {
            Some((left, value)) => format!("{} = {}", typed(left.trim()), value.trim()),
            None => typed(t),
        },
    };
    format!("{visibility}{body}{flags}").trim().to_owned()
}

/// `int count` or `count: int` as `count : int`; a single word is the name.
fn typed(text: &str) -> String {
    if let Some((name, ty)) = text.split_once(':') {
        return format!("{} : {}", name.trim(), ty.trim());
    }
    match text.trim().rsplit_once(char::is_whitespace) {
        Some((ty, name)) => format!("{} : {}", name.trim(), ty.trim()),
        None => text.trim().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_read_as_uml_writes_them() {
        assert_eq!(member("+String owner"), "+ owner : String");
        assert_eq!(member("-List~int~ ids"), "- ids : List<int>");
        assert_eq!(member("+deposit(amount) bool"), "+ deposit(amount) : bool");
        assert_eq!(
            member("+withdraw(int amount, String why)"),
            "+ withdraw(amount : int, why : String)"
        );
        assert_eq!(member("count$"), "count {static}");
        assert_eq!(member("+area()* double"), "+ area() : double {abstract}");
        assert_eq!(member("+area() double*"), "+ area() : double {abstract}");
        assert_eq!(member("name: String"), "name : String");
        assert_eq!(member("int size = 0"), "size : int = 0");
    }

    #[test]
    fn relations_read_their_heads_and_cardinalities() {
        let mut classes = Classes::default();
        let r = relation("Customer \"1\" --> \"*\" Ticket : buys", &mut classes).unwrap().unwrap();
        assert_eq!((r.heads, r.dashed), (("", ">"), false));
        assert_eq!(r.cardinalities, ("1".to_owned(), "*".to_owned()));
        assert_eq!(r.label, "buys");
        let r = relation("Animal <|-- Duck", &mut classes).unwrap().unwrap();
        assert_eq!(r.heads, ("<|", ""));
        let r = relation("Car *-- Wheel", &mut classes).unwrap().unwrap();
        assert_eq!(r.heads, ("*", ""));
        let r = relation("Pond o-- Duck", &mut classes).unwrap().unwrap();
        assert_eq!(r.heads, ("o", ""));
        let r = relation("Shape ..|> Drawable", &mut classes).unwrap().unwrap();
        assert_eq!((r.heads, r.dashed), (("", "|>"), true));
        assert!(relation("Bar ()-- Foo", &mut classes).unwrap().is_none());
        assert!(relation("Duck : +swim()", &mut classes).is_none());
        let names: Vec<&str> = classes.list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["Customer", "Ticket", "Animal", "Duck", "Car", "Wheel", "Pond", "Shape", "Drawable"]
        );
    }
}
