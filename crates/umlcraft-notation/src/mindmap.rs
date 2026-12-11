//! Mind maps (`DiagramKind::MindMap`): a central topic with topics branching off it to the left
//! and right, floating topics with their own branches, links between topics and clouds around
//! a topic and its subtopics. Topics are presentations (`Shape::Topic`), not model elements;
//! a topic names the topic it branches off (`parent`), and siblings are ordered as in the view.
//!
//! Where a topic stands follows from the tree, as in Astah: [`tidy`] sizes every topic to its
//! text and lays the branches out, keeping only the central and floating topics where they
//! are. [`crate::edit::apply`] tidies every mind map after each edit. The scene draws the
//! topics ([`layout`], [`decorate`]): the central and floating topics as filled boxes with
//! rounded corners, the others as their text over a line in their branch's color, joined to
//! the topic they branch off by a curve (a band tapering from 5 to 2 px for main topics).
//! Measured on `Sample.asta`'s "Process & Artifact" mind map.

use std::collections::{HashMap, HashSet};

use umlcraft_model::{
    Color, DiagramKind, Id, Model, Op, Point, Presentation, Rect, Result, Shape, Size, Style, Tx,
    View,
};

use crate::scene::{
    EdgeShape, EndMarker, Figure, LabelAlign, LineStyle, NodeShape, Row, RowRole, TextMeasure,
    line_height, text_lines,
};

/// The central topic's fill and border.
pub const CENTRAL_FILL: Color = Color::rgb(0xFF, 0xFF, 0x99);
/// A floating topic's fill and border.
pub const FLOATING_FILL: Color = Color::rgb(0xFF, 0xFF, 0xCC);
/// The colors new main topics take for their branches, in turn.
pub const BRANCH_COLORS: [Color; 6] = [
    Color::rgb(0x66, 0xCC, 0xFF),
    Color::rgb(0xFF, 0x99, 0x99),
    Color::rgb(0x7A, 0xCC, 0x52),
    Color::rgb(0xFF, 0x99, 0x29),
    Color::rgb(0xE6, 0xE6, 0x25),
    Color::rgb(0x17, 0x3A, 0x91),
];
/// Links between topics.
pub const LINK_COLOR: Color = Color::rgb(0x99, 0x99, 0x99);
/// A cloud's border and fill.
pub const CLOUD_LINE: Color = Color::rgb(0x00, 0x00, 0xFF);
pub const CLOUD_FILL: Color = Color::rgb(0xFF, 0xFF, 0xFF);
/// Where a new mind map's central topic goes.
pub const CENTRAL_AT: Point = Point::new(400.0, 300.0);

/// The text starts this far right of the topic's left edge and ends this far left of its right.
const INSET: f32 = 10.0;
/// From the central (or a floating) topic to its main topics, and from a topic to its
/// subtopics.
const CENTRAL_SPACE: f32 = 40.0;
const SPACE: f32 = 20.0;
/// A cloud's margin above and below what it holds, which the layout leaves free.
const CLOUD_MARGIN: f32 = 13.0;
/// How far a cloud's outline stands off the boxes it holds.
const CLOUD_PAD: (f32, f32) = (12.0, 8.0);
/// The radius of the circle that marks a folded topic.
pub const FOLD_MARK: f32 = 4.0;
/// The radius of the central topic's corners.
pub const CORNER: f32 = 5.658;

/// The gap between the subtopics of a topic at `level` (0: central or floating).
fn vertical_gap(level: usize) -> f32 {
    match level {
        0 => 20.0,
        1 => 10.0,
        _ => 5.0,
    }
}

/// Font size and weight of a topic at `level`: 20 bold for the central and floating topics,
/// 16 for main topics, 12 below.
pub fn font(level: usize) -> (f32, bool) {
    match level {
        0 => (20.0, true),
        1 => (16.0, false),
        _ => (12.0, false),
    }
}

/// A topic as the layout reads it from its presentation.
#[derive(Clone, Debug)]
pub struct Topic {
    pub id: Id,
    pub bounds: Rect,
    pub text: String,
    pub parent: Option<Id>,
    pub floating: bool,
    pub left: bool,
    pub folded: bool,
    pub boundary: bool,
    pub style: Style,
}

impl Topic {
    pub fn of(p: &Presentation) -> Option<Self> {
        let Shape::Topic { bounds, text, parent, floating, left, folded, boundary } = &p.shape
        else {
            return None;
        };
        Some(Self {
            id: p.id,
            bounds: *bounds,
            text: text.clone(),
            parent: *parent,
            floating: *floating,
            left: *left,
            folded: *folded,
            boundary: *boundary,
            style: p.style.clone(),
        })
    }

    /// The central topic or a floating one: a topic of its own, placed by hand.
    pub fn is_top(&self) -> bool {
        self.parent.is_none()
    }
}

/// The topics of a mind map with the tree they make.
#[derive(Debug, Default)]
pub struct Tree {
    topics: Vec<Topic>,
    index: HashMap<Id, usize>,
    children: HashMap<Id, Vec<Id>>,
}

impl Tree {
    pub fn of(view: &View) -> Self {
        Self::new(view.presentations().iter().filter_map(Topic::of).collect())
    }

    /// The tree of `topics`, parents before their children, siblings in order.
    pub fn new(topics: Vec<Topic>) -> Self {
        let index = topics.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let mut children: HashMap<Id, Vec<Id>> = HashMap::new();
        for t in &topics {
            if let Some(parent) = t.parent {
                children.entry(parent).or_default().push(t.id);
            }
        }
        Self { topics, index, children }
    }

    pub fn topics(&self) -> &[Topic] {
        &self.topics
    }

    pub fn get(&self, id: Id) -> Option<&Topic> {
        self.index.get(&id).map(|&i| &self.topics[i])
    }

    pub fn children(&self, id: Id) -> &[Id] {
        self.children.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The central topic: the first topic without parent that is not floating.
    pub fn central(&self) -> Option<Id> {
        self.topics.iter().find(|t| t.is_top() && !t.floating).map(|t| t.id)
    }

    /// How deep `id` lies: 0 for the central and floating topics, 1 for main topics.
    pub fn level(&self, id: Id) -> usize {
        let mut level = 0;
        let mut at = self.get(id).and_then(|t| t.parent);
        while let Some(p) = at {
            level += 1;
            at = self.get(p).and_then(|t| t.parent);
            if level > self.topics.len() {
                break;
            }
        }
        level
    }

    /// The main topic `id` belongs to (itself, if it is one).
    pub fn main_of(&self, id: Id) -> Option<Id> {
        let mut at = id;
        // Topics branching off each other (from a file past the model's check) lead to none.
        for _ in 0..=self.topics.len() {
            let t = self.get(at)?;
            let parent = self.get(t.parent?)?;
            if parent.is_top() {
                return Some(at);
            }
            at = parent.id;
        }
        None
    }

    /// Whether `id` stands on the left of its central or floating topic.
    pub fn is_left(&self, id: Id) -> bool {
        self.main_of(id).and_then(|m| self.get(m)).is_some_and(|m| m.left)
    }

    /// Whether `id` is hidden in a folded topic.
    pub fn is_hidden(&self, id: Id) -> bool {
        let mut at = self.get(id).and_then(|t| t.parent);
        let mut steps = 0;
        while let Some(p) = at.and_then(|p| self.get(p)) {
            if p.folded {
                return true;
            }
            at = p.parent;
            steps += 1;
            if steps > self.topics.len() {
                break;
            }
        }
        false
    }

    /// Whether `id` is `ancestor` or lies below it.
    pub fn is_within(&self, id: Id, ancestor: Id) -> bool {
        let mut at = Some(id);
        let mut steps = 0;
        while let Some(t) = at {
            if t == ancestor {
                return true;
            }
            at = self.get(t).and_then(|t| t.parent);
            steps += 1;
            if steps > self.topics.len() {
                break;
            }
        }
        false
    }

    /// The color of the branch `id` stands on: its main topic's, or the one it takes from
    /// [`BRANCH_COLORS`] by its place among its siblings.
    pub fn branch_color(&self, id: Id) -> Color {
        let Some(main) = self.main_of(id) else { return CENTRAL_FILL };
        if let Some(c) = self.get(main).and_then(|m| m.style.stroke) {
            return c;
        }
        let parent = self.get(main).and_then(|m| m.parent);
        let i = parent.map_or(0, |p| self.children(p).iter().position(|&c| c == main).unwrap_or(0));
        BRANCH_COLORS[i % BRANCH_COLORS.len()]
    }

    /// The topic and everything below it, depth first.
    pub fn subtree(&self, id: Id) -> Vec<Id> {
        let mut out = vec![id];
        // Each once, should topics branch off each other.
        let mut seen = HashSet::from([id]);
        let mut i = 0;
        while i < out.len() {
            let fresh: Vec<Id> =
                self.children(out[i]).iter().copied().filter(|&c| seen.insert(c)).collect();
            out.extend(fresh);
            i += 1;
        }
        out
    }
}

/// The size a topic at `level` takes for `text`: as wide as its widest line and 10 on each
/// side, each line as high as the font, 4 above and below.
pub fn size(text: &str, level: usize, style: &Style, measure: &dyn TextMeasure) -> Size {
    let (default, bold) = font(level);
    let font_size = style.font_size.unwrap_or(default);
    let lines = text_lines(text);
    let width = lines.iter().map(|l| measure.width(l, font_size, bold)).fold(0.0, f32::max);
    Size::new(width + 2.0 * INSET, lines.len() as f32 * line_height(font_size) + 8.0)
}

/// What the layout needs to know of a topic.
struct Placing<'a> {
    tree: &'a Tree,
    sizes: HashMap<Id, Size>,
    extents: HashMap<Id, f32>,
    placed: HashMap<Id, Rect>,
}

impl Placing<'_> {
    /// The subtopics laid out under `id`: none when it is folded.
    fn shown(&self, id: Id) -> &[Id] {
        match self.tree.get(id) {
            Some(t) if !t.folded => self.tree.children(id),
            _ => &[],
        }
    }

    /// How high `id` and its subtopics stand, a cloud's margin included.
    fn extent(&mut self, id: Id) -> f32 {
        if let Some(&e) = self.extents.get(&id) {
            return e;
        }
        let own = self.sizes.get(&id).map_or(0.0, |s| s.height);
        let children = self.shown(id).to_vec();
        let gap = vertical_gap(self.tree.level(id));
        let block = self.block(&children, gap);
        let mut extent = own.max(block);
        if self.tree.get(id).is_some_and(|t| t.boundary) {
            extent += 2.0 * CLOUD_MARGIN;
        }
        self.extents.insert(id, extent);
        extent
    }

    /// How high `children` stand one below the other, `gap` apart; a single child leaves a
    /// gap below it, as in Astah.
    fn block(&mut self, children: &[Id], gap: f32) -> f32 {
        if children.is_empty() {
            return 0.0;
        }
        let sum: f32 = children.iter().map(|&c| self.extent(c)).sum();
        let gaps = if children.len() == 1 { 1.0 } else { (children.len() - 1) as f32 };
        sum + gaps * gap
    }

    /// Places `id` with its middle at `center_y` and its inner edge at `edge` (its left edge
    /// on the right side, its right edge on the left), then its subtopics.
    fn place(&mut self, id: Id, left: bool, center_y: f32, edge: f32) {
        let size = self.sizes.get(&id).copied().unwrap_or_default();
        let x = if left { edge - size.width } else { edge };
        let rect = Rect::new(x, center_y - size.height / 2.0, size.width, size.height);
        self.placed.insert(id, rect);
        let children = self.shown(id).to_vec();
        let next = if left { rect.x - SPACE } else { rect.right() + SPACE };
        self.column(&children, left, center_y, next, vertical_gap(self.tree.level(id)));
    }

    /// Places `children` one below the other, the block centered on `center_y`.
    fn column(&mut self, children: &[Id], left: bool, center_y: f32, edge: f32, gap: f32) {
        let mut top = center_y - self.block(children, gap) / 2.0;
        for &c in children {
            let extent = self.extent(c);
            self.place(c, left, top + extent / 2.0, edge);
            top += extent + gap;
        }
    }
}

/// Where every topic of `view` goes: its size from its text, the central and floating topics
/// where they are, the others along their branches.
pub fn layout_tree(tree: &Tree, measure: &dyn TextMeasure) -> HashMap<Id, Rect> {
    let sizes = tree
        .topics()
        .iter()
        .map(|t| (t.id, size(&t.text, tree.level(t.id), &t.style, measure)))
        .collect();
    let mut placing = Placing { tree, sizes, extents: HashMap::new(), placed: HashMap::new() };
    for top in tree.topics().iter().filter(|t| t.is_top()) {
        let size = placing.sizes.get(&top.id).copied().unwrap_or_default();
        let rect = Rect::from_origin_size(Point::new(top.bounds.x, top.bounds.y), size);
        placing.placed.insert(top.id, rect);
        if top.folded {
            continue;
        }
        let children = tree.children(top.id);
        let (lefts, rights): (Vec<Id>, Vec<Id>) =
            children.iter().partition(|&&c| tree.get(c).is_some_and(|t| t.left));
        let center = rect.center().y;
        let gap = vertical_gap(0);
        placing.column(&rights, false, center, rect.right() + CENTRAL_SPACE, gap);
        placing.column(&lefts, true, center, rect.x - CENTRAL_SPACE, gap);
    }
    placing.placed
}

/// Lays out the mind map `diagram` ([`layout_tree`]) and stores where its topics go. Topics
/// hidden in a folded topic keep their place.
pub fn tidy(tx: &mut Tx<'_>, diagram: Id, measure: &dyn TextMeasure) -> Result<()> {
    let model = tx.model();
    if model.diagram_kind(diagram) != Some(DiagramKind::MindMap) {
        return Ok(());
    }
    let tree = Tree::of(model.view_of(diagram)?);
    let placed = layout_tree(&tree, measure);
    for t in tree.topics() {
        let Some(&rect) = placed.get(&t.id) else { continue };
        let b = t.bounds;
        let moved = [rect.x - b.x, rect.y - b.y, rect.width - b.width, rect.height - b.height];
        if moved.iter().any(|d| d.abs() > 0.01) {
            tx.set_bounds(diagram, t.id, rect)?;
        }
    }
    Ok(())
}

/// What the layout of each mind map of `model` depends on: its topics' texts, fonts, tree,
/// order, flags and bounds (a topic dragged away goes back). An edit that leaves it alone
/// leaves the map as it is, so that a map imported with Astah's layout keeps it until it is
/// changed.
pub fn fingerprints(model: &Model) -> HashMap<Id, u64> {
    use std::hash::{Hash, Hasher};
    model
        .views()
        .filter(|&(d, _)| model.diagram_kind(d) == Some(DiagramKind::MindMap))
        .map(|(d, view)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for t in Tree::of(view).topics() {
                (t.id, &t.text, t.parent, t.floating, t.left, t.folded, t.boundary).hash(&mut h);
                t.style.font_size.map(f32::to_bits).hash(&mut h);
                let b = t.bounds;
                [b.x, b.y, b.width, b.height].map(f32::to_bits).hash(&mut h);
            }
            (d, h.finish())
        })
        .collect()
}

/// [`tidy`] for every mind map whose fingerprint differs from `before` ([`fingerprints`]).
pub fn tidy_changed(
    tx: &mut Tx<'_>,
    before: &HashMap<Id, u64>,
    measure: &dyn TextMeasure,
) -> Result<()> {
    let changed: Vec<Id> = fingerprints(tx.model())
        .into_iter()
        .filter(|(d, f)| before.get(d) != Some(f))
        .map(|(d, _)| d)
        .collect();
    changed.into_iter().try_for_each(|d| tidy(tx, d, measure))
}

/// A new topic's presentation.
fn topic(parent: Option<Id>, text: &str, at: Point) -> Presentation {
    let mut p = Presentation::node(None, Rect::new(at.x, at.y, 40.0, 24.0));
    p.shape = Shape::Topic {
        bounds: Rect::new(at.x, at.y, 40.0, 24.0),
        text: text.to_owned(),
        parent,
        floating: false,
        left: false,
        folded: false,
        boundary: false,
    };
    p
}

/// Gives a new mind map its central topic, named like the diagram. Returns the topic.
pub fn start(tx: &mut Tx<'_>, diagram: Id, name: &str) -> Result<Id> {
    tx.add_presentation(diagram, topic(None, name, CENTRAL_AT))
}

fn tree_of(tx: &Tx<'_>, diagram: Id) -> Result<Tree> {
    Ok(Tree::of(tx.model().view_of(diagram)?))
}

/// Adds a topic `text` below `parent`, at `index` among its subtopics (last if `None`). A main
/// topic goes on the side `left` says, or where there are fewer, and takes the next branch
/// color. Returns the topic.
pub fn add_topic(
    tx: &mut Tx<'_>,
    diagram: Id,
    parent: Id,
    text: &str,
    index: Option<usize>,
    left: Option<bool>,
) -> Result<Id> {
    let tree = tree_of(tx, diagram)?;
    let Some(owner) = tree.get(parent) else {
        return Err(umlcraft_model::ModelError::NotFound(parent));
    };
    let siblings = tree.children(parent);
    let mut p = topic(Some(parent), text, Point::new(owner.bounds.right(), owner.bounds.y));
    if owner.is_top() {
        let on_left = siblings.iter().filter(|&&c| tree.get(c).is_some_and(|t| t.left)).count();
        let side = left.unwrap_or(on_left * 2 < siblings.len());
        if let Shape::Topic { left, .. } = &mut p.shape {
            *left = side;
        }
        let used = siblings.len();
        p.style.stroke = Some(BRANCH_COLORS[used % BRANCH_COLORS.len()]);
    }
    let view = tx.model().view_of(diagram)?;
    let at = match index.and_then(|i| siblings.get(i)) {
        Some(&before) => view.presentations().iter().position(|q| q.id == before),
        None => None,
    };
    match at {
        Some(index) => {
            let id = p.id;
            tx.apply(Op::InsertPresentation { diagram, index, presentation: p })?;
            Ok(id)
        }
        None => tx.add_presentation(diagram, p),
    }
}

/// Adds a topic after `topic` among its siblings (below the central or a floating topic: its
/// last subtopic). Returns the topic.
pub fn add_sibling(tx: &mut Tx<'_>, diagram: Id, topic: Id, text: &str) -> Result<Id> {
    let tree = tree_of(tx, diagram)?;
    let Some(t) = tree.get(topic) else { return Err(umlcraft_model::ModelError::NotFound(topic)) };
    match t.parent {
        None => add_topic(tx, diagram, topic, text, None, None),
        Some(parent) => {
            let place = tree.children(parent).iter().position(|&c| c == topic).map(|i| i + 1);
            add_topic(tx, diagram, parent, text, place, Some(t.left))
        }
    }
}

/// Adds a floating topic at `at`. Returns it.
pub fn add_floating(tx: &mut Tx<'_>, diagram: Id, text: &str, at: Point) -> Result<Id> {
    let mut p = topic(None, text, at);
    if let Shape::Topic { floating, .. } = &mut p.shape {
        *floating = true;
    }
    tx.add_presentation(diagram, p)
}

/// Draws a link from topic `source` to topic `target`.
pub fn link(tx: &mut Tx<'_>, diagram: Id, source: Id, target: Id) -> Result<Id> {
    let tree = tree_of(tx, diagram)?;
    if source == target || tree.get(source).is_none() || tree.get(target).is_none() {
        return Err(umlcraft_model::ModelError::Refused(umlcraft_model::Refusal::CannotConnect {
            tool: "topicLink",
            from: "topic",
            to: "topic",
        }));
    }
    tx.add_edge(diagram, None, source, target, Vec::new())
}

/// Whether `p` is a link between two topics of `view`.
pub fn is_link(view: &View, p: &Presentation) -> bool {
    let topic = |id: Id| view.get(id).is_some_and(|q| matches!(q.shape, Shape::Topic { .. }));
    p.element.is_none()
        && matches!(&p.shape, Shape::Edge { source, target, .. } if topic(*source) && topic(*target))
}

/// Moves `topic` below `parent`, at `index` among its subtopics (last if `None`); as a main
/// topic, on the side `left` says or keeps. Refused for the central topic and below the
/// topic itself.
pub fn move_topic(
    tx: &mut Tx<'_>,
    diagram: Id,
    topic: Id,
    parent: Id,
    index: Option<usize>,
    left: Option<bool>,
) -> Result<()> {
    let tree = tree_of(tx, diagram)?;
    let (Some(t), Some(new_parent)) = (tree.get(topic), tree.get(parent)) else {
        return Err(umlcraft_model::ModelError::NotFound(topic));
    };
    if (t.is_top() && !t.floating) || tree.is_within(parent, topic) {
        return Err(umlcraft_model::ModelError::Refused(umlcraft_model::Refusal::CannotConnect {
            tool: "topic",
            from: "topic",
            to: "topic",
        }));
    }
    let main = new_parent.is_top();
    let side = left.unwrap_or(t.left);
    let color = (main && t.style.stroke.is_none()).then(|| tree.branch_color(topic));
    tx.update_presentation(diagram, topic, |p| {
        if let Shape::Topic { parent: old, floating, left, .. } = &mut p.shape {
            *old = Some(parent);
            *floating = false;
            *left = main && side;
        }
        if let Some(c) = color {
            p.style.stroke = Some(c);
        }
    })?;
    // Its place among the new siblings: right before the one now at `index`, else after the
    // last of them.
    let tree = tree_of(tx, diagram)?;
    let siblings: Vec<Id> = tree.children(parent).iter().copied().filter(|&c| c != topic).collect();
    let view = tx.model().view_of(diagram)?;
    let pos = |id: Id| view.presentations().iter().position(|q| q.id == id);
    let from = pos(topic).unwrap_or(0);
    let to = match index.and_then(|i| siblings.get(i)) {
        Some(&before) => pos(before).map(|b| if b > from { b - 1 } else { b }),
        None => siblings.last().and_then(|&l| pos(l)).map(|l| if l > from { l } else { l + 1 }),
    };
    if let Some(to) = to
        && to != from
    {
        tx.apply(Op::ReorderPresentation { diagram, id: topic, index: to })?;
    }
    Ok(())
}

/// After topics were dragged to `moved`: a topic dropped on another topic goes below it, a main
/// topic dropped on the other side of its central topic changes sides; otherwise the layout puts
/// it back. The central and floating topics stay where they were dropped.
pub fn after_drag(tx: &mut Tx<'_>, diagram: Id, moved: &[(Id, Rect)]) -> Result<()> {
    for &(id, rect) in moved {
        let tree = tree_of(tx, diagram)?;
        let Some(t) = tree.get(id) else { continue };
        if t.is_top() {
            continue;
        }
        let at = rect.center();
        let target = tree.topics().iter().find(|o| {
            o.id != id
                && !tree.is_within(o.id, id)
                && !tree.is_hidden(o.id)
                && o.bounds.contains(at)
        });
        if let Some(target) = target {
            if Some(target.id) != t.parent {
                let left = target.is_top().then(|| at.x < target.bounds.center().x);
                move_topic(tx, diagram, id, target.id, None, left)?;
            }
            continue;
        }
        let parent = t.parent.and_then(|p| tree.get(p));
        if let Some(parent) = parent.filter(|p| p.is_top()) {
            let left = at.x < parent.bounds.center().x;
            if left != t.left {
                tx.update_presentation(diagram, id, |p| {
                    if let Shape::Topic { left: l, .. } = &mut p.shape {
                        *l = left;
                    }
                })?;
            }
        }
    }
    Ok(())
}

/// The node of topic `p` drawn at `bounds` ([`layout`]).
pub fn node(view: &View, p: &Presentation, bounds: Rect, measure: &dyn TextMeasure) -> NodeShape {
    let (rect, figure, rows) = layout(view, p, bounds, measure);
    NodeShape { id: p.id, element: None, rect, figure, rows, fill: p.style.fill, stroke: None }
}

/// Lays out topic `p` as drawn at `bounds`: its text, in the font of its level. The branch and
/// colors follow in [`decorate`], which knows the tree.
pub fn layout(
    view: &View,
    p: &Presentation,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let Shape::Topic { text, .. } = &p.shape else {
        return (bounds, Figure::Other, Vec::new());
    };
    topic_layout(text, level_in(view, p), &p.style, None, bounds, measure)
}

/// Lays out a topic at `level` showing `text` at `bounds`; its rows edit `element`, if any.
pub fn topic_layout(
    text: &str,
    level: usize,
    style: &Style,
    element: Option<Id>,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let (default, bold) = font(level);
    let font_size = style.font_size.unwrap_or(default);
    let height = line_height(font_size);
    let lines = text_lines(text);
    let top = bounds.y + (bounds.height - lines.len() as f32 * height) / 2.0;
    let rows = lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            let width = measure.width(&line, font_size, bold);
            Row {
                text: line,
                rect: Rect::new(bounds.x + INSET, top + i as f32 * height, width, height),
                size: font_size,
                bold,
                italic: false,
                underline: false,
                align: LabelAlign::Left,
                role: RowRole::Name,
                element,
                hinted: false,
                color: style.font_color,
            }
        })
        .collect();
    (bounds, Figure::Topic { level, branch: None, fold: None }, rows)
}

/// How deep topic `p` lies in `view`.
fn level_in(view: &View, p: &Presentation) -> usize {
    let mut level = 0;
    let mut at = p;
    while let Shape::Topic { parent: Some(parent), .. } = &at.shape {
        let Some(next) = view.get(*parent) else { break };
        level += 1;
        at = next;
        if level > view.presentations().len() {
            break;
        }
    }
    level
}

/// The id of the cloud around `topic`'s branch: not a presentation, so a click on it selects
/// nothing.
pub fn cloud_id(topic: Id) -> Id {
    Id::from_u128(topic.as_uuid().as_u128() ^ 0x6d69_6e64_6d61_7063_6c6f_7564_0000_0001)
}

/// Finishes the scene of a mind map: drops the topics hidden in folded ones (and the links to
/// them), gives every topic its branch and colors, puts the clouds behind everything and draws
/// the links as dashed grey arrows.
pub fn decorate(view: &View, nodes: &mut Vec<NodeShape>, edges: &mut Vec<EdgeShape>) {
    let tree = Tree::of(view);
    nodes.retain(|n| !tree.is_hidden(n.id));
    edges.retain(|e| {
        let ends = view.get(e.id).and_then(Presentation::endpoints);
        !ends.is_some_and(|(s, t)| tree.is_hidden(s) || tree.is_hidden(t))
    });
    dress(&tree, nodes);
    for edge in edges {
        if view.get(edge.id).is_some_and(|p| is_link(view, p)) {
            edge.stroke = Some(LINK_COLOR);
            edge.line = LineStyle::ShortDashed;
            edge.target_marker = EndMarker::FilledArrow;
        }
    }
}

/// Gives the topic nodes of `tree` their branches, colors and fold marks, and puts the clouds
/// behind everything.
pub fn dress(tree: &Tree, nodes: &mut Vec<NodeShape>) {
    let rects: HashMap<Id, Rect> = nodes
        .iter()
        .filter(|n| matches!(n.figure, Figure::Topic { .. }))
        .map(|n| (n.id, n.rect))
        .collect();
    for node in nodes.iter_mut() {
        let Some(t) = tree.get(node.id) else { continue };
        // A folded topic with subtopics shows a small circle where they would branch off.
        if t.folded && !tree.children(t.id).is_empty() {
            let r = node.rect;
            let at = match (t.is_top(), tree.is_left(t.id)) {
                (true, _) => Point::new(r.right() + FOLD_MARK, r.center().y),
                (false, true) => Point::new(r.x - FOLD_MARK, r.bottom()),
                (false, false) => Point::new(r.right() + FOLD_MARK, r.bottom()),
            };
            if let Figure::Topic { fold, .. } = &mut node.figure {
                *fold = Some(at);
            }
        }
        if t.is_top() {
            let fill = if t.floating { FLOATING_FILL } else { CENTRAL_FILL };
            node.fill = Some(t.style.fill.unwrap_or(fill));
            node.stroke = Some(t.style.stroke.unwrap_or(t.style.fill.unwrap_or(fill)));
            continue;
        }
        node.stroke = Some(tree.branch_color(t.id));
        let Some(parent) = t.parent.and_then(|p| rects.get(&p)) else { continue };
        let left = tree.is_left(t.id);
        let main = tree.get(t.parent.unwrap_or(t.id)).is_some_and(Topic::is_top);
        if let Figure::Topic { branch, .. } = &mut node.figure {
            *branch = Some(if main {
                main_branch(*parent, node.rect, left)
            } else {
                sub_branch(*parent, node.rect, left)
            });
        }
    }
    // Clouds, outermost first, behind all topics.
    let mut clouds: Vec<(usize, NodeShape)> = tree
        .topics()
        .iter()
        .filter(|t| t.boundary && rects.contains_key(&t.id))
        .map(|t| {
            let boxes: Vec<(usize, Rect)> = tree
                .subtree(t.id)
                .into_iter()
                .filter_map(|id| Some((tree.level(id), *rects.get(&id)?)))
                .collect();
            let outline = cloud(&boxes, tree.is_left(t.id), t.is_top());
            let rect = bounds_of(&outline);
            let node = NodeShape {
                id: cloud_id(t.id),
                element: None,
                rect,
                figure: Figure::Cloud(outline),
                rows: Vec::new(),
                fill: Some(CLOUD_FILL),
                stroke: Some(CLOUD_LINE),
            };
            (tree.level(t.id), node)
        })
        .collect();
    clouds.sort_by_key(|(level, _)| *level);
    let tops: Vec<NodeShape> = clouds.into_iter().map(|(_, n)| n).collect();
    nodes.splice(0..0, tops);
}

/// The curve from the central topic to a main topic: from where the line between their
/// centers leaves the central topic to the main topic's bottom corner facing it.
fn main_branch(parent: Rect, child: Rect, left: bool) -> [Point; 4] {
    let end = if left {
        Point::new(child.right(), child.bottom())
    } else {
        Point::new(child.x, child.bottom())
    };
    let start = crate::scene::border_point_from(parent, parent.center(), end);
    let s = if left { -1.0 } else { 1.0 };
    [
        start,
        Point::new(start.x, start.y + (end.y - start.y) / 3.0),
        Point::new(end.x - s * 30.0, end.y),
        end,
    ]
}

/// The curve from a topic to a subtopic: from its bottom outer corner to the subtopic's bottom
/// inner corner.
fn sub_branch(parent: Rect, child: Rect, left: bool) -> [Point; 4] {
    let (start, end) = if left {
        (Point::new(parent.x, parent.bottom()), Point::new(child.right(), child.bottom()))
    } else {
        (Point::new(parent.right(), parent.bottom()), Point::new(child.x, child.bottom()))
    };
    let s = if left { -1.0 } else { 1.0 };
    [start, Point::new(start.x + s * 5.0, start.y), Point::new(end.x - s * 15.0, end.y), end]
}

/// The band a main topic's branch is drawn as: 5 px wide at the central topic, 2 px at the
/// main topic.
pub fn band(curve: &[Point; 4]) -> Vec<Point> {
    let points = crate::route::flatten(curve);
    let n = points.len();
    let mut upper = Vec::with_capacity(n);
    let mut lower = Vec::with_capacity(n);
    for (i, &p) in points.iter().enumerate() {
        let a = points[i.saturating_sub(1)];
        let b = points[(i + 1).min(n - 1)];
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
        let (nx, ny) = (-dy / len, dx / len);
        let t = i as f32 / (n - 1).max(1) as f32;
        let half = (5.0 + (2.0 - 5.0) * t) / 2.0;
        upper.push(Point::new(p.x + nx * half, p.y + ny * half));
        lower.push(Point::new(p.x - nx * half, p.y - ny * half));
    }
    lower.reverse();
    upper.extend(lower);
    upper
}

fn bounds_of(points: &[Point]) -> Rect {
    points.iter().map(|&p| Rect::from_corners(p, p)).reduce(|a, b| a.union(&b)).unwrap_or_default()
}

/// The outline of a cloud around `boxes` (each with its level): along the top of each level's
/// topmost box, down the far side and back along the bottom of each level's lowest box, each
/// stretch bulging outwards in bumps about 40 long, as Astah draws it. Around the central or
/// a floating topic, around everything.
fn cloud(boxes: &[(usize, Rect)], left: bool, top: bool) -> Vec<Point> {
    let (px, py) = CLOUD_PAD;
    let all = boxes.iter().map(|(_, r)| *r).reduce(|a, b| a.union(&b)).unwrap_or_default();
    let corners: Vec<Point> = if top {
        let r = Rect::new(all.x - px, all.y - py, all.width + 2.0 * px, all.height + 2.0 * py);
        vec![
            Point::new(r.x, r.y),
            Point::new(r.right(), r.y),
            Point::new(r.right(), r.bottom()),
            Point::new(r.x, r.bottom()),
        ]
    } else {
        let mut levels: Vec<usize> = boxes.iter().map(|(l, _)| *l).collect();
        levels.sort_unstable();
        levels.dedup();
        let inner = |r: &Rect| if left { r.right() + px } else { r.x - px };
        let far = if left { all.x - px } else { all.right() + px };
        let mut upper = Vec::new();
        let mut lower = Vec::new();
        for level in levels {
            let row: Vec<&Rect> =
                boxes.iter().filter(|(l, _)| *l == level).map(|(_, r)| r).collect();
            let Some(first) = row.iter().min_by(|a, b| a.y.total_cmp(&b.y)) else { continue };
            let Some(last) = row.iter().max_by(|a, b| a.bottom().total_cmp(&b.bottom())) else {
                continue;
            };
            upper.push(Point::new(inner(first), first.y - py));
            lower.push(Point::new(inner(last), last.bottom() + py));
        }
        let (Some(&top_end), Some(&bottom_end)) = (upper.last(), lower.last()) else {
            return Vec::new();
        };
        let mut points = upper.clone();
        points.push(Point::new(far, top_end.y));
        points.push(Point::new(far, bottom_end.y));
        lower.reverse();
        points.extend(lower);
        points
    };
    bumps(&corners)
}

/// The closed outline through `corners`, each side bulging outwards in bumps.
fn bumps(corners: &[Point]) -> Vec<Point> {
    let n = corners.len();
    if n < 3 {
        return corners.to_vec();
    }
    // Which way is out: the outline's turning sense (y points down).
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let out = if area > 0.0 { -1.0 } else { 1.0 };
    let mut points = Vec::new();
    for i in 0..n {
        let (a, b) = (corners[i], corners[(i + 1) % n]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 0.5 {
            continue;
        }
        let parts = (len / 40.0).round().max(1.0) as usize;
        let (nx, ny) = (dy / len * out, -dx / len * out);
        for k in 0..parts {
            let t0 = k as f32 / parts as f32;
            let t1 = (k + 1) as f32 / parts as f32;
            let p0 = Point::new(a.x + dx * t0, a.y + dy * t0);
            let p1 = Point::new(a.x + dx * t1, a.y + dy * t1);
            let c = Point::new((p0.x + p1.x) / 2.0 + nx * 10.0, (p0.y + p1.y) / 2.0 + ny * 10.0);
            const STEPS: usize = 6;
            for s in 0..STEPS {
                let t = s as f32 / STEPS as f32;
                let u = 1.0 - t;
                points.push(Point::new(
                    u * u * p0.x + 2.0 * u * t * c.x + t * t * p1.x,
                    u * u * p0.y + 2.0 * u * t * c.y + t * t * p1.y,
                ));
            }
        }
    }
    points
}

/// The topic presentations of `model`'s mind map `diagram`, for the MCP server and tests.
pub fn tree(model: &Model, diagram: Id) -> Option<Tree> {
    Some(Tree::of(model.view(diagram)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use umlcraft_model::{Document, ElementData, ElementKind};

    struct Fixed;
    impl TextMeasure for Fixed {
        fn width(&self, text: &str, size: f32, _: bool) -> f32 {
            text.chars().count() as f32 * size / 2.0
        }
    }

    fn map() -> (Document, Id, Id) {
        let mut doc = Document::new(umlcraft_model::Model::new("m"));
        let root = doc.model().root();
        let (mut diagram, mut central) = (root, root);
        doc.edit("map", |tx| {
            diagram = tx.create(
                root,
                ElementData::new("Plan", ElementKind::diagram(DiagramKind::MindMap)),
            )?;
            central = start(tx, diagram, "Plan")?;
            Ok(())
        })
        .unwrap();
        (doc, diagram, central)
    }

    #[test]
    fn main_topics_alternate_sides_and_lie_beside_the_central_topic() {
        let (mut doc, diagram, central) = map();
        let mut ids = Vec::new();
        doc.edit("topics", |tx| {
            for name in ["a", "b", "c"] {
                ids.push(add_topic(tx, diagram, central, name, None, None)?);
            }
            tidy(tx, diagram, &Fixed)
        })
        .unwrap();
        let tree = Tree::of(doc.model().view(diagram).unwrap());
        let c = tree.get(central).unwrap().bounds;
        let [a, b, cc] = [ids[0], ids[1], ids[2]].map(|id| tree.get(id).unwrap().clone());
        assert!(!a.left && b.left && !cc.left);
        assert_eq!(a.bounds.x, c.right() + CENTRAL_SPACE);
        assert_eq!(b.bounds.right(), c.x - CENTRAL_SPACE);
        // Two on the right, one gap of 20 apart, centered on the central topic.
        assert!((a.bounds.bottom() + 20.0 - cc.bounds.y).abs() < 0.01);
        let middle = (a.bounds.y + cc.bounds.bottom()) / 2.0;
        assert!((middle - c.center().y).abs() < 0.01);
        assert_ne!(a.style.stroke, b.style.stroke);
    }

    #[test]
    fn only_changed_maps_are_laid_out_again_and_dragged_topics_go_back() {
        let (mut doc, diagram, central) = map();
        // Placed by hand, as an import from Astah places them.
        let mut topic = central;
        doc.edit("topic", |tx| {
            topic = add_topic(tx, diagram, central, "a", None, Some(false))?;
            tx.set_bounds(diagram, topic, Rect::new(900.0, 50.0, 30.0, 20.0))
        })
        .unwrap();
        let root = doc.model().root();
        crate::edit::apply(&mut doc, "elsewhere", &Fixed, |tx| tx.rename(root, "n")).unwrap();
        let bounds = |doc: &Document| {
            Tree::of(doc.model().view(diagram).unwrap()).get(topic).unwrap().bounds
        };
        assert_eq!(bounds(&doc), Rect::new(900.0, 50.0, 30.0, 20.0));
        crate::edit::apply(&mut doc, "drag", &Fixed, |tx| {
            crate::edit::set_node_bounds(
                tx,
                diagram,
                &[(topic, Rect::new(900.0, 700.0, 30.0, 20.0))],
            )
        })
        .unwrap();
        let c = Tree::of(doc.model().view(diagram).unwrap()).get(central).unwrap().bounds;
        assert_eq!(bounds(&doc).x, c.right() + CENTRAL_SPACE);
    }

    #[test]
    fn deleting_a_topic_deletes_its_subtopics_and_moving_reorders() {
        let (mut doc, diagram, central) = map();
        let (mut a, mut b, mut a1) = (central, central, central);
        doc.edit("topics", |tx| {
            a = add_topic(tx, diagram, central, "a", None, Some(false))?;
            b = add_topic(tx, diagram, central, "b", None, Some(false))?;
            a1 = add_topic(tx, diagram, a, "a1", None, None)?;
            Ok(())
        })
        .unwrap();
        doc.edit("move", |tx| move_topic(tx, diagram, b, a, Some(0), None)).unwrap();
        let tree = Tree::of(doc.model().view(diagram).unwrap());
        assert_eq!(tree.children(a), &[b, a1]);
        assert_eq!(tree.level(b), 2);
        doc.edit("delete", |tx| tx.remove_presentation(diagram, a)).unwrap();
        let tree = Tree::of(doc.model().view(diagram).unwrap());
        assert_eq!(tree.topics().len(), 1);
    }

    /// A topic of `id` branching off `parent`, as a file past the model's checks could hold it.
    fn loose(id: Id, parent: Option<Id>) -> Topic {
        Topic {
            id,
            bounds: Rect::new(0.0, 0.0, 40.0, 20.0),
            text: String::new(),
            parent,
            floating: false,
            left: false,
            folded: false,
            boundary: false,
            style: Style::default(),
        }
    }

    #[test]
    fn walks_up_and_down_stop_on_topics_branching_off_each_other() {
        let [central, a, b, s] = [(); 4].map(|_| Id::generate());
        let tree = Tree::new(vec![
            loose(central, None),
            loose(a, Some(b)),
            loose(b, Some(a)),
            loose(s, Some(s)),
        ]);
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mains = [a, b, s].map(|id| tree.main_of(id));
            let colors = [a, s].map(|id| tree.branch_color(id));
            let left = tree.is_left(a);
            let subtrees = [a, s].map(|id| tree.subtree(id).len());
            let _ = done.send((mains, colors, left, subtrees));
        });
        let (mains, _, left, subtrees) =
            wait.recv_timeout(std::time::Duration::from_secs(10)).expect("a walk hangs");
        assert_eq!(mains, [None; 3]);
        assert!(!left);
        assert_eq!(subtrees, [2, 1]);
    }
}
