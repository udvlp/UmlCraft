//! Mind maps: topics are presentations, not model elements, so `create_element`, `connect`
//! and `update_element` take their own path for them.

use super::*;
use umlcraft_notation::mindmap;

/// The keys `update_element` takes for a topic.
const TOPIC_KEYS: [&str; 9] =
    ["id", "diagram", "name", "parent", "index", "side", "folded", "cloud", "color"];

/// The settings only topics have, which other elements refuse: their place and their looks.
const TOPIC_ONLY: [&str; 7] = ["parent", "index", "side", "floating", "folded", "cloud", "color"];

/// Refuses the settings only topics have, given for `what`, another element.
pub(super) fn refuse_topic_settings(args: &Value, what: &str) -> Result<(), String> {
    match TOPIC_ONLY.into_iter().find(|key| args.get(key).is_some()) {
        Some(key) => Err(format!("only mind map topics take `{key}`, not a {what}")),
        None => Ok(()),
    }
}

/// `side` as the tools write it: `left` or `right`.
fn side(args: &Value) -> Result<Option<bool>, String> {
    match opt_str(args, "side") {
        None => Ok(None),
        Some("left") => Ok(Some(true)),
        Some("right") => Ok(Some(false)),
        Some(other) => Err(format!("`side` is `left` or `right`, not `{other}`")),
    }
}

/// How `args` change a topic's look: text, folding, cloud, side and color.
struct Looks {
    text: Option<String>,
    folded: Option<bool>,
    cloud: Option<bool>,
    left: Option<bool>,
    color: Option<umlcraft_model::Color>,
}

impl Looks {
    fn parse(args: &Value) -> Result<Self, String> {
        let color = opt_str(args, "color")
            .map(|c| c.parse().map_err(|_| format!("`color` {c:?} is no color like `#66ccff`")))
            .transpose()?;
        Ok(Self {
            text: opt_str(args, "name").map(str::to_owned),
            folded: bool_arg(args, "folded")?,
            cloud: bool_arg(args, "cloud")?,
            left: side(args)?,
            color,
        })
    }

    fn apply(&self, tx: &mut Tx<'_>, diagram: Id, topic: Id) -> Result<(), ModelError> {
        tx.update_presentation(diagram, topic, |p| {
            if let Shape::Topic { text, folded, boundary, left, .. } = &mut p.shape {
                if let Some(t) = &self.text {
                    *text = t.clone();
                }
                if let Some(v) = self.folded {
                    *folded = v;
                }
                if let Some(v) = self.cloud {
                    *boundary = v;
                }
                if let Some(v) = self.left {
                    *left = v;
                }
            }
            if let Some(c) = self.color {
                p.style.stroke = Some(c);
            }
        })
    }
}

fn tree(host: &dyn Host, diagram: Id) -> Result<mindmap::Tree, String> {
    mindmap::tree(host.document().model(), diagram).ok_or_else(|| "not a diagram".to_owned())
}

/// `create_element` with tool `topic`: a topic `name` below `parent` (the central topic if
/// not given), at `index` among its subtopics, on `side`; with `floating`, a floating topic
/// at `x`, `y`. Folded, with a cloud or a color if `args` say so.
pub(super) fn create_topic(host: &mut dyn Host, diagram: Id, args: &Value) -> Outcome {
    let tree = tree(host, diagram)?;
    let text = opt_str(args, "name").unwrap_or("Topic").to_owned();
    let floating = bool_arg(args, "floating")?.unwrap_or(false);
    let index = opt_num(args, "index").map(|i| i.max(0.0) as usize);
    let side = side(args)?;
    // Text and side are set as the topic is made.
    let looks = Looks { text: None, left: None, ..Looks::parse(args)? };
    let topic = if floating {
        if args.get("parent").is_some() {
            return Err("a floating topic has no `parent`".into());
        }
        let at = match (opt_num(args, "x"), opt_num(args, "y")) {
            (Some(x), Some(y)) => Point::new(x, y),
            _ => free_origin(host.document().model(), diagram),
        };
        change(host, "create_element", |tx| {
            let topic = mindmap::add_floating(tx, diagram, &text, at)?;
            looks.apply(tx, diagram, topic)?;
            Ok(topic)
        })?
    } else {
        let parent = match opt_id(args, "parent")? {
            Some(p) if tree.get(p).is_some() => p,
            Some(p) => return Err(format!("{p} is no topic of this mind map")),
            None => tree.central().ok_or("the mind map has no central topic")?,
        };
        change(host, "create_element", |tx| {
            let topic = mindmap::add_topic(tx, diagram, parent, &text, index, side)?;
            looks.apply(tx, diagram, topic)?;
            Ok(topic)
        })?
    };
    Ok(Reply::json(json!({ "element": topic, "kind": "topic", "name": text })))
}

/// `connect` with tool `topicLink`: a link from topic `source` to topic `target`.
pub(super) fn link_topics(host: &mut dyn Host, diagram: Id, args: &Value) -> Outcome {
    let (source, target) = (id_arg(args, "source")?, id_arg(args, "target")?);
    let link = change(host, "connect", |tx| mindmap::link(tx, diagram, source, target))?;
    Ok(Reply::json(json!({ "element": link, "kind": "topicLink" })))
}

/// `update_element` on a topic: its text (`name`), folding, cloud, side, branch color, or
/// a new place below `parent` at `index`.
pub(super) fn update_topic(host: &mut dyn Host, diagram: Id, id: Id, args: &Value) -> Outcome {
    let keys = args.as_object().into_iter().flat_map(|a| a.keys().map(String::as_str));
    if let Some(key) = keys.into_iter().find(|k| !TOPIC_KEYS.contains(k)) {
        return Err(format!("a topic takes {}, not `{key}`", TOPIC_KEYS[2..].join(", ")));
    }
    let looks = Looks::parse(args)?;
    let parent = opt_id(args, "parent")?;
    let index = opt_num(args, "index").map(|i| i.max(0.0) as usize);
    let tree = tree(host, diagram)?;
    if parent.is_some_and(|p| tree.get(p).is_none()) {
        return Err("`parent` is no topic of this mind map".into());
    }
    change(host, "update_element", |tx| {
        if parent.is_some() || index.is_some() {
            let topic = tree.get(id).ok_or(ModelError::NotFound(id))?;
            let to = parent.or(topic.parent).ok_or(ModelError::NotFound(id))?;
            mindmap::move_topic(tx, diagram, id, to, index, looks.left)?;
        }
        looks.apply(tx, diagram, id)
    })?;
    Ok(Reply::json(json!({ "presentation": id })))
}

/// What `get_diagram` says of a topic beyond its bounds.
pub(super) fn describe(tree: &mindmap::Tree, id: Id, node: &mut Value) {
    let Some(t) = tree.get(id) else { return };
    node["parent"] = json!(t.parent);
    if t.is_top() {
        node["central"] = json!(!t.floating);
        node["floating"] = json!(t.floating);
    } else {
        node["side"] = json!(if tree.is_left(id) { "left" } else { "right" });
        node["level"] = json!(tree.level(id));
    }
    if t.folded {
        node["folded"] = json!(true);
    }
    if t.boundary {
        node["cloud"] = json!(true);
    }
    if tree.main_of(id) == Some(id) {
        node["color"] = json!(tree.branch_color(id).to_string());
    }
}
