//! Mind maps: Astah keeps the topics as presentations without a model (`MMTopicPresentation`),
//! the central one as the diagram's `rootTopic`, the others as its `children` and theirs, plus
//! `floatingTopics` with their own branches. The lines to subtopics (`MMEdgePresentation`) carry
//! a main topic's branch color, clouds (`MMBoundaryPresentation`) name the topic they surround,
//! and links (`MMLinkPresentation`) join two topics with the arrow at the first one.

use umlcraft_notation::mindmap::{CENTRAL_FILL, FLOATING_FILL};

use super::diagrams::NodeData;
use super::*;

/// A topic read from Astah, before it is placed.
struct AstahTopic {
    source: ObjId,
    parent: Option<ObjId>,
    floating: bool,
    /// Its parent is the central or a floating topic.
    main: bool,
}

impl Importer<'_> {
    /// Recreates the topics, links, notes and free texts of the mind map `object`.
    pub(super) fn mind_map_presentations(&mut self, diagram: Id, object: ObjId) {
        let r = self.r;
        let sources = self.presentations_back_to_front(object);
        let topics = self.mind_map_topics(object);
        let reached: HashSet<ObjId> = topics.iter().map(|t| t.source).collect();
        // Topics outside the tree have no place in it.
        self.lost_presentations += sources
            .iter()
            .filter(|&&p| r.class(p) == "MMTopicPresentation" && !reached.contains(&p))
            .count();
        let clouds: HashSet<ObjId> = sources
            .iter()
            .copied()
            .chain(topics.iter().filter_map(|t| r.obj(t.source, "boundary")))
            .filter(|&b| {
                r.class(b) == "MMBoundaryPresentation"
                    && r.g.bool_field(b, "visible") != Some(false)
            })
            .filter_map(|b| r.obj(b, "topic"))
            .collect();

        // Notes and free texts and lines, which keep their place.
        let mut others: Vec<(ObjId, Option<NodeData>)> = Vec::new();
        for &p in &sources {
            match r.class(p) {
                "TextPresentation" | "LinePresentation" => others.push((p, None)),
                "NotePresentation" => {
                    if let Some((p, node)) = self.node(diagram, DiagramKind::MindMap, p) {
                        others.push((p, Some(node)));
                    }
                }
                _ => {}
            }
        }
        let topic_rects = topics.iter().filter_map(|t| self.rect(t.source));
        let other_rects = others
            .iter()
            .filter_map(|(p, n)| n.as_ref().map(|n| n.bounds).or_else(|| self.rect(*p)));
        let min = topic_rects
            .chain(other_rects)
            .fold((f32::MAX, f32::MAX), |(x, y), b| (x.min(b.x), y.min(b.y)));
        let shift = Point::new((MARGIN - min.0).max(0.0), (MARGIN - min.1).max(0.0));

        let mut presentation_of: HashMap<ObjId, Id> = HashMap::new();
        for (source, node) in others {
            let presentation = match node {
                Some(node) => Presentation {
                    id: Id::generate(),
                    element: node.element,
                    shape: Shape::Node {
                        bounds: node.bounds.translate(shift.x, shift.y),
                        regions: node.regions,
                    },
                    style: node.style,
                },
                None => {
                    let Some(presentation) = self.free_shape(source, shift) else { continue };
                    presentation
                }
            };
            if let Some(id) = self.insert(diagram, presentation, None) {
                presentation_of.insert(source, id);
            }
        }

        // Topics in tree order, so siblings keep Astah's order.
        for t in &topics {
            let parent = match t.parent {
                Some(parent) => match presentation_of.get(&parent) {
                    Some(&id) => Some(id),
                    None => {
                        self.lost_presentations += 1;
                        continue;
                    }
                },
                None => None,
            };
            let p = t.source;
            let at = r.point_at(p, "location").unwrap_or_default();
            let size = |field: &str, default: f32| {
                r.num(p, field).filter(|n| *n > 0.0).map_or(default, |n| n as f32)
            };
            let bounds = Rect::new(
                at.x + shift.x,
                at.y + shift.y,
                size("width", 40.0),
                size("height", 24.0),
            );
            let mut text = r.text(p, "text");
            if text.is_empty() {
                text = r.text(p, "label");
            }
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            let style = self.topic_style(t);
            let presentation = Presentation {
                id: Id::generate(),
                element: None,
                shape: Shape::Topic {
                    bounds,
                    text,
                    parent,
                    floating: t.floating,
                    left: t.main && r.text(p, "position") == "left",
                    folded: r.flag(p, "isFolded"),
                    boundary: clouds.contains(&p),
                },
                style,
            };
            if let Some(id) = self.insert(diagram, presentation, None) {
                presentation_of.insert(p, id);
            }
        }

        // Links, and anchors of notes.
        for &p in &sources {
            match r.class(p) {
                "MMLinkPresentation" => {
                    let ends: Vec<Id> = r
                        .list(p, "servers")
                        .iter()
                        .filter_map(|s| presentation_of.get(s).copied())
                        .collect();
                    // Astah draws the arrow at the first server.
                    let [target, source] = ends[..] else {
                        self.lost_presentations += 1;
                        continue;
                    };
                    if source == target {
                        self.lost_presentations += 1;
                        continue;
                    }
                    self.insert(diagram, Presentation::edge(None, source, target, vec![]), None);
                }
                "NoteAnchorPresentation" => {
                    self.edge(diagram, p, &presentation_of, shift);
                }
                _ => {}
            }
        }
    }

    /// The central topic and the floating ones, each followed by its subtopics depth first, in
    /// the order of Astah's `children`. A topic reached twice (a damaged file) counts once.
    fn mind_map_topics(&self, object: ObjId) -> Vec<AstahTopic> {
        let r = self.r;
        let is_topic = |t: &ObjId| r.class(*t) == "MMTopicPresentation";
        let tops =
            r.obj(object, "rootTopic").filter(is_topic).map(|t| (t, false)).into_iter().chain(
                r.list(object, "floatingTopics").into_iter().filter(is_topic).map(|t| (t, true)),
            );
        let mut seen = HashSet::new();
        let mut topics = Vec::new();
        for (top, floating) in tops {
            let mut stack = vec![(top, None, 0usize)];
            while let Some((t, parent, level)) = stack.pop() {
                if !seen.insert(t) {
                    continue;
                }
                topics.push(AstahTopic {
                    source: t,
                    parent,
                    floating: floating && parent.is_none(),
                    main: level == 1,
                });
                if level >= MAX_NESTING {
                    continue;
                }
                let children = r.list(t, "children").into_iter().filter(is_topic);
                let children: Vec<ObjId> = children.collect();
                stack.extend(children.into_iter().rev().map(|c| (c, Some(t), level + 1)));
            }
        }
        topics
    }

    /// A topic's colors: the fill and border of the central and floating topics where they
    /// differ from UmlCraft's, a main topic's branch color from its line, a font color.
    fn topic_style(&self, t: &AstahTopic) -> Style {
        let r = self.r;
        let p = t.source;
        let color = |object: ObjId, key: &str| -> Option<Color> {
            r.style(object, key).and_then(|c| c.to_ascii_lowercase().parse().ok())
        };
        let mut style = Style { font_color: self.ink(p, "font.color"), ..Style::default() };
        if t.parent.is_none() {
            let default = if t.floating { FLOATING_FILL } else { CENTRAL_FILL };
            let fill = color(p, "fill.color");
            style.fill = fill.filter(|&c| c != default);
            style.stroke = color(p, "line.color").filter(|&c| c != fill.unwrap_or(default));
        } else if t.main {
            style.stroke = r.obj(p, "edge").and_then(|edge| color(edge, "line.color"));
        }
        style
    }
}
