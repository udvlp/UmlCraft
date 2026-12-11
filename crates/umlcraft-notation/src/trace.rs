//! Traceability maps (`DiagramKind::TraceabilityMap`): what an element depends on, left of it,
//! and what depends on it, right of it, followed through the model to the depth the map
//! asks for and laid out like a mind map ([`crate::mindmap`]). The map stores only where it
//! starts and how far it goes (`umlcraft_model::TraceabilityProps`); its topics are computed
//! each time the scene is built, one node per element whose id is the element's, so a click
//! selects the element.
//!
//! A relationship leads from the element that depends to the one it depends on: from client
//! to supplier (dependencies, realizations and the requirement relations, which are
//! dependencies with a stereotype), from the specific to the general element, from the
//! including to the included use case, from the extending to the extended one, and along an
//! association to an end marked navigable. An element also depends on the diagrams it owns.

use std::collections::{HashMap, HashSet, VecDeque};

use umlcraft_model::{
    DiagramKind, ElementKind, Id, Model, Navigability, Point, Rect, RefRole, Style,
    TraceabilityProps, Tx,
};

use crate::mindmap::{self, Topic, Tree};
use crate::scene::{NodeShape, Scene, TextMeasure, keyword_text};

/// The settings of the traceability map `diagram`.
pub fn props(model: &Model, diagram: Id) -> Option<&TraceabilityProps> {
    match model.get(diagram)?.kind() {
        ElementKind::Diagram(p) if p.diagram == DiagramKind::TraceabilityMap => Some(&p.trace),
        _ => None,
    }
}

/// Changes the settings of the traceability map `diagram`.
pub fn set_props(
    tx: &mut Tx<'_>,
    diagram: Id,
    f: impl FnOnce(&mut TraceabilityProps),
) -> umlcraft_model::Result<()> {
    tx.update(diagram, |data| {
        if let ElementKind::Diagram(p) = &mut data.kind {
            f(&mut p.trace);
            p.trace.depth = p.trace.depth.clamp(1, umlcraft_model::trace::MAX_DEPTH);
        }
    })
}

/// Whether a map may start at an element of `kind`: anything but the project, diagrams,
/// relationships and what lives inside other elements' boxes.
pub fn can_start_at(kind: &ElementKind) -> bool {
    !kind.is_relationship()
        && !matches!(
            kind,
            ElementKind::Model
                | ElementKind::Diagram(_)
                | ElementKind::Structogram(_)
                | ElementKind::CrudAccess(_)
        )
}

/// One step from an element to another, and what the relationship is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub other: Id,
    pub relation: String,
}

/// Every element's steps to what it depends on (`targets`) and from what depends on it
/// (`sources`).
#[derive(Debug, Default)]
pub struct Relations {
    targets: HashMap<Id, Vec<Step>>,
    sources: HashMap<Id, Vec<Step>>,
}

impl Relations {
    pub fn of(model: &Model, diagrams: bool) -> Self {
        let mut r = Self::default();
        for e in model.elements() {
            let label = || {
                e.data().stereotypes.first().cloned().unwrap_or_else(|| e.kind().type_name().into())
            };
            for (from, to) in ends(e.kind()) {
                r.add(model, from, to, label());
            }
            if diagrams
                && let ElementKind::Diagram(p) = e.kind()
                && p.diagram != DiagramKind::TraceabilityMap
                && let Some(owner) = e.owner()
            {
                r.add(model, owner, e.id(), "diagram".into());
            }
        }
        // Siblings in a stable order: by name, then id.
        let name = |id: Id| model.get(id).map_or(String::new(), |e| e.name().to_lowercase());
        for steps in r.targets.values_mut().chain(r.sources.values_mut()) {
            steps.sort_by_cached_key(|s| (name(s.other), s.other));
        }
        r
    }

    fn add(&mut self, model: &Model, from: Id, to: Id, relation: String) {
        if from == to || !model.contains(from) || !model.contains(to) {
            return;
        }
        let entry = self.targets.entry(from).or_default();
        if !entry.iter().any(|s| s.other == to && s.relation == relation) {
            entry.push(Step { other: to, relation: relation.clone() });
            self.sources.entry(to).or_default().push(Step { other: from, relation });
        }
    }

    pub fn targets(&self, id: Id) -> &[Step] {
        self.targets.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn sources(&self, id: Id) -> &[Step] {
        self.sources.get(&id).map_or(&[], Vec::as_slice)
    }
}

/// The dependencies a relationship of `kind` makes, each from the element that depends to the
/// one it depends on.
fn ends(kind: &ElementKind) -> Vec<(Id, Id)> {
    if let ElementKind::Association(a) = kind {
        let [x, y] = &a.ends;
        let mut out = Vec::new();
        if y.navigability == Navigability::Navigable {
            out.push((x.participant, y.participant));
        }
        if x.navigability == Navigability::Navigable {
            out.push((y.participant, x.participant));
        }
        return out;
    }
    if !kind.is_relationship() {
        return Vec::new();
    }
    let refs = kind.references();
    let find = |roles: &[RefRole]| refs.iter().find(|(_, r)| roles.contains(r)).map(|(id, _)| *id);
    let from = find(&[RefRole::Client, RefRole::Specific, RefRole::Including, RefRole::Extension]);
    let to = find(&[RefRole::Supplier, RefRole::General, RefRole::Addition, RefRole::Extended]);
    from.zip(to).into_iter().collect()
}

/// An element on the map: where it hangs, on which side, and the relationship that led to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub element: Id,
    pub parent: Option<Id>,
    pub left: bool,
    pub level: usize,
    pub relation: String,
}

/// The elements the map `diagram` shows: its root, then what the root depends on (left) and
/// what depends on it (right), each followed as deep as the map goes. The map is walked
/// breadth-first, so an element shows once, where the fewest steps reach it (on a tie, the
/// left side and the earlier sibling win), and everything within the depth shows; the
/// relationships back to an element shown are not followed again.
pub fn entries(model: &Model, diagram: Id) -> Vec<Entry> {
    let Some(p) = props(model, diagram).copied() else { return Vec::new() };
    let Some(root) = p.root.filter(|&r| model.contains(r)) else { return Vec::new() };
    let relations = Relations::of(model, p.diagrams);
    let mut out =
        vec![Entry { element: root, parent: None, left: false, level: 0, relation: String::new() }];
    let mut seen: HashSet<Id> = HashSet::from([root]);
    let mut queue: VecDeque<(Id, bool, usize)> = [(true, p.targets), (false, p.sources)]
        .into_iter()
        .filter(|&(_, on)| on)
        .map(|(left, _)| (root, left, 0))
        .collect();
    while let Some((from, left, level)) = queue.pop_front() {
        if level >= usize::from(p.depth) {
            continue;
        }
        let steps = if left { relations.targets(from) } else { relations.sources(from) };
        for step in steps {
            if seen.insert(step.other) {
                out.push(Entry {
                    element: step.other,
                    parent: Some(from),
                    left,
                    level: level + 1,
                    relation: step.relation.clone(),
                });
                queue.push_back((step.other, left, level + 1));
            }
        }
    }
    out
}

/// Whether `entry` gets a keyword row above its name: the relationship that led to it.
fn has_keyword(entry: &Entry) -> bool {
    !matches!(entry.relation.as_str(), "" | "diagram")
}

/// What a topic of the map says: the relationship that led to it as a keyword, then the
/// element's name.
fn topic_text(model: &Model, entry: &Entry, guillemets: bool) -> String {
    let name = crate::member::display_name(model, entry.element);
    if has_keyword(entry) {
        format!("{}\n{name}", keyword_text(&entry.relation, guillemets))
    } else {
        name
    }
}

/// The scene of the traceability map `diagram`: its elements as mind map topics, the root
/// in the middle, kept right and below of the diagram's origin.
pub fn scene(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Scene {
    let entries = entries(model, diagram);
    if entries.is_empty() {
        return Scene::empty();
    }
    let guillemets = measure.display().guillemets;
    let keywords: HashSet<Id> =
        entries.iter().filter(|e| has_keyword(e)).map(|e| e.element).collect();
    let topics: Vec<Topic> = entries
        .iter()
        .map(|e| Topic {
            id: e.element,
            bounds: Rect::new(mindmap::CENTRAL_AT.x, mindmap::CENTRAL_AT.y, 0.0, 0.0),
            text: topic_text(model, e, guillemets),
            parent: e.parent,
            floating: false,
            left: e.left,
            folded: false,
            boundary: false,
            style: Style::default(),
        })
        .collect();
    let tree = Tree::new(topics);
    let rects = mindmap::layout_tree(&tree, measure);
    // Everything right and below of (20, 20), however far the left side reaches.
    let all = rects.values().copied().reduce(|a, b| a.union(&b)).unwrap_or_default();
    let (dx, dy) = (20.0 - all.x, 20.0 - all.y);
    let mut nodes: Vec<NodeShape> = tree
        .topics()
        .iter()
        .filter_map(|t| {
            let rect = rects.get(&t.id)?.translate(dx, dy);
            let level = tree.level(t.id);
            let (rect, figure, mut rows) =
                mindmap::topic_layout(&t.text, level, &t.style, Some(t.id), rect, measure);
            // The keyword above the name is no part of it.
            if keywords.contains(&t.id) {
                rows[0].element = None;
                rows[0].italic = true;
            }
            Some(NodeShape {
                id: t.id,
                element: Some(t.id),
                rect,
                figure,
                rows,
                fill: None,
                stroke: None,
            })
        })
        .collect();
    mindmap::dress(&tree, &mut nodes);
    Scene { nodes, edges: Vec::new(), sequence: None }
}

/// Where the map's root is drawn, for tests and the MCP server.
pub fn root_at(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Option<Point> {
    let root = props(model, diagram)?.root?;
    Some(scene(model, diagram, measure).node(root)?.rect.origin())
}

#[cfg(test)]
mod tests {
    use super::*;
    use umlcraft_model::{Document, ElementData};

    #[test]
    fn a_map_shows_what_its_root_depends_on_left_and_what_depends_on_it_right() {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let mut ids = HashMap::new();
        doc.edit("model", |tx| {
            for name in ["Order", "Customer", "Invoice", "Payment"] {
                ids.insert(name, tx.create(root, ElementData::new(name, ElementKind::class()))?);
            }
            // Order depends on Customer, Invoice on Order, Payment on Invoice.
            for (client, supplier) in
                [("Order", "Customer"), ("Invoice", "Order"), ("Payment", "Invoice")]
            {
                tx.create(
                    root,
                    ElementData::new(
                        "",
                        ElementKind::Dependency(umlcraft_model::DirectedProps {
                            client: ids[client],
                            supplier: ids[supplier],
                        }),
                    ),
                )?;
            }
            let mut kind = ElementKind::diagram(DiagramKind::TraceabilityMap);
            if let ElementKind::Diagram(p) = &mut kind {
                p.trace.root = Some(ids["Order"]);
            }
            ids.insert("map", tx.create(root, ElementData::new("Trace", kind))?);
            Ok(())
        })
        .unwrap();
        let map = ids["map"];
        let shown = |doc: &Document| -> Vec<(Id, bool, usize)> {
            entries(doc.model(), map).iter().map(|e| (e.element, e.left, e.level)).collect()
        };
        assert_eq!(
            shown(&doc),
            [(ids["Order"], false, 0), (ids["Customer"], true, 1), (ids["Invoice"], false, 1)]
        );
        doc.edit("deeper", |tx| set_props(tx, map, |p| p.depth = 2)).unwrap();
        assert_eq!(shown(&doc).last(), Some(&(ids["Payment"], false, 2)));
        let scene = scene(doc.model(), map, &crate::scene::ApproxMeasure);
        let (order, customer) =
            (scene.node(ids["Order"]).unwrap(), scene.node(ids["Customer"]).unwrap());
        assert!(customer.rect.right() < order.rect.x);
        assert!(customer.rows.iter().any(|r| r.text.contains("dependency")));
        // Deleting the root leaves an empty map.
        doc.edit("delete", |tx| tx.delete(ids["Order"])).unwrap();
        assert!(entries(doc.model(), map).is_empty());
    }

    /// A model with classes `names`, a dependency for each pair of `depends` (client,
    /// supplier) and a traceability map from `root` as deep as `depth`.
    fn map(
        names: &[&'static str],
        depends: &[(&str, &str)],
        root: &str,
        depth: u8,
    ) -> (Document, HashMap<&'static str, Id>) {
        let mut doc = Document::new(Model::new("m"));
        let owner = doc.model().root();
        let mut ids = HashMap::new();
        doc.edit("model", |tx| {
            for &name in names {
                ids.insert(name, tx.create(owner, ElementData::new(name, ElementKind::class()))?);
            }
            for (client, supplier) in depends {
                let kind = ElementKind::Dependency(umlcraft_model::DirectedProps {
                    client: ids[client],
                    supplier: ids[supplier],
                });
                tx.create(owner, ElementData::new("", kind))?;
            }
            let mut kind = ElementKind::diagram(DiagramKind::TraceabilityMap);
            if let ElementKind::Diagram(p) = &mut kind {
                p.trace.root = Some(ids[root]);
                p.trace.depth = depth;
            }
            ids.insert("map", tx.create(owner, ElementData::new("Trace", kind))?);
            Ok(())
        })
        .unwrap();
        (doc, ids)
    }

    #[test]
    fn a_map_shows_every_element_within_its_depth_where_it_is_reached_first() {
        // R depends on A and B, A on B, B on C: C is two steps from R.
        let (doc, ids) =
            map(&["R", "A", "B", "C"], &[("R", "A"), ("R", "B"), ("A", "B"), ("B", "C")], "R", 2);
        let shown: Vec<(Id, Option<Id>, usize)> = entries(doc.model(), ids["map"])
            .iter()
            .map(|e| (e.element, e.parent, e.level))
            .collect();
        assert_eq!(
            shown,
            [
                (ids["R"], None, 0),
                (ids["A"], Some(ids["R"]), 1),
                (ids["B"], Some(ids["R"]), 1),
                (ids["C"], Some(ids["B"]), 2),
            ]
        );
    }

    #[test]
    fn only_a_relationship_makes_a_keyword_row() {
        let (doc, ids) = map(
            &["Order\nsystem", "Customer"],
            &[("Order\nsystem", "Customer")],
            "Order\nsystem",
            1,
        );
        let scene = scene(doc.model(), ids["map"], &crate::scene::ApproxMeasure);
        // The root's two-line name is all name.
        let root = scene.node(ids["Order\nsystem"]).unwrap();
        assert_eq!(root.rows.len(), 2);
        assert!(root.rows.iter().all(|r| !r.italic && r.element == Some(ids["Order\nsystem"])));
        let customer = scene.node(ids["Customer"]).unwrap();
        assert!(customer.rows[0].italic && customer.rows[0].element.is_none());
        assert!(!customer.rows[1].italic && customer.rows[1].element == Some(ids["Customer"]));
    }
}
