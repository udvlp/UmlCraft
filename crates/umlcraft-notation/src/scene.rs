//! Turns a diagram view into drawable shapes in logical coordinates. The scene also carries the
//! layout of every text row, so painting, hit testing and inline editing agree on positions.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use umlcraft_model::{
    ActivityNodeKind, ActivityNodeProps, Aggregation, AssociationEnd, Cardinality, CardinalityMax,
    CardinalityMin, Color, DiagramKind, DiagramProps, EdgeLabels, Element, ElementKind, ErDisplay,
    FlowShape, Id, InstanceKind, LineShape, LinkEnd, MessageSort, Model, Multiplicity,
    Navigability, Point, Presentation, PseudostateKind, Qualifier, Rect, Regions, Shape, Size,
    StateProps, Style, TransitionProps, TypeRef, View,
};

use crate::labels::{self, FreeLabel, LabelKind};
use crate::member::{member_label, member_shown};
use crate::route::{self, Route, anchor_point};
use crate::sequence::{self, SequenceLayout};

/// Measures text, so nodes can grow with their content. The app measures with the real font;
/// [`ApproxMeasure`] is good enough for tests and headless use.
pub trait TextMeasure {
    fn width(&self, text: &str, font_size: f32, bold: bool) -> f32;

    /// The width with every character's advance in whole pixels, as Java measures Astah's font
    /// ([`metrics`](crate::metrics)). Astah centers the names in boxes by this width and sizes
    /// tabs by it, though it draws the texts with exact advances.
    fn rounded_width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        crate::metrics::java_width(text, font_size, bold)
            .unwrap_or_else(|| self.width(text, font_size, bold))
    }

    /// The width Astah sizes boxes, labels and tabs by: the larger of the whole-pixel width
    /// and the exact one.
    fn astah_width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        self.width(text, font_size, bold).max(self.rounded_width(text, font_size, bold))
    }

    /// How diagrams measured by this are drawn beyond what they store: the settings
    /// ([`Display`]). All off by default, as in Astah.
    fn display(&self) -> Display {
        Display::default()
    }
}

pub struct ApproxMeasure;

impl TextMeasure for ApproxMeasure {
    fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        text.chars().count() as f32 * font_size * if bold { 0.62 } else { 0.55 }
    }
}

/// How diagrams are drawn beyond what they store: the user's settings in the app, the
/// server's own in a headless MCP session. All off, diagrams look as in Astah.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Display {
    /// Members show their visibility in UmlCraft's own column ([`visibility_column`]), a minus
    /// as wide as a plus.
    pub visibility_column: bool,
    /// Abstract classes show «abstract» above their name instead of `{abstract}` below it.
    pub abstract_stereotype: bool,
    /// Read-only attributes end in `{readOnly}`.
    pub read_only_constraint: bool,
    /// Stereotypes and keywords stand in guillemets: `«include»` instead of `<<include>>`.
    pub guillemets: bool,
}

impl<T: TextMeasure + ?Sized> TextMeasure for Box<T> {
    fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        (**self).width(text, font_size, bold)
    }

    fn rounded_width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        (**self).rounded_width(text, font_size, bold)
    }

    fn display(&self) -> Display {
        (**self).display()
    }
}

/// `measure` drawing as `display` says.
pub struct Displayed<M> {
    pub measure: M,
    pub display: Display,
}

impl<M: TextMeasure> TextMeasure for Displayed<M> {
    fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        self.measure.width(text, font_size, bold)
    }

    fn rounded_width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        self.measure.rounded_width(text, font_size, bold)
    }

    fn display(&self) -> Display {
        self.display
    }
}

pub struct Scene {
    pub nodes: Vec<NodeShape>,
    pub edges: Vec<EdgeShape>,
    /// Activations, insertion slots etc. of a sequence diagram.
    pub sequence: Option<SequenceLayout>,
}

impl Scene {
    pub fn empty() -> Self {
        Self { nodes: Vec::new(), edges: Vec::new(), sequence: None }
    }

    pub fn node(&self, id: Id) -> Option<&NodeShape> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn edge(&self, id: Id) -> Option<&EdgeShape> {
        self.edges.iter().find(|e| e.id == id)
    }

    /// The nodes by id, to look up many: where an id repeats, the first, as [`Scene::node`].
    pub fn nodes_by_id(&self) -> HashMap<Id, &NodeShape> {
        let mut map = HashMap::with_capacity(self.nodes.len());
        for n in &self.nodes {
            map.entry(n.id).or_insert(n);
        }
        map
    }

    /// The edges by id, to look up many: where an id repeats, the first, as [`Scene::edge`].
    pub fn edges_by_id(&self) -> HashMap<Id, &EdgeShape> {
        let mut map = HashMap::with_capacity(self.edges.len());
        for e in &self.edges {
            map.entry(e.id).or_insert(e);
        }
        map
    }

    /// Bounding box of all nodes and lines as drawn, so that a diagram of free lines or a loop
    /// to self fits too.
    pub fn bounds(&self) -> Option<Rect> {
        let nodes = self.nodes.iter().map(NodeShape::extent);
        let lines =
            self.edges.iter().flat_map(|e| e.path().into_owned()).map(|p| Rect::from_corners(p, p));
        nodes.chain(lines).reduce(|a, b| a.union(&b))
    }
}

pub struct NodeShape {
    pub id: Id,
    pub element: Option<Id>,
    /// Bounds as drawn: the stored bounds, grown to fit the content.
    pub rect: Rect,
    pub figure: Figure,
    pub rows: Vec<Row>,
    /// Fill color chosen for this presentation; unset, the default fill.
    pub fill: Option<Color>,
    /// Line color of its own (a mind map topic's branch); unset, the theme's.
    pub stroke: Option<Color>,
}

impl NodeShape {
    /// The rectangle lines end at: the drawn bounds, for an actor grown down over the name
    /// below the figure, so that a line from below stops under the name instead of crossing it.
    pub fn clip_rect(&self) -> Rect {
        let r = self.rect;
        // An IE or IDEF1X table's name stands above it, and lines end above the name, as in
        // Astah.
        if matches!(self.figure, Figure::ErTable { .. }) {
            let top = self.rows.iter().map(|row| row.rect.y).fold(r.y, f32::min);
            return Rect::new(r.x, top, r.width, r.bottom() - top);
        }
        if !matches!(self.figure, Figure::Actor | Figure::Robustness(_)) {
            return r;
        }
        let bottom = self.rows.iter().map(|row| row.rect.bottom()).fold(r.bottom(), f32::max);
        Rect::new(r.x, r.y, r.width, bottom - r.y)
    }

    /// Whether `p` hits the node. Hollow frames (system boundaries, combined fragments) only
    /// count at their border and texts, so clicks inside reach what they contain or the empty
    /// canvas. Lifelines count at their head and along their dashed line.
    pub fn hit(&self, p: Point, tolerance: f32) -> bool {
        if let Figure::Classifier { template: Some(t), .. } = &self.figure
            && t.inflate(tolerance).contains(p)
        {
            return true;
        }
        // Names drawn outside the figure (below a lollipop or an actor) belong to it.
        if self.rows.iter().any(|r| r.rect.contains(p)) {
            return true;
        }
        if !self.rect.inflate(tolerance).contains(p) {
            return false;
        }
        match &self.figure {
            Figure::Boundary
            | Figure::Fragment { .. }
            | Figure::Partition { .. }
            | Figure::Frame { .. }
            | Figure::TimingFrame { .. } => {
                let inner = self.rect.inflate(-2.0 * tolerance.max(3.0));
                !inner.contains(p) || self.rows.iter().any(|r| r.rect.contains(p))
            }
            Figure::Lifeline { head, .. } => {
                head.contains(p) || (p.x - head.center().x).abs() <= tolerance + 4.0
            }
            _ => self.rect.contains(p),
        }
    }

    /// What the node covers as drawn: its bounds, a template box sticking out of them and
    /// names drawn outside them.
    pub fn extent(&self) -> Rect {
        let rect = match &self.figure {
            Figure::Classifier { template: Some(t), .. } => self.rect.union(t),
            _ => self.rect,
        };
        let rect = self.outside().iter().fold(rect, |r, o| r.union(o));
        self.rows.iter().fold(rect, |r, row| r.union(&row.rect))
    }

    /// What is drawn for the node outside its bounds, one rectangle each: texts such as a
    /// pin's name or an object node's properties, and the triangle of an exception.
    pub fn outside(&self) -> Vec<Rect> {
        let inside = self.rect.inflate(0.5);
        let mut out: Vec<Rect> =
            self.rows.iter().map(|r| r.rect).filter(|r| !inside.contains_rect(r)).collect();
        if let Figure::Pin { exception: Some(t), .. } | Figure::ObjectNode { exception: Some(t) } =
            &self.figure
        {
            out.push(Rect::from_corners(Point::new(t[1].x, t[0].y), t[2]));
        }
        out
    }

    /// Whether the user may resize the node. Lifelines, activation bars and diagram frames
    /// are sized by the sequence layout.
    pub fn resizable(&self) -> bool {
        !matches!(
            self.figure,
            Figure::Lifeline { .. }
                | Figure::Activation
                | Figure::Frame { .. }
                | Figure::TimingFrame { .. }
                | Figure::TimingSpan { .. }
                | Figure::TimeTick { .. }
                | Figure::Port { .. }
                | Figure::Pin { .. }
                | Figure::EntryPoint
                | Figure::ExitPoint
                | Figure::TableRow { .. }
        )
    }
}

/// What a compartment of a classifier box lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compartment {
    Attributes,
    Operations,
    Literals,
    /// An object's slots, one per attribute of its class.
    Slots,
    /// ER diagrams in IE and IDEF1X: an entity's primary key.
    ErKeys,
    /// ER diagrams in IE and IDEF1X: an entity's other attributes, or a relationship's.
    ErColumns,
    /// SysML: the equations of a constraint block.
    Equations,
    /// SysML: the parameters of a constraint block, or the ports of a block.
    Ports,
}

/// A compartment of a classifier box under a point, for adding a member to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompartmentHit {
    /// The box's presentation and the element it shows.
    pub node: Id,
    pub element: Id,
    pub compartment: Compartment,
    /// The last member listed there, if any: a new one goes after it.
    pub last: Option<Id>,
    /// Where a row added at its end goes.
    pub new_row: Rect,
}

/// The compartment of a classifier box at `p` that takes new members: attributes, operations
/// or literals, not an object's slots.
pub fn compartment_at(scene: &Scene, p: Point) -> Option<CompartmentHit> {
    scene.nodes.iter().rev().filter(|n| n.rect.contains(p)).find_map(|n| {
        let (separators, _) = n.figure.compartments()?;
        compartment_hit(n, separators.iter().rposition(|&y| y <= p.y)?)
    })
}

/// The compartment `compartment` of the box `node` shows, if it shows one.
pub fn compartment_of(scene: &Scene, node: Id, compartment: Compartment) -> Option<CompartmentHit> {
    let n = scene.node(node)?;
    let (_, compartments) = n.figure.compartments()?;
    compartment_hit(n, compartments.iter().position(|&c| c == compartment)?)
}

/// The `i`th compartment of the box `n`, unless it lists what is not typed in there: an object's
/// slots, or a block's equations and ports.
fn compartment_hit(n: &NodeShape, i: usize) -> Option<CompartmentHit> {
    let (separators, compartments) = n.figure.compartments()?;
    let compartment = *compartments.get(i)?;
    if matches!(compartment, Compartment::Slots | Compartment::Equations | Compartment::Ports) {
        return None;
    }
    let top = *separators.get(i)?;
    let bottom = separators.get(i + 1).copied().unwrap_or(n.rect.bottom());
    let rows: Vec<&Row> = n
        .rows
        .iter()
        .filter(|r| r.role == RowRole::Member && r.rect.y >= top && r.rect.y < bottom)
        .collect();
    let size = rows.first().copied().or_else(|| n.rows.first()).map_or(FONT_SIZE, |r| r.size);
    let height = line_height(size);
    let y = rows.last().map_or(top + BOX_PAD_Y, |r| r.rect.bottom());
    Some(CompartmentHit {
        node: n.id,
        element: n.element?,
        compartment,
        last: rows.last().and_then(|r| r.element),
        new_row: Rect::new(n.rect.x + BOX_PAD_X, y, n.rect.width - 2.0 * BOX_PAD_X, height),
    })
}

/// The outline of a node; its texts are in [`NodeShape::rows`].
pub enum Figure {
    /// Box with compartment separators at the given y positions, each above the compartment of
    /// the same index in `compartments`; a template's parameters are in a dashed box on its top
    /// right corner.
    Classifier {
        separators: Vec<f32>,
        compartments: Vec<Compartment>,
        template: Option<Rect>,
    },
    /// A requirement or test case: a box with a 2 px border and a line at `separator` between
    /// its name and its identifier and text.
    Requirement {
        separator: f32,
    },
    /// Interface drawn as a small circle.
    Lollipop,
    /// Required interface drawn as a socket: a half circle of the lollipop's size, open toward
    /// `open` (a unit vector), away from the line that ends at its back.
    Socket {
        open: Point,
    },
    /// Package, with Astah's fork icon in the tab for a subsystem.
    Package {
        tab: Rect,
        subsystem: bool,
    },
    Actor,
    /// A class drawn as the icon of its robustness stereotype (boundary, control or entity) in
    /// the middle of its box, its name below.
    Robustness(HeadIcon),
    /// Ellipse; with extension points, a line at `separator` divides name and points.
    UseCase {
        separator: Option<f32>,
    },
    /// System boundary: a frame around the use cases of a system.
    Boundary,
    /// A lifeline: its head (a box or an icon) and the dashed line from `line.0` down to
    /// `line.1`.
    Lifeline {
        head: Rect,
        icon: HeadIcon,
        line: (f32, f32),
    },
    /// Activation bar on a lifeline.
    Activation,
    /// Sequence diagrams: a state invariant, a box with round ends across its lifeline.
    StateInvariant,
    /// Sequence diagrams: the cross that ends a lifeline without a destroy message.
    Termination,
    /// Sequence diagrams: a duration constraint's line at `x` from `top` to `bottom`, with an
    /// open arrow and a bar across it at both ends.
    Duration {
        x: f32,
        top: f32,
        bottom: f32,
    },
    /// Sequence diagrams: a time constraint's line, going on from a message's arrowhead.
    TimeTick {
        from: Point,
        to: Point,
    },
    /// The frame around a diagram, with its kind and name in a tab at the top left.
    Frame {
        tab: Rect,
    },
    /// Timing diagrams: the frame with its tab, 2 px lines across it at the lanes' edges
    /// (`lanes`) and the ticks of the time axis at `ticks` across its bottom edge.
    TimingFrame {
        tab: Rect,
        lanes: Vec<f32>,
        ticks: Vec<f32>,
    },
    /// Timing diagrams: a lane, its name column and the lifeline's state line.
    TimingLane {
        name: Rect,
        line: Vec<Point>,
    },
    /// Timing diagrams: a duration constraint's line at `y` from `left` to `right`, with an
    /// open arrow and a bar at both ends.
    TimingSpan {
        y: f32,
        left: f32,
        right: f32,
    },
    /// Combined fragment or interaction use: a frame with the operator in a tab at the top
    /// left and dashed lines between the operands. Interaction uses are filled.
    Fragment {
        tab: Rect,
        separators: Vec<f32>,
        filled: bool,
    },
    Note,
    /// Activity diagrams: an action, drawn with rounded corners.
    Action,
    /// Flowcharts: an action drawn as the symbol of its stereotype.
    Flow(FlowShape),
    /// Data flow diagrams: a process, external entity, data store or anchor in the diagram's
    /// notation; whether it is a copy (shown a second time on the diagram).
    Dfd(crate::dfd::DfdFigure, umlcraft_model::DfdNotation, bool),
    /// Mind maps: a topic at `level` (0: the central or a floating topic, drawn as a filled
    /// box with rounded corners; deeper ones as their text over a line), with the curve of its
    /// branch from the topic it branches off.
    Topic {
        level: usize,
        branch: Option<[Point; 4]>,
        /// A folded topic: the middle of the circle that marks it.
        fold: Option<Point>,
    },
    /// Mind maps: a cloud around a topic and its subtopics, its outline.
    Cloud(Vec<Point>),
    /// Requirement tables and CRUD matrices: a row of cells, the lines between them at the
    /// given x positions; a row seen through shows the colored cells below it.
    TableRow {
        separators: Vec<f32>,
        see_through: bool,
    },
    /// Initial node: a filled circle.
    Initial,
    /// Activity final node: a ring around a filled circle.
    ActivityFinal,
    /// Flow final node: a crossed-out circle.
    FlowFinal,
    /// Decision or merge node.
    Diamond,
    /// Fork or join node: a filled bar.
    Bar,
    /// A box, such as an instance or a deployment's device.
    Rectangle,
    /// Activity diagrams: an object node, with the triangle of an exception beside it.
    ObjectNode {
        exception: Option<[Point; 3]>,
    },
    /// Send signal action: a pentagon pointing right.
    SendSignal,
    /// Accept event action: a box with a notch on its left.
    AcceptEvent,
    /// Accept time event action: an hourglass.
    Hourglass,
    /// Call behavior action: an action with a rake in its bottom right corner.
    CallBehavior,
    /// A pin on the border of an action. Without flows it shows which way objects go: an
    /// arrow from the first point to the second. An exception pin has a triangle beside it:
    /// its top, then the ends of its base.
    Pin {
        arrow: Option<[Point; 2]>,
        exception: Option<[Point; 3]>,
    },
    /// Swimlane with its name above a line at `header`. Hollow like a system boundary.
    Partition {
        header: f32,
    },
    /// State machines: a state with rounded corners; a line at `separator` divides the name
    /// from the internal activities or substates. An orthogonal state has its regions in order,
    /// divided by dashed lines: horizontal ones, or `vertical` ones from the separator down.
    /// A submachine state has a second line at `submachine`, below `include / Machine`, and
    /// Astah's submachine icon in its bottom right corner.
    State {
        separator: Option<f32>,
        regions: Vec<RegionShape>,
        vertical: bool,
        submachine: Option<f32>,
    },
    /// Entry point: a circle on the border of a state or the frame.
    EntryPoint,
    /// Exit point: a crossed circle on the border of a state or the frame.
    ExitPoint,
    /// Stub state: a filled bar at the top of its box, its name below it.
    Stub,
    /// History pseudostate: a circle around its letter.
    Circle,
    /// Component: a box with the component icon in `icon`.
    Component {
        icon: Rect,
    },
    /// Artifact: a box with a document icon in `icon`.
    Artifact {
        icon: Rect,
    },
    /// Deployment node: a box seen from the front right, `depth` deep.
    Cube {
        depth: f32,
    },
    /// Composite structure diagrams: a structured class, its name above the line at `separator`
    /// and its parts below it. SysML draws the block a diagram belongs to as the diagram's
    /// frame, with its header in `tab`.
    Structured {
        separator: f32,
        tab: Option<Rect>,
    },
    /// A part inside a structured class; SysML's constraint properties are rounded.
    Part {
        rounded: bool,
    },
    /// A port: a small square on the border of a class or a part, its name outside; where the
    /// style places it (`name_placed`, as Astah keeps it), or beside the port.
    Port {
        name_placed: bool,
    },
    /// A free text: only its rows are drawn.
    Text,
    /// A picture: the SVG document `svg` drawn stretched to the node.
    Image {
        svg: String,
    },
    /// ER diagrams: an entity, a rectangle; a weak one has a second frame inside, an
    /// associative one a rhombus.
    ErEntity {
        weak: bool,
        associative: bool,
    },
    /// ER diagrams: an attribute, an ellipse; dashed if derived, double if multivalued. A key
    /// has its name underlined (`underlines`, one per line of the name), a partial key dotted.
    ErAttribute {
        derived: bool,
        multivalued: bool,
        underlines: Vec<[Point; 2]>,
        dotted: bool,
    },
    /// ER diagrams: a relationship, a rhombus; an identifying one has a second one inside.
    ErRelationship {
        identifying: bool,
    },
    /// ER diagrams: an IS-A, a triangle pointing up to the supertype.
    ErIsA,
    /// ER diagrams in IE and IDEF1X: an entity (or a relationship drawn as a box) with a thick
    /// frame and its name above it, listing its attributes in compartments: the primary key,
    /// then the others, each below the line at the separator of the same index (the first is
    /// the box's top). Dependent entities have rounded corners.
    ErTable {
        separators: Vec<f32>,
        compartments: Vec<Compartment>,
        rounded: bool,
    },
    /// ER diagrams in IE and IDEF1X: an IS-A's subtype symbol. IE: a half circle on a bar,
    /// crossed when the subtypes are complete; IDEF1X: a circle over a bar, two when complete.
    ErSubtype {
        complete: bool,
        idef1x: bool,
    },
    Other,
}

/// The area of one region of an orthogonal state. Regions one below the other span the state's
/// width, the first one including the name; regions side by side start below the name and the
/// internal activities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionShape {
    pub region: Id,
    pub rect: Rect,
}

/// How a lifeline's head is drawn: a box with the name inside, or an icon with the name below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadIcon {
    Box,
    Actor,
    Boundary,
    Control,
    Entity,
}

impl Figure {
    /// The compartments of a box that lists members: the y of the line above each and what
    /// each lists.
    fn compartments(&self) -> Option<(&[f32], &[Compartment])> {
        match self {
            Self::Classifier { separators, compartments, .. }
            | Self::ErTable { separators, compartments, .. } => Some((separators, compartments)),
            _ => None,
        }
    }

    /// The heights of the lines across the figure between its compartments.
    pub(crate) fn dividers(&self) -> &[f32] {
        self.compartments().map_or(&[], |(separators, _)| separators)
    }

    /// The figure's outline, where edges end.
    pub(crate) fn outline(&self) -> Outline {
        match self {
            Self::Initial
            | Self::ActivityFinal
            | Self::FlowFinal
            | Self::Circle
            | Self::EntryPoint
            | Self::ExitPoint
            | Self::Lollipop
            | Self::Socket { .. }
            | Self::UseCase { .. }
            | Self::ErAttribute { .. }
            | Self::Dfd(crate::dfd::DfdFigure::Process, umlcraft_model::DfdNotation::DeMarco, _) => {
                Outline::Ellipse
            }
            Self::Diamond | Self::ErRelationship { .. } => Outline::Diamond,
            Self::ErIsA => Outline::Triangle,
            _ => Outline::Rect,
        }
    }
}

/// Shapes whose border edges are clipped at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outline {
    Rect,
    Ellipse,
    Diamond,
    /// Pointing up: its tip in the middle of the top, its base along the bottom.
    Triangle,
}

impl Outline {
    fn contains(self, rect: Rect, p: Point) -> bool {
        let c = rect.center();
        let (dx, dy) = ((p.x - c.x) / (rect.width / 2.0), (p.y - c.y) / (rect.height / 2.0));
        match self {
            Self::Rect => dx.abs() <= 1.0 && dy.abs() <= 1.0,
            Self::Ellipse => dx * dx + dy * dy <= 1.0,
            Self::Diamond => dx.abs() + dy.abs() <= 1.0,
            // Half as wide as the box at the middle, as wide at the bottom.
            Self::Triangle => dy <= 1.0 && dx.abs() <= (dy + 1.0) / 2.0,
        }
    }

    /// Where the line from `inside` toward `toward` leaves the outline.
    pub fn border_point(self, rect: Rect, inside: Point, toward: Point) -> Point {
        if self == Self::Rect || rect.width <= 0.0 || rect.height <= 0.0 {
            return border_point_from(rect, inside, toward);
        }
        if self.contains(rect, toward) || !self.contains(rect, inside) {
            return inside;
        }
        // The outlines are convex, so the line crosses them once: bisect.
        let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
        let at = |t: f32| {
            Point::new(inside.x + (toward.x - inside.x) * t, inside.y + (toward.y - inside.y) * t)
        };
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if self.contains(rect, at(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        at(lo)
    }

    /// Where a line that comes from `from` and ends at `at`, inside `rect` but outside the
    /// outline (an anchor on the box of a rhombus, as routed lines have), meets the outline when
    /// it goes on straight; `at` where it never does or already lies on the outline.
    pub fn reach_in(self, rect: Rect, from: Point, at: Point) -> Point {
        const STEPS: usize = 64;
        let on_box = at.x >= rect.x - 0.5
            && at.x <= rect.right() + 0.5
            && at.y >= rect.y - 0.5
            && at.y <= rect.bottom() + 0.5;
        if self == Self::Rect || !on_box || self.contains(rect, at) {
            return at;
        }
        let len = from.distance(at);
        if len == 0.0 {
            return at;
        }
        let (dx, dy) = ((at.x - from.x) / len, (at.y - from.y) / len);
        let step = (rect.width + rect.height) / STEPS as f32;
        let along = |t: f32| Point::new(at.x + dx * t, at.y + dy * t);
        let Some(k) = (1..=STEPS).find(|&k| self.contains(rect, along(k as f32 * step))) else {
            return at;
        };
        // The outline lies between the last step outside and the first inside: bisect.
        let (mut lo, mut hi) = ((k - 1) as f32 * step, k as f32 * step);
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if self.contains(rect, along(mid)) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        along(hi)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRole {
    Stereotype,
    /// The node element's name (or a note's text).
    Name,
    /// A member element (attribute, operation, literal).
    Member,
    /// A slot of an object; the row's element is the slot's attribute, the node's the object.
    Slot,
    /// A requirement's `Id = …` (its identifier), on one or more rows.
    RequirementId,
    /// A requirement's `text = …`, on one or more rows.
    RequirementText,
    /// A process's number (data flow diagrams).
    Identifier,
    /// A process's operation (data flow diagrams in Gane and Sarson's notation).
    Operation,
    /// A cell of a CRUD matrix: what the node's function does with the row's element, the
    /// column's data.
    Crud,
}

/// One line of text inside or below a node.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub text: String,
    pub rect: Rect,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: LabelAlign,
    pub role: RowRole,
    /// Element this row edits: the node's element for names, the member for members.
    pub element: Option<Id>,
    /// Drawn with whole-pixel advances, as Astah draws the texts in fragment tabs.
    pub hinted: bool,
    /// A text color of its own; unset, the theme's.
    pub color: Option<Color>,
}

impl Row {
    /// `text` in `rect`, left-aligned in a plain font of `size`, as a name of no element; the
    /// rest is set with struct update syntax.
    pub fn plain(text: String, rect: Rect, size: f32) -> Self {
        Self {
            text,
            rect,
            size,
            bold: false,
            italic: false,
            underline: false,
            align: LabelAlign::Left,
            role: RowRole::Name,
            element: None,
            hinted: false,
            color: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle {
    Solid,
    /// Astah's dashes for replies and create messages.
    Dashed,
    /// Lifelines.
    LongDashed,
    /// Dependencies, realizations, include, extend, note anchors; separators between operands.
    ShortDashed,
    /// Template boxes.
    Dotted,
}

impl LineStyle {
    /// Lengths of dashes and gaps, in logical units; empty for a solid line.
    pub fn dashes(self) -> &'static [f32] {
        match self {
            Self::Solid => &[],
            Self::Dashed => &[10.0, 5.0],
            Self::LongDashed => &[12.0, 6.0],
            Self::ShortDashed => &[5.0, 5.0],
            Self::Dotted => &[3.0, 3.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndMarker {
    None,
    OpenArrow,
    FilledArrow,
    HollowTriangle,
    HollowDiamond,
    FilledDiamond,
    /// A diamond at an end that is not navigable either: the cross right behind it, as Astah
    /// draws it.
    DiamondCross {
        filled: bool,
    },
    /// A diamond at a navigable end: an open arrow behind it. Astah draws only the arrow there,
    /// which hides the aggregation.
    DiamondArrow {
        filled: bool,
    },
    /// A small x across the line near the end: the end is not navigable.
    Cross,
    /// A circle with a cross inside at the end: the owner of a nested element.
    Containment,
    /// ER diagrams in IE: exactly one, a bar across the line.
    ErOne,
    /// ER diagrams in IE: zero or one, a circle and a bar.
    ErZeroOne,
    /// ER diagrams in IE: one or more, a bar and a crow's foot.
    ErOneMany,
    /// ER diagrams in IE: zero or more, a circle and a crow's foot.
    ErZeroMany,
    /// ER diagrams in IDEF1X: a filled dot at the child.
    ErDot,
    /// ER diagrams in IDEF1X: a small hollow diamond at a parent that may be missing.
    ErOptional,
}

/// The marker at an end of an ER line in IE or IDEF1X, from the cardinality there, and the
/// text beside it for what the marker does not say. In IDEF1X a parent (an end of at most one,
/// facing one of more, or the source of a one-to-one line) has no dot, a diamond when it may be
/// missing; a child has a dot, with `P` for one or more, `Z` for zero or one, or its count.
pub fn er_end(
    idef1x: bool,
    cardinality: Option<Cardinality>,
    other: Option<Cardinality>,
    source: bool,
) -> (EndMarker, Option<String>) {
    let Some(c) = cardinality else { return (EndMarker::None, None) };
    let zero = matches!(c.min, CardinalityMin::Count(0) | CardinalityMin::Any);
    let one = c.max == CardinalityMax::Count(1);
    if idef1x {
        let other_one = other.is_none_or(|o| o.max == CardinalityMax::Count(1));
        if one && (!other_one || source) {
            return (if zero { EndMarker::ErOptional } else { EndMarker::None }, None);
        }
        let text = match (c.min, c.max) {
            (CardinalityMin::Count(0), CardinalityMax::Many(_)) => None,
            (CardinalityMin::Count(1), CardinalityMax::Many(_)) => Some("P".to_owned()),
            (CardinalityMin::Count(0), CardinalityMax::Count(1)) => Some("Z".to_owned()),
            (CardinalityMin::Count(a), CardinalityMax::Count(b)) if a == b => Some(a.to_string()),
            _ => Some(c.to_string()),
        };
        return (EndMarker::ErDot, text);
    }
    let marker = match (zero, one) {
        (false, true) => EndMarker::ErOne,
        (true, true) => EndMarker::ErZeroOne,
        (false, false) => EndMarker::ErOneMany,
        (true, false) => EndMarker::ErZeroMany,
    };
    let plain = matches!(c.min, CardinalityMin::Count(0 | 1))
        && matches!(c.max, CardinalityMax::Count(1) | CardinalityMax::Many(_));
    (marker, (!plain).then(|| c.to_string()))
}

/// The ends of an ER line in IE or IDEF1X, the source's first: each one's cardinality and verb
/// phrase (the participation's role).
pub(crate) struct ErEnds {
    pub idef1x: bool,
    pub ends: [(Option<Cardinality>, String); 2],
}

#[derive(Clone, Debug)]
pub struct EdgeShape {
    pub id: Id,
    /// Polyline from the source border through the waypoints to the target border. For curves,
    /// the control polygon; [`EdgeShape::path`] is the line as drawn.
    pub points: Vec<Point>,
    pub line: LineStyle,
    /// Straight, right-angled or curved.
    pub shape: LineShape,
    pub source_marker: EndMarker,
    pub target_marker: EndMarker,
    pub labels: Vec<EdgeLabel>,
    /// The route follows from the layout (sequence messages); it has no waypoints to drag.
    pub fixed: bool,
    /// Bounds of the source and target node, and where the line aims inside them as stored.
    pub ends: [Rect; 2],
    pub anchors: [Option<Point>; 2],
    /// The filled triangle next to an association's name that shows which way it reads.
    pub name_arrow: Option<[Point; 3]>,
    /// The boxes of qualified association ends, against their node, with one row per qualifier.
    pub qualifiers: Vec<(Rect, Vec<Row>)>,
    /// Where the line meets the source and target node. A qualifier box moves the end of the
    /// line away from it; placed end labels stay relative to it, as in Astah's files.
    pub node_tips: [Point; 2],
    /// The labels not placed by hand, which [`labels::place`](crate::labels::place) moves to
    /// where they cover least.
    pub free_labels: Vec<FreeLabel>,
    /// The line stands for an association; its role and multiplicity labels are in
    /// `end_labels`.
    pub association: bool,
    pub end_labels: Vec<EndLabel>,
    /// The constraint labels (`{…}`) among the labels, one per constraint.
    pub constraint_labels: Vec<ConstraintLabel>,
    /// A color of its own for the line and its arrow heads; unset, the theme's.
    pub stroke: Option<Color>,
    /// ER diagrams: drawn as two lines beside the route (total participation), see
    /// [`draw::double_line`](crate::draw::double_line).
    pub double: bool,
}

/// A constraint shown on a line, among its labels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConstraintLabel {
    /// Its index in [`EdgeShape::labels`].
    pub index: usize,
    /// Which of the line's constraints it shows, the index into
    /// [`Style::constraint_offsets`].
    pub constraint: usize,
    /// Its top left corner where it goes when not moved by hand, which its offset is
    /// relative to.
    pub default: Point,
}

/// A constraint label of a line, from [`line_constraint_at`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineConstraintHit {
    pub edge: Id,
    pub constraint: usize,
    /// The label's top left corner as drawn.
    pub anchor: Point,
    /// Its top left corner when not moved by hand.
    pub default: Point,
}

/// A role name or multiplicity among an edge's labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndLabel {
    /// Its index in [`EdgeShape::labels`].
    pub index: usize,
    /// The association end it belongs to: 0 for the source, 1 for the target.
    pub end: usize,
    pub multiplicity: bool,
}

/// A role name or multiplicity to edit in place, from [`end_label_at`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndLabelHit {
    pub edge: Id,
    pub end: usize,
    pub multiplicity: bool,
    /// Where the label is, or would go for a role not given yet.
    pub rect: Rect,
}

/// A grip on a selected edge: an existing waypoint, the middle of a segment where dragging
/// inserts a new waypoint, or (on right-angled lines) a segment that moves across.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeHandle {
    Waypoint(usize),
    Insert(usize),
    Segment(usize),
}

fn middle(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

impl EdgeShape {
    /// A solid straight line `id` through `points` between nodes `ends`, without markers,
    /// labels or anchors; it meets the nodes at its first and last point.
    pub fn new(id: Id, points: Vec<Point>, ends: [Rect; 2]) -> Self {
        let node_tips = [points[0], points[points.len() - 1]];
        Self {
            id,
            points,
            node_tips,
            line: LineStyle::Solid,
            shape: LineShape::Line,
            source_marker: EndMarker::None,
            target_marker: EndMarker::None,
            labels: Vec::new(),
            fixed: false,
            ends,
            anchors: [None; 2],
            name_arrow: None,
            qualifiers: Vec::new(),
            free_labels: Vec::new(),
            association: false,
            end_labels: Vec::new(),
            constraint_labels: Vec::new(),
            stroke: None,
            double: false,
        }
    }

    pub fn waypoints(&self) -> &[Point] {
        &self.points[1..self.points.len() - 1]
    }

    /// The line as drawn: the points, or for curves many points along the curve.
    pub fn path(&self) -> Cow<'_, [Point]> {
        if self.shape.is_curve() {
            Cow::Owned(route::flatten(&route::bezier(&self.points)))
        } else {
            Cow::Borrowed(&self.points)
        }
    }

    /// The route as drawn, with the anchors as stored.
    pub fn route(&self) -> Route {
        Route {
            waypoints: self.waypoints().to_vec(),
            source_anchor: self.anchors[0],
            target_anchor: self.anchors[1],
        }
    }

    /// Grips in drawing order: waypoints first, then segment middles. Right-angled lines are
    /// changed by moving their segments.
    pub fn handles(&self) -> Vec<(EdgeHandle, Point)> {
        if self.fixed {
            return Vec::new();
        }
        if self.shape.is_right_angle() {
            return self
                .points
                .windows(2)
                .enumerate()
                .map(|(i, w)| (EdgeHandle::Segment(i), middle(w[0], w[1])))
                .collect();
        }
        let waypoints =
            self.waypoints().iter().enumerate().map(|(i, &p)| (EdgeHandle::Waypoint(i), p));
        let inserts = self
            .points
            .windows(2)
            .enumerate()
            .map(|(i, w)| (EdgeHandle::Insert(i), middle(w[0], w[1])));
        waypoints.chain(inserts).collect()
    }

    pub fn handle_at(&self, p: Point, tolerance: f32) -> Option<EdgeHandle> {
        self.handles()
            .into_iter()
            .find(|(_, hp)| (hp.x - p.x).abs() <= tolerance && (hp.y - p.y).abs() <= tolerance)
            .map(|(h, _)| h)
    }
}

/// Waypoints after dragging `handle` to `to`.
fn drag_waypoint(waypoints: &[Point], handle: EdgeHandle, to: Point) -> Vec<Point> {
    let mut result = waypoints.to_vec();
    match handle {
        EdgeHandle::Waypoint(i) if i < result.len() => result[i] = to,
        EdgeHandle::Insert(i) => result.insert(i.min(result.len()), to),
        EdgeHandle::Waypoint(_) | EdgeHandle::Segment(_) => {}
    }
    result
}

/// The route of `edge` (as drawn) when it gets the line style `shape`, as Astah changes it: a
/// straight line loses its waypoints, a curve keeps them, and a line that gets right angles
/// has its waypoints turned into corners.
pub fn restyle(edge: &EdgeShape, shape: LineShape) -> Route {
    let route = edge.route();
    let [source, target] = edge.ends;
    let (from, to) =
        (anchor_point(source, route.source_anchor), anchor_point(target, route.target_anchor));
    let waypoints = match shape {
        LineShape::Line => Vec::new(),
        LineShape::Curve => route.waypoints.clone(),
        _ if edge.shape.is_right_angle() => route.waypoints.clone(),
        _ => route::orthogonalize(source, from, &route.waypoints, target, to),
    };
    Route { waypoints, ..route }
}

/// The route of `edge` (as drawn when the drag started) after dragging `handle` to `to`.
pub fn drag_handle(edge: &EdgeShape, handle: EdgeHandle, to: Point) -> Route {
    let route = edge.route();
    match handle {
        EdgeHandle::Segment(i) => route::drag_segment(&edge.points, &route, edge.ends, i, to),
        _ => Route { waypoints: drag_waypoint(&route.waypoints, handle, to), ..route },
    }
}

/// Waypoints of a loop at the top right corner, for edges from a node to itself.
pub fn self_loop(r: Rect) -> Vec<Point> {
    self_loop_at(r, 0)
}

/// How far a loop in `slot` reaches out from its corner, and how far in its ends sit: the
/// loops of the next round go around those of the round before.
fn loop_reach(slot: usize) -> (f32, f32) {
    let round = (slot / 4) as f32;
    (30.0 + 20.0 * round, 20.0 + 20.0 * round)
}

/// The corner of a loop in `slot`, the corners in turn clockwise from the top right one: its
/// point and which way is outwards (`1.0` right or down, `-1.0` left or up).
fn loop_corner(r: Rect, slot: usize) -> (Point, f32, f32) {
    match slot % 4 {
        0 => (Point::new(r.right(), r.y), 1.0, -1.0),
        1 => (Point::new(r.right(), r.bottom()), 1.0, 1.0),
        2 => (Point::new(r.x, r.bottom()), -1.0, 1.0),
        _ => (Point::new(r.x, r.y), -1.0, -1.0),
    }
}

/// Waypoints of the loop in `slot` of a node: the corners in turn, so that the loops of a
/// node with several do not lie on each other (see [`loop_slot_on`]). At the right corners
/// a loop leaves the right side and comes back through the top or bottom; at the left ones it
/// leaves the top or bottom and comes back through the left side, so that loops at two corners
/// of a side end on different sides, with room for the texts at their ends.
pub fn self_loop_at(r: Rect, slot: usize) -> Vec<Point> {
    let (c, sx, sy) = loop_corner(r, slot);
    let (out, inn) = loop_reach(slot);
    let mut points = vec![
        Point::new(c.x + sx * out, c.y - sy * inn),
        Point::new(c.x + sx * out, c.y + sy * out),
        Point::new(c.x - sx * inn, c.y + sy * out),
    ];
    if sx < 0.0 {
        points.reverse();
    }
    points
}

/// The corners of `node` (drawn at `r`), numbered as the slots of [`self_loop_at`], those
/// beside the fewest lines to other nodes first: a line to a node above takes the top side,
/// one to a node to the right the right side, and so on.
pub fn free_corners(view: &View, node: Id, r: Rect) -> [usize; 4] {
    // Lines on the top, right, bottom and left side.
    let mut sides = [0usize; 4];
    for p in view.presentations() {
        let Shape::Edge { source, target, .. } = &p.shape else { continue };
        let other = match (*source == node, *target == node) {
            (true, false) => *target,
            (false, true) => *source,
            _ => continue,
        };
        let Some(o) = view.get(other).and_then(|n| n.bounds()) else { continue };
        let c = o.center();
        let side = if c.y < r.y {
            0
        } else if c.y > r.bottom() {
            2
        } else if c.x > r.center().x {
            1
        } else {
            3
        };
        sides[side] += 1;
    }
    // Slot corners: top right, bottom right, bottom left, top left.
    let beside =
        [sides[0] + sides[1], sides[2] + sides[1], sides[2] + sides[3], sides[0] + sides[3]];
    let mut corners = [0, 1, 2, 3];
    corners.sort_by_key(|&c| beside[c]);
    corners
}

/// The slot for one more loop of `node` (drawn at `r`) on `view`: among the corners with the
/// fewest loops, the one beside the fewest lines to other nodes (see [`free_corners`]).
pub fn loop_slot_on(view: &View, node: Id, r: Rect) -> usize {
    let mut taken = [0usize; 4];
    for p in view.presentations() {
        if let Shape::Edge { source, target, waypoints, .. } = &p.shape
            && *source == node
            && *target == node
        {
            taken[loop_corner_of(r, waypoints)] += 1;
        }
    }
    let fewest = *taken.iter().min().expect("four corners");
    let corner = free_corners(view, node, r)
        .into_iter()
        .find(|&c| taken[c] == fewest)
        .expect("a corner with the fewest");
    fewest * 4 + corner
}

/// The corner of `r` a loop with `waypoints` keeps to, numbered as the slots of
/// [`self_loop_at`]: the one on the side of their middle. Without waypoints it is drawn as
/// [`self_loop`], at the top right one.
pub fn loop_corner_of(r: Rect, waypoints: &[Point]) -> usize {
    if waypoints.is_empty() {
        return 0;
    }
    let n = waypoints.len() as f32;
    let x = waypoints.iter().map(|w| w.x).sum::<f32>() / n;
    let y = waypoints.iter().map(|w| w.y).sum::<f32>() / n;
    match (x >= r.center().x, y >= r.center().y) {
        (true, false) => 0,
        (true, true) => 1,
        (false, true) => 2,
        (false, false) => 3,
    }
}

/// The anchor (relative to `r`) straight across from a loop's bend `w` on the nearest side of
/// `r`: above or below it when `w` lies within its width, else left or right of it.
fn loop_anchor(r: Rect, w: Point) -> Point {
    let f = route::clamped_relative(r, w);
    if w.x >= r.x && w.x <= r.right() {
        Point::new(f.x, if w.y < r.center().y { 0.0 } else { 1.0 })
    } else {
        Point::new(if w.x < r.x { 0.0 } else { 1.0 }, f.y)
    }
}

/// The anchors (relative to `r`) at the ends of [`self_loop_at`]'s waypoints for `slot`, on the
/// border, so that the loop keeps to the corner however the line is drawn.
pub fn self_loop_anchors_at(r: Rect, slot: usize) -> (Point, Point) {
    let (c, sx, sy) = loop_corner(r, slot);
    let (_, inn) = loop_reach(slot);
    let side = |s: f32| if s > 0.0 { 1.0 } else { 0.0 };
    let f = route::clamped_relative(r, Point::new(c.x - sx * inn, c.y - sy * inn));
    let (beside, across) = (Point::new(side(sx), f.y), Point::new(f.x, side(sy)));
    // As the waypoints of `self_loop_at` run.
    if sx < 0.0 { (across, beside) } else { (beside, across) }
}

/// Size of the diagram font. Astah draws all class diagram texts in 12 px "Dialog" (Arial).
pub const FONT_SIZE: f32 = 12.0;
/// Line height relative to the font size; 15.09375 for 12 px, as Java lays out "Dialog".
pub const LINE_SPACING: f32 = 1.2578125;
/// Height of an edge label line in logical units.
pub const LABEL_HEIGHT: f32 = FONT_SIZE * LINE_SPACING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelAlign {
    Left,
    Center,
    Right,
}

/// A text placed next to an edge. `anchor.y` is the top of the text; `anchor.x` is its left
/// edge, center or right edge depending on `align`.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeLabel {
    pub text: String,
    pub anchor: Point,
    pub align: LabelAlign,
    /// Static association ends show their role underlined.
    pub underline: bool,
    /// «include» or «extend», which can be dragged away from the line.
    pub keyword: bool,
    /// A text color of its own; unset, the theme's.
    pub color: Option<Color>,
}

impl EdgeLabel {
    /// A plain label: not underlined, not a keyword, in the theme's color.
    pub fn new(text: String, anchor: Point, align: LabelAlign) -> Self {
        Self { text, anchor, align, underline: false, keyword: false, color: None }
    }
}

/// An uncommitted change shown while the user drags.
#[derive(Clone, Debug, Default)]
pub struct Preview {
    pub moved: HashSet<Id>,
    pub dx: f32,
    pub dy: f32,
    pub resized: Option<(Id, Rect)>,
    pub route: Option<(Id, Route)>,
    /// A free line with one end (0 start, 1 end) dragged to a point.
    pub line_end: Option<(Id, usize, Point)>,
    /// A classifier box (its presentation) with an empty row more in a compartment, which
    /// holds the row of a member being typed so the box grows around it.
    pub spare_row: Option<(Id, Compartment)>,
}

impl Preview {
    pub fn rect(&self, presentation: Id, rect: Rect) -> Rect {
        match self.resized {
            Some((id, r)) if id == presentation => r,
            _ if self.moved.contains(&presentation) => rect.translate(self.dx, self.dy),
            _ => rect,
        }
    }
}

pub fn line_height(size: f32) -> f32 {
    size * LINE_SPACING
}

/// Stereotypes as Astah writes them, `<<entity, control>>`, or with `guillemets` as UML does,
/// `«entity, control»`.
pub fn stereotype_text(names: &[String], guillemets: bool) -> String {
    keyword_text(&names.join(", "), guillemets)
}

/// A keyword or stereotype: `<<include>>` as Astah writes it, `«include»` with `guillemets`.
pub fn keyword_text(text: &str, guillemets: bool) -> String {
    if guillemets { format!("«{text}»") } else { format!("<<{text}>>") }
}

/// The visibility symbol a member's text starts with, as drawn, and the rest of the text from
/// the space on. Unlike Astah, UmlCraft can draw the symbol centered in the width of a `+`, so
/// all names of a compartment start in one column, and a minus as `−`, as wide as the plus
/// ([`TextMeasure::visibility_column`]).
pub fn visibility_column(text: &str) -> Option<(&'static str, &str)> {
    let rest = text.get(1..).filter(|rest| rest.starts_with(' '))?;
    let symbol = match &text[..1] {
        "+" => "+",
        "-" => "\u{2212}",
        "#" => "#",
        "~" => "~",
        _ => return None,
    };
    Some((symbol, rest))
}

/// Width of a row's text as drawn: a member's visibility symbol in its column, where the
/// column is on ([`visibility_column`]). `rounded` measures in whole pixels.
pub fn row_text_width(
    text: &str,
    role: RowRole,
    size: f32,
    bold: bool,
    measure: &dyn TextMeasure,
    rounded: bool,
) -> f32 {
    let width = |text: &str| {
        if rounded {
            measure.rounded_width(text, size, bold)
        } else {
            measure.width(text, size, bold)
        }
    };
    match visibility_column(text)
        .filter(|_| role == RowRole::Member && measure.display().visibility_column)
    {
        Some((_, rest)) => width("+") + width(rest),
        None => width(text),
    }
}

/// A row before it is positioned.
#[derive(Clone)]
struct Line {
    text: String,
    size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    role: RowRole,
    element: Option<Id>,
    color: Option<Color>,
    /// Room before the text: a member's continued line starts under its name where the
    /// visibility has a column of its own ([`Line::wrapped`]).
    indent: f32,
}

/// `text` as one line: line breaks and tabs become spaces, other control characters are
/// dropped. Rows and labels are drawn as single lines; texts that may have several (notes, free
/// texts, names, edge labels, a state's activities) are split before ([`text_lines`]).
fn single_line(text: &str) -> String {
    if !text.chars().any(char::is_control) {
        return text.to_owned();
    }
    let text = text.replace("\r\n", " ");
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// The lines of a text that may hold line breaks (`\n` or `\r\n`), each a [`single_line`]:
/// names, edge labels and a state's activities are drawn on the lines they are written on, as
/// Astah draws them. A text without a break is one line, as it was.
pub fn text_lines(text: &str) -> Vec<String> {
    text.split('\n').map(|l| single_line(l.strip_suffix('\r').unwrap_or(l))).collect()
}

/// Rows of `lines` one below the other, the first in `first`, each as high as it.
fn stacked(lines: Vec<Line>, first: Rect, align: LabelAlign) -> Vec<Row> {
    lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| line.place(first.translate(0.0, first.height * i as f32), align))
        .collect()
}

/// The width of the widest of `lines`.
fn widest<'a>(lines: impl IntoIterator<Item = &'a Line>, measure: &dyn TextMeasure) -> f32 {
    lines.into_iter().map(|l| l.width(measure)).fold(0.0, f32::max)
}

/// `r` grown to at least `width` × `height`, its top left corner kept.
fn at_least(r: Rect, width: f32, height: f32) -> Rect {
    Rect::new(r.x, r.y, r.width.max(width), r.height.max(height))
}

impl Line {
    fn new(text: impl Into<String>, size: f32, role: RowRole, element: Option<Id>) -> Self {
        Self {
            text: single_line(&text.into()),
            size,
            bold: false,
            italic: false,
            underline: false,
            role,
            element,
            color: None,
            indent: 0.0,
        }
    }

    /// A line that keeps the line breaks of `text`, to be [`split`](Self::split) once styled.
    fn broken(text: &str, size: f32, role: RowRole, element: Option<Id>) -> Self {
        Self { text: text_lines(text).join("\n"), ..Self::new("", size, role, element) }
    }

    /// A name's lines ([`text_lines`]) in `size`, bold or not.
    fn name(text: &str, size: f32, bold: bool, element: Option<Id>) -> Vec<Line> {
        let mut line = Self::broken(text, size, RowRole::Name, element);
        line.bold = bold;
        line.split()
    }

    /// This line in this style, one per line of its text ([`text_lines`]).
    fn split(self) -> Vec<Line> {
        self.text
            .split('\n')
            .map(|text| Line { text: text.to_owned(), ..self.clone_style() })
            .collect()
    }

    fn width(&self, measure: &dyn TextMeasure) -> f32 {
        self.indent + self.width_of(&self.text, measure, false)
    }

    /// Width of `text` in this line's font, a member's visibility in its column.
    fn width_of(&self, text: &str, measure: &dyn TextMeasure, rounded: bool) -> f32 {
        row_text_width(text, self.role, self.size, self.bold, measure, rounded)
    }

    /// Width of `text` as Astah measures it to size and break boxes: as plain text, without
    /// UmlCraft's column for the visibility, the larger of Java's whole-pixel width and the
    /// exact one.
    fn astah_width_of(&self, text: &str, measure: &dyn TextMeasure) -> f32 {
        measure.astah_width(text, self.size, self.bold)
    }

    /// Pieces the text may break between. A leading visibility symbol stays with the next word.
    fn words(&self) -> Vec<String> {
        let mut words: Vec<String> = self.text.split(' ').map(str::to_owned).collect();
        if words.len() > 1 && matches!(words[0].as_str(), "+" | "-" | "#" | "~") {
            let first = words.remove(0);
            words[0] = format!("{first} {}", words[0]);
        }
        words
    }

    /// Width of the longest piece that cannot break.
    fn widest_word(&self, measure: &dyn TextMeasure) -> f32 {
        self.words().iter().map(|w| self.width_of(w, measure, false)).fold(0.0, f32::max)
    }

    /// This line, broken at spaces into lines no wider than `max`. Where a member's visibility
    /// has a column of its own, the further lines start under its name, as narrower lines.
    fn wrapped(self, max: f32, measure: &dyn TextMeasure) -> Vec<Line> {
        if self.width(measure) <= max {
            return vec![self];
        }
        let indent = if self.role == RowRole::Member
            && measure.display().visibility_column
            && visibility_column(&self.text).is_some()
        {
            measure.width("+", self.size, self.bold) + measure.width(" ", self.size, self.bold)
        } else {
            0.0
        };
        let mut texts = Vec::new();
        let mut current = String::new();
        // The line's width so far, as the sum of its words and spaces: measuring each growing
        // line exactly would shape it again for every word. Only a sum close to `max`, where
        // kerning could tip it, is checked exactly.
        let space = measure.width(" ", self.size, self.bold);
        let mut estimate = 0.0;
        for word in self.words() {
            let word_width = measure.width(&word, self.size, self.bold);
            if current.is_empty() {
                current = word;
                estimate = word_width;
                continue;
            }
            let max = if texts.is_empty() { max } else { max - indent };
            let guess = estimate + space + word_width;
            let candidate = format!("{current} {word}");
            // Break where Astah breaks: by the exact width of the plain text, not by the
            // visibility column's nor Java's whole-pixel width.
            let too_wide = if guess > max * 1.1 {
                true
            } else if guess < max * 0.9 {
                false
            } else {
                measure.width(&candidate, self.size, self.bold) > max
            };
            if too_wide {
                texts.push(std::mem::replace(&mut current, word));
                estimate = word_width;
            } else {
                current = candidate;
                estimate = guess;
            }
        }
        texts.push(current);
        texts
            .into_iter()
            .enumerate()
            .map(|(i, text)| Line {
                text,
                indent: if i == 0 { 0.0 } else { indent },
                ..self.clone_style()
            })
            .collect()
    }

    fn clone_style(&self) -> Line {
        Line { text: String::new(), ..*self }
    }

    fn place(self, rect: Rect, align: LabelAlign) -> Row {
        let rect = Rect::new(rect.x + self.indent, rect.y, rect.width - self.indent, rect.height);
        Row {
            // A line not split, if any, still draws on one line.
            text: if self.text.contains('\n') { single_line(&self.text) } else { self.text },
            rect,
            size: self.size,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            align,
            role: self.role,
            element: self.element,
            hinted: false,
            color: self.color,
        }
    }
}

/// Builds the scene of `diagram`, with `preview` applied.
pub fn build(model: &Model, diagram: Id, preview: &Preview, measure: &dyn TextMeasure) -> Scene {
    build_with(model, diagram, preview, measure, true)
}

/// [`build`] with the labels of lines where Astah puts them, not moved off what they cover
/// ([`labels::place`]): for layout and routing, which need where nodes and lines are and what
/// the labels say, but not where they end up.
pub fn build_geometry(model: &Model, diagram: Id, measure: &dyn TextMeasure) -> Scene {
    build_with(model, diagram, &Preview::default(), measure, false)
}

fn build_with(
    model: &Model,
    diagram: Id,
    preview: &Preview,
    measure: &dyn TextMeasure,
    place_labels: bool,
) -> Scene {
    let Some(view) = model.view(diagram) else { return Scene::empty() };
    match model.diagram_kind(diagram) {
        Some(DiagramKind::RequirementTable) => return crate::table::scene(model, diagram, measure),
        Some(DiagramKind::CrudMatrix) => return crate::crud::scene(model, diagram, measure),
        Some(DiagramKind::TraceabilityMap) => {
            return crate::trace::scene(model, diagram, measure);
        }
        _ => {}
    }
    let diagram_kind = model.get(diagram).map(|d| d.kind());
    let props = match diagram_kind {
        Some(ElementKind::Diagram(p)) => Some(p),
        _ => None,
    };
    let kind = props.map(|p| p.diagram);
    let listing = diagram_kind.and_then(ErListing::of);
    let dfd = diagram_kind.map_or(Default::default(), crate::dfd::notation_of);
    let reading =
        props.map_or(crate::er::CardinalityReading::LookAcross, crate::er::CardinalityReading::of);
    // IE and IDEF1X list the attributes in their owners' boxes.
    let listed = |p: &Presentation| {
        listing.is_some()
            && p.element
                .and_then(|e| model.get(e))
                .is_some_and(|e| matches!(e.kind(), ElementKind::ErAttribute(_)))
    };
    let mut nodes: Vec<NodeShape> = view
        .presentations()
        .iter()
        .filter(|p| !listed(p))
        .filter_map(|p| {
            let bounds = preview.rect(p.id, p.bounds()?);
            let spare = preview.spare_row.filter(|(n, _)| *n == p.id).map(|(_, c)| c);
            Some(match p.shape {
                Shape::Topic { .. } => crate::mindmap::node(view, p, bounds, measure),
                _ => layout_node(model, p, bounds, kind, listing, dfd, spare, measure),
            })
        })
        .collect();
    if kind == Some(DiagramKind::DataFlow) {
        crate::dfd::mark_copies(&mut nodes);
        for node in &mut nodes {
            if let Figure::Dfd(_, umlcraft_model::DfdNotation::DeMarco, true) = node.figure {
                node.rows.push(crate::dfd::copy_mark(node.rect, node.element, measure));
            }
        }
    }
    if props.is_some_and(|p| p.simple_states) {
        for node in &mut nodes {
            simplify_state(model, node);
        }
    }
    let is_sequence = kind == Some(DiagramKind::Sequence);
    let is_timing = kind == Some(DiagramKind::Timing);
    if kind.is_some_and(DiagramKind::shows_parts) {
        crate::sysml::frame_block(model, diagram, &mut nodes, measure);
        place_port_names(&mut nodes);
    }
    aim_sockets(view, &mut nodes);
    let (sequence, messages) = if is_sequence {
        let (layout, messages) = sequence::arrange(model, diagram, view, &mut nodes, measure);
        if props.is_some_and(|p| p.hide_frame) {
            nodes.retain(|n| n.element != Some(diagram));
        }
        (Some(layout), messages)
    } else if is_timing {
        (None, crate::timing::arrange(model, diagram, view, &mut nodes, measure))
    } else {
        package_frame(model, diagram, &mut nodes, measure);
        if kind.is_some_and(DiagramKind::is_activity) {
            activity_borders(model, diagram, view, preview, &mut nodes);
        }
        if kind == Some(DiagramKind::StateMachine) {
            state_borders(model, diagram, view, preview, &mut nodes);
        }
        (None, Vec::new())
    };
    let mut rects: HashMap<Id, Rect> = nodes.iter().map(|n| (n.id, n.rect)).collect();
    // Anchors are relative to `rects`; lines are clipped at these.
    let clips: HashMap<Id, Rect> = nodes.iter().map(|n| (n.id, n.clip_rect())).collect();
    let mut outlines: HashMap<Id, Outline> =
        nodes.iter().map(|n| (n.id, n.figure.outline())).collect();
    let common_lines = crate::shared::common_lines(model, view, &rects);
    let is_message = |p: &Presentation| {
        p.element
            .and_then(|e| model.get(e))
            .is_some_and(|e| matches!(e.kind(), ElementKind::Message(_)))
    };

    let iconic_interfaces: HashSet<Id> = view
        .presentations()
        .iter()
        .filter(|p| p.style.iconic && is_interface(model, p.element))
        .map(|p| p.id)
        .collect();
    let sockets: HashSet<Id> = view
        .presentations()
        .iter()
        .filter(|p| p.style.socket && iconic_interfaces.contains(&p.id))
        .map(|p| p.id)
        .collect();
    let candidates: Vec<&Presentation> = view
        .presentations()
        .iter()
        // On sequence diagrams the layout draws the messages.
        .filter(|p| !(is_sequence && is_message(p)))
        .collect();
    let lines = Lines {
        model,
        view,
        preview,
        measure,
        listing,
        reading,
        common_lines,
        clips,
        iconic_interfaces,
        sockets,
    };
    let mut edges: Vec<EdgeShape> =
        candidates.iter().filter_map(|p| lines.edge(p, &rects, &outlines)).collect();
    // Lines that end on another line (notes anchored to a relationship) end in the middle of
    // that line, as in Astah.
    let built: HashSet<Id> = edges.iter().map(|e| e.id).collect();
    for e in &edges {
        let (a, b) = route::middle_segment(&e.points, e.shape.is_curve());
        let c = middle(a, b);
        rects.insert(e.id, Rect::new(c.x, c.y, 0.0, 0.0));
        outlines.insert(e.id, Outline::Rect);
    }
    edges.extend(
        candidates
            .iter()
            .filter(|p| !built.contains(&p.id))
            .filter_map(|p| lines.edge(p, &rects, &outlines)),
    );
    keywords_away_from_notes(&candidates, &built, &mut edges, measure);
    let anchors = association_class_anchors(model, view, &nodes, &edges);
    edges.extend(anchors);
    edges.extend(view.presentations().iter().filter_map(|p| free_line(p, preview)));
    edges.extend(messages);
    if kind == Some(DiagramKind::Communication) {
        let arrows = crate::communication::arrows(model, diagram, view, &edges, measure);
        edges.extend(arrows);
    }
    if kind == Some(DiagramKind::MindMap) {
        crate::mindmap::decorate(view, &mut nodes, &mut edges);
    }
    for label in edges.iter_mut().flat_map(|e| &mut e.labels) {
        label.text = single_line(&label.text);
    }
    if place_labels {
        labels::place(&nodes, &mut edges, measure);
    }
    Scene { nodes, edges, sequence }
}

/// What building the lines of a diagram looks up besides each line itself.
struct Lines<'a> {
    model: &'a Model,
    view: &'a View,
    preview: &'a Preview,
    measure: &'a dyn TextMeasure,
    listing: Option<ErListing>,
    reading: crate::er::CardinalityReading,
    /// Where shared generalizations and realizations run together, per group.
    common_lines: HashMap<crate::shared::Group, f32>,
    /// The rectangles lines are clipped at, by node.
    clips: HashMap<Id, Rect>,
    /// Interfaces drawn as circles, and those of them drawn as sockets.
    iconic_interfaces: HashSet<Id>,
    sockets: HashSet<Id>,
}

impl Lines<'_> {
    /// The line of presentation `p` between nodes drawn at `rects` with `outlines`, if `p` is
    /// a line and both its ends are there.
    fn edge(
        &self,
        p: &Presentation,
        rects: &HashMap<Id, Rect>,
        outlines: &HashMap<Id, Outline>,
    ) -> Option<EdgeShape> {
        let &Self {
            model,
            view,
            preview,
            measure,
            listing,
            reading,
            ref common_lines,
            ref clips,
            ref iconic_interfaces,
            ref sockets,
        } = self;
        let Shape::Edge { source, target, waypoints, source_anchor, target_anchor, labels } =
            &p.shape
        else {
            return None;
        };
        let (source_rect, target_rect) = (*rects.get(source)?, *rects.get(target)?);
        let (mut points, mut anchors) = match &preview.route {
            Some((id, r)) if *id == p.id => {
                (r.waypoints.clone(), [r.source_anchor, r.target_anchor])
            }
            _ => (waypoints.clone(), [*source_anchor, *target_anchor]),
        };
        if preview.moved.contains(source) && preview.moved.contains(target) {
            points.iter_mut().for_each(|w| *w = w.offset(preview.dx, preview.dy));
        }
        if source == target && points.is_empty() {
            points = self_loop(source_rect);
        }
        // A loop without anchors leaves and enters its node square to its first and last
        // bend, not aiming at the middle.
        if source == target
            && anchors == [None, None]
            && let (Some(&first), Some(&last)) = (points.first(), points.last())
        {
            anchors = [Some(loop_anchor(source_rect, first)), Some(loop_anchor(source_rect, last))];
        }
        // Shared generalizations and realizations run over their group's common line.
        let dragged = matches!(&preview.route, Some((id, _)) if *id == p.id);
        if !p.style.shared.is_separate()
            && !dragged
            && let Some(group) = crate::shared::group(model, view, p)
            && let Some(&at) = common_lines.get(&group)
        {
            let general = group.0;
            let from = route::anchor_point(source_rect, anchors[0]);
            let to = route::anchor_point(target_rect, anchors[1]);
            points = if general == *target {
                crate::shared::waypoints(from, to, at, p.style.shared)
            } else {
                let mut w = crate::shared::waypoints(to, from, at, p.style.shared);
                w.reverse();
                w
            };
            points.dedup();
        }
        let element = p.element.and_then(|e| model.get(e));
        // An association class's line shows the class's name and constraints, as Astah
        // draws its one element.
        let class = match element.map(|e| e.kind()) {
            Some(ElementKind::Association(a)) => a.class.and_then(|c| model.get(c)),
            _ => None,
        };
        let name = |e: &Element| match class {
            Some(c) if e.name().is_empty() => c.name().to_owned(),
            _ => e.name().to_owned(),
        };
        let constraints: Vec<String> = match element {
            Some(e) if !p.style.hide_constraints => {
                let own = e.data().constraints.iter();
                own.chain(class.iter().flat_map(|c| &c.data().constraints)).cloned().collect()
            }
            _ => Vec::new(),
        };
        // A bound class's «bind» stands above the line like «include», what it
        // substitutes below it in place of a name.
        let binding = element.and_then(|e| match e.kind() {
            ElementKind::Dependency(d) if e.data().stereotypes.iter().any(|s| s == "bind") => {
                crate::member::binding_text(model, d.client, d.supplier)
            }
            _ => None,
        });
        let keyword = binding.is_some().then(|| keyword_text("bind", measure.display().guillemets));
        // A requirement relation's stereotypes stand above the middle of the line, its name
        // below, as Astah draws them.
        let relation_keyword = element.and_then(|e| {
            let stereotypes = &e.data().stereotypes;
            (matches!(e.kind(), ElementKind::Dependency(_))
                && umlcraft_model::RequirementRelation::of(stereotypes).is_some())
            .then(|| keyword_text(&stereotypes.join(", "), measure.display().guillemets))
        });
        // A line to a socket is its «use» already, as Astah draws it.
        let to_socket = sockets.contains(target) || sockets.contains(source);
        let label = element.and_then(|e| {
            let stereotypes: Vec<&str> = e
                .data()
                .stereotypes
                .iter()
                .map(String::as_str)
                .filter(|s| binding.is_none() || *s != "bind")
                .filter(|s| !to_socket || *s != "use")
                .filter(|_| relation_keyword.is_none())
                .collect();
            let stereotypes = stereotypes.join(", ");
            let name = name(e);
            let parts: Vec<String> = [
                (!stereotypes.is_empty())
                    .then(|| keyword_text(&stereotypes, measure.display().guillemets)),
                (!name.is_empty()).then_some(name),
                binding.clone(),
            ]
            .into_iter()
            .flatten()
            .collect();
            (!parts.is_empty()).then(|| parts.join(" "))
        });
        // Realizing a circle and depending on a socket are plain lines.
        let to_lollipop = match element.map(|e| e.kind()) {
            Some(ElementKind::Dependency(_)) => to_socket,
            _ => iconic_interfaces.contains(target),
        };
        let outline = |id| outlines.get(id).copied().unwrap_or(Outline::Rect);
        let clip = |id, rect| clips.get(id).copied().unwrap_or(rect);
        let qualifiers = match element.map(|e| e.kind()) {
            Some(ElementKind::Association(a)) => a
                .ends
                .each_ref()
                .map(|end| end.qualifiers.iter().map(|q| qualifier_text(model, q)).collect()),
            _ => Default::default(),
        };
        let er = listing.and_then(|l| {
            let entity = |node: &Id| view.get(*node).and_then(|n| n.element);
            er_ends(model, element?, entity(source), entity(target), l.idef1x)
        });
        // A participation shows its cardinality as the diagram writes it.
        let cardinality = element.and_then(|e| match e.kind() {
            ElementKind::ErParticipation(_) => {
                crate::er::shown_cardinality(model, e.id(), reading).map(|c| reading.text(c))
            }
            _ => None,
        });
        let line = LineParts {
            id: p.id,
            kind: element.map(|e| e.kind()),
            qualifiers,
            ends: [
                (source_rect, clip(source, source_rect), outline(source)),
                (target_rect, clip(target, target_rect), outline(target)),
            ],
            anchors,
            shape: p.style.line_shape,
            waypoints: &points,
            name: label,
            has_name: element.is_some_and(|e| !name(e).is_empty()),
            bind_keyword: keyword,
            relation_keyword,
            constraints,
            to_lollipop,
            placed: labels,
            style: &p.style,
            er,
            cardinality,
        };
        let mut edge = edge_for(line, measure);
        // A total IS-A has a double line to its supertype, in Chen.
        if listing.is_none()
            && let Some(ElementKind::ErSubtyping(s)) = element.map(|e| e.kind())
        {
            let total = matches!(
                model.get(s.is_a).map(|e| e.kind()),
                Some(ElementKind::ErIsA(i)) if i.total
            );
            edge.double = s.supertype && total;
        }
        Some(edge)
    }
}

/// The dashed lines from association classes to the middle of their association's line, as
/// Astah draws them: from the middle of the line's visible part toward the center of the class
/// box, ending at its border. They are not stored; each takes the id of its class box, so a
/// click on it selects the class.
fn association_class_anchors(
    model: &Model,
    view: &umlcraft_model::View,
    nodes: &[NodeShape],
    edges: &[EdgeShape],
) -> Vec<EdgeShape> {
    let mut anchors = Vec::new();
    for p in view.presentations() {
        let Some(ElementKind::Association(a)) =
            p.element.and_then(|e| model.get(e)).map(|e| e.kind())
        else {
            continue;
        };
        let Some(class) = a.class else { continue };
        let Some(edge) = edges.iter().find(|e| e.id == p.id) else { continue };
        let (a, b) = route::middle_segment(&edge.points, edge.shape.is_curve());
        let at = middle(a, b);
        for node in nodes.iter().filter(|n| n.element == Some(class)) {
            let rect = node.clip_rect();
            if rect.contains(at) {
                continue;
            }
            let from = border_point_from(rect, rect.center(), at);
            let ends = [node.rect, Rect::new(at.x, at.y, 0.0, 0.0)];
            anchors.push(EdgeShape {
                line: LineStyle::ShortDashed,
                fixed: true,
                stroke: edge.stroke,
                ..EdgeShape::new(node.id, vec![from, at], ends)
            });
        }
    }
    anchors
}

/// A free line, moved along while it is dragged.
fn free_line(p: &Presentation, preview: &Preview) -> Option<EdgeShape> {
    let Shape::Line { from, to, dashed, start_arrow, end_arrow } = p.shape else { return None };
    let (dx, dy) =
        if preview.moved.contains(&p.id) { (preview.dx, preview.dy) } else { (0.0, 0.0) };
    let (mut from, mut to) = (from.offset(dx, dy), to.offset(dx, dy));
    match preview.line_end {
        Some((id, 0, at)) if id == p.id => from = at,
        Some((id, _, at)) if id == p.id => to = at,
        _ => {}
    }
    let marker = |on: bool| if on { EndMarker::OpenArrow } else { EndMarker::None };
    let ends = [Rect::new(from.x, from.y, 0.0, 0.0), Rect::new(to.x, to.y, 0.0, 0.0)];
    Some(EdgeShape {
        line: if dashed { LineStyle::ShortDashed } else { LineStyle::Solid },
        source_marker: marker(start_arrow),
        target_marker: marker(end_arrow),
        fixed: true,
        ..EdgeShape::new(p.id, vec![from, to], ends)
    })
}

/// A note anchored to the middle of an include or extend comes from one side of its line; the
/// «include» or «extend» goes to the other, unless it was placed by hand.
fn keywords_away_from_notes(
    candidates: &[&Presentation],
    lines: &HashSet<Id>,
    edges: &mut [EdgeShape],
    measure: &dyn TextMeasure,
) {
    let keywords_placed: HashSet<Id> = candidates
        .iter()
        .filter(|p| matches!(&p.shape, Shape::Edge { labels, .. } if labels.keyword.is_some()))
        .map(|p| p.id)
        .collect();
    let placed = |id: Id| keywords_placed.contains(&id);
    let index: HashMap<Id, usize> = edges.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
    // Each anchored line with the point the note's line comes from.
    let notes: Vec<(Id, Point)> = candidates
        .iter()
        .filter_map(|p| {
            let Shape::Edge { source, target, .. } = &p.shape else { return None };
            let line = if lines.contains(target) {
                *target
            } else if lines.contains(source) {
                *source
            } else {
                return None;
            };
            let pts = &edges[*index.get(&p.id)?].points;
            Some((line, if line == *target { pts[pts.len() - 2] } else { pts[1] }))
        })
        .filter(|(line, _)| !placed(*line))
        .collect();
    for (line, from) in notes {
        let Some(&i) = index.get(&line) else { continue };
        let edge = &mut edges[i];
        let (a, b) = route::middle_segment(&edge.points, edge.shape.is_curve());
        let center = middle(a, b);
        let Some(label) = edge.labels.iter_mut().find(|l| l.keyword) else { continue };
        let (half_w, half_h) = (label_width(&label.text, measure) / 2.0, LABEL_HEIGHT / 2.0);
        let mid = label.anchor.offset(half_w, half_h);
        let (lx, ly) = (mid.x - center.x, mid.y - center.y);
        if lx * (from.x - center.x) + ly * (from.y - center.y) > 0.0 {
            label.anchor = center.offset(-lx - half_w, -ly - half_h);
        }
    }
}

/// The frame Astah may draw around a class or use case diagram (a node presentation of the
/// diagram itself), reaching 15 beyond the other nodes. Its tab holds "pkg" in bold and the
/// name of the diagram's package, on use case diagrams "uc" and the diagram's own name.
fn package_frame(model: &Model, diagram: Id, nodes: &mut [NodeShape], measure: &dyn TextMeasure) {
    const MARGIN: f32 = 15.0;
    let Some(index) = nodes.iter().position(|n| n.element == Some(diagram)) else { return };
    let activity = model.diagram_kind(diagram).is_some_and(DiagramKind::is_activity);
    // Activity parameter nodes and the entry and exit points of a state machine sit on the
    // frame, wherever it ends.
    let on_frame = |n: &NodeShape| {
        n.element.and_then(|e| model.get(e)).is_some_and(|e| match e.kind() {
            ElementKind::ActivityNode(p) => p.node == ActivityNodeKind::ActivityParameter,
            ElementKind::Pseudostate(p) => {
                p.pseudostate.is_border_point()
                    && e.owner()
                        .and_then(|o| model.get(o))
                        .is_some_and(|o| matches!(o.kind(), ElementKind::StateMachine))
            }
            _ => false,
        })
    };
    let content = nodes
        .iter()
        .filter(|n| n.element != Some(diagram) && !on_frame(n))
        // Astah's activity frames hold the texts below object nodes and pins too.
        .map(|n| if activity { n.extent() } else { n.rect })
        .reduce(|a, b| a.union(&b));
    let frame = &mut nodes[index];
    let mut r = frame.rect;
    if let Some(c) = content {
        r.width = r.width.max(c.right() + MARGIN - r.x);
        r.height = r.height.max(c.bottom() + MARGIN - r.y);
    }
    let d = model.get(diagram);
    let own_name = || d.map(|d| d.name()).unwrap_or_default();
    let owner_name = || {
        d.and_then(|d| d.owner()).and_then(|o| model.get(o)).map(|o| o.name()).unwrap_or_default()
    };
    // Astah's keywords and where the name after them starts, measured.
    let (keyword, name_x, name) = match d.and_then(|d| d.kind().as_diagram()) {
        Some(DiagramKind::UseCase) => ("uc", 26.0, own_name().to_owned()),
        Some(DiagramKind::Activity | DiagramKind::Flowchart) => {
            ("act", 29.34, own_name().to_owned())
        }
        Some(DiagramKind::StateMachine) => ("stm", 34.0, own_name().to_owned()),
        Some(DiagramKind::Communication) => ("sd", 27.0, own_name().to_owned()),
        Some(DiagramKind::Component) => ("cmp", 37.0, owner_name().to_owned()),
        // SysML's header: `req [package] Package [Diagram]`, the package left out at the root.
        Some(DiagramKind::Requirement) => {
            let root = d.and_then(|d| d.owner()) == Some(model.root());
            let package = if root { String::new() } else { format!("{} ", owner_name()) };
            ("req", 31.0, format!("[package] {package}[{}]", own_name()))
        }
        _ => ("pkg", 33.0, owner_name().to_owned()),
    };
    frame.rect = r;
    (frame.figure, frame.rows) = match crate::sysml::header(model, diagram) {
        Some((keyword, name)) => sequence::frame_with_header(keyword, &name, r, diagram, measure),
        None => sequence::frame_with_tab(keyword, name_x, &name, r, diagram, measure),
    };
    if crate::sysml::header(model, diagram).is_some() {
        frame.rect = crate::sysml::around_tab(frame.rect, &frame.figure);
    }
}

fn is_interface(model: &Model, element: Option<Id>) -> bool {
    element
        .and_then(|e| model.get(e))
        .is_some_and(|e| matches!(e.kind(), ElementKind::Interface(_)))
}

/// Lays out the node `p` in `bounds`, as it is drawn on a diagram of `kind`; on ER diagrams
/// in IE or IDEF1X, as `listing` says; with room for one more row in compartment `spare`.
#[allow(clippy::too_many_arguments)]
fn layout_node(
    model: &Model,
    p: &Presentation,
    bounds: Rect,
    kind: Option<DiagramKind>,
    listing: Option<ErListing>,
    dfd: umlcraft_model::DfdNotation,
    spare: Option<Compartment>,
    measure: &dyn TextMeasure,
) -> NodeShape {
    let element = p.element.and_then(|e| model.get(e));
    let composite = kind.is_some_and(DiagramKind::shows_parts);
    let (rect, figure, rows) = match (element, &p.shape) {
        (_, Shape::Text { text, .. }) => layout_text(text, &p.style, bounds, measure),
        (_, Shape::Image { svg, .. }) => (bounds, Figure::Image { svg: svg.clone() }, Vec::new()),
        (Some(e), Shape::Node { .. }) if e.kind().is_data_flow_node() => {
            crate::dfd::layout(e, &p.style, bounds, dfd, measure)
        }
        (Some(e), _) if listing.is_some() && matches!(e.kind(), ElementKind::ErIsA(_)) => {
            layout_er_subtype(model, e, &p.style, bounds, listing.unwrap_or_default(), measure)
        }
        (Some(e), _)
            if listing.is_some()
                && matches!(
                    e.kind(),
                    ElementKind::ErEntity(_) | ElementKind::ErRelationship(_)
                ) =>
        {
            layout_er_table(model, e, &p.style, bounds, listing.unwrap_or_default(), spare, measure)
        }
        (Some(e), _) if composite && matches!(e.kind(), ElementKind::Class(_)) => {
            layout_structured(model, e, &p.style, bounds, measure)
        }
        (Some(e), Shape::Node { .. })
            if kind == Some(DiagramKind::Communication)
                && matches!(e.kind(), ElementKind::Lifeline(_)) =>
        {
            crate::communication::layout_lifeline(model, e.id(), &p.style, bounds, measure)
        }
        (Some(e), _) if composite && matches!(e.kind(), ElementKind::Attribute(_)) => {
            layout_part(model, e, &p.style, bounds, measure)
        }
        (Some(e), _) => layout_element(model, e, &p.style, p.regions(), bounds, spare, measure),
        (None, _) => (bounds, Figure::Other, Vec::new()),
    };
    NodeShape {
        id: p.id,
        element: p.element,
        rect,
        figure,
        rows: colored(rows, &p.style),
        fill: p.style.fill,
        stroke: None,
    }
}

/// The rows with the name in the presentation's font color, as Astah colors only the name.
pub(crate) fn colored(mut rows: Vec<Row>, style: &Style) -> Vec<Row> {
    for row in rows.iter_mut().filter(|r| r.role == RowRole::Name) {
        row.color = style.font_color;
    }
    rows
}

/// A free text as Astah draws it: no outline, each line 10 right of the box's left edge, the
/// first baseline 17 below its top. The box grows to hold the text.
fn layout_text(
    text: &str,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    const FIRST_BASELINE: f32 = 17.0;
    let size = style.font_size.unwrap_or(FONT_SIZE);
    let height = line_height(size);
    let top = bounds.y + FIRST_BASELINE - crate::draw::baseline(size);
    let rows: Vec<Row> = text_lines(text)
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let line = Line::new(text, size, RowRole::Name, None);
            let w = line.width(measure);
            let y = top + i as f32 * height;
            line.place(Rect::new(bounds.x + 10.0, y, w, height), LabelAlign::Left)
        })
        .collect();
    let width = rows.iter().map(|r| r.rect.width + 20.0).fold(bounds.width, f32::max);
    let bottom = rows.last().map_or(0.0, |r| r.rect.bottom() - bounds.y);
    let rect = Rect::new(bounds.x, bounds.y, width, bounds.height.max(bottom));
    (rect, Figure::Text, rows)
}

fn layout_element(
    model: &Model,
    e: &Element,
    style: &Style,
    regions: Option<&Regions>,
    bounds: Rect,
    spare: Option<Compartment>,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let id = e.id();
    // The name, one line per line it is written on.
    let name_lines = |size: f32, bold: bool| Line::name(e.name(), size, bold, Some(id));
    // Lines further down than the first one.
    let more = |lines: &[Line]| lines.len().saturating_sub(1) as f32;
    match e.kind() {
        ElementKind::Interface(_) if style.iconic => {
            // Astah: a circle of radius 10 filling a 20 × 20 box (its 2 px line reaches 1
            // beyond), the bold name right below it.
            let r = Rect::new(bounds.x, bounds.y, LOLLIPOP_BOX, LOLLIPOP_BOX);
            let top = r.center().y + LOLLIPOP_RADIUS;
            let rows = name_below(name_lines(12.0, true), r.center().x, top, 0.0, measure);
            // A socket opens to the left until `aim_sockets` turns it away from its line.
            let figure = if style.socket {
                Figure::Socket { open: Point::new(-1.0, 0.0) }
            } else {
                Figure::Lollipop
            };
            (r, figure, rows)
        }
        ElementKind::Class(_) if style.iconic && robustness_icon(e).is_some() => {
            // Astah: the icon (60 × 40 for a boundary, 40 × 40 otherwise) in the middle of the
            // box, the bold name centered below it, its baseline 13 below the box.
            let icon = robustness_icon(e).unwrap_or(HeadIcon::Entity);
            let size = robustness_size(icon);
            let r = at_least(bounds, size.width, size.height);
            let top = r.bottom() + 13.0 - crate::draw::baseline(FONT_SIZE);
            let rows = name_below(name_lines(FONT_SIZE, true), r.center().x, top, r.width, measure);
            (r, Figure::Robustness(icon), rows)
        }
        kind if is_boxed_classifier(kind) => {
            layout_classifier(model, e, style, bounds, false, spare, measure)
        }
        ElementKind::Package | ElementKind::Model => {
            // Astah: the bold name centered 5 below a tab 15 high; each further line of the
            // name makes the package higher.
            let lines = name_lines(FONT_SIZE, true);
            let h = line_height(FONT_SIZE);
            let r = at_least(bounds, widest(&lines, measure) + 20.0, 40.0 + h * more(&lines));
            let tab = Rect::new(r.x, r.y, (r.width * 0.4).min(80.0), 15.0);
            let rows = stacked(lines, Rect::new(r.x, r.y + 20.0, r.width, h), LabelAlign::Center);
            let subsystem = crate::palette::is_subsystem(e);
            (r, Figure::Package { tab, subsystem }, rows)
        }
        ElementKind::Actor(_) => {
            // Astah: a stick figure of fixed size in the middle of the box, the bold name
            // centered below it, its baseline 13 below the feet.
            let r = at_least(bounds, ACTOR_FIGURE.width, ACTOR_FIGURE.height);
            let feet = r.center().y + ACTOR_FIGURE.height / 2.0;
            let top = feet + 13.0 - crate::draw::baseline(FONT_SIZE);
            let rows = name_below(name_lines(FONT_SIZE, true), r.center().x, top, r.width, measure);
            (r, Figure::Actor, rows)
        }
        ElementKind::UseCase(_) => layout_use_case(model, e, style, bounds, measure),
        ElementKind::Requirement(_) | ElementKind::TestCase(_) => {
            layout_requirement(e, style, bounds, false, measure)
        }
        ElementKind::ErEntity(_)
        | ElementKind::ErAttribute(_)
        | ElementKind::ErRelationship(_)
        | ElementKind::ErIsA(_) => layout_er(e, style, bounds, measure),
        // Astah has no system boundary of its own; it is drawn as a rectangle with a text: the
        // name in regular type, centered, its baseline 24 below the top.
        ElementKind::SystemBoundary => {
            let lines = name_lines(FONT_SIZE, false);
            let w = widest(&lines, measure);
            let r = at_least(bounds, (w + 20.0).max(120.0), 80.0);
            let rows = match style.name_offset {
                // Astah's free text: 10 right of its box, the baseline 17 below the box's top.
                Some(at) => {
                    let top = r.y + at.y + 17.0 - crate::draw::baseline(FONT_SIZE);
                    stacked(
                        lines,
                        Rect::new(r.x + at.x + 10.0, top, w, line_height(FONT_SIZE)),
                        LabelAlign::Left,
                    )
                }
                None => {
                    let top = r.y + 24.0 - crate::draw::baseline(FONT_SIZE);
                    stacked(
                        lines,
                        Rect::new(r.x, top, r.width, line_height(FONT_SIZE)),
                        LabelAlign::Center,
                    )
                }
            };
            (r, Figure::Boundary, rows)
        }
        // The sequence layout places lifelines.
        ElementKind::Lifeline(_) => (bounds, Figure::Other, Vec::new()),
        ElementKind::ActivityNode(p)
            if style.iconic
                && p.node == ActivityNodeKind::Action
                && FlowShape::of(&e.data().stereotypes).is_some() =>
        {
            let shape = FlowShape::of(&e.data().stereotypes).unwrap_or(FlowShape::Process);
            layout_flow(e, shape, bounds, measure)
        }
        ElementKind::ActivityNode(p) => layout_activity_node(model, e, p, bounds, measure),
        ElementKind::State(p) => layout_state(model, e, p, regions, style, bounds, measure),
        ElementKind::Component(_) | ElementKind::Artifact(_) | ElementKind::Node(_) => {
            layout_box(model, e, e.kind(), None, style, bounds, measure)
        }
        ElementKind::Instance(p) if p.instance == InstanceKind::Object => {
            layout_object(model, e, p.classifier, style, bounds, measure)
        }
        ElementKind::Instance(p) => {
            let figure = match p.instance {
                InstanceKind::Object => ElementKind::Class(Default::default()),
                InstanceKind::Component => ElementKind::Component(Default::default()),
                InstanceKind::Node => ElementKind::Node(Default::default()),
            };
            layout_box(model, e, &figure, Some(p.classifier), style, bounds, measure)
        }
        ElementKind::Port(p) => {
            // Its name goes outside the border it sits on (`place_port_names`); until then,
            // above its right side.
            let text = format!("{}{}", e.name(), typed_suffix(model, &p.type_ref, p.multiplicity));
            let lines = Line::name(&text, 12.0, false, Some(id));
            let (w, h) = (widest(&lines, measure), line_height(12.0));
            let r = Rect::new(bounds.x, bounds.y, PORT_SIZE, PORT_SIZE);
            let at = match style.name_offset {
                Some(at) => Point::new(r.x + at.x, r.y + at.y),
                None => Point::new(r.right() + 2.0, r.y - h * lines.len() as f32),
            };
            let rows = stacked(lines, Rect::new(at.x, at.y, w, h), LabelAlign::Left);
            (r, Figure::Port { name_placed: style.name_offset.is_some() }, rows)
        }
        ElementKind::FinalState => (bounds, Figure::ActivityFinal, Vec::new()),
        ElementKind::Pseudostate(p) => {
            let figure = match p.pseudostate {
                PseudostateKind::Initial | PseudostateKind::Junction => Figure::Initial,
                PseudostateKind::Choice => Figure::Diamond,
                PseudostateKind::Fork | PseudostateKind::Join => Figure::Bar,
                PseudostateKind::ShallowHistory | PseudostateKind::DeepHistory => Figure::Circle,
                PseudostateKind::EntryPoint => Figure::EntryPoint,
                PseudostateKind::ExitPoint => Figure::ExitPoint,
                PseudostateKind::StubState => Figure::Stub,
            };
            let h = line_height(FONT_SIZE);
            match p.pseudostate {
                // Astah: the name centered below the circle; `state_borders` puts it above a
                // point on the top of its state.
                PseudostateKind::EntryPoint | PseudostateKind::ExitPoint => {
                    let lines = name_lines(FONT_SIZE, false);
                    let w = widest(&lines, measure).max(bounds.width);
                    let rows = stacked(
                        lines,
                        Rect::new(bounds.center().x - w / 2.0, bounds.bottom(), w, h),
                        LabelAlign::Center,
                    );
                    return (bounds, figure, rows);
                }
                // Astah: a bar 3 high as wide as the name and 10 on each side, the name 3
                // below it.
                PseudostateKind::StubState => {
                    let lines = name_lines(FONT_SIZE, false);
                    let r = at_least(
                        bounds,
                        widest(&lines, measure) + 2.0 * STUB_PAD_X,
                        STUB_BAR + 2.0 * STUB_GAP + h + h * more(&lines),
                    );
                    let rows = stacked(
                        lines,
                        Rect::new(r.x, r.y + STUB_BAR + STUB_GAP, r.width, h),
                        LabelAlign::Center,
                    );
                    return (r, figure, rows);
                }
                _ => {}
            }
            let letter = match p.pseudostate {
                PseudostateKind::ShallowHistory => "H",
                PseudostateKind::DeepHistory => "H*",
                _ => return (bounds, figure, Vec::new()),
            };
            let row = Line::new(letter, FONT_SIZE, RowRole::Stereotype, Some(id)).place(
                Rect::new(bounds.x, bounds.center().y - h / 2.0, bounds.width, h),
                LabelAlign::Center,
            );
            (bounds, figure, vec![row])
        }
        ElementKind::Partition => {
            // The name centered in the header, which keeps its height.
            let mut lines = name_lines(FONT_SIZE, false);
            if let Some(s) = crate::sysml::activity_stereotypes(e) {
                let text = keyword_text(&s, measure.display().guillemets);
                lines.insert(0, Line::new(text, FONT_SIZE, RowRole::Stereotype, None));
            }
            let h = line_height(FONT_SIZE);
            let r = at_least(bounds, (widest(&lines, measure) + 20.0).max(40.0), PARTITION_HEADER);
            let top = r.y + (PARTITION_HEADER - h - h * more(&lines)) / 2.0;
            let rows = stacked(lines, Rect::new(r.x, top, r.width, h), LabelAlign::Center);
            (r, Figure::Partition { header: r.y + PARTITION_HEADER }, rows)
        }
        ElementKind::Comment(p) => {
            let lines = Line::broken(&p.body, 12.0, RowRole::Name, Some(id)).split();
            // Astah starts the text 2 from the top left corner and wraps it at the right edge;
            // the note only grows wider for a word that does not fit.
            let h = line_height(12.0);
            let word_w = lines.iter().map(|l| l.widest_word(measure)).fold(0.0, f32::max);
            let width = bounds.width.max(word_w + 4.0);
            let lines: Vec<Line> =
                lines.into_iter().flat_map(|l| l.wrapped(width - 4.0, measure)).collect();
            let r = at_least(bounds, width, 4.0 + h * lines.len() as f32);
            let first = Rect::new(r.x + 2.0, r.y + 2.0, r.width - 4.0, h);
            (r, Figure::Note, stacked(lines, first, LabelAlign::Left))
        }
        _ => {
            let rows = stacked(
                name_lines(12.0, false),
                Rect::new(bounds.x, bounds.y + 6.0, bounds.width, line_height(12.0)),
                LabelAlign::Center,
            );
            (bounds, Figure::Other, rows)
        }
    }
}

/// The lines of an icon's name one below the other from `top`, centered on `x` in a box 4
/// wider on each side than the widest of them, or than `min_width`.
fn name_below(
    lines: Vec<Line>,
    x: f32,
    top: f32,
    min_width: f32,
    measure: &dyn TextMeasure,
) -> Vec<Row> {
    let w = widest(&lines, measure).max(min_width) + 8.0;
    let h = lines.first().map_or(0.0, |l| line_height(l.size));
    stacked(lines, Rect::new(x - w / 2.0, top, w, h), LabelAlign::Center)
}

/// Flowchart shapes keep their width and wrap their names in their label area, Astah's way;
/// they grow wider only for a word that does not fit and higher for the lines. The lines stand
/// left-aligned in a block centered in the label area. Icons keep their size and show the name
/// below.
fn layout_flow(
    e: &Element,
    shape: FlowShape,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    use crate::flow::{self, TextPlace};
    let h = line_height(FONT_SIZE);
    let min = flow::min_size(shape);
    let line = |text: String| Line::new(text, FONT_SIZE, RowRole::Name, Some(e.id()));
    let TextPlace::Inside { fx, .. } = flow::text_place(shape) else {
        let r = at_least(bounds, min.width, min.height);
        let lines = Line::name(e.name(), FONT_SIZE, false, Some(e.id()));
        let top = r.bottom() + flow::BELOW_BASELINE - crate::draw::baseline(FONT_SIZE);
        return (r, Figure::Flow(shape), name_below(lines, r.center().x, top, r.width, measure));
    };
    let width = bounds.width.max(min.width);
    let lines: Vec<Line> =
        wrap(e.name(), width * fx, FONT_SIZE, measure).into_iter().map(line).collect();
    let w = widest(&lines, measure);
    let n = lines.len().max(1) as f32;
    let needed = flow::needed(shape, w, (n - 1.0) * h + FLOW_TEXT_HEIGHT);
    let (width, height) = (width.max(needed.width), bounds.height.max(needed.height));
    let r = if shape == FlowShape::OffPageConnector {
        let side = width.max(height);
        Rect::new(bounds.x, bounds.y, side, side)
    } else {
        Rect::new(bounds.x, bounds.y, width, height)
    };
    let area = flow::label_area(shape, r);
    let top = area.center().y - h * n / 2.0;
    let rows = stacked(lines, Rect::new(area.center().x - w / 2.0, top, w, h), LabelAlign::Left);
    (r, Figure::Flow(shape), rows)
}

/// The height Astah gives a line of text when it sizes a flowchart shape.
const FLOW_TEXT_HEIGHT: f32 = 14.1328125;

/// Height of a swimlane's name block; Astah's is 35 px.
pub const PARTITION_HEADER: f32 = 35.0;

/// Activity nodes: control nodes keep their size and show no name; actions and object nodes
/// grow around their wrapped name.
fn layout_activity_node(
    model: &Model,
    e: &Element,
    props: &ActivityNodeProps,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    const PAD_X: f32 = 10.0;
    const PAD_Y: f32 = 4.0;
    let id = e.id();
    let h = line_height(FONT_SIZE);
    let figure = match props.node {
        ActivityNodeKind::Action => Figure::Action,
        ActivityNodeKind::Object => Figure::ObjectNode { exception: None },
        ActivityNodeKind::Initial => Figure::Initial,
        ActivityNodeKind::ActivityFinal => Figure::ActivityFinal,
        ActivityNodeKind::FlowFinal => Figure::FlowFinal,
        ActivityNodeKind::Decision | ActivityNodeKind::Merge => Figure::Diamond,
        ActivityNodeKind::Fork | ActivityNodeKind::Join => Figure::Bar,
        ActivityNodeKind::SendSignal => Figure::SendSignal,
        ActivityNodeKind::AcceptEvent => Figure::AcceptEvent,
        ActivityNodeKind::AcceptTimeEvent => Figure::Hourglass,
        ActivityNodeKind::CallBehavior => Figure::CallBehavior,
        ActivityNodeKind::Connector => Figure::Circle,
        // Where a pin's texts go depends on the side of its action; `activity_borders` moves them.
        ActivityNodeKind::InputPin | ActivityNodeKind::OutputPin => {
            Figure::Pin { arrow: None, exception: None }
        }
        ActivityNodeKind::ActivityParameter => Figure::Part { rounded: false },
    };
    // A centered line of `text` whose top is at `top`, at least as wide as `r`.
    let below = |text: String, role: RowRole, element: Option<Id>, r: Rect, top: f32| {
        let w = measure.width(&text, FONT_SIZE, false).max(r.width);
        Line::new(text, FONT_SIZE, role, element)
            .place(Rect::new(r.center().x - w / 2.0, top, w, h), LabelAlign::Center)
    };
    // Object node properties (`{ordering=FIFO}` …), one per line.
    let properties = || {
        props.property_lines().into_iter().map(|t| (t, RowRole::Member, None)).collect::<Vec<(
            String,
            RowRole,
            Option<Id>,
        )>>()
    };
    let stereotypes = crate::sysml::activity_stereotypes(e)
        .map(|s| keyword_text(&s, measure.display().guillemets));
    match props.node {
        ActivityNodeKind::Initial
        | ActivityNodeKind::ActivityFinal
        | ActivityNodeKind::FlowFinal
        | ActivityNodeKind::Decision
        | ActivityNodeKind::Merge
        | ActivityNodeKind::Fork
        | ActivityNodeKind::Join => return (bounds, figure, Vec::new()),
        // Astah: an hourglass of 20 × 25, the name centered 2 below it.
        ActivityNodeKind::AcceptTimeEvent => {
            let rows = text_lines(e.name())
                .into_iter()
                .enumerate()
                .map(|(i, text)| {
                    below(
                        text,
                        RowRole::Name,
                        Some(id),
                        bounds,
                        bounds.bottom() + 2.0 + h * i as f32,
                    )
                })
                .collect();
            return (bounds, figure, rows);
        }
        // Astah: a circle around the name, as wide as the name's box divided by 0.7.
        ActivityNodeKind::Connector => {
            let lines = Line::name(e.name(), FONT_SIZE, false, Some(id));
            let w = lines
                .iter()
                .map(|l| measure.astah_width(&l.text, FONT_SIZE, false))
                .fold(0.0, f32::max);
            let more = h * (lines.len() - 1) as f32;
            let d = w.max(CONNECTOR_TEXT_HEIGHT + more) / 0.7;
            let side = bounds.width.max(bounds.height).max(d);
            let r = Rect::new(bounds.x, bounds.y, side, side);
            let top = r.center().y - (h + more) / 2.0;
            let rows = stacked(lines, Rect::new(r.x, top, r.width, h), LabelAlign::Center);
            return (r, figure, rows);
        }
        // A pin keeps its size; its name, state and properties stand outside it, one per line.
        ActivityNodeKind::InputPin | ActivityNodeKind::OutputPin => {
            let mut lines: Vec<(String, RowRole, Option<Id>)> = stereotypes
                .into_iter()
                .map(|t| (t, RowRole::Stereotype, None))
                .chain(
                    text_lines(&object_label(model, e, props))
                        .into_iter()
                        .map(|t| (t, RowRole::Name, Some(id))),
                )
                .collect();
            if !props.in_state.is_empty() {
                lines.push((format!("[{}]", props.in_state), RowRole::Member, None));
            }
            lines.extend(properties());
            let rows = lines
                .into_iter()
                .enumerate()
                .map(|(i, (t, role, element))| {
                    below(t, role, element, bounds, bounds.bottom() + h * i as f32)
                })
                .collect();
            return (bounds, figure, rows);
        }
        _ => {}
    }
    let text = match props.node {
        n if n.is_object() => object_label(model, e, props),
        // A call behavior action without a name of its own shows the activity it calls.
        ActivityNodeKind::CallBehavior if e.name().is_empty() => props
            .behavior
            .and_then(|b| model.get(b))
            .map(|b| b.name().to_owned())
            .unwrap_or_default(),
        _ => e.name().to_owned(),
    };
    // Astah: signal actions are 20 wider than their texts on each side and show their kind
    // as a stereotype above the name; a call behavior action keeps 12 below the name for its
    // rake.
    let (pad_x, min_width, icon) = match props.node {
        ActivityNodeKind::SendSignal | ActivityNodeKind::AcceptEvent => (20.0, 40.0, 0.0),
        ActivityNodeKind::CallBehavior => (PAD_X, 60.0, CALL_ICON_ROOM),
        _ => (PAD_X, 40.0, 0.0),
    };
    let keyword = match props.node {
        ActivityNodeKind::SendSignal => Some("signal sending"),
        ActivityNodeKind::AcceptEvent => Some("signal receipt"),
        _ => None,
    }
    .map(|k| keyword_text(k, measure.display().guillemets))
    .or(stereotypes);
    let width = bounds.width.max(min_width);
    let names = wrap(&text, width - 2.0 * pad_x, FONT_SIZE, measure);
    // Object nodes in a state show it as `[state]` in a line of its own below the name; the
    // line belongs to no element, so editing the name inline leaves the state alone.
    let state = (props.node.is_object() && !props.in_state.is_empty())
        .then(|| format!("[{}]", props.in_state));
    let widest = keyword
        .iter()
        .chain(&names)
        .chain(&state)
        .map(|n| measure.width(n, FONT_SIZE, false))
        .fold(0.0, f32::max);
    let count = keyword.iter().len() + names.len() + state.iter().len();
    let block = h * count as f32;
    let r = at_least(bounds, min_width.max(widest + 2.0 * pad_x), block + 2.0 * PAD_Y + icon);
    // Astah puts a call behavior action's name 2.5 below the middle of what the rake leaves.
    let top = r.y + (r.height - icon - block) / 2.0 + if icon > 0.0 { 2.5 } else { 0.0 };
    let line = |text, role| Line::new(text, FONT_SIZE, role, None);
    let lines: Vec<Line> = keyword
        .map(|k| line(k, RowRole::Stereotype))
        .into_iter()
        .chain(names.into_iter().map(|n| Line::new(n, FONT_SIZE, RowRole::Name, Some(id))))
        .chain(state.map(|s| line(s, RowRole::Member)))
        .collect();
    let mut rows = stacked(lines, Rect::new(r.x, top, r.width, h), LabelAlign::Center);
    // Astah writes an object node's properties below it, the first baseline 18 below it.
    if props.node.is_object() {
        let first = r.bottom() + OBJECT_PROPERTIES_GAP;
        rows.extend(
            properties()
                .into_iter()
                .enumerate()
                .map(|(i, (t, role, element))| below(t, role, element, r, first + h * i as f32)),
        );
    }
    // Astah marks an object node holding exceptions by a triangle 5 right of its top right
    // corner, standing on the line of its top; an activity parameter shows none.
    let figure = match figure {
        Figure::ObjectNode { .. } if props.is_exception => Figure::ObjectNode {
            exception: Some(exception_mark(r.right() + EXCEPTION_GAP, r.y - EXCEPTION_HEIGHT)),
        },
        f => f,
    };
    (r, figure, rows)
}

/// Astah's exception triangle: 15 wide, 7.5·√2 high, 5 from the node.
pub(crate) const EXCEPTION_WIDTH: f32 = 15.0;
pub(crate) const EXCEPTION_HEIGHT: f32 = 7.5 * std::f32::consts::SQRT_2;
pub(crate) const EXCEPTION_GAP: f32 = 5.0;

/// The exception triangle whose box has its top left corner at (`x`, `y`): its top in the
/// middle of the box's top, its base along the box's bottom. Astah draws it on whole pixels.
fn exception_mark(x: f32, y: f32) -> [Point; 3] {
    let p = |x: f32, y: f32| Point::new(x.round(), y.round());
    [
        p(x + EXCEPTION_WIDTH / 2.0, y),
        p(x, y + EXCEPTION_HEIGHT),
        p(x + EXCEPTION_WIDTH, y + EXCEPTION_HEIGHT),
    ]
}

/// Where Astah puts the exception triangle of a pin on `side` of its action (0 top, 1 right,
/// 2 bottom, 3 left): left of the pin and above its top, right of it for a pin on the right,
/// and one triangle's height below the pin's top for a pin on the bottom.
fn pin_exception(pin: Rect, side: u8) -> [Point; 3] {
    let c = pin.center().x;
    let x = if side == 1 {
        c + PIN_SIZE / 2.0 + EXCEPTION_GAP
    } else {
        c - PIN_SIZE / 2.0 - EXCEPTION_GAP - EXCEPTION_WIDTH
    };
    let y = if side == 2 { pin.y + EXCEPTION_HEIGHT } else { pin.y - EXCEPTION_HEIGHT };
    exception_mark(x, y)
}

/// What a pin whose square is `square` on `side` of its action covers as drawn: the square,
/// its lines of text (`rows`, their sizes in order: name, state, properties), centered below
/// it or stacked above it on the top side, and its exception triangle. The same as the pin's
/// [`NodeShape::extent`].
pub(crate) fn pin_cover(square: Rect, side: u8, rows: &[Size], exception: bool) -> Rect {
    let width = rows.iter().map(|r| r.width).fold(0.0, f32::max);
    let height: f32 = rows.iter().map(|r| r.height).sum();
    let mut cover = square;
    if !rows.is_empty() {
        let y = if side == 0 { square.y - height } else { square.bottom() };
        cover = cover.union(&Rect::new(square.center().x - width / 2.0, y, width, height));
    }
    if exception {
        let t = pin_exception(square, side);
        cover = cover.union(&Rect::from_corners(Point::new(t[1].x, t[0].y), t[2]));
    }
    cover
}

/// The height Astah gives a connector's name, which with the name's width sets the circle.
const CONNECTOR_TEXT_HEIGHT: f32 = 15.09375;
/// Room a call behavior action keeps below its name for the rake.
const CALL_ICON_ROOM: f32 = 15.0;
/// How far below an object node its first property line starts.
const OBJECT_PROPERTIES_GAP: f32 = 5.0;
/// Width and height of a pin's square, as Astah draws it.
pub const PIN_SIZE: f32 = 15.0;

/// `name : Type` of an object node, pin or activity parameter, or its name alone.
fn object_label(model: &Model, e: &Element, props: &ActivityNodeProps) -> String {
    let type_name = crate::member::type_label(model, &props.type_ref).filter(|t| !t.is_empty());
    match type_name {
        Some(t) if e.name().is_empty() => format!(": {t}"),
        Some(t) => format!("{} : {t}", e.name()),
        None => e.name().to_owned(),
    }
}

/// Moves pins and activity parameter nodes to where their action or the frame is drawn, and
/// gives unconnected pins their arrow.
fn activity_borders(
    model: &Model,
    diagram: Id,
    view: &View,
    preview: &Preview,
    nodes: &mut [NodeShape],
) {
    let hosts = border_hosts(model, diagram, view, preview, nodes);
    if hosts.is_empty() {
        return;
    }
    // Nodes with a flow: their pins show no arrow, as in Astah.
    let mut flowing: HashSet<Id> = HashSet::new();
    for e in model.elements() {
        if let ElementKind::ActivityEdge(p) = e.kind() {
            flowing.extend([p.source, p.target]);
        }
    }
    for node in nodes.iter_mut() {
        let Some(&track) = hosts.get(&node.id) else { continue };
        let kind = node.element.and_then(|e| model.get(e)).map(|e| e.kind());
        let Some(ElementKind::ActivityNode(props)) = kind else { continue };
        let pin = props.node.is_pin();
        // A pin's center keeps to a line half its size outside the action; an activity
        // parameter's to the frame.
        let reach = if pin { PIN_SIZE / 2.0 } else { 0.0 };
        let side = match track {
            Some((was, now)) => onto_border(node, was.inflate(reach), now.inflate(reach)),
            None => 2,
        };
        if !pin {
            continue;
        }
        // The texts of a pin on the top of its action stand above it, stacked upward as Astah
        // does: the name next to the pin (its lines in their order), the state above it, and
        // above those the properties in their order.
        if side == 0 && !node.rows.is_empty() {
            let height: f32 = node.rows.iter().map(|r| r.rect.height).sum();
            let names = node.rows.iter().take_while(|r| r.role == RowRole::Name).count().max(1);
            let head = (names + usize::from(!props.in_state.is_empty())).min(node.rows.len());
            let names = names.min(head);
            let order: Vec<usize> =
                (head..node.rows.len()).chain(names..head).chain(0..names).collect();
            let mut y = node.rect.y - height;
            for i in order {
                let r = node.rows[i].rect;
                node.rows[i].rect = r.translate(0.0, y - r.y);
                y += r.height;
            }
        }
        let arrow = node
            .element
            .filter(|e| !flowing.contains(e))
            .map(|_| pin_arrow(node.rect, side, props.node == ActivityNodeKind::InputPin));
        let exception = props.is_exception.then(|| pin_exception(node.rect, side));
        node.figure = Figure::Pin { arrow, exception };
    }
}

/// Moves entry and exit points to where their state or the frame is drawn, and the names of
/// those on the top of their state above them.
fn state_borders(
    model: &Model,
    diagram: Id,
    view: &View,
    preview: &Preview,
    nodes: &mut [NodeShape],
) {
    let hosts = border_hosts(model, diagram, view, preview, nodes);
    for node in nodes.iter_mut() {
        let Some(&Some((was, now))) = hosts.get(&node.id) else { continue };
        if onto_border(node, was, now) == 0 {
            let shift = -(node.rect.height + node.rows.iter().map(|r| r.rect.height).sum::<f32>());
            node.rows.iter_mut().for_each(|r| r.rect = r.rect.translate(0.0, shift));
        }
    }
}

/// For each node borne on the border of another ([`crate::composite::borne_nodes`]): where
/// that one is stored, `preview` applied, and where it is drawn among `nodes`, if it is shown.
fn border_hosts(
    model: &Model,
    diagram: Id,
    view: &View,
    preview: &Preview,
    nodes: &[NodeShape],
) -> HashMap<Id, Option<(Rect, Rect)>> {
    let borne = crate::composite::borne_nodes(model, diagram);
    if borne.is_empty() {
        return HashMap::new();
    }
    let drawn: HashMap<Id, Rect> = nodes.iter().map(|n| (n.id, n.rect)).collect();
    let before = |id: Id| view.get(id).and_then(|p| Some(preview.rect(id, p.bounds()?)));
    borne
        .into_iter()
        .map(|(node, host)| (node, host.and_then(|h| Some((before(h)?, *drawn.get(&h)?)))))
        .collect()
}

/// Moves `node` with its texts from the border of its host as it was (`was`) to the same place
/// on its border as it is drawn (`now`). Returns the side it is on (0 top, 1 right, 2 bottom,
/// 3 left).
fn onto_border(node: &mut NodeShape, was: Rect, now: Rect) -> u8 {
    let place = crate::composite::border_place(was, node.rect.center());
    let old = node.rect;
    node.rect = crate::composite::centered(crate::composite::border_point(now, place), old);
    let (dx, dy) = (node.rect.x - old.x, node.rect.y - old.y);
    for row in &mut node.rows {
        row.rect = row.rect.translate(dx, dy);
    }
    place.0
}

/// The arrow Astah draws in a pin without flows: 11 long through its middle, into the action
/// for an input pin, out of it for an output pin. `side` is the side of the action the pin is
/// on (0 top, 1 right, 2 bottom, 3 left).
fn pin_arrow(r: Rect, side: u8, input: bool) -> [Point; 2] {
    let c = r.center();
    let half = r.width / 2.0 - 2.0;
    // The direction away from the action.
    let (ox, oy) = match side {
        0 => (0.0, -1.0),
        1 => (1.0, 0.0),
        2 => (0.0, 1.0),
        _ => (-1.0, 0.0),
    };
    let (ox, oy) = if input { (-ox, -oy) } else { (ox, oy) };
    [c.offset(-ox * half, -oy * half), c.offset(ox * half, oy * half)]
}

/// Depth of a deployment node's cube.
const CUBE_DEPTH: f32 = 4.0;
/// Astah's boxes (classes, objects, components, nodes): at least 10 beside the widest text, 4
/// above and below the content of each compartment.
const BOX_PAD_X: f32 = 10.0;
const BOX_PAD_Y: f32 = 4.0;

/// The height of a compartment holding `lines`, with [`BOX_PAD_Y`] above and below them.
fn block_height(lines: &[Line]) -> f32 {
    2.0 * BOX_PAD_Y + lines.iter().map(|l| line_height(l.size)).sum::<f32>()
}

/// The smallest box Astah draws for these.
const BOX_MIN_WIDTH: f32 = 40.0;
const BOX_MIN_HEIGHT: f32 = 30.0;

/// The stereotype rows of a box's header: one per non-empty set, such as an element's own and
/// then its classifier's.
fn stereotype_lines<'a>(
    sets: impl IntoIterator<Item = &'a Vec<String>>,
    size: f32,
    id: Id,
    measure: &dyn TextMeasure,
) -> Vec<Line> {
    let guillemets = measure.display().guillemets;
    sets.into_iter()
        .filter(|s| !s.is_empty())
        .map(|s| Line::new(stereotype_text(s, guillemets), size, RowRole::Stereotype, Some(id)))
        .collect()
}

/// Components, artifacts, nodes and instances as Astah draws them: a box (or cube) with
/// stereotypes and the name at the top. `instance_of` is set for instances, which show
/// `name : Type` underlined and their classifier's stereotypes below their own; `figure` then is
/// the kind of element they are an instance of.
///
/// Astah's rows start 4 below the top of a box or of a cube's front face.
/// Component and artifact names are regular; texts are centered left of the icon, which takes
/// 15 off the right of a component and 11 off an artifact.
fn layout_box(
    model: &Model,
    e: &Element,
    figure: &ElementKind,
    instance_of: Option<Option<Id>>,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let id = e.id();
    let mut lines = match instance_of {
        Some(classifier) => instance_header(model, e, classifier, style, measure).0,
        None => {
            let own = (!style.hide_stereotypes).then_some(&e.data().stereotypes);
            let mut lines = stereotype_lines(own, FONT_SIZE, id, measure);
            let bold = matches!(figure, ElementKind::Node(_));
            lines.extend(Line::name(e.name(), FONT_SIZE, bold, Some(id)));
            lines
        }
    };
    let italic = matches!(figure, ElementKind::Component(p) if p.is_abstract);
    for line in lines.iter_mut().filter(|l| l.role == RowRole::Name) {
        line.italic = italic;
    }

    let (depth, icon_room) = match figure {
        ElementKind::Node(_) => (CUBE_DEPTH, 0.0),
        ElementKind::Component(_) => (0.0, 15.0),
        ElementKind::Artifact(_) => (0.0, 11.0),
        _ => (0.0, 0.0),
    };
    let widest = widest(&lines, measure);
    let h = line_height(FONT_SIZE);
    let text_h = h * lines.len() as f32;
    // The bounds are a cube's front face; its top and side stick out above and to the right
    // (see `draw`).
    let r = at_least(
        bounds,
        (widest + 2.0 * BOX_PAD_X + icon_room).max(BOX_MIN_WIDTH),
        (text_h + 2.0 * BOX_PAD_Y).max(BOX_MIN_HEIGHT),
    );
    let front = r;
    let first = Rect::new(front.x, front.y + BOX_PAD_Y, front.width - icon_room, h);
    let rows = stacked(lines, first, LabelAlign::Center);
    let figure = match figure {
        // The icon 6 below the top: a component's 12 × 14 with its tabs 2 further left, an
        // artifact's 10 × 14.
        ElementKind::Component(_) => {
            Figure::Component { icon: Rect::new(front.right() - 20.0, front.y + 6.0, 14.0, 14.0) }
        }
        ElementKind::Artifact(_) => {
            Figure::Artifact { icon: Rect::new(front.right() - 16.0, front.y + 6.0, 10.0, 14.0) }
        }
        ElementKind::Node(_) => Figure::Cube { depth },
        _ => Figure::Rectangle,
    };
    (r, figure, rows)
}

/// What an instance shows: `name : Type`, `: Type` without a name, less where `style` hides
/// the name or the type. Also whether it starts with the colon.
fn instance_text(
    model: &Model,
    e: &Element,
    classifier: Option<Id>,
    style: &Style,
) -> (String, bool) {
    let name = if style.hide_instance_name { "" } else { e.name() };
    let type_name = classifier
        .and_then(|c| model.get(c))
        .map(|c| c.name())
        .filter(|_| !style.hide_instance_type);
    match type_name {
        Some(t) if name.is_empty() => (format!(": {t}"), true),
        Some(t) => (format!("{name} : {t}"), false),
        None => (name.to_owned(), false),
    }
}

/// An instance's header: its own stereotypes, then its classifier's, as Astah shows them, and
/// its [`instance_text`] underlined. Also whether that starts with the colon.
fn instance_header(
    model: &Model,
    e: &Element,
    classifier: Option<Id>,
    style: &Style,
    measure: &dyn TextMeasure,
) -> (Vec<Line>, bool) {
    let id = e.id();
    let own = (!style.hide_stereotypes).then_some(&e.data().stereotypes);
    let base = classifier
        .and_then(|c| model.get(c))
        .map(|c| &c.data().stereotypes)
        .filter(|_| !style.hide_stereotypes);
    let mut header = stereotype_lines([own, base].into_iter().flatten(), FONT_SIZE, id, measure);
    let (text, colon_first) = instance_text(model, e, classifier, style);
    let mut name = Line::broken(&text, FONT_SIZE, RowRole::Name, Some(id));
    name.underline = true;
    header.extend(name.split());
    (header, colon_first)
}

/// An object as Astah draws it: a box like a class's, with `name : Class` underlined in the
/// header and one compartment of slots (`total = 42`) below, 8 px high when empty, unless the
/// style hides it.
fn layout_object(
    model: &Model,
    e: &Element,
    classifier: Option<Id>,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    const PAD_X: f32 = BOX_PAD_X;
    let id = e.id();
    let (header, colon_first) = instance_header(model, e, classifier, style, measure);
    // Without a name Astah centers " : Class" but draws it from the colon on: the text sits
    // as far left as the missing space is wide.
    let shift = match header.iter().find(|l| l.role == RowRole::Name) {
        Some(first) if colon_first => {
            let astah = |text: &str| {
                first.width_of(text, measure, false).max(first.width_of(text, measure, true))
            };
            astah(&format!(" {}", first.text)) - astah(&first.text)
        }
        _ => 0.0,
    };
    let slots: Vec<Line> = crate::object::slots(model, id)
        .into_iter()
        .filter(|(_, value)| {
            !style.hide_attributes && !(style.hide_empty_slots && value.is_empty())
        })
        .map(|(attribute, value)| {
            let text = crate::object::slot_text(model, attribute, &value);
            Line::new(text, FONT_SIZE, RowRole::Slot, Some(attribute))
        })
        .collect();

    let slots_h = if style.hide_attributes { 0.0 } else { block_height(&slots) };
    let content_h = block_height(&header) + slots_h;
    // Sized automatically, Astah makes the box as wide as its widest text as it measures it
    // (Java's whole-pixel width or the exact one, whichever is larger), around its center.
    let r = if style.auto_size {
        let widest = header
            .iter()
            .chain(&slots)
            .map(|l| l.width(measure).max(l.width_of(&l.text, measure, true)))
            .fold(0.0, f32::max);
        let width = (widest + 2.0 * PAD_X).max(BOX_MIN_WIDTH);
        Rect::new(bounds.center().x - width / 2.0, bounds.y, width, bounds.height.max(content_h))
    } else {
        let widest = widest(header.iter().chain(&slots), measure);
        at_least(bounds, (widest + 2.0 * PAD_X).max(BOX_MIN_WIDTH), content_h)
    };
    let (slots, compartments) = if style.hide_attributes {
        (Vec::new(), Vec::new())
    } else {
        (vec![slots], vec![Compartment::Slots])
    };
    let (mut rows, separators) = place_compartments(r, header, slots, None);
    // Only the name's first line starts with the colon.
    if let Some(name) = rows.iter_mut().find(|row| row.role == RowRole::Name) {
        name.rect.width -= shift;
    }
    (r, Figure::Classifier { separators, compartments, template: None }, rows)
}

/// On diagrams with [`umlcraft_model::DiagramProps::simple_states`]: a state with nothing
/// below its name (no entry, do or exit activity, no internal transition, no region or
/// substate, not a submachine state) loses the line and shows its stereotypes and name
/// centered in it, as the UML specification draws a simple state.
fn simplify_state(model: &Model, node: &mut NodeShape) {
    let Figure::State { separator, regions, submachine: None, .. } = &mut node.figure else {
        return;
    };
    let Some(element) = node.element.and_then(|e| model.get(e)) else { return };
    let ElementKind::State(props) = element.kind() else { return };
    let quiet = |s: &str| s.trim().is_empty();
    if !(quiet(&props.entry) && quiet(&props.do_activity) && quiet(&props.exit))
        || props.submachine.is_some()
        || !regions.is_empty()
    {
        return;
    }
    let holds = element.children().iter().filter_map(|&c| model.get(c)).any(|c| {
        matches!(
            c.kind(),
            ElementKind::InternalTransition(_)
                | ElementKind::Region
                | ElementKind::State(_)
                | ElementKind::FinalState
                | ElementKind::Pseudostate(_)
        )
    });
    if holds || node.rows.is_empty() {
        return;
    }
    *separator = None;
    let top = node.rows.iter().map(|r| r.rect.y).fold(f32::MAX, f32::min);
    let bottom = node.rows.iter().map(|r| r.rect.bottom()).fold(f32::MIN, f32::max);
    let dy = node.rect.center().y - (top + bottom) / 2.0;
    for row in &mut node.rows {
        row.rect.y += dy;
    }
}

/// States: their stereotypes and the name, centered; below a line the internal activities
/// (`entry / …`), or room for the substates of a composite state.
fn layout_state(
    model: &Model,
    e: &Element,
    props: &StateProps,
    layout: Option<&Regions>,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    const PAD_X: f32 = 8.0;
    const PAD_Y: f32 = 4.0;
    let id = e.id();
    let kind_of = |c: Id| model.get(c).map(|c| c.kind());
    let regions: Vec<Id> = e
        .children()
        .iter()
        .copied()
        .filter(|&c| matches!(kind_of(c), Some(ElementKind::Region)))
        .collect();
    // Entry, do and exit, then the internal transitions, each of which edits its own element;
    // each on the lines it is written on.
    let mut activities: Vec<Line> =
        [("entry", &props.entry), ("do", &props.do_activity), ("exit", &props.exit)]
            .into_iter()
            .filter(|(_, text)| !text.trim().is_empty())
            .flat_map(|(label, text)| {
                let text = format!("{label} / {}", text.trim());
                Line::broken(&text, FONT_SIZE, RowRole::Stereotype, Some(id)).split()
            })
            .collect();
    activities.extend(
        e.children()
            .iter()
            .filter_map(|&c| match kind_of(c)? {
                ElementKind::InternalTransition(t) => {
                    Some(Line::broken(&t.label(), FONT_SIZE, RowRole::Member, Some(c)).split())
                }
                _ => None,
            })
            .flatten(),
    );
    let name = Line::name(e.name(), FONT_SIZE, false, Some(id));
    let h = line_height(FONT_SIZE);
    if props.submachine.is_some() {
        return layout_submachine_state(model, props, name, activities, bounds, measure);
    }
    let own = (!style.hide_stereotypes).then_some(&e.data().stereotypes);
    let mut head = stereotype_lines(own, FONT_SIZE, id, measure);
    head.extend(name);
    let widest = widest(activities.iter().chain(&head), measure);
    let header = h * head.len() as f32 + 2.0 * PAD_Y;
    let body = if activities.is_empty() { 0.0 } else { h * activities.len() as f32 + 2.0 * PAD_Y };
    // Every region keeps at least `MIN_REGION` across the lines, however small the state is
    // stored.
    let across = if regions.len() >= 2 { MIN_REGION * regions.len() as f32 } else { 0.0 };
    // Regions side by side keep some depth below the activities instead of running into them.
    let depth = if regions.len() >= 2 { 2.0 * MIN_REGION } else { 0.0 };
    let vertical = layout.is_some_and(|l| l.vertical);
    let (min_width, min_height) = if vertical { (across, depth) } else { (0.0, across) };
    let r = at_least(
        bounds,
        (widest + 2.0 * PAD_X).max(BOX_MIN_WIDTH).max(min_width),
        (header + body + min_height).max(BOX_MIN_HEIGHT),
    );
    // As in Astah, the name heads every state, above a line, with its stereotypes above it.
    let mut rows = stacked(head, Rect::new(r.x, r.y + PAD_Y, r.width, h), LabelAlign::Center);
    let separator = Some(r.y + header);
    let first = Rect::new(r.x + PAD_X, r.y + header + PAD_Y, r.width - 2.0 * PAD_X, h);
    rows.extend(stacked(activities, first, LabelAlign::Left));
    let default_layout = Regions::default();
    let layout = layout.unwrap_or(&default_layout);
    let regions = region_shapes(r, r.y + header + body, layout, &regions);
    (r, Figure::State { separator, regions, vertical: layout.vertical, submachine: None }, rows)
}

/// Submachine states as Astah draws them: the name 2 below the top, a line, `include /
/// Machine` centered, another line, then the internal activities, and room for the submachine
/// icon in the bottom right corner. Stub states inside are drawn on their own.
fn layout_submachine_state(
    model: &Model,
    props: &StateProps,
    name: Vec<Line>,
    activities: Vec<Line>,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let h = line_height(FONT_SIZE);
    let machine = props.submachine.and_then(|m| model.get(m)).map_or("", |m| m.name());
    let include = Line::new(format!("include / {machine}"), FONT_SIZE, RowRole::Stereotype, None);
    let widest = widest(activities.iter().chain(&name).chain([&include]), measure);
    let first = SUBMACHINE_NAME_TOP + h * name.len() as f32 + SUBMACHINE_NAME_BOTTOM;
    let second = first + SUBMACHINE_NAME_TOP + h + SUBMACHINE_INCLUDE_BOTTOM;
    let body = if activities.is_empty() {
        SUBMACHINE_ICON_ROOM
    } else {
        SUBMACHINE_ACTIVITY_TOP + h * activities.len() as f32 + SUBMACHINE_ICON_GAP
    };
    let r = at_least(
        bounds,
        (widest + 2.0 * SUBMACHINE_PAD_X).max(SUBMACHINE_MIN_WIDTH),
        second + body,
    );
    let mut rows =
        stacked(name, Rect::new(r.x, r.y + SUBMACHINE_NAME_TOP, r.width, h), LabelAlign::Center);
    rows.push(
        include.place(
            Rect::new(r.x, r.y + first + SUBMACHINE_NAME_TOP, r.width, h),
            LabelAlign::Center,
        ),
    );
    let pad = SUBMACHINE_PAD_X;
    let top = r.y + second + SUBMACHINE_ACTIVITY_TOP;
    rows.extend(stacked(
        activities,
        Rect::new(r.x + pad, top, r.width - 2.0 * pad, h),
        LabelAlign::Left,
    ));
    let figure = Figure::State {
        separator: Some(r.y + first),
        regions: Vec::new(),
        vertical: false,
        submachine: Some(r.y + second),
    };
    (r, figure, rows)
}

/// Measured in Astah: a submachine state's name and `include / …` start 3 below the line (or
/// edge) above them; the line below the name comes 3 after it, the one below `include` 2.01
/// after it.
const SUBMACHINE_NAME_TOP: f32 = 3.0;
const SUBMACHINE_NAME_BOTTOM: f32 = 3.0;
const SUBMACHINE_INCLUDE_BOTTOM: f32 = 2.01;
/// Room below the second line without internal activities, for the icon.
const SUBMACHINE_ICON_ROOM: f32 = 18.0;
/// Where a submachine state's internal activities start below the second line, and the room
/// below them, which the icon shares.
const SUBMACHINE_ACTIVITY_TOP: f32 = 5.0;
const SUBMACHINE_ICON_GAP: f32 = 13.01;
const SUBMACHINE_PAD_X: f32 = 10.0;
/// Wide enough for the icon.
const SUBMACHINE_MIN_WIDTH: f32 = 55.0;
/// A stub state's bar, the gap between bar and name (and below it) and the room beside the
/// name, measured in Astah.
const STUB_BAR: f32 = 3.0;
const STUB_GAP: f32 = 3.0;
const STUB_PAD_X: f32 = 10.0;
/// Size of entry and exit points, as Astah draws them.
pub const POINT_SIZE: f32 = 20.0;

/// The smallest extent of a region across its dividing lines.
pub const MIN_REGION: f32 = 20.0;

/// The areas of `regions` in a state drawn at `r` whose regions start below `top`. The lines
/// between them follow `layout`; lines it lacks divide the space after the last one evenly.
/// One region or none has no lines.
fn region_shapes(r: Rect, top: f32, layout: &Regions, regions: &[Id]) -> Vec<RegionShape> {
    if regions.len() < 2 {
        return Vec::new();
    }
    // Along the axis across the lines: where the regions may start and end, from the edge
    // the stored offsets are measured from.
    let top = top.min(r.bottom() - MIN_REGION).max(r.y);
    let (origin, start, end) = if layout.vertical {
        (r.x, r.x, r.right())
    } else {
        (r.y, top.min(r.bottom() - MIN_REGION * regions.len() as f32).max(r.y), r.bottom())
    };
    let mut lines = Vec::with_capacity(regions.len() - 1);
    let mut previous = start;
    for i in 0..regions.len() - 1 {
        let left = (regions.len() - 1 - i) as f32;
        let at = match layout.separators.get(i) {
            Some(&offset) => origin + offset,
            None => previous + (end - previous) / (left + 1.0),
        };
        let at = at.max(previous + MIN_REGION).min(end - MIN_REGION * left);
        lines.push(at);
        previous = at;
    }
    let mut bounds = vec![if layout.vertical { r.x } else { r.y }];
    bounds.extend(lines);
    bounds.push(end);
    regions
        .iter()
        .zip(bounds.windows(2))
        .map(|(&region, w)| RegionShape {
            region,
            rect: if layout.vertical {
                Rect::new(w[0], top, w[1] - w[0], r.bottom() - top)
            } else {
                Rect::new(r.x, w[0], r.width, w[1] - w[0])
            },
        })
        .collect()
}

/// The regions of the orthogonal state shown by node `p`, where its stored bounds put them.
/// Heights do not depend on the font, so an estimate of text widths will do.
pub fn state_regions(model: &Model, p: &Presentation) -> Vec<RegionShape> {
    let Some(bounds) = p.bounds() else { return Vec::new() };
    match layout_node(model, p, bounds, None, None, Default::default(), None, &ApproxMeasure).figure
    {
        Figure::State { regions, .. } => regions,
        _ => Vec::new(),
    }
}

/// The outline lines to node `p` end at. It does not depend on the font.
pub fn outline_of(model: &Model, p: &Presentation) -> Outline {
    let Some(bounds) = p.bounds() else { return Outline::Rect };
    layout_node(model, p, bounds, None, None, Default::default(), None, &ApproxMeasure)
        .figure
        .outline()
}

/// Region shapes' dividing lines, as offsets from the state's top (or left) edge in the form
/// [`Regions::separators`] keeps them.
pub fn region_separators(r: Rect, regions: &[RegionShape], vertical: bool) -> Vec<f32> {
    regions.iter().skip(1).map(|s| if vertical { s.rect.x - r.x } else { s.rect.y - r.y }).collect()
}

/// Splits `text` into lines no wider than `max`, and where it breaks lines itself; words longer
/// than a line stay whole.
fn wrap(text: &str, max: f32, size: f32, measure: &dyn TextMeasure) -> Vec<String> {
    text_lines(text).iter().flat_map(|line| wrap_line(line, max, size, measure)).collect()
}

/// [`wrap`] for a text without line breaks.
fn wrap_line(text: &str, max: f32, size: f32, measure: &dyn TextMeasure) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate =
            if current.is_empty() { word.to_owned() } else { format!("{current} {word}") };
        if !current.is_empty() && measure.width(&candidate, size, false) > max {
            lines.push(std::mem::replace(&mut current, word.to_owned()));
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

/// How far the second frame of a weak entity, multivalued attribute or identifying relationship
/// lies inside the first.
pub const ER_INSET: f32 = 4.0;

/// What an IS-A reads until it is given a name.
pub const IS_A: &str = "IS-A";

/// An ER node in Chen notation: the name centered in the shape, broken at spaces to fit the part
/// of the shape a text fits in (all of a rectangle, the rectangle inscribed in an ellipse, the
/// middle of a rhombus, the lower middle of a triangle). The box grows until the name fits and
/// never shrinks below the stored size.
fn layout_er(
    e: &Element,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let size = style.font_size.unwrap_or(FONT_SIZE);
    let h = line_height(size);
    let second = |double: bool| if double { 2.0 * ER_INSET } else { 0.0 };
    // The share of the box's width and height the name may take, the padding around it, and
    // where the middle of the name block lies (as a share of the height).
    let (share, pad, middle, figure) = match e.kind() {
        ElementKind::ErEntity(p) if p.associative => {
            (0.5, 4.0, 0.5, Figure::ErEntity { weak: p.weak, associative: true })
        }
        ElementKind::ErEntity(p) => {
            (1.0, 10.0 + second(p.weak), 0.5, Figure::ErEntity { weak: p.weak, associative: false })
        }
        ElementKind::ErAttribute(p) => (
            std::f32::consts::FRAC_1_SQRT_2,
            4.0 + second(p.multivalued),
            0.5,
            Figure::ErAttribute {
                derived: p.derived,
                multivalued: p.multivalued,
                underlines: Vec::new(),
                dotted: p.key == Some(umlcraft_model::ErKey::Partial),
            },
        ),
        ElementKind::ErRelationship(p) => (
            0.5,
            4.0 + second(p.identifying),
            0.5,
            Figure::ErRelationship { identifying: p.identifying },
        ),
        _ => (0.5, 2.0, 0.65, Figure::ErIsA),
    };
    let name = match e.kind() {
        ElementKind::ErIsA(_) if e.name().trim().is_empty() => IS_A,
        _ => e.name(),
    };
    let paragraphs = Line::name(name, size, false, Some(e.id()));
    let widest_word = paragraphs.iter().map(|l| l.widest_word(measure)).fold(0.0, f32::max);
    let room = (bounds.width * share - pad).max(widest_word);
    let names: Vec<Line> = paragraphs.into_iter().flat_map(|l| l.wrapped(room, measure)).collect();
    let widest = widest(&names, measure);
    let block = h * names.len() as f32;
    let r = at_least(bounds, (widest + pad) / share, (block + pad) / share);
    let top = r.y + r.height * middle - block / 2.0;
    let rows = stacked(names, Rect::new(r.x, top, r.width, h), LabelAlign::Center);
    let mut figure = figure;
    if let (Figure::ErAttribute { underlines, .. }, ElementKind::ErAttribute(p)) =
        (&mut figure, e.kind())
        && p.key.is_some()
    {
        *underlines = rows
            .iter()
            .filter(|row| !row.text.is_empty())
            .map(|row| {
                let w = measure.width(&row.text, row.size, row.bold);
                let x = crate::draw::text_left(row.rect, w, row.align);
                let y = row.rect.y + row.size * crate::draw::UNDERLINE;
                [Point::new(x, y), Point::new(x + w, y)]
            })
            .collect();
    }
    let mut rows = rows;
    // "d" (disjoint) or "o" (overlapping) beside the tip.
    if let ElementKind::ErIsA(p) = e.kind()
        && let Some(disjoint) = p.disjoint
    {
        let line = Line::new(if disjoint { "d" } else { "o" }, size, RowRole::Stereotype, None);
        let w = line.width(measure);
        let at = Rect::new(r.center().x + 8.0, r.y - h / 2.0, w, h);
        rows.push(line.place(at, LabelAlign::Left));
    }
    (r, figure, rows)
}

/// How an ER diagram in IE or IDEF1X draws its elements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ErListing {
    pub idef1x: bool,
    pub display: ErDisplay,
    /// The database's names instead of the logical ones.
    pub physical: bool,
}

impl ErListing {
    /// The listing of a diagram element, if it is an ER diagram in IE or IDEF1X.
    pub fn of(kind: &ElementKind) -> Option<Self> {
        match kind {
            ElementKind::Diagram(DiagramProps {
                diagram: DiagramKind::EntityRelationship,
                notation,
                er_display,
                physical_names,
                ..
            }) if notation.lists_attributes() => Some(Self {
                idef1x: *notation == umlcraft_model::ErNotation::Idef1x,
                display: *er_display,
                physical: *physical_names,
            }),
            _ => None,
        }
    }
}

/// Gap between the name above an IE or IDEF1X box and the box.
const ER_NAME_GAP: f32 = 3.0;

/// The height of an IE or IDEF1X table's name above its box, at `font_size`: Astah's node
/// includes it (19.1 at 12 pt in `Sample.asta`), UmlCraft's starts at the box.
pub fn er_name_band(font_size: f32) -> f32 {
    line_height(font_size) + ER_NAME_GAP + 1.0
}

/// Room after the names of an IE or IDEF1X box, before the types or `(FK)`, as Astah leaves it.
const ER_COLUMN_GAP: f32 = 6.0;
/// Room between the types of an IDEF1X box and `(FK)`.
const ER_FOREIGN_KEY_GAP: f32 = 3.3;
/// How far the parts of a composite attribute are indented below it.
const ER_PART_INDENT: f32 = 10.0;
/// What follows a foreign key column.
pub const ER_FOREIGN_KEY: &str = "(FK)";

/// The name an ER element shows: its physical name where the diagram asks for those and it has
/// one, else its own.
fn er_name(e: &Element, physical: bool) -> &str {
    let physical_name = match e.kind() {
        ElementKind::ErEntity(p) => p.physical_name.as_str(),
        ElementKind::ErAttribute(p) => p.physical_name.as_str(),
        _ => "",
    };
    if physical && !physical_name.is_empty() { physical_name } else { e.name() }
}

/// An attribute's type as the table shows it: a column typed by a domain (an `erDomain` of
/// that name in a package around it) shows the domain's datatype and length, as Astah does;
/// a domain without a datatype (an enumerated type) shows its name.
fn er_resolved(
    model: &Model,
    attribute: &Element,
    mut p: umlcraft_model::ErAttributeProps,
) -> umlcraft_model::ErAttributeProps {
    let name = p.datatype.trim();
    if name.is_empty() {
        return p;
    }
    let mut owner = attribute.owner();
    while let Some(o) = owner {
        let domain =
            model.children(o).iter().filter_map(|&c| model.get(c)).find_map(|c| match c.kind() {
                ElementKind::ErDomain(d) if c.name().eq_ignore_ascii_case(name) => Some(d),
                _ => None,
            });
        if let Some(d) = domain {
            if !d.datatype.trim().is_empty() {
                p.datatype = d.datatype.clone();
                if p.length_precision.trim().is_empty() {
                    p.length_precision = d.length_precision.clone();
                }
            }
            return p;
        }
        owner = model.get(o).and_then(|e| e.owner());
    }
    p
}

/// An attribute's type as IDEF1X shows it: `VARCHAR (20)`.
fn er_type(p: &umlcraft_model::ErAttributeProps) -> String {
    match (p.datatype.trim(), p.length_precision.trim()) {
        ("", _) => String::new(),
        (t, "") => t.to_owned(),
        (t, l) => format!("{t} ({l})"),
    }
}

/// An entity (or a relationship drawn as a box) in IE or IDEF1X: its name in bold above the
/// box, its primary key in the first compartment, the other attributes in the second (a
/// relationship has only that), parts of composite attributes indented below them. Each row has
/// the name, in IDEF1X the type, and `(FK)` after a foreign key column, in columns. The box is
/// as high as its content and at least as wide as stored.
fn layout_er_table(
    model: &Model,
    e: &Element,
    style: &Style,
    bounds: Rect,
    listing: ErListing,
    spare: Option<Compartment>,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    const PAD_X: f32 = BOX_PAD_X;
    const PAD_Y: f32 = BOX_PAD_Y;
    let size = style.font_size.unwrap_or(FONT_SIZE);
    let h = line_height(size);
    let entity = matches!(e.kind(), ElementKind::ErEntity(_));
    // The attributes in order, each with its indent; parts follow their whole.
    fn collect<'m>(
        model: &'m Model,
        owner: &Element,
        indent: f32,
        out: &mut Vec<(&'m Element, f32)>,
    ) {
        for c in owner.children().iter().filter_map(|&c| model.get(c)) {
            if matches!(c.kind(), ElementKind::ErAttribute(_)) {
                out.push((c, indent));
                collect(model, c, indent + ER_PART_INDENT, out);
            }
        }
    }
    let mut attributes = Vec::new();
    collect(model, e, 0.0, &mut attributes);
    let is_key = |a: &Element| matches!(a.kind(), ElementKind::ErAttribute(p) if p.key.is_some());
    let (keys, others): (Vec<_>, Vec<_>) = attributes.iter().copied().partition(|(a, _)| is_key(a));
    let compartments: Vec<(Compartment, Vec<(&Element, f32)>)> = match (entity, listing.display) {
        (_, ErDisplay::Name) => Vec::new(),
        (true, ErDisplay::Keys) => vec![(Compartment::ErKeys, keys)],
        (true, ErDisplay::Attributes) => {
            vec![(Compartment::ErKeys, keys), (Compartment::ErColumns, others)]
        }
        (false, ErDisplay::Keys) => Vec::new(),
        (false, ErDisplay::Attributes) => vec![(Compartment::ErColumns, attributes.clone())],
    };
    let foreign =
        |a: &Element| matches!(a.kind(), ElementKind::ErAttribute(p) if p.foreign_key.is_some());
    // Only IDEF1X shows the types; each is resolved through its domain once.
    let all = compartments.iter().flat_map(|(_, rows)| rows.iter());
    let types: HashMap<Id, String> = if listing.idef1x {
        all.clone()
            .map(|(a, _)| {
                let text = match a.kind() {
                    ElementKind::ErAttribute(p) => er_type(&er_resolved(model, a, p.clone())),
                    _ => String::new(),
                };
                (a.id(), text)
            })
            .collect()
    } else {
        HashMap::new()
    };
    let type_text = |a: &Element| types.get(&a.id()).map_or("", String::as_str);
    let name_w = all
        .clone()
        .map(|(a, indent)| indent + measure.width(er_name(a, listing.physical), size, false))
        .fold(0.0, f32::max);
    let type_w = if listing.idef1x {
        all.clone().map(|(a, _)| measure.width(type_text(a), size, false)).fold(0.0, f32::max)
    } else {
        0.0
    };
    let fk_w = measure.width(ER_FOREIGN_KEY, size, false);
    let any_fk = all.clone().any(|(a, _)| foreign(a));
    let type_x = PAD_X + name_w + ER_COLUMN_GAP;
    let fk_x = if type_w > 0.0 { type_x + type_w + ER_FOREIGN_KEY_GAP } else { type_x };
    let content_w = if any_fk {
        fk_x + fk_w + PAD_X
    } else if type_w > 0.0 {
        type_x + type_w + PAD_X
    } else {
        PAD_X + name_w + PAD_X
    };
    let names = Line::name(er_name(e, listing.physical), size, true, Some(e.id()));
    let block = |n: usize| 2.0 * PAD_Y + n as f32 * h;
    let content_h = if compartments.is_empty() {
        block(names.len())
    } else {
        compartments
            .iter()
            .map(|(c, rows)| block(rows.len() + usize::from(Some(*c) == spare)))
            .sum()
    };
    let width = bounds.width.max(content_w).max(MIN_CLASSIFIER_WIDTH);
    let r = Rect::new(bounds.x, bounds.y, width, content_h);

    let w = widest(&names, measure);
    let more = h * (names.len() - 1) as f32;
    // Showing names only, the name stands in the box, as in Astah; otherwise above it.
    let mut rows = if compartments.is_empty() {
        stacked(names, Rect::new(r.x, r.y + PAD_Y, r.width, h), LabelAlign::Center)
    } else {
        // At the top of the name band, where Astah's node starts; further lines of the name
        // push it up.
        stacked(names, Rect::new(r.x, r.y - er_name_band(size) - more, w, h), LabelAlign::Left)
    };
    let mut separators = Vec::new();
    let mut kinds = Vec::new();
    let mut y = r.y;
    for (compartment, attributes) in &compartments {
        separators.push(y);
        kinds.push(*compartment);
        y += PAD_Y;
        for (a, indent) in attributes {
            let cell = |text: &str, x: f32, role: RowRole| {
                let line = Line::new(text, size, role, Some(a.id()));
                let w = line.width(measure);
                line.place(Rect::new(r.x + x, y, w, h), LabelAlign::Left)
            };
            let name = er_name(a, listing.physical);
            let mut row = cell(name, PAD_X + indent, RowRole::Member);
            row.rect.width = (r.width - 2.0 * PAD_X - indent).max(row.rect.width);
            rows.push(row);
            let datatype = type_text(a);
            if listing.idef1x && !datatype.is_empty() {
                rows.push(cell(datatype, type_x, RowRole::Stereotype));
            }
            if foreign(a) {
                rows.push(cell(ER_FOREIGN_KEY, fk_x, RowRole::Stereotype));
            }
            y += h;
        }
        if Some(*compartment) == spare {
            y += h;
        }
        y += PAD_Y;
    }
    let weak = matches!(e.kind(), ElementKind::ErEntity(p) if p.weak);
    // Dependent: weak, or identified through a foreign key (a subtype, an identifying child).
    let rounded = entity && (weak || attributes.iter().any(|(a, _)| is_key(a) && foreign(a)));
    (r, Figure::ErTable { separators, compartments: kinds, rounded }, rows)
}

/// Width and height of the IE subtype symbol: a half circle on a bar.
const ER_SUBTYPE_IE: Size = Size::new(24.0, 12.0);
/// Width and height of the IDEF1X subtype symbol: a circle over one or two bars.
const ER_SUBTYPE_IDEF1X: Size = Size::new(24.0, 26.0);

/// An IS-A in IE or IDEF1X: the subtype symbol, its size fixed, centered where the IS-A is;
/// the name of the discriminator beside it.
fn layout_er_subtype(
    model: &Model,
    e: &Element,
    style: &Style,
    bounds: Rect,
    listing: ErListing,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let ElementKind::ErIsA(p) = e.kind() else { return (bounds, Figure::Other, Vec::new()) };
    let s = if listing.idef1x { ER_SUBTYPE_IDEF1X } else { ER_SUBTYPE_IE };
    let c = bounds.center();
    let r = Rect::new(c.x - s.width / 2.0, c.y - s.height / 2.0, s.width, s.height);
    let size = style.font_size.unwrap_or(FONT_SIZE);
    let h = line_height(size);
    let rows = p
        .discriminator
        .and_then(|d| model.get(d))
        .map(|d| {
            let line = Line::new(er_name(d, listing.physical), size, RowRole::Stereotype, None);
            let w = line.width(measure);
            line.place(Rect::new(r.right() + 2.0, r.bottom() - h, w, h), LabelAlign::Left)
        })
        .into_iter()
        .collect();
    (r, Figure::ErSubtype { complete: p.total, idef1x: listing.idef1x }, rows)
}

/// What the ends of the line of ER element `element` show in IE or IDEF1X, from `source` to
/// `target` (the elements of its end nodes): a relationship drawn as a line from its
/// participations, a participation of a relationship drawn as a box at its entity.
fn er_ends(
    model: &Model,
    element: &Element,
    source: Option<Id>,
    target: Option<Id>,
    idef1x: bool,
) -> Option<ErEnds> {
    let end = |p: &umlcraft_model::ErParticipationProps| (p.cardinality, p.role.clone());
    match element.kind() {
        ElementKind::ErRelationship(_) => {
            let parts: Vec<&umlcraft_model::ErParticipationProps> = element
                .children()
                .iter()
                .filter_map(|&c| match model.get(c)?.kind() {
                    ElementKind::ErParticipation(p) => Some(p),
                    _ => None,
                })
                .collect();
            let first = parts.iter().position(|p| Some(p.entity) == source)?;
            let second =
                (0..parts.len()).find(|&i| i != first && Some(parts[i].entity) == target)?;
            Some(ErEnds { idef1x, ends: [end(parts[first]), end(parts[second])] })
        }
        ElementKind::ErParticipation(p) => {
            Some(ErEnds { idef1x, ends: [(None, String::new()), end(p)] })
        }
        _ => None,
    }
}

/// Use case ellipse as Astah draws it: the bold name centered, and with extension points a line
/// below it, then "extension points" and the points, left-aligned on the rectangle inscribed in
/// the ellipse. The ellipse is at least as large as Astah makes it for its content.
///
/// Unlike Astah, which only breaks names where they contain line breaks and widens the ellipse
/// instead, the name also breaks at spaces to fit the ellipse's width less Astah's padding; the
/// ellipse widens only for a word that does not fit, and grows in height until the name lies
/// inside it. With `auto_size` (use cases from `.asta` files) it is as Astah draws it: the name
/// breaks only at its line breaks, and the ellipse widens around its center for the longest
/// line plus the padding.
fn layout_use_case(
    model: &Model,
    e: &Element,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    /// Width beyond the name.
    const NAME_PAD: f32 = 62.0;
    const MIN_SIZE: Size = Size { width: 90.0, height: 40.0 };
    /// From the top of the last name row to the line below it.
    const SEPARATOR: f32 = 17.09;
    /// From the line to the baseline of "extension points".
    const FIRST_BASELINE: f32 = 15.0;
    /// From the last baseline to the end of the text block.
    const DESCENT: f32 = 2.09;
    /// Above and below the text block when the ellipse has extension points.
    const MARGIN: f32 = 18.2214;
    /// Space kept between a wrapped name and the ellipse.
    const NAME_GAP: f32 = 4.0;
    let id = e.id();
    let extension_points: Vec<(Id, &str)> = e
        .children()
        .iter()
        .filter_map(|&c| model.get(c))
        .filter(|c| matches!(c.kind(), ElementKind::ExtensionPoint))
        .map(|c| (c.id(), c.name()))
        .collect();
    let width = |line: &Line| line.width(measure).max(line.width_of(&line.text, measure, true));

    let h = line_height(FONT_SIZE);
    let paragraphs = Line::name(e.name(), FONT_SIZE, true, Some(id));
    let points: Vec<Line> = if extension_points.is_empty() {
        Vec::new()
    } else {
        std::iter::once(Line::new("extension points", FONT_SIZE, RowRole::Stereotype, Some(id)))
            .chain(
                extension_points
                    .iter()
                    .map(|&(ep, name)| Line::new(name, FONT_SIZE, RowRole::Member, Some(ep))),
            )
            .collect()
    };
    let auto_size = style.auto_size;
    // As wide as stored, at least as wide as the longest word plus the padding and the points.
    let r_width = paragraphs
        .iter()
        .map(|l| if auto_size { width(l) } else { l.widest_word(measure) } + NAME_PAD)
        .chain(points.iter().map(width))
        .fold(MIN_SIZE.width.max(bounds.width), f32::max);
    let names: Vec<Line> =
        paragraphs.into_iter().flat_map(|l| l.wrapped(r_width - NAME_PAD, measure)).collect();
    // Lines that still do not fit (Astah measures by the larger of two widths) widen it too.
    let r_width = names.iter().map(|l| width(l) + NAME_PAD).fold(r_width, f32::max);
    // The points stand on the rectangle inscribed in the ellipse, 1/√2 of its width: the
    // ellipse is wide enough that each of them fits there with a gap. Astah's own use cases
    // keep its width.
    let sqrt2 = std::f32::consts::SQRT_2;
    let r_width = if auto_size {
        r_width
    } else {
        points.iter().map(|l| sqrt2 * (width(l) + NAME_GAP)).fold(r_width, f32::max)
    };
    let names_h = h * names.len() as f32;
    let block = if points.is_empty() {
        names_h
    } else {
        names_h - h + SEPARATOR + FIRST_BASELINE + h * (points.len() - 1) as f32 + DESCENT
    };
    // Astah keeps the stored height.
    let height = if auto_size {
        MIN_SIZE.height
    } else if points.is_empty() && names.len() > 1 {
        // The name block with a gap around it inside the ellipse: its corners on or within it.
        // A single line keeps Astah's height.
        let widest = names.iter().map(width).fold(0.0, f32::max);
        let across = ((widest + 2.0 * NAME_GAP) / r_width).min(0.99);
        MIN_SIZE.height.max((names_h + 2.0 * NAME_GAP) / (1.0 - across * across).sqrt())
    } else if points.is_empty() {
        MIN_SIZE.height
    } else {
        // And high enough that the rows of the points lie within that rectangle too, which
        // reaches 1/√2 of the half height above and below the center.
        let first = -block / 2.0 + names_h - h + SEPARATOR + FIRST_BASELINE
            - crate::draw::baseline(FONT_SIZE);
        let last = first + h * points.len() as f32;
        let reach = first.abs().max(last.abs()) + NAME_GAP / 2.0;
        (block + 2.0 * MARGIN).max(2.0 * sqrt2 * reach)
    };
    let x = if auto_size { bounds.center().x - r_width / 2.0 } else { bounds.x };
    let r = Rect::new(x, bounds.y, r_width, bounds.height.max(height));

    let top = r.center().y - block / 2.0;
    let mut rows = stacked(names, Rect::new(r.x, top, r.width, h), LabelAlign::Center);
    let separator = (!points.is_empty()).then_some(top + names_h - h + SEPARATOR);
    if let Some(separator) = separator {
        let inner = r.width / std::f32::consts::SQRT_2;
        let left = r.center().x - inner / 2.0;
        let first = separator + FIRST_BASELINE - crate::draw::baseline(FONT_SIZE);
        rows.extend(stacked(points, Rect::new(left, first, inner, h), LabelAlign::Left));
    }
    (r, Figure::UseCase { separator }, rows)
}

/// Nodes drawn completely inside container nodes (system boundaries, packages) among `ids`,
/// recursively, together with `ids` themselves; for states also their substates, which may reach
/// out of them (a vertex belongs to the state its center lies in). Moving a container moves its
/// contents.
pub fn with_contents(model: &Model, scene: &Scene, ids: &[Id]) -> Vec<Id> {
    let nodes = scene.nodes_by_id();
    let mut result: Vec<Id> = ids.to_vec();
    let mut taken: HashSet<Id> = result.iter().copied().collect();
    let mut i = 0;
    while i < result.len() {
        if let Some(container) = nodes.get(&result[i]).copied()
            && matches!(
                container.figure,
                Figure::Boundary
                    | Figure::Package { .. }
                    | Figure::Partition { .. }
                    | Figure::State { .. }
                    | Figure::Cube { .. }
                    | Figure::Component { .. }
                    | Figure::Artifact { .. }
                    | Figure::Structured { .. }
                    | Figure::Part { .. }
            )
        {
            let substate = |n: &NodeShape| {
                matches!(container.figure, Figure::State { .. })
                    && container
                        .element
                        .zip(n.element)
                        .is_some_and(|(s, e)| model.is_ancestor(s, e))
            };
            // Ports sit on the border, half outside.
            let port = |n: &NodeShape| {
                matches!(n.figure, Figure::Port { .. })
                    && container.rect.inflate(PORT_SIZE / 2.0 + 0.5).contains(n.rect.center())
            };
            for n in &scene.nodes {
                if n.id != container.id
                    && (container.rect.contains_rect(&n.rect) || substate(n) || port(n))
                    && taken.insert(n.id)
                {
                    result.push(n.id);
                }
            }
        }
        i += 1;
    }
    result
}

/// The size Astah gives the box of presentation `p` when it sizes it to its content, for
/// classifier boxes that are sized automatically (`Style::auto_size`) and for the height of
/// state invariants. Astah does that when the
/// content changes, not when it draws, so the bounds are only fitted while editing.
pub fn fitted_size(model: &Model, p: &Presentation, measure: &dyn TextMeasure) -> Option<Size> {
    fitted_box(model, p, measure).map(|(size, _)| size)
}

/// The size a node is drawn at, for nodes that grow beyond their stored bounds as they are
/// drawn without being sized automatically: a use case is as wide as its name needs. Arranging
/// lays them out at that size, so that a system boundary is sized around what it shows.
pub fn drawn_size(model: &Model, p: &Presentation, measure: &dyn TextMeasure) -> Option<Size> {
    let bounds = p.bounds()?;
    let element = model.get(p.element?)?;
    match element.kind() {
        ElementKind::UseCase(_) => {
            Some(layout_use_case(model, element, &p.style, bounds, measure).0.size())
        }
        _ => None,
    }
}

/// [`fitted_size`] and the texts of the box, one per line, to tell when its content changed.
pub fn fitted_box(
    model: &Model,
    p: &Presentation,
    measure: &dyn TextMeasure,
) -> Option<(Size, String)> {
    let bounds = p.bounds()?;
    let element = model.get(p.element?)?;
    // A state invariant keeps its width; its height follows the lines its condition takes.
    if matches!(element.kind(), ElementKind::StateInvariant(_)) {
        let height = sequence::invariant_height(element.name(), bounds.width, measure);
        return Some((
            Size::new(bounds.width, height),
            format!("{}\n{}", bounds.width, element.name()),
        ));
    }
    // The size of a box as laid out, and its texts.
    let summary = |(r, _, rows): (Rect, Figure, Vec<Row>)| {
        let texts: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
        (r.size(), texts.join("\n"))
    };
    // A state grows for its name, stereotypes and activities, so that lines and loops leave
    // the state where it is drawn; it never shrinks below the size it was given.
    if let ElementKind::State(props) = element.kind() {
        let layout = layout_state(model, element, props, p.regions(), &p.style, bounds, measure);
        return Some(summary(layout));
    }
    // A property of a block grows for its text, so that its ports stay on its border.
    if matches!(element.kind(), ElementKind::Attribute(_))
        && crate::sysml::is_property(model, element)
    {
        return Some(summary(layout_part(model, element, &p.style, bounds, measure)));
    }
    // The head of a lifeline grows for its name; it never shrinks below the size it was given.
    if matches!(element.kind(), ElementKind::Lifeline(_)) {
        let (width, text) =
            crate::sequence::fitted_head(model, element.id(), &p.style, bounds, measure)?;
        return Some((Size::new(width.max(bounds.width), bounds.height), text));
    }
    // An object grows for its name and slots as it is drawn, so that lines leave it where it
    // is drawn; sized by hand, it never shrinks below the size it was given.
    if let ElementKind::Instance(i) = element.kind()
        && i.instance == InstanceKind::Object
        && !p.style.iconic
    {
        return Some(summary(layout_object(
            model,
            element,
            i.classifier,
            &p.style,
            bounds,
            measure,
        )));
    }
    if p.style.auto_size
        && matches!(element.kind(), ElementKind::Requirement(_) | ElementKind::TestCase(_))
    {
        return Some(summary(layout_requirement(element, &p.style, bounds, true, measure)));
    }
    if !p.style.auto_size || p.style.iconic || !is_boxed_classifier(element.kind()) {
        return None;
    }
    Some(summary(layout_classifier(model, element, &p.style, bounds, true, None, measure)))
}

/// Radius of an interface drawn as a circle.
pub const LOLLIPOP_RADIUS: f32 = 10.0;
/// Width and height of the box of an interface drawn as a circle or socket, as Astah stores it.
pub const LOLLIPOP_BOX: f32 = 2.0 * LOLLIPOP_RADIUS;

/// The robustness icon a class may be drawn as: Astah offers it when the class's first
/// stereotype is «boundary», «control» or «entity».
pub fn robustness_icon(e: &Element) -> Option<HeadIcon> {
    if !matches!(e.kind(), ElementKind::Class(_)) {
        return None;
    }
    match e.data().stereotypes.first()?.to_ascii_lowercase().as_str() {
        "boundary" => Some(HeadIcon::Boundary),
        "control" => Some(HeadIcon::Control),
        "entity" => Some(HeadIcon::Entity),
        _ => None,
    }
}

/// The size of Astah's robustness icons.
pub fn robustness_size(icon: HeadIcon) -> Size {
    match icon {
        HeadIcon::Boundary => Size::new(60.0, 40.0),
        _ => Size::new(40.0, 40.0),
    }
}

/// Astah's stick figure of an actor: from hand to hand and from head to feet. It keeps this
/// size in boxes of any size.
pub const ACTOR_FIGURE: Size = Size { width: 28.0, height: 55.0 };

/// Astah's narrowest classifier box.
const MIN_CLASSIFIER_WIDTH: f32 = 40.0;
/// Astah's lowest classifier box, sized automatically (one with only a name).
const MIN_CLASSIFIER_HEIGHT: f32 = 30.0;
/// Astah makes automatically sized classifier boxes this much higher than their content when
/// they show a compartment below the name; a box with only its name gets nothing extra.
const AUTO_SIZE_EXTRA_HEIGHT: f32 = 3.0;
/// The line spacing older Astah versions fitted boxes with (14.13 at 12 px; `Sample.asta`'s
/// interfaces on the composite structure diagram are 36.27 high for two lines).
const OLDER_LINE_SPACING: f32 = 1.177_734_4;

/// A class on a composite structure diagram: its stereotypes and bold name centered at the top,
/// a line below them, and room for its parts below the line. It keeps its size, growing only
/// for its name.
fn layout_structured(
    model: &Model,
    e: &Element,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let id = e.id();
    let size = style.font_size.unwrap_or(FONT_SIZE);
    let stereotypes =
        if style.hide_stereotypes { Vec::new() } else { e.data().stereotypes.clone() };
    let mut header = stereotype_lines([&stereotypes], size, id, measure);
    let mut name =
        Line::broken(&crate::member::display_name(model, id), size, RowRole::Name, Some(id));
    name.bold = true;
    name.italic = matches!(e.kind(), ElementKind::Class(p) if p.is_abstract);
    header.extend(name.split());
    let header_h = block_height(&header);
    let width = (widest(&header, measure) + 2.0 * BOX_PAD_X).max(MIN_CLASSIFIER_WIDTH);
    let r = at_least(bounds, width, header_h + 20.0);
    let (rows, _) = place_compartments(r, header, Vec::new(), None);
    (r, Figure::Structured { separator: r.y + header_h, tab: None }, rows)
}

/// A part on a composite structure diagram: a box with `name : Type [multiplicity]` centered
/// at its top. The text edits the attribute as a member does.
fn layout_part(
    model: &Model,
    e: &Element,
    style: &Style,
    bounds: Rect,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let size = style.font_size.unwrap_or(FONT_SIZE);
    // As Astah writes a part: `- rear : Wheel[2]`.
    let sysml = crate::sysml::is_property(model, e);
    let mut text = match sysml {
        true => e.name().to_owned(),
        false => format!("{} {}", e.data().visibility.symbol(), e.name()),
    };
    if let ElementKind::Attribute(p) = e.kind() {
        text.push_str(&typed_suffix(model, &p.type_ref, p.multiplicity));
    }
    let mut lines = Line::broken(&text, size, RowRole::Member, Some(e.id())).split();
    // A constraint property shows the equations of its constraint block.
    let constraint = crate::sysml::constraint_of(model, e.id()).filter(|_| sysml);
    if let Some(constraint) = constraint {
        lines.extend(equations(constraint, size, e.id()));
    }
    let h = line_height(size);
    let block = h * lines.len() as f32;
    // Astah's parts grow only when the text needs more than 10 beside it and 9 above and below.
    let r = at_least(bounds, widest(&lines, measure) + 20.0, block + 18.0);
    // Astah centers the text in the box both ways.
    let first = Rect::new(r.x, r.center().y - block / 2.0, r.width, h);
    let figure = Figure::Part { rounded: constraint.is_some() };
    (r, figure, stacked(lines, first, LabelAlign::Center))
}

/// The constraints of `e` in braces, one per line, as rows of `row`.
fn equations(e: &Element, size: f32, row: Id) -> impl Iterator<Item = Line> {
    e.data()
        .constraints
        .iter()
        .map(move |c| Line::new(format!("{{{c}}}"), size, RowRole::Stereotype, Some(row)))
}

/// What follows the name of a part or port: ` : Type` and `[multiplicity]`, where given.
fn typed_suffix(
    model: &Model,
    type_ref: &Option<TypeRef>,
    multiplicity: Option<Multiplicity>,
) -> String {
    let mut text = String::new();
    if let Some(t) = type_ref {
        text.push_str(&format!(" : {}", crate::member::type_text(model, t)));
    }
    if let Some(m) = multiplicity {
        text.push_str(&format!("[{m}]"));
    }
    text
}

/// Turns each socket away from the first line that ends at it, toward the side the line does
/// not come from.
fn aim_sockets(view: &umlcraft_model::View, nodes: &mut [NodeShape]) {
    let centers: HashMap<Id, Point> = nodes.iter().map(|n| (n.id, n.rect.center())).collect();
    for node in nodes.iter_mut() {
        let Figure::Socket { open } = &mut node.figure else { continue };
        let other = view.presentations().iter().find_map(|p| match p.shape {
            Shape::Edge { source, target, .. } if target == node.id => Some(source),
            Shape::Edge { source, target, .. } if source == node.id => Some(target),
            _ => None,
        });
        let Some(from) = other.and_then(|o| centers.get(&o)) else { continue };
        let c = node.rect.center();
        let (dx, dy) = (c.x - from.x, c.y - from.y);
        let length = dx.hypot(dy);
        if length > 0.01 {
            *open = Point::new(dx / length, dy / length);
        }
    }
}

/// Width and height of a port's square.
pub const PORT_SIZE: f32 = crate::composite::PORT_SIZE;

/// Puts each port's name outside the border of the class or part it sits on: beside the port
/// on the left and right, above or below it at the top and bottom.
fn place_port_names(nodes: &mut [NodeShape]) {
    let hosts: Vec<Rect> = nodes
        .iter()
        .filter(|n| {
            matches!(
                n.figure,
                Figure::Structured { .. } | Figure::Part { .. } | Figure::Component { .. }
            )
        })
        .map(|n| n.rect)
        .collect();
    let beside = |n: &NodeShape| matches!(n.figure, Figure::Port { name_placed: false });
    for port in nodes.iter_mut().filter(|n| beside(n)) {
        let c = port.rect.center();
        let Some(side) = crate::composite::side_on(&hosts, c) else { continue };
        let p = port.rect;
        // The lines of the name one below the other, ending above the port or starting below
        // it.
        let block: f32 = port.rows.iter().map(|r| r.rect.height).sum();
        let mut above = 0.0;
        for row in &mut port.rows {
            let (w, h) = (row.rect.width, row.rect.height);
            let (x, y) = match side {
                0 => (p.x + p.width + 2.0, p.y - block + above),
                1 => (p.right() + 2.0, p.y - block + above),
                2 => (p.x + p.width + 2.0, p.bottom() + above),
                _ => (p.x - 2.0 - w, p.y - block + above),
            };
            row.rect = Rect::new(x, y, w, h);
            above += h;
        }
    }
}

/// Classes, interfaces, enumerations and data types, drawn as boxes with compartments.
pub fn is_boxed_classifier(kind: &ElementKind) -> bool {
    matches!(
        kind,
        ElementKind::Class(_)
            | ElementKind::Interface(_)
            | ElementKind::Enumeration(_)
            | ElementKind::DataType(_)
    )
}

/// Lays out a classifier box in `bounds`, or with `fit` at the size Astah gives it when it
/// sizes the box automatically.
fn layout_classifier(
    model: &Model,
    e: &Element,
    style: &Style,
    bounds: Rect,
    fit: bool,
    spare: Option<Compartment>,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    // An empty compartment is 2 × `BOX_PAD_Y` high.
    const PAD_X: f32 = BOX_PAD_X;
    let id = e.id();
    let kind = e.kind();
    let size = style.font_size.unwrap_or(FONT_SIZE);

    // Italics alone are easy to miss, so abstract classes say it in words as well: UML's
    // `{abstract}` below the name or, as a setting, «abstract» above it. A class with a
    // stereotype «abstract» of its own, or whose name says it (`Person {abstract}`,
    // `Person <<abstract>>`, as Astah users write it), says it once.
    let is_abstract = matches!(kind, ElementKind::Class(p) if p.is_abstract);
    let named_so = {
        let name = e.name().to_lowercase();
        ["{abstract}", "<<abstract>>", "«abstract»"].iter().any(|s| name.contains(s))
    };
    let says_so =
        named_so || !style.hide_stereotypes && e.data().stereotypes.iter().any(|s| s == "abstract");
    let keyword = is_abstract && !measure.display().abstract_stereotype && !says_so;
    let mut stereotypes: Vec<String> = match kind {
        ElementKind::Interface(_) => vec!["interface".into()],
        ElementKind::Enumeration(_) => vec!["enumeration".into()],
        // «valueType» stands for it.
        ElementKind::DataType(_)
            if !style.hide_stereotypes
                && e.data().stereotypes.iter().any(|s| s == crate::sysml::VALUE_TYPE) =>
        {
            Vec::new()
        }
        ElementKind::DataType(_) => vec!["dataType".into()],
        _ if is_abstract && !keyword && !says_so => vec!["abstract".into()],
        _ => Vec::new(),
    };
    if !style.hide_stereotypes {
        stereotypes.extend(e.data().stereotypes.iter().cloned());
    }
    // Astah gives the keyword and each stereotype a row of its own, in their order.
    let rows: Vec<Vec<String>> = stereotypes.into_iter().map(|s| vec![s]).collect();
    let mut header = stereotype_lines(&rows, size, id, measure);
    // The name on the lines it is written on.
    let mut name =
        Line::broken(&crate::member::display_name(model, id), size, RowRole::Name, Some(id));
    name.bold = true;
    name.italic = is_abstract;
    header.extend(name.split());
    if keyword {
        header.push(Line::new("{abstract}", size, RowRole::Stereotype, Some(id)));
    }

    let members = |pick: fn(&ElementKind) -> bool| -> Vec<Line> {
        e.children()
            .iter()
            .filter_map(|&c| model.get(c))
            .filter(|c| pick(c.kind()) && member_shown(model, c.id(), style))
            .map(|c| {
                let mut text = member_label(model, c.id(), style, measure.display().guillemets);
                if matches!(c.kind(), ElementKind::Attribute(p) if p.is_read_only)
                    && measure.display().read_only_constraint
                {
                    text.push_str(" {readOnly}");
                }
                // Astah appends the constraints after a space, one brace pair each:
                // `- x : int {x > 0}{x < 9}`.
                let constraints = &c.data().constraints;
                let hidden = match c.kind() {
                    ElementKind::Attribute(_) => style.hide_attribute_constraints,
                    ElementKind::Operation(_) => style.hide_operation_constraints,
                    _ => true,
                };
                if !hidden && !constraints.is_empty() {
                    text.push(' ');
                    constraints.iter().for_each(|k| text.push_str(&format!("{{{k}}}")));
                }
                let mut line = Line::new(text, size, RowRole::Member, Some(c.id()));
                match c.kind() {
                    ElementKind::Attribute(p) => line.underline = p.is_static,
                    ElementKind::Operation(p) => {
                        line.underline = p.is_static;
                        line.italic = p.is_abstract;
                    }
                    _ => {}
                }
                line
            })
            .collect()
    };
    let attributes = members(|k| matches!(k, ElementKind::Attribute(_)));
    let operations = members(|k| matches!(k, ElementKind::Operation(_)));
    let mut compartments: Vec<Vec<Line>> = Vec::new();
    let mut kinds = Vec::new();
    // SysML: a constraint block lists its equations and parameters, and attributes and
    // operations only if it has any; a block also lists its ports.
    let constraint = crate::sysml::is_constraint_block(e);
    let titled = |title: &str, lines: Vec<Line>| -> Vec<Line> {
        let mut heading = Line::new(title, size, RowRole::Stereotype, Some(id));
        heading.italic = true;
        std::iter::once(heading).chain(lines).collect()
    };
    let ports = || -> Vec<Line> {
        let port = |c: &Element| match c.kind() {
            ElementKind::Port(p) => {
                let typed = typed_suffix(model, &p.type_ref, p.multiplicity);
                let text = format!("{}{typed}", c.name());
                Some(Line::new(text, size, RowRole::Stereotype, Some(c.id())))
            }
            _ => None,
        };
        e.children().iter().filter_map(|&c| model.get(c)).filter_map(port).collect()
    };
    if constraint {
        compartments.push(titled("constraints", equations(e, size, id).collect()));
        kinds.push(Compartment::Equations);
        compartments.push(titled("parameters", ports()));
        kinds.push(Compartment::Ports);
    }
    let wanted = |lines: &[Line], c| !constraint || !lines.is_empty() || spare == Some(c);
    if !style.hide_attributes && wanted(&attributes, Compartment::Attributes) {
        compartments.push(attributes);
        kinds.push(Compartment::Attributes);
    }
    if !style.hide_operations && wanted(&operations, Compartment::Operations) {
        compartments.push(operations);
        kinds.push(Compartment::Operations);
    }
    if crate::sysml::is_block(e) {
        let ports = ports();
        if !ports.is_empty() {
            compartments.push(titled("ports", ports));
            kinds.push(Compartment::Ports);
        }
    }
    // Astah lists an enumeration's literals in a compartment of their own at the bottom.
    if let ElementKind::Enumeration(_) = kind {
        compartments.push(members(|k| matches!(k, ElementKind::EnumerationLiteral)));
        kinds.push(Compartment::Literals);
    }

    let spare_idx = spare.and_then(|s| kinds.iter().position(|&k| k == s));

    // A line needs its width as Astah measures it (Java's whole-pixel width or the exact one,
    // whichever is larger), or more where UmlCraft's visibility column takes more room.
    let needs = |l: &Line| l.astah_width_of(&l.text, measure).max(l.width(measure));
    // Fitted, the box is as wide as its widest line and 3 higher than its content. Sized
    // automatically, Astah keeps the stored size but widens the box around its center when a
    // line does not fit. Otherwise it keeps its width and only grows for the header and for
    // words that cannot break; longer members continue on further lines where Astah breaks
    // them, and the box grows where only UmlCraft's visibility column does not fit.
    let refit = fit || style.auto_size;
    let width = if refit {
        let widest =
            header.iter().chain(compartments.iter().flatten()).map(needs).fold(0.0, f32::max);
        widest + 2.0 * PAD_X
    } else {
        let header_w = widest(&header, measure);
        let word_w =
            compartments.iter().flatten().map(|l| l.widest_word(measure)).fold(0.0, f32::max);
        bounds.width.max(header_w.max(word_w) + 2.0 * PAD_X)
    }
    .max(MIN_CLASSIFIER_WIDTH);
    let compartments: Vec<Vec<Line>> = if refit {
        compartments
    } else {
        compartments
            .into_iter()
            .map(|c| c.into_iter().flat_map(|l| l.wrapped(width - 2.0 * PAD_X, measure)).collect())
            .collect()
    };
    let width =
        compartments.iter().flatten().map(|l| l.width(measure) + 2.0 * PAD_X).fold(width, f32::max);
    let header_h = block_height(&header);
    let content_h = header_h + compartments.iter().map(|c| block_height(c)).sum::<f32>();
    let extra = if compartments.is_empty() { 0.0 } else { AUTO_SIZE_EXTRA_HEIGHT };
    let fitted_h = (content_h + extra).max(MIN_CLASSIFIER_HEIGHT);
    // A box sized automatically whose stored height is that of its content keeps its stored
    // width and only widens around its center. One whose content changed since (other
    // members, another font size) Astah fits anew, also narrower, around its stored center.
    // One fitted by an older Astah, with its smaller line spacing, Astah draws as stored.
    let shorter: f32 = header
        .iter()
        .chain(compartments.iter().flatten())
        .map(|l| l.size * (LINE_SPACING - OLDER_LINE_SPACING))
        .sum();
    let older = style.auto_size
        && !fit
        && (fitted_h - bounds.height).abs() > 0.5
        && (fitted_h - shorter - bounds.height).abs() <= 0.5;
    let stale = style.auto_size && !fit && !older && (fitted_h - bounds.height).abs() > 0.5;
    let width = if refit && !fit && !stale { bounds.width.max(width) } else { width };
    // A box whose content no longer fits its stored height grows as if fitted: 3 below the
    // content (`CD_Dokus.asta`, `Serial_kurz` at 14 px).
    let height = if older {
        bounds.height
    } else if fit || stale || content_h > bounds.height + 0.5 {
        fitted_h
    } else {
        bounds.height
    };
    let c = bounds.center();
    let mut r = if stale {
        Rect::new(c.x - width / 2.0, c.y - height / 2.0, width, height)
    } else if refit && !fit && width > bounds.width {
        Rect::new(c.x - width / 2.0, bounds.y, width, height)
    } else {
        Rect::new(bounds.x, bounds.y, width, height)
    };
    // The row of a member being typed grows the box downward from its drawn top (matching
    // `edit::apply` on commit), without triggering `stale` re-centering or inserting a fake row.
    let spare_room = spare_idx.map(|i| {
        let spare_h = line_height(size);
        let spare_content_h = content_h + spare_h;
        let spare_fitted_h = (spare_content_h + extra).max(MIN_CLASSIFIER_HEIGHT);
        if style.auto_size || spare_content_h > r.height + 0.5 {
            r.height = r.height.max(spare_fitted_h);
        }
        (i, spare_h)
    });

    let (mut rows, separators) = place_compartments(r, header, compartments, spare_room);
    let template = template_box(model, id, r, measure, &mut rows);
    (r, Figure::Classifier { separators, compartments: kinds, template }, rows)
}

/// Astah's narrowest requirement box.
const REQUIREMENT_MIN_WIDTH: f32 = 115.0;
/// Astah's narrowest test case box.
const TEST_CASE_MIN_WIDTH: f32 = 98.0;
/// The least height of the compartment below a requirement's or test case's name.
const REQUIREMENT_MIN_COMPARTMENT: f32 = 30.0;

/// A requirement or test case as Astah draws it: «requirement» or «testCase» and the bold
/// name centered at the top, then a compartment with a requirement's `Id = …` and `text = …`,
/// broken at the box's width (a test case's stays empty). The box is at least 115 wide (98 for
/// a test case) and grows only for its name; with `fit`, at the size Astah gives it when it
/// sizes the box automatically, else never below the stored size.
fn layout_requirement(
    e: &Element,
    style: &Style,
    bounds: Rect,
    fit: bool,
    measure: &dyn TextMeasure,
) -> (Rect, Figure, Vec<Row>) {
    let id = e.id();
    let size = style.font_size.unwrap_or(FONT_SIZE);
    let (keyword, min_width) = match e.kind() {
        ElementKind::TestCase(_) => ("testCase", TEST_CASE_MIN_WIDTH),
        _ => ("requirement", REQUIREMENT_MIN_WIDTH),
    };
    let mut stereotypes = vec![keyword.to_owned()];
    if !style.hide_stereotypes {
        stereotypes.extend(e.data().stereotypes.iter().filter(|s| *s != keyword).cloned());
    }
    let mut header = stereotype_lines([&stereotypes], size, id, measure);
    header.extend(Line::name(e.name(), size, true, Some(id)));
    let needs =
        header.iter().map(|l| l.astah_width_of(&l.text, measure)).fold(0.0, f32::max) + 20.0;
    // Astah gives a test case whole pixels, a requirement the exact width.
    let needs = if keyword == "testCase" { needs.ceil() } else { needs };
    let width = if fit { needs.max(min_width) } else { needs.max(min_width).max(bounds.width) };
    let mut details = Vec::new();
    if let ElementKind::Requirement(p) = e.kind() {
        let max = width - 2.0 * BOX_PAD_X;
        for (role, text) in [
            (RowRole::RequirementId, format!("Id = {}", p.identifier)),
            (RowRole::RequirementText, format!("text = {}", p.text)),
        ] {
            details.extend(
                break_lines(&text, max, size, measure)
                    .into_iter()
                    .map(|line| Line::new(line, size, role, Some(id))),
            );
        }
    }
    let header_h = block_height(&header);
    let details_h = block_height(&details).max(REQUIREMENT_MIN_COMPARTMENT);
    let content_h = header_h + details_h;
    let height = if fit { content_h } else { content_h.max(bounds.height) };
    let r = Rect::new(bounds.x, bounds.y, width, height);
    let (rows, separators) = place_compartments(r, header, vec![details], None);
    let separator = separators.first().copied().unwrap_or(r.y + header_h);
    (r, Figure::Requirement { separator }, rows)
}

/// Breaks `text` into lines no wider than `max` as Java's line breaker does for Astah's
/// requirements: at its line breaks, after spaces and hyphens, and inside a word that does not
/// fit on a line of its own.
fn break_lines(text: &str, max: f32, size: f32, measure: &dyn TextMeasure) -> Vec<String> {
    let width = |s: &str| measure.width(s.trim_end(), size, false);
    let mut lines = Vec::new();
    for paragraph in text_lines(text) {
        // Pieces ending after a space or a hyphen.
        let mut pieces: Vec<String> = Vec::new();
        let mut piece = String::new();
        for c in paragraph.chars() {
            piece.push(c);
            if c == ' ' || c == '-' {
                pieces.push(std::mem::take(&mut piece));
            }
        }
        if !piece.is_empty() {
            pieces.push(piece);
        }
        let mut current = String::new();
        for piece in pieces {
            let joined = format!("{current}{piece}");
            if width(&joined) <= max || joined.trim().is_empty() {
                current = joined;
                continue;
            }
            if !current.trim().is_empty() {
                lines.push(current.trim_end().to_owned());
            }
            current = String::new();
            // A piece wider than a line goes on character by character.
            for c in piece.chars() {
                let joined = format!("{current}{c}");
                if !current.is_empty() && width(&joined) > max && c != ' ' {
                    lines.push(std::mem::take(&mut current).trim_end().to_owned());
                    current.push(c);
                } else {
                    current = joined;
                }
            }
        }
        lines.push(current.trim_end().to_owned());
    }
    lines
}

/// Places a box's `header` and `compartments` in `r`: the header's lines centered one below the
/// other from `BOX_PAD_Y` below the top, then per compartment a separator and its lines
/// left-aligned `BOX_PAD_X` inside, `BOX_PAD_Y` above and below them. Returns the rows and the
/// separators.
fn place_compartments(
    r: Rect,
    header: Vec<Line>,
    compartments: Vec<Vec<Line>>,
    spare: Option<(usize, f32)>,
) -> (Vec<Row>, Vec<f32>) {
    let mut rows = Vec::new();
    let mut y = r.y + BOX_PAD_Y;
    for line in header {
        let h = line_height(line.size);
        rows.push(line.place(Rect::new(r.x, y, r.width, h), LabelAlign::Center));
        y += h;
    }
    y += BOX_PAD_Y;
    let mut separators = Vec::new();
    for (i, compartment) in compartments.into_iter().enumerate() {
        separators.push(y);
        y += BOX_PAD_Y;
        for line in compartment {
            let h = line_height(line.size);
            let rect = Rect::new(r.x + BOX_PAD_X, y, r.width - 2.0 * BOX_PAD_X, h);
            rows.push(line.place(rect, LabelAlign::Left));
            y += h;
        }
        if let Some((idx, spare_h)) = spare
            && i == idx
        {
            y += spare_h;
        }
        y += BOX_PAD_Y;
    }
    (rows, separators)
}

/// The dashed box with a template's parameters (`T>Number, N:int=10`), as Astah draws it: 4 px
/// around the text, which runs in one line with exact advances, its bottom 5 below the
/// classifier's top and a fifth of it sticking out on the right. Each parameter is a row of its
/// own, so it can be edited.
fn template_box(
    model: &Model,
    id: Id,
    r: Rect,
    measure: &dyn TextMeasure,
    rows: &mut Vec<Row>,
) -> Option<Rect> {
    const PAD: f32 = 4.0;
    const BELOW_TOP: f32 = 5.0;
    const BASELINE_BELOW_TOP: f32 = 15.0;
    let parameters = crate::member::template_parameters(model, id);
    if parameters.is_empty() {
        return None;
    }
    let count = parameters.len();
    let texts: Vec<(Id, String)> = parameters
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let text = crate::member::template_parameter_text(model, p);
            (p, if i + 1 < count { format!("{text}, ") } else { text })
        })
        .collect();
    let all: String = texts.iter().map(|(_, t)| t.as_str()).collect();
    let width = measure.width(&all, FONT_SIZE, false) + 2.0 * PAD;
    let height = line_height(FONT_SIZE) + PAD;
    let rect = Rect::new(r.right() - 0.8 * width, r.y + BELOW_TOP - height, width, height);
    let top = rect.y + BASELINE_BELOW_TOP - crate::draw::baseline(FONT_SIZE);
    let mut x = rect.x + PAD;
    for (parameter, text) in texts {
        let w = measure.width(&text, FONT_SIZE, false);
        let line = Line::new(text, FONT_SIZE, RowRole::Member, Some(parameter));
        rows.push(line.place(Rect::new(x, top, w, line_height(FONT_SIZE)), LabelAlign::Left));
        x += w;
    }
    Some(rect)
}

/// The text row under `p` on the topmost node there, e.g. for inline editing.
pub fn row_at(scene: &Scene, p: Point) -> Option<(&NodeShape, &Row)> {
    scene.nodes.iter().rev().find_map(|n| {
        let row = n.rows.iter().find(|r| r.role != RowRole::Stereotype && r.rect.contains(p))?;
        Some((n, row))
    })
}

/// What a line shows, gathered from its presentation and element ([`Lines::edge`]).
struct LineParts<'a> {
    id: Id,
    kind: Option<&'a ElementKind>,
    /// An association's qualifiers per end, as text.
    qualifiers: [Vec<String>; 2],
    /// Each end's rectangle the anchors are relative to, the one the line is clipped at, and
    /// its outline.
    ends: [(Rect, Rect, Outline); 2],
    anchors: [Option<Point>; 2],
    shape: LineShape,
    waypoints: &'a [Point],
    /// The name label, whether the element has a name, and a «bind» above the line.
    name: Option<String>,
    has_name: bool,
    bind_keyword: Option<String>,
    /// A requirement relation's stereotypes, which stand above the middle like «bind».
    relation_keyword: Option<String>,
    /// Constraints shown below the name, without braces.
    constraints: Vec<String>,
    to_lollipop: bool,
    placed: &'a EdgeLabels,
    style: &'a Style,
    /// ER diagrams in IE and IDEF1X: what the ends show.
    er: Option<ErEnds>,
    /// ER diagrams in Chen: the cardinality a participation shows at its entity, as written.
    cardinality: Option<String>,
}

fn edge_for(line: LineParts<'_>, measure: &dyn TextMeasure) -> EdgeShape {
    let LineParts {
        id,
        kind,
        qualifiers,
        ends: [(source_anchors, source, source_outline), (target_anchors, target, target_outline)],
        anchors,
        shape,
        waypoints,
        name: name_label,
        has_name,
        bind_keyword,
        relation_keyword,
        constraints,
        to_lollipop,
        placed,
        style,
        er,
        cardinality,
    } = line;
    let er = er.as_ref();
    // The line runs from the source anchor through the waypoints to the target anchor; it is
    // drawn from where it leaves the source to where it enters the target. Right-angled lines
    // keep their first and last segment straight as the ends move.
    let (from, to) =
        (anchor_point(source_anchors, anchors[0]), anchor_point(target_anchors, anchors[1]));
    let fitted;
    let waypoints = if shape.is_right_angle() {
        fitted = route::fit_corners(source, from, waypoints, target, to);
        &fitted[..]
    } else {
        waypoints
    };
    // Waypoints inside an end node are hidden: the line starts where it last leaves the source
    // and ends where it first enters the target.
    let skip = waypoints.iter().take_while(|&&p| source_outline.contains(source, p)).count();
    let keep = skip
        + waypoints[skip..].iter().take_while(|&&p| !target_outline.contains(target, p)).count();
    let start = if skip > 0 { waypoints[skip - 1] } else { from };
    let end = waypoints.get(keep).copied().unwrap_or(to);
    let waypoints = &waypoints[skip..keep];
    let mut points = Vec::with_capacity(waypoints.len() + 2);
    let first_toward = waypoints.first().copied().unwrap_or(end);
    let last_from = waypoints.last().copied().unwrap_or(start);
    // An end on the box of a rhombus, an ellipse or a triangle but outside the figure goes on
    // to the figure's outline instead of stopping short of it.
    let (start, end) = (
        source_outline.reach_in(source, first_toward, start),
        target_outline.reach_in(target, last_from, end),
    );
    points.push(source_outline.border_point(source, start, first_toward));
    points.extend_from_slice(waypoints);
    points.push(target_outline.border_point(target, end, last_from));

    let mut edge = EdgeShape {
        shape,
        anchors,
        stroke: style.stroke,
        ..EdgeShape::new(id, points, [source, target])
    };
    let node_tips = edge.node_tips;
    // Role, multiplicity and whether the role is underlined (static), per end.
    let mut ends: [(Option<String>, Option<String>, bool); 2] = Default::default();
    let mut label = name_label;
    let mut second_line: Option<String> = None;
    // «include», «extend» and «bind» stand above the middle of the line, apart from any name.
    // Astah centers «bind» and a requirement relation's stereotype right above the middle
    // however the line runs.
    let centered = bind_keyword.is_some() || relation_keyword.is_some();
    let mut keyword = bind_keyword.or(relation_keyword);
    let end_marker = |end: &AssociationEnd| match (end.aggregation, end.navigability) {
        (Aggregation::None, Navigability::Navigable) => EndMarker::OpenArrow,
        (Aggregation::None, Navigability::NonNavigable) => EndMarker::Cross,
        (Aggregation::None, Navigability::Unspecified) => EndMarker::None,
        // A diamond keeps the navigability behind it.
        (a, Navigability::Navigable) => {
            EndMarker::DiamondArrow { filled: a == Aggregation::Composite }
        }
        (a, Navigability::NonNavigable) => {
            EndMarker::DiamondCross { filled: a == Aggregation::Composite }
        }
        (Aggregation::Shared, Navigability::Unspecified) => EndMarker::HollowDiamond,
        (Aggregation::Composite, Navigability::Unspecified) => EndMarker::FilledDiamond,
    };
    match kind {
        Some(ElementKind::Association(p)) => {
            let [a, b] = &p.ends;
            edge.association = true;
            edge.source_marker = end_marker(a);
            edge.target_marker = end_marker(b);
            // Role names show their visibility, as Astah does: "- customer". Constraints follow
            // in the same label: "- customer {ordered}".
            let texts = |end: &AssociationEnd| {
                // A minus as wide as the plus, as in compartments (`visibility_column`).
                let role = (!end.role.is_empty()).then(|| {
                    let text = format!("{} {}", end.visibility.symbol(), end.role);
                    match visibility_column(&text).filter(|_| measure.display().visibility_column) {
                        Some((symbol, rest)) => format!("{symbol}{rest}"),
                        None => text,
                    }
                });
                let constraints = end.constraints.iter().map(|c| format!("{{{c}}}"));
                let role = role.into_iter().chain(constraints).collect::<Vec<_>>().join(" ");
                let multiplicity = end.multiplicity.map(|m| m.to_string());
                ((!role.is_empty()).then_some(role), multiplicity, end.is_static)
            };
            ends = [texts(a), texts(b)];
            // Qualifiers sit in a box against the end's node; the line then ends at the box.
            for (i, texts) in qualifiers.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                let n = edge.points.len();
                let (tip, next) = if i == 0 { (0, 1) } else { (n - 1, n - 2) };
                let rect = edge.ends[i];
                let (b, rows) = qualifier_box(rect, edge.points[tip], texts, measure);
                edge.points[tip] = border_point_from(b, edge.points[tip], edge.points[next]);
                edge.qualifiers.push((b, rows));
            }
        }
        // A link looks like an association between objects, with plain role names.
        Some(ElementKind::Link(p)) => {
            let marker = |end: &LinkEnd| {
                end_marker(&AssociationEnd {
                    navigability: end.navigability,
                    aggregation: end.aggregation,
                    ..AssociationEnd::new(end.instance)
                })
            };
            let [a, b] = &p.ends;
            edge.source_marker = marker(a);
            edge.target_marker = marker(b);
            let role = |end: &LinkEnd| (!end.role.is_empty()).then(|| end.role.clone());
            ends = [(role(a), None, false), (role(b), None, false)];
        }
        Some(ElementKind::Generalization(_)) => edge.target_marker = EndMarker::HollowTriangle,
        // Realizing an interface drawn as a circle is a plain line ("lollipop").
        Some(ElementKind::Realization(_) | ElementKind::Dependency(_)) if to_lollipop => {}
        Some(ElementKind::Realization(_)) => {
            edge.line = LineStyle::ShortDashed;
            edge.target_marker = EndMarker::HollowTriangle;
        }
        Some(ElementKind::Dependency(_)) => {
            edge.line = LineStyle::ShortDashed;
            edge.target_marker = EndMarker::OpenArrow;
        }
        Some(ElementKind::Include(_)) => {
            edge.line = LineStyle::ShortDashed;
            edge.target_marker = EndMarker::OpenArrow;
            keyword = Some(keyword_text("include", measure.display().guillemets));
        }
        Some(ElementKind::Extend(_)) => {
            // Astah shows an extend's condition in its properties only, not at the line.
            edge.line = LineStyle::ShortDashed;
            edge.target_marker = EndMarker::OpenArrow;
            keyword = Some(keyword_text("extend", measure.display().guillemets));
        }
        Some(ElementKind::Message(p)) => match p.sort {
            MessageSort::Asynchronous => edge.target_marker = EndMarker::OpenArrow,
            MessageSort::Reply => {
                edge.line = LineStyle::Dashed;
                edge.target_marker = EndMarker::OpenArrow;
            }
            _ => edge.target_marker = EndMarker::FilledArrow,
        },
        Some(ElementKind::ActivityEdge(p)) => {
            edge.target_marker = EndMarker::OpenArrow;
            let text = p.label();
            if !text.is_empty() {
                label = join_label(label, text);
            }
        }
        // The name is the data that flows.
        Some(ElementKind::DataFlow(p)) => {
            edge.target_marker = EndMarker::OpenArrow;
            if p.both_ways {
                edge.source_marker = EndMarker::OpenArrow;
            }
        }
        Some(ElementKind::Transition(p)) => {
            edge.target_marker = EndMarker::OpenArrow;
            // Astah puts the guard (and what follows) on a line below the trigger.
            let trigger = p.trigger.trim();
            let text = if trigger.is_empty() || p.guard.trim().is_empty() {
                p.label()
            } else {
                let rest = TransitionProps { trigger: String::new(), ..p.clone() }.label();
                second_line = Some(rest);
                trigger.to_owned()
            };
            if !text.is_empty() {
                label = join_label(label, text);
            }
        }
        // A connector is a plain line, with the multiplicity of each end.
        Some(ElementKind::Connector(p)) => {
            let multiplicity = |i: usize| p.ends[i].multiplicity.map(|m| m.to_string());
            ends = [(None, multiplicity(0), false), (None, multiplicity(1), false)];
        }
        // A containment line runs from the owner to the nested element the edge stands for.
        Some(k)
            if k.is_classifier()
                || matches!(k, ElementKind::Requirement(_) | ElementKind::TestCase(_)) =>
        {
            edge.source_marker = EndMarker::Containment;
            label = None;
        }
        // ER diagrams: plain lines. A participation has its cardinality and role at the
        // entity, like an association's multiplicity at its end; an attribute's line shows
        // the attribute, whose name is in the ellipse.
        // In IE and IDEF1X the ends show the cardinalities as markers (a relationship between
        // two entities is one line), the roles as verb phrases.
        Some(ElementKind::ErRelationship(_) | ElementKind::ErParticipation(_)) if er.is_some() => {
            let er = er.expect("checked");
            edge.association = true;
            let [(a, a_role), (b, b_role)] = &er.ends;
            let (source_marker, source_text) = er_end(er.idef1x, *a, *b, true);
            let (target_marker, target_text) = er_end(er.idef1x, *b, *a, false);
            edge.source_marker = source_marker;
            edge.target_marker = target_marker;
            let role = |r: &String| (!r.is_empty()).then(|| r.clone());
            ends = [(role(a_role), source_text, false), (role(b_role), target_text, false)];
            label = None;
            // As Astah draws it: a relationship whose child may have no parent is dashed.
            let optional_parent = |c: &Option<Cardinality>| {
                c.is_some_and(|c| {
                    matches!(c.min, CardinalityMin::Count(0) | CardinalityMin::Any)
                        && c.max == CardinalityMax::Count(1)
                })
            };
            let identifying = matches!(kind, Some(ElementKind::ErRelationship(p)) if p.identifying);
            if !identifying && (optional_parent(a) || optional_parent(b)) {
                edge.line = LineStyle::Dashed;
            }
        }
        Some(ElementKind::ErParticipation(p)) => {
            edge.association = true;
            edge.double = p.total;
            let role = (!p.role.is_empty()).then(|| p.role.clone());
            ends = [(None, None, false), (role, cardinality, false)];
        }
        Some(ElementKind::ErSubtyping(_)) => {}
        Some(ElementKind::ErAttribute(_)) => label = None,
        // A constraint between associations: `{xor}` beside a dashed line.
        Some(ElementKind::Constraint(_)) => {
            edge.line = LineStyle::ShortDashed;
            label = label.map(|text| format!("{{{text}}}"));
        }
        _ => edge.line = LineStyle::ShortDashed,
    }

    let pts = &edge.points;
    let n = pts.len();
    let at = |text: String, base: Point, offset: Point| {
        EdgeLabel::new(text, base.offset(offset.x, offset.y), LabelAlign::Left)
    };
    let (a, b) = route::middle_segment(pts, shape.is_curve());
    let center = middle(a, b);
    let association = matches!(kind, Some(ElementKind::Association(_)));
    // The name on the lines it is written on: the first where Astah puts a name, the others
    // below it, left-aligned with it, as Astah puts a transition's guard below its trigger.
    let mut lines: Vec<String> = label.as_deref().map(text_lines).unwrap_or_default();
    lines.extend(second_line.as_deref().map(text_lines).unwrap_or_default());
    let mut lines = lines.into_iter();
    let name = label.and(lines.next()).map(|text| match placed.name {
        Some(offset) => at(text, center, offset),
        None => association_name(text, center, measure),
    });
    let further: Vec<String> = lines.collect();
    let across = (center.offset(-1.0, 0.0), center.offset(1.0, 0.0));
    let segment = if centered { across } else { (a, b) };
    if let Some(text) = keyword {
        let index = edge.labels.len();
        note_free(&mut edge.free_labels, index, placed.keyword.is_none(), LabelKind::Keyword, 1);
        edge.labels.push(keyword_label(text, segment, placed.keyword, measure));
    }
    // Astah shows which way an association's name reads, from its first end to its second,
    // with a small triangle next to the name.
    if association
        && has_name
        && let Some(name) = &name
    {
        let width = label_width(&name.text, measure);
        edge.name_arrow = Some(name_arrow(name.anchor, width, (a, b)));
    }
    let below: Vec<EdgeLabel> = name
        .as_ref()
        .map(|first| {
            further
                .into_iter()
                .enumerate()
                .map(|(i, text)| {
                    let anchor = first.anchor.offset(0.0, line_height(FONT_SIZE) * (i + 1) as f32);
                    EdgeLabel { text, anchor, ..first.clone() }
                })
                .collect()
        })
        .unwrap_or_default();
    // Constraints stand below the name, one `{…}` per row, each centered on the middle of the
    // line: the first row's top 22.64 below the top of the name where Astah puts it (whether or
    // not the name was moved by hand), or 9 below the middle without a name; rows 15.09 apart.
    // A row moved by hand keeps its offset from that place (Astah's `localMovement`), so it
    // follows the line but not the name. The rows not moved by hand move along with a name the
    // layout moves out of the way, and come first among the labels so they do.
    let (still, moved): (Vec<_>, Vec<_>) = {
        const BELOW_NAME: f32 = 22.64;
        const BELOW_MIDDLE: f32 = 9.0;
        let first_top = match &name {
            Some(n) => {
                let rows = 1 + below.len();
                let top = match placed.name {
                    Some(_) => association_name(n.text.clone(), center, measure).anchor.y,
                    None => n.anchor.y,
                };
                top + BELOW_NAME + (rows - 1) as f32 * LABEL_HEIGHT
            }
            None => center.y + BELOW_MIDDLE,
        };
        constraints
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let text = format!("{{{c}}}");
                let width = label_width(&text, measure);
                let default =
                    Point::new(center.x - width / 2.0, first_top + i as f32 * LABEL_HEIGHT);
                let offset = style.constraint_offsets.get(i).copied().flatten();
                let anchor = offset.map_or(default, |o| default.offset(o.x, o.y));
                let label = EdgeLabel::new(text, anchor, LabelAlign::Left);
                (i, default, offset.is_some(), label)
            })
            .partition(|&(_, _, moved, _)| !moved)
    };
    if name.is_some() || !still.is_empty() {
        let lines = usize::from(name.is_some()) + below.len();
        let (index, lines) = (edge.labels.len(), lines + still.len());
        let free = placed.name.is_none() && name.is_some();
        note_free(&mut edge.free_labels, index, free, LabelKind::Name, lines);
    }
    // Astah colors only the name, not the ends' roles and multiplicities.
    let colored = |l: EdgeLabel| EdgeLabel { color: style.font_color, ..l };
    edge.labels.extend(name.map(colored));
    edge.labels.extend(below.into_iter().map(colored));
    for (constraint, default, _, label) in still.into_iter().chain(moved) {
        let index = edge.labels.len();
        edge.constraint_labels.push(ConstraintLabel { index, constraint, default });
        edge.labels.push(label);
    }
    let [(source_role, source_mult, source_static), (target_role, target_mult, target_static)] =
        ends;
    let (source_tip, source_from) = (pts[0], pts[1]);
    let (target_tip, target_from) = (pts[n - 1], pts[n - 2]);
    let flip = mirrored_loop(pts, edge.ends);
    let place = |text: Option<String>, offset: Option<Point>, end: End, role, underline| {
        text.map(|text| {
            let node_tip = node_tips[usize::from(!end.source)];
            let label = match offset {
                Some(offset) => at(text, node_tip, offset),
                None => end_label(text, end, role, measure),
            };
            EdgeLabel { underline, ..label }
        })
    };
    let source = End { tip: source_tip, next: source_from, source: true, flip };
    let target = End { tip: target_tip, next: target_from, source: false, flip };
    let labels = [
        (source_role, placed.source_role, source, true, source_static),
        (source_mult, placed.source_multiplicity, source, false, false),
        (target_role, placed.target_role, target, true, target_static),
        (target_mult, placed.target_multiplicity, target, false, false),
    ];
    for (text, offset, end, role, underline) in labels {
        let Some(label) = place(text, offset, end, role, underline) else { continue };
        let kind = if role {
            LabelKind::Role { source: end.source }
        } else {
            LabelKind::Multiplicity { source: end.source }
        };
        note_free(&mut edge.free_labels, edge.labels.len(), offset.is_none(), kind, 1);
        if edge.association {
            let (index, end) = (edge.labels.len(), usize::from(!end.source));
            edge.end_labels.push(EndLabel { index, end, multiplicity: !role });
        }
        edge.labels.push(label);
    }
    edge
}

/// Notes the label at `index`, with the `lines - 1` after it that move along, as free if it
/// was not placed by hand.
fn note_free(
    free_labels: &mut Vec<FreeLabel>,
    index: usize,
    free: bool,
    kind: LabelKind,
    lines: usize,
) {
    if free {
        free_labels.push(FreeLabel { kind, index, lines, moved: false });
    }
}

/// A qualifier as Astah shows it: `key : Key`, or just the name if it has no type.
fn qualifier_text(model: &Model, q: &Qualifier) -> String {
    match crate::member::type_label(model, &q.type_ref) {
        Some(ty) if !ty.is_empty() => format!("{} : {ty}", q.name),
        _ => q.name.clone(),
    }
}

/// The box of qualifiers at the end `tip` of a line on the border of `node`, as Astah draws it:
/// outside the side `tip` lies on and centered on `tip`, 20 wider than the widest text, rows
/// 4 apart, at least 30 high. Texts start 10 from the left, their first baseline 13 below the top.
fn qualifier_box(
    node: Rect,
    tip: Point,
    texts: &[String],
    measure: &dyn TextMeasure,
) -> (Rect, Vec<Row>) {
    const PAD: f32 = 10.0;
    const FIRST_BASELINE: f32 = 13.0;
    const MIN_HEIGHT: f32 = 30.0;
    let step = LABEL_HEIGHT + 4.0;
    let widths: Vec<f32> = texts.iter().map(|t| measure.width(t, FONT_SIZE, false)).collect();
    let width = widths.iter().copied().fold(0.0, f32::max) + 2.0 * PAD;
    let height = (texts.len() as f32 * step - 4.0).max(MIN_HEIGHT);
    let rect = match crate::labels::nearest_side(node, tip) {
        0 => Rect::new(node.x - width, tip.y - height / 2.0, width, height),
        1 => Rect::new(node.right(), tip.y - height / 2.0, width, height),
        2 => Rect::new(tip.x - width / 2.0, node.y - height, width, height),
        _ => Rect::new(tip.x - width / 2.0, node.bottom(), width, height),
    };
    let rows = texts
        .iter()
        .zip(widths)
        .enumerate()
        .map(|(i, (text, w))| {
            let top = rect.y + FIRST_BASELINE + i as f32 * step - crate::draw::baseline(FONT_SIZE);
            let line = Line::new(text.clone(), FONT_SIZE, RowRole::Member, None);
            line.place(Rect::new(rect.x + PAD, top, w, line_height(FONT_SIZE)), LabelAlign::Left)
        })
        .collect();
    (rect, rows)
}

/// An edge's name followed by `text`, e.g. a flow's guard.
fn join_label(name: Option<String>, text: String) -> Option<String> {
    Some(match name {
        Some(name) => format!("{name} {text}"),
        None => text,
    })
}

/// One end of a drawn line: where it meets the node, the next point along it, whether it is
/// the end the line starts at, and whether its labels go to the other sides ([`mirrored_loop`]).
#[derive(Clone, Copy)]
struct End {
    tip: Point,
    next: Point,
    source: bool,
    flip: bool,
}

/// Whether the line `points` from a node to itself (`ends`) turns the other way than a loop at
/// the top right corner (out, up, back, down): its roles and multiplicities then go to the
/// other sides, so that they keep beside the loop as at that corner, not away from it.
pub(crate) fn mirrored_loop(points: &[Point], ends: [Rect; 2]) -> bool {
    if ends[0] != ends[1] || points.len() < 3 {
        return false;
    }
    let (a, b, c) = (points[0], points[1], points[2]);
    (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) > 0.0
}

/// The width of the box Astah gives a label: the text's whole-pixel width or its exact one,
/// whichever is larger, and at least 10.
pub fn label_width(text: &str, measure: &dyn TextMeasure) -> f32 {
    measure.astah_width(text, FONT_SIZE, false).max(10.0)
}

/// How far the roles and multiplicities at an end keep from the node there, at least.
pub const END_LABEL_GAP: f32 = 6.0;

/// Places a role name (`role`) or multiplicity at an end of the line as Astah does: the
/// label's center lies 27 (roles) or 18 (multiplicities) along the line from its end and 18
/// across it, roles to the left of the direction the line runs in (from source to target),
/// multiplicities to the right. A label so wide that it would come closer than
/// [`END_LABEL_GAP`] to the node, along the line, lies further along, where Astah lets it
/// touch the node. The text starts at the left of the label.
fn end_label(text: String, end: End, role: bool, measure: &dyn TextMeasure) -> EdgeLabel {
    const ROLE: (f32, f32) = (27.0, 18.0);
    const MULTIPLICITY: (f32, f32) = (18.0, -18.0);
    let End { tip, next, source, flip } = end;
    let len = tip.distance(next).max(1e-6);
    let (ux, uy) = ((next.x - tip.x) / len, (next.y - tip.y) / len);
    let (tx, ty) = if source { (ux, uy) } else { (-ux, -uy) };
    let (lx, ly) = if flip { (-ty, tx) } else { (ty, -tx) };
    let (along, left) = if role { ROLE } else { MULTIPLICITY };
    let width = label_width(&text, measure);
    // Half the label's extent along the line.
    let half = (ux.abs() * width + uy.abs() * LABEL_HEIGHT) / 2.0;
    let along = along.max(END_LABEL_GAP + half);
    let center = Point::new(tip.x + along * ux + left * lx, tip.y + along * uy + left * ly);
    let anchor = center.offset(-width / 2.0, -LABEL_HEIGHT / 2.0);
    EdgeLabel::new(text, anchor, LabelAlign::Left)
}

/// Places the name of an edge as Astah does, whatever the edge (associations, dependencies,
/// transitions, flows …) and whichever way it runs: centered on the middle of the line, its
/// center 9 below it. A flow's guard and a transition's `trigger [guard] / effect` count as
/// names.
fn association_name(text: String, middle: Point, measure: &dyn TextMeasure) -> EdgeLabel {
    let width = label_width(&text, measure);
    let anchor = middle.offset(-width / 2.0, 9.0 - LABEL_HEIGHT / 2.0);
    EdgeLabel::new(text, anchor, LabelAlign::Left)
}

/// Astah's triangle that shows which way a name reads, next to the name's box (top left `at`,
/// `width` wide): it points along the line `a`–`b`, horizontally or vertically, whichever is
/// closer, and sits 4 to the right or left of the box, or below or above it.
pub(crate) fn name_arrow(at: Point, width: f32, (a, b): (Point, Point)) -> [Point; 3] {
    // The triangle is 10 long and 10 wide; beside the box its middle is 7.5 below the box's
    // top, below the box its base 15.5 below the top, above it 3.5 above.
    const GAP: f32 = 4.0;
    const LENGTH: f32 = 10.0;
    const HALF: f32 = 5.0;
    const BESIDE_MIDDLE: f32 = 7.5;
    const BELOW_BASE: f32 = 15.5;
    const ABOVE_BASE: f32 = 3.5;
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (left, top, right) = (at.x, at.y, at.x + width);
    let cx = at.x + width / 2.0;
    let p = Point::new;
    if dx.abs() >= dy.abs() {
        let (base, tip) = if dx >= 0.0 {
            (right + GAP, right + GAP + LENGTH)
        } else {
            (left - GAP, left - GAP - LENGTH)
        };
        let middle = top + BESIDE_MIDDLE;
        [p(base, middle - HALF), p(base, middle + HALF), p(tip, middle)]
    } else {
        let (base, tip) = if dy >= 0.0 {
            (top + BELOW_BASE, top + BELOW_BASE + LENGTH)
        } else {
            (top - ABOVE_BASE, top - ABOVE_BASE - LENGTH)
        };
        [p(cx - HALF, base), p(cx + HALF, base), p(cx, tip)]
    }
}

/// Places «include» or «extend» next to the middle of the segment `a`–`b`, so that it does not
/// cover the line: above lines that run across, centered and right on top as Astah does; to the
/// right of lines that run up or down, 4 away; in between on the side above or to the right.
/// `placed` is a position set by hand, relative to the middle.
fn keyword_label(
    text: String,
    (a, b): (Point, Point),
    placed: Option<Point>,
    measure: &dyn TextMeasure,
) -> EdgeLabel {
    let center = middle(a, b);
    let anchor = match placed {
        Some(offset) => center.offset(offset.x, offset.y),
        None => {
            // The line's normal, pointing up or to the right.
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = dx.hypot(dy);
            let dir = if length > 0.0 { (dx / length, dy / length) } else { (1.0, 0.0) };
            let normal = crate::labels::up_or_right(dir);
            // The label's middle as far out along the normal as the label reaches back.
            let size = (label_width(&text, measure), LABEL_HEIGHT);
            crate::labels::beside(center, normal, 4.0 * normal.0.abs(), size)
        }
    };
    EdgeLabel { keyword: true, ..EdgeLabel::new(text, anchor, LabelAlign::Left) }
}

/// Where the line from the center of `rect` toward `toward` leaves the rectangle.
pub fn border_point(rect: Rect, toward: Point) -> Point {
    border_point_from(rect, rect.center(), toward)
}

/// Where the line from `inside` (a point in `rect`) toward `toward` leaves the rectangle; `toward`
/// itself if it lies inside too.
pub(crate) fn border_point_from(rect: Rect, inside: Point, toward: Point) -> Point {
    let (dx, dy) = (toward.x - inside.x, toward.y - inside.y);
    let exit = |d: f32, pos: f32, low: f32, high: f32| {
        if d > 0.0 {
            (high - pos) / d
        } else if d < 0.0 {
            (low - pos) / d
        } else {
            f32::INFINITY
        }
    };
    let t = exit(dx, inside.x, rect.x, rect.right())
        .min(exit(dy, inside.y, rect.y, rect.bottom()))
        .clamp(0.0, 1.0);
    Point::new(inside.x + dx * t, inside.y + dy * t)
}

/// Distance from `p` to the segment `a`–`b`.
pub fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (vx, vy) = (b.x - a.x, b.y - a.y);
    let len2 = vx * vx + vy * vy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.x - a.x) * vx + (p.y - a.y) * vy) / len2).clamp(0.0, 1.0)
    };
    p.distance(Point::new(a.x + t * vx, a.y + t * vy))
}

/// Topmost node or edge under `p` (logical coordinates), with `tolerance` for thin lines.
/// Lines are drawn above the nodes but those [in front of them](crate::draw::in_front_of_lines),
/// so they are hit before the others.
pub fn hit_test(scene: &Scene, p: Point, tolerance: f32) -> Option<Id> {
    let node_at = |in_front: bool| {
        scene
            .nodes
            .iter()
            .rev()
            .filter(|n| crate::draw::in_front_of_lines(n) == in_front)
            .find(|n| n.hit(p, tolerance))
            .map(|n| n.id)
    };
    // In the order they are drawn, from the front: nodes drawn after the lines, the lines,
    // the other nodes.
    node_at(true).or_else(|| edge_at(scene, p, tolerance)).or_else(|| node_at(false))
}

/// Topmost edge under `p`: its line within `tolerance`, or one of its qualifier boxes.
pub fn edge_at(scene: &Scene, p: Point, tolerance: f32) -> Option<Id> {
    let edge = scene.edges.iter().rev().find(|e| {
        e.path().windows(2).any(|w| distance_to_segment(p, w[0], w[1]) <= tolerance)
            || e.qualifiers.iter().any(|(rect, _)| rect.contains(p))
    });
    edge.map(|e| e.id)
}

/// A line between two regions of an orthogonal state under `p`, the topmost one: the state's
/// node, the index of the line (0 between the first two regions) and whether it is vertical.
pub fn region_line_at(
    scene: &Scene,
    p: Point,
    tolerance: f32,
) -> Option<(&NodeShape, usize, bool)> {
    scene.nodes.iter().rev().find_map(|n| {
        let Figure::State { regions, vertical, .. } = &n.figure else { return None };
        let index = regions.iter().skip(1).position(|region| {
            let a = region.rect;
            if *vertical {
                (p.x - a.x).abs() <= tolerance && p.y >= a.y && p.y <= a.bottom()
            } else {
                (p.y - a.y).abs() <= tolerance && p.x >= a.x && p.x <= a.right()
            }
        })?;
        Some((n, index, *vertical))
    })
}

/// The label of a sequence message under `p`: the message's presentation and the top left corner
/// of its name label (the first one; a stereotype above it moves with it).
pub fn message_label_at(scene: &Scene, p: Point, measure: &dyn TextMeasure) -> Option<(Id, Point)> {
    scene.edges.iter().rev().filter(|e| e.fixed).find_map(|e| {
        let hit = e.labels.iter().any(|l| {
            let area = crate::draw::label_area(l);
            let width = measure.width(&l.text, FONT_SIZE, false);
            let left = crate::draw::text_left(area, width, l.align);
            Rect::new(left, l.anchor.y, width, LABEL_HEIGHT).contains(p)
        });
        // Of a name on several lines, the last one, which stands where the label was placed.
        let first = e.labels.first()?;
        let h = line_height(FONT_SIZE);
        let name = e
            .labels
            .iter()
            .enumerate()
            .take_while(|&(i, l)| {
                l.align == first.align && (l.anchor.y - first.anchor.y - h * i as f32).abs() < 0.01
            })
            .last()
            .map_or(first, |(_, l)| l);
        let width = measure.width(&name.text, FONT_SIZE, false);
        let left = crate::draw::text_left(crate::draw::label_area(name), width, name.align);
        hit.then_some((e.id, Point::new(left, name.anchor.y)))
    })
}

/// The presentation of the duration or time constraint whose label lies under `p`, which can
/// be moved on its own.
pub fn constraint_label_at(scene: &Scene, p: Point) -> Option<Id> {
    scene.nodes.iter().rev().find_map(|n| {
        let constraint = matches!(n.figure, Figure::Duration { .. } | Figure::TimeTick { .. });
        let hit = n.rows.iter().any(|r| r.rect.inflate(1.0).contains(p));
        (constraint && hit).then_some(n.id)
    })
}

/// The «include» or «extend» label under `p`: the edge's presentation, the label's top left
/// corner and the middle of the line, which a label placed by hand is kept relative to.
pub fn keyword_label_at(
    scene: &Scene,
    p: Point,
    measure: &dyn TextMeasure,
) -> Option<(Id, Point, Point)> {
    scene.edges.iter().rev().filter(|e| !e.fixed).find_map(|e| {
        let label = e.labels.iter().find(|l| l.keyword)?;
        let width = measure.width(&label.text, FONT_SIZE, false);
        if !Rect::new(label.anchor.x, label.anchor.y, width, LABEL_HEIGHT).contains(p) {
            return None;
        }
        let (a, b) = route::middle_segment(&e.points, e.shape.is_curve());
        Some((e.id, label.anchor, middle(a, b)))
    })
}

/// The constraint label (`{…}`) of a line under `p`, the topmost if several overlap.
pub fn line_constraint_at(
    scene: &Scene,
    p: Point,
    measure: &dyn TextMeasure,
) -> Option<LineConstraintHit> {
    scene.edges.iter().rev().filter(|e| !e.fixed).find_map(|e| {
        e.constraint_labels.iter().rev().find_map(|c| {
            let label = &e.labels[c.index];
            let width = label_width(&label.text, measure);
            Rect::new(label.anchor.x, label.anchor.y, width, LABEL_HEIGHT).contains(p).then_some(
                LineConstraintHit {
                    edge: e.id,
                    constraint: c.constraint,
                    anchor: label.anchor,
                    default: c.default,
                },
            )
        })
    })
}

/// The role name or multiplicity of an association end at `p`, for editing it in place: a label
/// under `p`, else the role of the end whose tip lies near `p` on the line, even if it has none
/// yet.
pub fn end_label_at(
    scene: &Scene,
    p: Point,
    tolerance: f32,
    measure: &dyn TextMeasure,
) -> Option<EndLabelHit> {
    // How far from its tip a click on the line still means the end.
    const REACH: f32 = 40.0;
    let rect = |e: &EdgeShape, l: &EndLabel| {
        let label = &e.labels[l.index];
        let width = label_width(&label.text, measure);
        Rect::new(label.anchor.x, label.anchor.y, width, LABEL_HEIGHT)
    };
    let hit = |e: &EdgeShape, l: &EndLabel, rect: Rect| EndLabelHit {
        edge: e.id,
        end: l.end,
        multiplicity: l.multiplicity,
        rect,
    };
    let associations = || scene.edges.iter().rev().filter(|e| e.association);
    if let Some(found) = associations().find_map(|e| {
        e.end_labels
            .iter()
            .map(|l| (l, rect(e, l)))
            .find(|(_, r)| r.contains(p))
            .map(|(l, r)| hit(e, l, r))
    }) {
        return Some(found);
    }
    let e = scene.edge(edge_at(scene, p, tolerance)?).filter(|e| e.association)?;
    let n = e.points.len();
    let flip = mirrored_loop(&e.points, e.ends);
    let ends = [
        End { tip: e.points[0], next: e.points[1], source: true, flip },
        End { tip: e.points[n - 1], next: e.points[n - 2], source: false, flip },
    ];
    let end = (0..2).find(|&i| ends[i].tip.distance(p) <= REACH)?;
    if let Some(l) = e.end_labels.iter().find(|l| l.end == end && !l.multiplicity) {
        return Some(hit(e, l, rect(e, l)));
    }
    let role = EndLabel { index: usize::MAX, end, multiplicity: false };
    let label = end_label("role".into(), ends[end], true, measure);
    Some(hit(e, &role, Rect::new(label.anchor.x, label.anchor.y, 80.0, LABEL_HEIGHT)))
}

/// Nodes lying completely inside `area`, e.g. a rubber band.
pub fn nodes_in(scene: &Scene, area: Rect) -> Vec<Id> {
    scene.nodes.iter().filter(|n| area.contains_rect(&n.rect)).map(|n| n.id).collect()
}

/// One of the eight resize handles around a selected node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    pub const ALL: [Handle; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    /// Relative position on the rectangle: (0, 0) top left … (1, 1) bottom right.
    fn factors(self) -> (f32, f32) {
        match self {
            Self::TopLeft => (0.0, 0.0),
            Self::Top => (0.5, 0.0),
            Self::TopRight => (1.0, 0.0),
            Self::Right => (1.0, 0.5),
            Self::BottomRight => (1.0, 1.0),
            Self::Bottom => (0.5, 1.0),
            Self::BottomLeft => (0.0, 1.0),
            Self::Left => (0.0, 0.5),
        }
    }

    pub fn position(self, r: Rect) -> Point {
        let (fx, fy) = self.factors();
        Point::new(r.x + r.width * fx, r.y + r.height * fy)
    }

    /// The handle of `r` within `tolerance` of `p`, if any.
    pub fn at(r: Rect, p: Point, tolerance: f32) -> Option<Handle> {
        Self::ALL.into_iter().find(|h| {
            let hp = h.position(r);
            (hp.x - p.x).abs() <= tolerance && (hp.y - p.y).abs() <= tolerance
        })
    }

    /// `r` resized by dragging this handle by (`dx`, `dy`), never smaller than `min`.
    pub fn resize(self, r: Rect, dx: f32, dy: f32, min: f32) -> Rect {
        let (fx, fy) = self.factors();
        let (mut left, mut top, mut right, mut bottom) = (r.x, r.y, r.right(), r.bottom());
        if fx == 0.0 {
            left = (left + dx).min(right - min);
        } else if fx == 1.0 {
            right = (right + dx).max(left + min);
        }
        if fy == 0.0 {
            top = (top + dy).min(bottom - min);
        } else if fy == 1.0 {
            bottom = (bottom + dy).max(top + min);
        }
        Rect::new(left, top, right - left, bottom - top)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Left,
    HorizontalCenter,
    Right,
    Top,
    VerticalCenter,
    Bottom,
}

/// New bounds that align `rects` to the first one, like most diagram editors do.
pub fn align(rects: &[Rect], alignment: Alignment) -> Vec<Rect> {
    let Some(reference) = rects.first().copied() else { return Vec::new() };
    rects
        .iter()
        .map(|r| {
            let (x, y) = match alignment {
                Alignment::Left => (reference.x, r.y),
                Alignment::HorizontalCenter => (reference.center().x - r.width / 2.0, r.y),
                Alignment::Right => (reference.right() - r.width, r.y),
                Alignment::Top => (r.x, reference.y),
                Alignment::VerticalCenter => (r.x, reference.center().y - r.height / 2.0),
                Alignment::Bottom => (r.x, reference.bottom() - r.height),
            };
            Rect::new(x, y, r.width, r.height)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use umlcraft_model::sample::order_system;
    use umlcraft_model::{ElementData, TypeRef};

    #[test]
    fn border_point_leaves_through_the_right_side() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert_eq!(border_point(r, Point::new(300.0, 25.0)), Point::new(100.0, 25.0));
        assert_eq!(border_point(r, Point::new(50.0, -100.0)), Point::new(50.0, 0.0));
        assert_eq!(border_point(r, Point::new(50.0, 25.0)), Point::new(50.0, 25.0));
    }

    #[test]
    fn sample_class_diagram_scene() {
        let (doc, ids) = order_system();
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        assert_eq!(scene.nodes.len(), 3);
        assert_eq!(scene.edges.len(), 2);
        let generalization = scene
            .edges
            .iter()
            .find(|e| e.target_marker == EndMarker::HollowTriangle)
            .expect("generalization edge");
        // Premium (80,260 160x60) → Customer (80,80 160x90): straight up between the boxes.
        assert_eq!(generalization.points, vec![Point::new(160.0, 260.0), Point::new(160.0, 170.0)]);
        let customer = scene.nodes.iter().find(|n| n.element == Some(ids.customer)).unwrap();
        let Figure::Classifier { separators, .. } = &customer.figure else { panic!() };
        assert_eq!(separators.len(), 2, "attributes and operations");
        let texts: Vec<(&str, RowRole)> =
            customer.rows.iter().map(|r| (r.text.as_str(), r.role)).collect();
        assert_eq!(texts, vec![("Customer", RowRole::Name), ("- name : String", RowRole::Member)]);
        // The stored bounds are big enough, so the box keeps them.
        assert_eq!(customer.rect, Rect::new(80.0, 80.0, 160.0, 90.0));
    }

    #[test]
    fn free_texts_and_lines_are_drawn_as_astah_draws_them() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let mut line = Presentation::line(Point::new(10.0, 300.0), Point::new(150.0, 300.0));
        if let Shape::Line { dashed, start_arrow, .. } = &mut line.shape {
            (*dashed, *start_arrow) = (true, true);
        }
        let (text, line) = doc
            .edit("free", |tx| {
                let text = Presentation::text(Rect::new(40.0, 400.0, 30.0, 23.0), "a\nb c".into());
                Ok((tx.add_presentation(d, text)?, tx.add_presentation(d, line)?))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.node(text).unwrap();
        assert!(matches!(node.figure, Figure::Text));
        let rows: Vec<(&str, f32)> =
            node.rows.iter().map(|r| (r.text.as_str(), r.rect.x)).collect();
        assert_eq!(rows, vec![("a", 50.0), ("b c", 50.0)]);
        // The first baseline lies 17 below the top; the box grows to hold both lines.
        let baseline = node.rows[0].rect.y + crate::draw::baseline(FONT_SIZE);
        assert!((baseline - 417.0).abs() < 1e-3, "{baseline}");
        assert!(node.rect.bottom() >= node.rows[1].rect.bottom());
        let edge = scene.edge(line).unwrap();
        assert_eq!(edge.points, vec![Point::new(10.0, 300.0), Point::new(150.0, 300.0)]);
        assert_eq!((edge.line, edge.source_marker), (LineStyle::ShortDashed, EndMarker::OpenArrow));
        assert_eq!(edge.target_marker, EndMarker::None);
        // Both move with the selection.
        let preview =
            Preview { moved: [text, line].into(), dx: 5.0, dy: 7.0, ..Preview::default() };
        let scene = build(doc.model(), d, &preview, &ApproxMeasure);
        assert_eq!(scene.node(text).unwrap().rect.x, 45.0);
        assert_eq!(scene.edge(line).unwrap().points[0], Point::new(15.0, 307.0));
    }

    #[test]
    fn objects_show_slots_and_links_their_roles() {
        let (mut doc, ids) = order_system();
        let d = ids.object_diagram;
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        assert_eq!(scene.nodes.len(), 2);
        let ada = &scene.nodes[0];
        let Figure::Classifier { separators, .. } = &ada.figure else { panic!() };
        assert_eq!(separators.len(), 1);
        let texts: Vec<(&str, RowRole, bool)> =
            ada.rows.iter().map(|r| (r.text.as_str(), r.role, r.underline)).collect();
        assert_eq!(
            texts,
            vec![("ada : Customer", RowRole::Name, true), ("name = \"Ada\"", RowRole::Slot, false)]
        );
        assert_eq!(ada.rows[1].element, Some(doc.model().children(ids.customer)[0]));

        let link = &scene.edges[0];
        assert_eq!(link.source_marker, EndMarker::None);
        assert_eq!(link.target_marker, EndMarker::OpenArrow);
        let labels: Vec<&str> = link.labels.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(labels, ["customer"]);

        // An unnamed object of a class without attributes keeps an empty slot compartment.
        let node = doc
            .edit("object", |tx| {
                crate::palette::create_node(
                    tx,
                    d,
                    crate::palette::NodeTool::Object,
                    Point::new(100.0, 300.0),
                    "",
                )
                .map(|(_, n)| n)
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let object = scene.node(node).unwrap();
        let Figure::Classifier { separators, .. } = &object.figure else { panic!() };
        assert_eq!(separators.len(), 1);
        assert_eq!(object.rows.len(), 1);
        assert!(object.rows[0].underline);

        // Astah's presentations may hide the name, the class or the slots.
        let ada_node = scene.nodes[0].id;
        let texts = |doc: &umlcraft_model::Document, hide: fn(&mut Style)| {
            let mut doc = doc.clone();
            doc.edit("hide", |tx| tx.update_presentation(d, ada_node, |p| hide(&mut p.style)))
                .unwrap();
            let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
            let ada = scene.node(ada_node).unwrap();
            let Figure::Classifier { separators, .. } = &ada.figure else { panic!() };
            let rows: Vec<String> = ada.rows.iter().map(|r| r.text.clone()).collect();
            (rows, separators.len())
        };
        let name = texts(&doc, |s| s.hide_instance_name = true);
        assert_eq!(name, (vec![": Customer".to_owned(), "name = \"Ada\"".to_owned()], 1));
        let class = texts(&doc, |s| s.hide_instance_type = true);
        assert_eq!(class.0[0], "ada");
        assert_eq!(texts(&doc, |s| s.hide_attributes = true), (vec!["ada : Customer".into()], 0));
    }

    #[test]
    fn boxes_grow_with_their_content_and_rows_are_editable() {
        let (mut doc, ids) = order_system();
        let customer = ids.customer;
        doc.edit("grow", |tx| {
            for i in 0..6 {
                let name = format!("aVeryLongAttributeName{i}");
                tx.create(
                    customer,
                    umlcraft_model::ElementData::new(name, ElementKind::attribute(None)),
                )?;
            }
            Ok(())
        })
        .unwrap();
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        let node = scene.nodes.iter().find(|n| n.element == Some(customer)).unwrap();
        assert!(node.rect.width > 160.0 && node.rect.height > 90.0, "{:?}", node.rect);
        let last = node.rows.last().unwrap();
        assert!(node.rect.contains_rect(&last.rect));
        let (hit, row) = row_at(&scene, last.rect.center()).unwrap();
        assert_eq!(hit.id, node.id);
        assert_eq!(row.role, RowRole::Member);
        assert_eq!(row.text, "+ aVeryLongAttributeName5");
    }

    /// Measured on a class «service» «extra» exported to Astah: baselines 15.09 apart, each
    /// row centered, the name below them.
    #[test]
    fn a_class_shows_each_stereotype_on_a_row_of_its_own() {
        let (mut doc, ids) = order_system();
        doc.edit("stereotypes", |tx| {
            tx.update(ids.order, |e| e.stereotypes = vec!["service".into(), "extra".into()])
        })
        .unwrap();
        let node = doc.model().shown_on(ids.order)[0].1;
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        let rows = &scene.node(node).unwrap().rows;
        let texts: Vec<&str> = rows.iter().take(3).map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["<<service>>", "<<extra>>", "Order"]);
        assert!((rows[1].rect.y - rows[0].rect.y - line_height(FONT_SIZE)).abs() < 0.01);
        assert!((rows[2].rect.y - rows[1].rect.y - line_height(FONT_SIZE)).abs() < 0.01);
    }

    #[test]
    fn hidden_compartments_and_lollipops() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let node = doc.model().shown_on(ids.order)[0].1;
        doc.edit("style", |tx| {
            tx.update_presentation(d, node, |p| {
                p.style.hide_attributes = true;
                p.style.hide_operations = true;
            })
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let order = scene.node(node).unwrap();
        assert!(
            matches!(&order.figure, Figure::Classifier { separators, .. } if separators.is_empty())
        );
        assert_eq!(order.rows.len(), 1);

        // An interface drawn as a circle, realized by Order: plain line, no triangle.
        let (interface, realization) = doc
            .edit("lollipop", |tx| {
                let (i, ni) = crate::palette::create_node(
                    tx,
                    d,
                    crate::palette::NodeTool::Interface,
                    Point::new(600.0, 100.0),
                    "I",
                )?;
                tx.update_presentation(d, ni, |p| p.style.iconic = true)?;
                let r = crate::palette::connect(
                    tx,
                    d,
                    crate::palette::EdgeTool::Realization,
                    node,
                    ni,
                )?;
                Ok((i, r))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let circle = scene.nodes.iter().find(|n| n.element == Some(interface)).unwrap();
        assert!(matches!(circle.figure, Figure::Lollipop));
        assert_eq!(circle.rect.size(), umlcraft_model::Size::new(20.0, 20.0));
        let edge = scene.edge(realization).unwrap();
        assert!(edge.line == LineStyle::Solid && edge.target_marker == EndMarker::None);

        // One Order requires, drawn as a socket: open away from Order, a plain line without
        // «use».
        let (interface, dependency) = doc
            .edit("socket", |tx| {
                let (i, ni) = crate::palette::create_node(
                    tx,
                    d,
                    crate::palette::NodeTool::Interface,
                    Point::new(600.0, 300.0),
                    "R",
                )?;
                tx.update_presentation(d, ni, |p| {
                    p.style.iconic = true;
                    p.style.socket = true;
                })?;
                let u =
                    crate::palette::connect(tx, d, crate::palette::EdgeTool::Dependency, node, ni)?;
                let usage = tx.model().view(d).and_then(|v| v.get(u)).and_then(|p| p.element);
                tx.update(usage.unwrap(), |data| data.stereotypes = vec!["use".into()])?;
                Ok((i, u))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let socket = scene.nodes.iter().find(|n| n.element == Some(interface)).unwrap();
        let Figure::Socket { open } = socket.figure else { panic!("not a socket") };
        let away = socket.rect.center().offset(-order.rect.center().x, -order.rect.center().y);
        assert!(open.x * away.x + open.y * away.y > 0.0, "{open:?} opens toward Order");
        let edge = scene.edge(dependency).unwrap();
        assert!(edge.line == LineStyle::Solid && edge.target_marker == EndMarker::None);
        assert!(edge.labels.iter().all(|l| !l.text.contains("use")), "{:?}", edge.labels);
    }

    #[test]
    fn system_boundaries_are_hollow_and_carry_their_contents() {
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let boundary = doc
            .edit("boundary", |tx| {
                let (_, node) = crate::palette::create_node(
                    tx,
                    d,
                    crate::palette::NodeTool::SystemBoundary,
                    Point::new(180.0, 60.0),
                    "System",
                )?;
                Ok(node)
            })
            .unwrap();
        let view = doc.model().view(d).unwrap();
        assert_eq!(view.presentations()[0].id, boundary, "boundaries go to the back");

        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let frame = scene.node(boundary).unwrap();
        assert!(matches!(frame.figure, Figure::Boundary));
        // As in Astah: the name regular, centered, its baseline 24 below the top.
        let name = &frame.rows[0];
        assert!(!name.bold && name.size == FONT_SIZE);
        let baseline = name.rect.y + crate::draw::baseline(FONT_SIZE);
        assert!((baseline - (frame.rect.y + 24.0)).abs() < 0.01, "{baseline}");
        assert!((name.rect.center().x - frame.rect.center().x).abs() < 0.01);
        // Inside the frame, away from border and title: not the boundary.
        let inside = Point::new(frame.rect.x + 40.0, frame.rect.bottom() - 40.0);
        assert_ne!(hit_test(&scene, inside, 4.0), Some(boundary));
        assert_eq!(hit_test(&scene, Point::new(frame.rect.x + 1.0, inside.y), 4.0), Some(boundary));
        assert_eq!(hit_test(&scene, frame.rows[0].rect.center(), 4.0), Some(boundary));

        // The "Place order" use case (220,110 140x60) lies inside the boundary (180,60 300x360).
        let use_case = doc.model().shown_on(doc.model().children(doc.model().root())[2])[0].1;
        let moved = with_contents(doc.model(), &scene, &[boundary]);
        assert!(moved.contains(&boundary) && moved.contains(&use_case), "{moved:?}");
        assert_eq!(moved.len(), 2, "the actor at x=60 is outside");
    }

    #[test]
    fn use_cases_list_extension_points_as_astah_does() {
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let place_order = doc.model().children(doc.model().root())[2];
        let node = doc.model().shown_on(place_order)[0].1;
        doc.edit("edit", |tx| {
            tx.create(
                place_order,
                umlcraft_model::ElementData::new("payment", ElementKind::ExtensionPoint),
            )?;
            tx.update_presentation(d, node, |p| {
                p.shape = Shape::Node { bounds: Rect::new(50.0, 50.0, 90.0, 40.0), regions: None };
            })
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &Fixed(76.6875));
        let node = scene.nodes.iter().find(|n| n.element == Some(place_order)).unwrap();
        // Astah's probe: the name plus 62 wide; one point makes it 85.72 high.
        assert!((node.rect.width - 138.6875).abs() < 0.01, "{:?}", node.rect);
        assert!((node.rect.height - 85.7208).abs() < 0.01, "{:?}", node.rect);
        let Figure::UseCase { separator: Some(sep) } = node.figure else { panic!("separator") };
        assert!((sep - 85.31).abs() < 0.02, "line at {sep}");
        let texts: Vec<(&str, bool, LabelAlign)> =
            node.rows.iter().map(|r| (r.text.as_str(), r.bold, r.align)).collect();
        assert_eq!(
            texts,
            [
                (doc.model().get(place_order).unwrap().name(), true, LabelAlign::Center),
                ("extension points", false, LabelAlign::Left),
                ("payment", false, LabelAlign::Left),
            ]
        );
        // Baselines and the left edge of the inscribed rectangle.
        let baseline = |i: usize| node.rows[i].rect.y + crate::draw::baseline(FONT_SIZE);
        assert!((baseline(1) - 100.31).abs() < 0.02 && (baseline(2) - 115.41).abs() < 0.02);
        assert!((node.rows[0].rect.y - 68.22).abs() < 0.02, "{:?}", node.rows[0].rect);
        assert!((node.rows[1].rect.x - 70.31).abs() < 0.02, "{:?}", node.rows[1].rect);
    }

    #[test]
    fn extend_keeps_its_condition_off_the_line() {
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let place_order = doc.model().children(doc.model().root())[2];
        let node = doc.model().shown_on(place_order)[0].1;
        let edge = doc
            .edit("extend", |tx| {
                let (_, other) = crate::palette::create_node(
                    tx,
                    d,
                    crate::palette::NodeTool::UseCase,
                    Point::new(220.0, 300.0),
                    "Use case ",
                )?;
                let edge =
                    crate::palette::connect(tx, d, crate::palette::EdgeTool::Extend, other, node)?;
                let relationship = tx.model().view(d).unwrap().get(edge).unwrap().element.unwrap();
                tx.update(relationship, |data| {
                    if let ElementKind::Extend(p) = &mut data.kind {
                        p.condition = "express".into();
                    }
                })?;
                Ok(edge)
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        assert_eq!(scene.edge(edge).unwrap().labels[0].text, "<<extend>>");
    }

    #[test]
    fn notes_anchor_to_the_middle_of_a_line() {
        use crate::palette::{EdgeTool, NodeTool, connect, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let place_order = doc.model().children(doc.model().root())[2];
        let node = doc.model().shown_on(place_order)[0].1;
        let (extend, anchor, note) = doc
            .edit("note", |tx| {
                let (_, other) =
                    create_node(tx, d, NodeTool::UseCase, Point::new(220.0, 300.0), "Use case ")?;
                let extend = connect(tx, d, EdgeTool::Extend, other, node)?;
                let (note, n_note) =
                    create_node(tx, d, NodeTool::Note, Point::new(500.0, 300.0), "")?;
                let anchor = connect(tx, d, EdgeTool::NoteAnchor, n_note, extend)?;
                Ok((extend, anchor, note))
            })
            .unwrap();
        let relationship = doc.model().view(d).unwrap().get(extend).unwrap().element.unwrap();
        let ElementKind::Comment(p) = doc.model().get(note).unwrap().kind() else { panic!() };
        assert_eq!(p.annotated, vec![relationship]);

        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let line = scene.edge(extend).unwrap();
        let (a, b) = route::middle_segment(&line.points, false);
        let tip = *scene.edge(anchor).expect("the anchor is drawn").points.last().unwrap();
        assert!(tip.distance(middle(a, b)) < 0.01, "{tip:?}");

        // The anchor goes with the line.
        doc.edit("delete", |tx| tx.remove_presentations(d, [extend].into_iter().collect()))
            .unwrap();
        assert!(doc.model().view(d).unwrap().get(anchor).is_none());
    }

    #[test]
    fn abstract_classes_say_so_in_words() {
        use crate::palette::{NodeTool, create_node};
        struct Stereotype;
        impl TextMeasure for Stereotype {
            fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
                ApproxMeasure.width(text, font_size, bold)
            }
            fn display(&self) -> Display {
                Display { abstract_stereotype: true, ..Display::default() }
            }
        }
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (class, node) = doc
            .edit("class", |tx| {
                create_node(tx, d, NodeTool::Class, Point::new(600.0, 400.0), "Shape")
            })
            .unwrap();
        doc.edit("abstract", |tx| {
            tx.update(class, |data| {
                if let ElementKind::Class(p) = &mut data.kind {
                    p.is_abstract = true;
                }
            })
        })
        .unwrap();
        let header = |model: &Model, measure: &dyn TextMeasure| -> Vec<(String, bool)> {
            let scene = build(model, d, &Preview::default(), measure);
            let rows = &scene.node(node).unwrap().rows;
            rows.iter().take(2).map(|r| (r.text.clone(), r.italic)).collect()
        };
        assert_eq!(
            header(doc.model(), &ApproxMeasure),
            [("Shape1".to_owned(), true), ("{abstract}".to_owned(), false)]
        );
        assert_eq!(
            header(doc.model(), &Stereotype),
            [("<<abstract>>".to_owned(), false), ("Shape1".to_owned(), true)]
        );
        // A stereotype «abstract» of its own says it once, either way.
        doc.edit("stereotype", |tx| {
            tx.update(class, |data| data.stereotypes = vec!["abstract".into()])
        })
        .unwrap();
        let once = [("<<abstract>>".to_owned(), false), ("Shape1".to_owned(), true)];
        assert_eq!(header(doc.model(), &ApproxMeasure), once);
        assert_eq!(header(doc.model(), &Stereotype), once);
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        assert!(!scene.node(node).unwrap().rows.iter().any(|r| r.text == "{abstract}"));
        // So does a name that says it.
        for name in ["Shape {abstract}", "Shape <<abstract>>", "Shape «Abstract»"] {
            doc.edit("name", |tx| {
                tx.update(class, |data| {
                    data.name = name.into();
                    data.stereotypes.clear();
                })
            })
            .unwrap();
            let rows = header(doc.model(), &ApproxMeasure);
            assert_eq!(rows.first(), Some(&(name.to_owned(), true)), "{name}");
            for measure in [&ApproxMeasure as &dyn TextMeasure, &Stereotype] {
                let scene = build(doc.model(), d, &Preview::default(), measure);
                let rows = &scene.node(node).unwrap().rows;
                assert!(!rows.iter().any(|r| r.text.ends_with("abstract}") && r.text != name));
                assert!(!rows.iter().any(|r| r.text == "<<abstract>>"), "{name}");
            }
        }
    }

    #[test]
    fn read_only_attributes_say_so_when_asked() {
        struct ReadOnly;
        impl TextMeasure for ReadOnly {
            fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
                ApproxMeasure.width(text, font_size, bold)
            }
            fn display(&self) -> Display {
                Display { read_only_constraint: true, ..Display::default() }
            }
        }
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let attribute = doc
            .edit("cap", |tx| {
                let kind = ElementKind::attribute(Some(TypeRef::Text("int".into())));
                let id = tx.create(ids.customer, ElementData::new("CAP", kind))?;
                tx.update(id, |data| {
                    if let ElementKind::Attribute(p) = &mut data.kind {
                        p.is_read_only = true;
                    }
                })?;
                Ok(id)
            })
            .unwrap();
        let row = |measure: &dyn TextMeasure| {
            let scene = build(doc.model(), d, &Preview::default(), measure);
            // A row too long for the box wraps at a space.
            let rows = scene.nodes.iter().flat_map(|n| &n.rows);
            let texts: Vec<&str> =
                rows.filter(|r| r.element == Some(attribute)).map(|r| r.text.as_str()).collect();
            texts.join(" ")
        };
        assert_eq!(row(&ApproxMeasure), "+ CAP : int");
        assert_eq!(row(&ReadOnly), "+ CAP : int {readOnly}");
    }

    #[test]
    fn association_ends_are_found_by_their_labels_and_near_their_tips() {
        use crate::palette::{EdgeTool, NodeTool, connect, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (association, edge) = doc
            .edit("association", |tx| {
                let (_, a) = create_node(tx, d, NodeTool::Class, Point::new(100.0, 900.0), "A")?;
                let (_, b) = create_node(tx, d, NodeTool::Class, Point::new(500.0, 900.0), "B")?;
                let edge = connect(tx, d, EdgeTool::Association, a, b)?;
                let view = tx.model().view(d).unwrap();
                Ok((view.get(edge).unwrap().element.unwrap(), edge))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let shape = scene.edge(edge).unwrap();
        assert!(shape.association && shape.end_labels.is_empty());
        // No role yet: near the target's tip, its role is offered where it would go.
        let tip = *shape.points.last().unwrap();
        let near = end_label_at(&scene, tip.offset(-20.0, 0.0), 3.0, &ApproxMeasure).unwrap();
        assert_eq!((near.edge, near.end, near.multiplicity), (edge, 1, false));
        let middle = middle(shape.points[0], tip);
        assert_eq!(end_label_at(&scene, middle, 3.0, &ApproxMeasure), None);

        doc.edit("ends", |tx| {
            tx.update(association, |data| {
                if let ElementKind::Association(p) = &mut data.kind {
                    p.ends[0].role = "owner".into();
                    p.ends[0].multiplicity = Some("1".parse().unwrap());
                }
            })
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let shape = scene.edge(edge).unwrap();
        assert_eq!(shape.end_labels.len(), 2);
        for l in &shape.end_labels {
            let label = &shape.labels[l.index];
            let inside = label.anchor.offset(2.0, LABEL_HEIGHT / 2.0);
            let hit = end_label_at(&scene, inside, 3.0, &ApproxMeasure).unwrap();
            assert_eq!((hit.end, hit.multiplicity), (0, l.multiplicity), "{}", label.text);
            assert_eq!(label.text.contains("owner"), !l.multiplicity);
        }
    }

    #[test]
    fn a_new_member_goes_below_the_last_one_of_its_compartment() {
        use crate::palette::{NodeTool, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (class, node) = doc
            .edit("class", |tx| {
                create_node(tx, d, NodeTool::Class, Point::new(600.0, 400.0), "Shape")
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let empty = compartment_of(&scene, node, Compartment::Attributes).unwrap();
        assert_eq!((empty.element, empty.last), (class, None));
        let inside = Point::new(empty.new_row.x + 5.0, empty.new_row.y + 2.0);
        assert_eq!(compartment_at(&scene, inside), Some(empty));
        let operations = compartment_of(&scene, node, Compartment::Operations).unwrap();
        assert!(operations.new_row.y > empty.new_row.y);
        assert_eq!(compartment_of(&scene, node, Compartment::Literals), None);

        let attribute = doc
            .edit("attribute", |tx| {
                tx.create(class, ElementData::new("area", ElementKind::attribute(None)))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let one = compartment_of(&scene, node, Compartment::Attributes).unwrap();
        assert_eq!(one.last, Some(attribute));
        assert!(one.new_row.y > empty.new_row.y);
        // The class's name is no compartment for members.
        let rect = scene.node(node).unwrap().rect;
        let name = Point::new(rect.x + 10.0, rect.y + 5.0);
        assert_eq!(compartment_at(&scene, name), None);
    }

    #[test]
    fn lines_from_below_an_actor_stop_under_its_name() {
        use crate::palette::{EdgeTool, NodeTool, connect, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let (upper, edge) = doc
            .edit("actors", |tx| {
                let (_, upper) =
                    create_node(tx, d, NodeTool::Actor, Point::new(600.0, 40.0), "Actor")?;
                let (_, lower) =
                    create_node(tx, d, NodeTool::Actor, Point::new(600.0, 300.0), "Actor")?;
                Ok((upper, connect(tx, d, EdgeTool::Generalization, upper, lower)?))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let actor = scene.nodes.iter().find(|n| n.id == upper).unwrap();
        let name = actor.rows[0].rect;
        assert!(name.bottom() > actor.rect.bottom(), "the name hangs below the box");
        let start = scene.edge(edge).unwrap().points[0];
        assert!(start.y >= name.bottom() - 0.01, "{start:?} crosses {name:?}");
    }

    #[test]
    fn bound_classes_show_what_they_bind() {
        use umlcraft_model::{DirectedProps, TemplateParameterProps, TypeExpr};
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (bound, bind) = doc
            .edit("bound", |tx| {
                let root = tx.model().root();
                let pair = tx.create(root, ElementData::new("Pair", ElementKind::class()))?;
                for name in ["T1", "T2"] {
                    let parameter =
                        ElementKind::TemplateParameter(TemplateParameterProps::default());
                    tx.create(pair, ElementData::new(name, parameter))?;
                }
                let mut kind = ElementKind::class();
                if let ElementKind::Class(p) = &mut kind {
                    p.binding = Some(TypeRef::Expr(Box::new(TypeExpr {
                        base: TypeRef::Element(pair),
                        arguments: vec![TypeRef::Text("int".into()), TypeRef::Text("int".into())],
                        prefix: String::new(),
                        modifier: String::new(),
                    })));
                }
                let class = tx.create(root, ElementData::new("", kind))?;
                let mut data = ElementData::new(
                    "",
                    ElementKind::Dependency(DirectedProps { client: class, supplier: pair }),
                );
                data.stereotypes = vec!["bind".into()];
                let dependency = tx.create(root, data)?;
                let n_pair = tx.add_node(d, Some(pair), Rect::new(400.0, 400.0, 80.0, 50.0))?;
                let n_class = tx.add_node(d, Some(class), Rect::new(700.0, 400.0, 120.0, 50.0))?;
                let edge = tx.add_edge(d, Some(dependency), n_class, n_pair, Vec::new())?;
                Ok((n_class, edge))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.nodes.iter().find(|n| n.id == bound).unwrap();
        assert!(node.rows.iter().any(|r| r.text == "Pair<int,int>"), "{:?}", node.rows);
        let edge = scene.edge(bind).unwrap();
        let texts: Vec<(&str, bool)> =
            edge.labels.iter().map(|l| (l.text.as_str(), l.keyword)).collect();
        assert_eq!(texts, [("<<bind>>", true), ("<T1->int,T2->int>", false)]);
        // Astah centers «bind» above the middle and the substitutions below it.
        let (a, b) = route::middle_segment(&edge.points, false);
        let center = middle(a, b);
        for label in &edge.labels {
            let w = label_width(&label.text, &ApproxMeasure);
            assert!((label.anchor.x + w / 2.0 - center.x).abs() < 0.01, "{label:?}");
        }
    }

    #[test]
    fn notes_wrap_their_text() {
        use crate::palette::{NodeTool, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (note, node) = doc
            .edit("note", |tx| {
                let (note, node) =
                    create_node(tx, d, NodeTool::Note, Point::new(500.0, 300.0), "")?;
                tx.update(note, |data| {
                    if let ElementKind::Comment(p) = &mut data.kind {
                        p.body = "one two three four five six seven eight nine ten\nend".into();
                    }
                })?;
                Ok((note, node))
            })
            .unwrap();
        let width = doc.model().view(d).unwrap().get(node).unwrap().bounds().unwrap().width;
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let shape = scene.nodes.iter().find(|n| n.element == Some(note)).unwrap();
        // Astah keeps the note's width and breaks the long line at spaces.
        assert_eq!(shape.rect.width, width);
        assert!(shape.rows.len() > 2, "{:?}", shape.rows);
        assert_eq!(shape.rows.last().unwrap().text, "end");
    }

    #[test]
    fn subsystems_are_packages_with_a_fork() {
        use crate::palette::{NodeTool, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (sub, pkg) = doc
            .edit("packages", |tx| {
                let (sub, _) =
                    create_node(tx, d, NodeTool::Subsystem, Point::new(500.0, 300.0), "Billing")?;
                let (pkg, _) =
                    create_node(tx, d, NodeTool::Package, Point::new(700.0, 300.0), "Shop")?;
                Ok((sub, pkg))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let shape = |id| scene.nodes.iter().find(|n| n.element == Some(id)).unwrap();
        assert!(matches!(shape(sub).figure, Figure::Package { subsystem: true, .. }));
        assert!(matches!(shape(pkg).figure, Figure::Package { subsystem: false, .. }));
        // Astah shows the fork, not the stereotype.
        let texts: Vec<_> = shape(sub).rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["Billing1"]);
    }

    #[test]
    fn keywords_give_way_to_notes() {
        use crate::palette::{EdgeTool, NodeTool, connect, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let place_order = doc.model().children(doc.model().root())[2];
        let node = doc.model().shown_on(place_order)[0].1;
        let extend = doc
            .edit("extend", |tx| {
                let (_, other) =
                    create_node(tx, d, NodeTool::UseCase, Point::new(220.0, 300.0), "Use case ")?;
                connect(tx, d, EdgeTool::Extend, other, node)
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let line = scene.edge(extend).unwrap();
        let (a, b) = route::middle_segment(&line.points, false);
        let center = middle(a, b);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let normal = (dy / dx.hypot(dy), -dx / dx.hypot(dy));
        // A note on either side of the line; the keyword stays on the other.
        for side in [1.0, -1.0] {
            let mut doc = doc.clone();
            let at = center.offset(side * normal.0 * 150.0 - 40.0, side * normal.1 * 150.0 - 20.0);
            let anchor = doc
                .edit("note", |tx| {
                    let (_, n_note) = create_node(tx, d, NodeTool::Note, at, "")?;
                    connect(tx, d, EdgeTool::NoteAnchor, n_note, extend)
                })
                .unwrap();
            let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
            let pts = &scene.edge(anchor).unwrap().points;
            let from = pts[pts.len() - 2];
            let label = scene.edge(extend).unwrap().labels.iter().find(|l| l.keyword).unwrap();
            let width = label_width(&label.text, &ApproxMeasure);
            let mid = label.anchor.offset(width / 2.0, LABEL_HEIGHT / 2.0);
            let toward =
                (mid.x - center.x) * (from.x - center.x) + (mid.y - center.y) * (from.y - center.y);
            assert!(toward < 0.0, "side {side}: {mid:?}, note from {from:?}");
        }
    }

    #[test]
    fn use_case_names_wrap_inside_the_ellipse() {
        use crate::palette::{NodeTool, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let (element, node) = doc
            .edit("use case", |tx| {
                create_node(tx, d, NodeTool::UseCase, Point::new(220.0, 300.0), "Use case ")
            })
            .unwrap();
        let bounds = Rect::new(220.0, 300.0, 160.0, 40.0);
        let name = "Wareneingang aus Einkauf bearbeiten";
        doc.edit("name", |tx| {
            tx.set_bounds(d, node, bounds)?;
            tx.rename(element, name)
        })
        .unwrap();
        // 7 per character.
        struct PerChar;
        impl TextMeasure for PerChar {
            fn width(&self, text: &str, _: f32, _: bool) -> f32 {
                7.0 * text.chars().count() as f32
            }
        }
        let measure = PerChar;
        let scene = build(doc.model(), d, &Preview::default(), &measure);
        let n = scene.node(node).unwrap();
        let names: Vec<&str> = n.rows.iter().map(|r| r.text.as_str()).collect();
        // 160 less Astah's 62 leaves 98, 14 characters of 7.
        assert_eq!(names, ["Wareneingang", "aus Einkauf", "bearbeiten"]);
        assert_eq!(n.rect.width, 160.0);
        // Taller, so that the name block's corners lie inside the ellipse.
        assert!(n.rect.height > 40.0, "{:?}", n.rect);
        let (c, a, b) = (n.rect.center(), n.rect.width / 2.0, n.rect.height / 2.0);
        for row in &n.rows {
            let w = measure.width(&row.text, FONT_SIZE, true);
            for (x, y) in [(c.x + w / 2.0, row.rect.y), (c.x + w / 2.0, row.rect.bottom())] {
                let (dx, dy) = ((x - c.x) / a, (y - c.y) / b);
                assert!(dx * dx + dy * dy <= 1.0, "{} at {y}", row.text);
            }
        }

        // A word wider than the space widens the ellipse; line breaks in the name stay.
        doc.edit("name", |tx| tx.rename(element, "Pinnwandeintragsverwaltung\nöffnen")).unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &measure);
        let n = scene.node(node).unwrap();
        let names: Vec<&str> = n.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(names, ["Pinnwandeintragsverwaltung", "öffnen"]);
        assert_eq!(n.rect.width, 26.0 * 7.0 + 62.0);
    }

    #[test]
    fn lines_end_at_the_ellipse_of_a_use_case() {
        use crate::palette::{EdgeTool, NodeTool, connect, create_node};
        let (mut doc, ids) = order_system();
        let d = ids.use_case_diagram;
        let place_order = doc.model().children(doc.model().root())[2];
        let node = doc.model().shown_on(place_order)[0].1;
        let extend = doc
            .edit("extend", |tx| {
                let (_, other) =
                    create_node(tx, d, NodeTool::UseCase, Point::new(220.0, 300.0), "Use case ")?;
                connect(tx, d, EdgeTool::Extend, other, node)
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let line = scene.edge(extend).unwrap();
        for (tip, rect) in
            [(line.points[0], line.ends[0]), (*line.points.last().unwrap(), line.ends[1])]
        {
            let c = rect.center();
            let (dx, dy) =
                ((tip.x - c.x) / (rect.width / 2.0), (tip.y - c.y) / (rect.height / 2.0));
            assert!((dx * dx + dy * dy - 1.0).abs() < 0.01, "{tip:?} on {rect:?}");
        }
    }

    #[test]
    fn waypoints_handles_and_previews() {
        let (doc, ids) = order_system();
        let d = ids.class_diagram;
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let edge = scene.edges.iter().find(|e| e.labels.len() == 3).unwrap();
        assert!(edge.waypoints().is_empty());
        let handles = edge.handles();
        assert_eq!(handles.len(), 1, "one segment, one insert grip");
        let (handle, at) = handles[0];
        assert_eq!(edge.handle_at(at, 3.0), Some(handle));
        let waypoints = drag_waypoint(edge.waypoints(), handle, Point::new(300.0, 30.0));
        assert_eq!(waypoints, vec![Point::new(300.0, 30.0)]);
        let moved = drag_waypoint(&waypoints, EdgeHandle::Waypoint(0), Point::new(310.0, 20.0));
        assert_eq!(moved, vec![Point::new(310.0, 20.0)]);

        let route = Route { waypoints, ..edge.route() };
        let preview = Preview { route: Some((edge.id, route)), ..Preview::default() };
        let scene = build(doc.model(), d, &preview, &ApproxMeasure);
        assert_eq!(scene.edge(edge.id).unwrap().points.len(), 3);
    }

    #[test]
    fn waypoints_inside_end_nodes_are_hidden() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let edge = scene.edges.iter().find(|e| e.labels.len() == 3).unwrap();
        let (id, [a, b]) = (edge.id, edge.ends);
        // A box grown over a waypoint: the line leaves the box beside it, not from inside.
        let inside = Point::new(a.x + 5.0, a.center().y);
        let outside = Point::new(a.right() + 10.0, a.y - 40.0);
        assert!(!b.contains(outside));
        doc.edit("route", |tx| tx.set_waypoints(d, id, vec![inside, outside])).unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let points = &scene.edge(id).unwrap().points;
        assert_eq!(points.len(), 3);
        assert_eq!(points[0], border_point_from(a, inside, outside));
        assert_eq!(points[1], outside);
    }

    #[test]
    fn line_shapes() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let edge = scene.edges.iter().find(|e| e.labels.len() == 3).unwrap();
        let (id, [a, b]) = (edge.id, edge.ends);
        let (from, to) = (a.center(), b.center());
        assert!(from.x != to.x && from.y != to.y, "the sample's ends do not line up");
        // Right angles without waypoints: Astah's corners, segments to drag, no waypoint grips.
        doc.edit("shape", |tx| {
            tx.update_presentation(d, id, |p| p.style.line_shape = LineShape::RightAngle)
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let edge = scene.edge(id).unwrap();
        assert_eq!(edge.waypoints(), &route::default_corners(a, from, b, to)[..]);
        assert!(edge.points.windows(2).all(|w| w[0].x == w[1].x || w[0].y == w[1].y));
        assert!(edge.handles().iter().all(|(h, _)| matches!(h, EdgeHandle::Segment(_))));
        // Curves: drawn along the curve, hit along it too.
        doc.edit("shape", |tx| {
            tx.update_presentation(d, id, |p| p.style.line_shape = LineShape::CurveRightAngle)
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let edge = scene.edge(id).unwrap();
        let path = edge.path();
        assert!(path.len() > edge.points.len());
        assert_eq!(hit_test(&scene, path[path.len() / 2], 1.0), Some(id));
    }

    #[test]
    fn roles_and_multiplicities_go_to_opposite_sides() {
        let (doc, ids) = order_system();
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        let association = scene.edges.iter().find(|e| e.labels.len() == 3).unwrap();
        // Order (source, right) → Customer (target, left), roughly horizontal.
        let pts = &association.points;
        let texts: Vec<&str> = association.labels.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["*", "+ customer", "1"], "roles show their visibility");
        let [star, role, one] = [0, 1, 2].map(|i| &association.labels[i]);
        // The line runs to the left: roles go left of that direction (below the line),
        // multiplicities right of it (above), at both ends.
        let end = pts[pts.len() - 1];
        assert!(role.anchor.y > end.y, "the role goes below the line");
        assert!(one.anchor.y + LABEL_HEIGHT < end.y, "the multiplicity above it");
        assert!(star.anchor.y + LABEL_HEIGHT < pts[0].y);
        // The multiplicities' centers lie 18 along the line from its ends.
        let center = |l: &EdgeLabel| l.anchor.x + label_width(&l.text, &ApproxMeasure) / 2.0;
        assert!((center(one) - end.x - 18.0).abs() < 0.5);
        assert!((pts[0].x - center(star) - 18.0).abs() < 0.5);
    }

    #[test]
    fn end_constraints_join_the_role() {
        let (mut doc, ids) = order_system();
        doc.edit("Constrain", |tx| {
            tx.update(ids.order_customer, |data| {
                if let ElementKind::Association(p) = &mut data.kind {
                    p.ends[0].constraints = vec!["ordered".into()];
                    p.ends[1].constraints = vec!["ordered".into(), "unique".into()];
                }
            })
        })
        .unwrap();
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        let association = scene.edges.iter().find(|e| e.labels.len() == 4).unwrap();
        let texts: Vec<&str> = association.labels.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["{ordered}", "*", "+ customer {ordered} {unique}", "1"]);
    }

    #[test]
    fn qualifiers_sit_in_a_box_against_their_node() {
        let (mut doc, ids) = order_system();
        doc.edit("Qualify", |tx| {
            tx.update(ids.order_customer, |data| {
                if let ElementKind::Association(p) = &mut data.kind {
                    p.ends[1].qualifiers = vec![Qualifier { name: "id".into(), type_ref: None }];
                    p.ends[1].is_static = true;
                }
            })
        })
        .unwrap();
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        let edge = scene.edges.iter().find(|e| !e.qualifiers.is_empty()).unwrap();
        let (rect, rows) = &edge.qualifiers[0];
        let node = edge.ends[1];
        let tip = edge.node_tips[1];
        let end = *edge.points.last().unwrap();
        // One row: the minimal height, the text 10 in, the box centered on where the line met
        // the node and flush with it.
        assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["id"]);
        assert_eq!(rect.height, 30.0);
        assert!((rows[0].rect.x - rect.x - 10.0).abs() < 1e-3);
        let touches = (rect.right() - node.x).abs() < 1e-3
            || (rect.x - node.right()).abs() < 1e-3
            || (rect.bottom() - node.y).abs() < 1e-3
            || (rect.y - node.bottom()).abs() < 1e-3;
        assert!(touches, "{rect:?} against {node:?}");
        let center = rect.center();
        assert!((center.x - tip.x).abs() < 1e-3 || (center.y - tip.y).abs() < 1e-3);
        // The line ends on the box's border.
        let on_border = (end.x - rect.x).abs() < 1e-3
            || (end.x - rect.right()).abs() < 1e-3
            || (end.y - rect.y).abs() < 1e-3
            || (end.y - rect.bottom()).abs() < 1e-3;
        assert!(on_border, "{end:?} on {rect:?}");
        assert!(hit_test(&scene, center, 0.0) == Some(edge.id));
        // A static end's role is underlined.
        let role = edge.labels.iter().find(|l| l.text.ends_with("customer")).unwrap();
        assert!(role.underline);
    }

    /// Measures every text as `0` wide, exactly and in whole pixels.
    struct Fixed(f32);

    impl TextMeasure for Fixed {
        fn width(&self, _: &str, _: f32, _: bool) -> f32 {
            self.0
        }

        fn rounded_width(&self, _: &str, _: f32, _: bool) -> f32 {
            self.0
        }
    }

    #[test]
    fn end_labels_go_where_astah_puts_them() {
        // A line Astah drew from (456.68, 335.15) to (720, 325.93) and where it put the labels
        // (top left corners), with their widths.
        let (from, to) = (Point::new(456.68, 335.15), Point::new(720.0, 325.93));
        let source = End { tip: from, next: to, source: true, flip: false };
        let target = End { tip: to, next: from, source: false, flip: false };
        let cases = [
            (source, true, 28.0, Point::new(469.03, 308.67)),
            (source, false, 10.0, Point::new(470.30, 344.96)),
            (target, true, 31.0, Point::new(676.89, 301.34)),
            (target, false, 18.01, Point::new(693.63, 337.00)),
        ];
        for (end, role, width, expected) in cases {
            let label = end_label(String::new(), end, role, &Fixed(width));
            assert_eq!(label.align, LabelAlign::Left);
            assert!(label.anchor.distance(expected) < 0.05, "{:?} vs {expected:?}", label.anchor);
        }
        // Labels are at least 10 wide.
        assert_eq!(label_width("1", &Fixed(6.67)), 10.0);
        // Names 9 below the middle, «include» right above it (Astah 12, probe through its API
        // and its SVG), centered by the label's width.
        let middle = Point::new(300.0, 325.0);
        let name = association_name("e".into(), middle, &Fixed(6.67));
        assert!(name.anchor.distance(Point::new(295.0, 326.45312)) < 0.01, "{:?}", name.anchor);
        let across = (Point::new(250.0, 325.0), Point::new(350.0, 325.0));
        let keyword = keyword_label("<<include>>".into(), across, None, &Fixed(68.0));
        assert!(keyword.anchor.distance(Point::new(266.0, 309.90625)) < 0.01);
    }

    #[test]
    fn keywords_stand_beside_their_line() {
        let measure = Fixed(68.0);
        let label = |a: Point, b: Point| keyword_label("<<extend>>".into(), (a, b), None, &measure);
        let area = |l: &EdgeLabel| Rect::new(l.anchor.x, l.anchor.y, 68.0, LABEL_HEIGHT);
        // Up or down: to the right, 4 away, centered on the middle's height.
        for (a, b) in [((100.0, 0.0), (100.0, 200.0)), ((100.0, 200.0), (100.0, 0.0))] {
            let k = label(Point::new(a.0, a.1), Point::new(b.0, b.1));
            assert_eq!(k.anchor, Point::new(104.0, 100.0 - LABEL_HEIGHT / 2.0), "{a:?}");
            assert!(k.keyword);
        }
        // Slanted either way: clear of the line.
        for (a, b) in [((0.0, 0.0), (100.0, 200.0)), ((0.0, 200.0), (100.0, 0.0))] {
            let (a, b) = (Point::new(a.0, a.1), Point::new(b.0, b.1));
            let r = area(&label(a, b));
            let crosses = (0..=100).any(|i| {
                let t = i as f32 / 100.0;
                r.contains(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t))
            });
            assert!(!crosses, "{r:?}");
        }
        // Placed by hand: relative to the middle.
        let placed = keyword_label(
            "<<extend>>".into(),
            (Point::new(0.0, 0.0), Point::new(0.0, 100.0)),
            Some(Point::new(-80.0, 10.0)),
            &measure,
        );
        assert_eq!(placed.anchor, Point::new(-80.0, 60.0));
    }

    /// Sizes measured in an SVG export of Astah 12.
    #[test]
    fn classifier_boxes_use_astahs_metrics() {
        let (doc, ids) = order_system();
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        let customer = scene.nodes.iter().find(|n| n.element == Some(ids.customer)).unwrap();
        let Figure::Classifier { separators, .. } = &customer.figure else { panic!() };
        let (top, x) = (customer.rect.y, customer.rect.x);
        // Header: 4 px, one 15.09 px line, 4 px; then the attributes the same way; operations empty.
        assert!((separators[0] - (top + 23.09375)).abs() < 1e-3);
        assert!((separators[1] - (separators[0] + 23.09375)).abs() < 1e-3);
        let name = &customer.rows[0];
        assert_eq!((name.size, name.bold, name.rect.y), (12.0, true, top + 4.0));
        let attribute = &customer.rows[1];
        let row_top = separators[0] + 4.0;
        assert_eq!((attribute.rect.x, attribute.rect.y), (x + 10.0, row_top));
        assert!((attribute.rect.height - 15.09375).abs() < 1e-4);
    }

    #[test]
    fn class_diagram_frames() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let frame = Presentation::node(Some(d), Rect::new(10.0, 10.0, 50.0, 50.0));
        let id = frame.id;
        doc.edit("frame", |tx| {
            tx.apply(umlcraft_model::Op::InsertPresentation {
                diagram: d,
                index: 0,
                presentation: frame,
            })
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.node(id).unwrap();
        let Figure::Frame { tab } = node.figure else { panic!("a frame") };
        // 15 beyond the other nodes.
        let content =
            scene.nodes.iter().filter(|n| n.id != id).map(|n| n.rect).reduce(|a, b| a.union(&b));
        let content = content.unwrap();
        assert_eq!(
            (node.rect.right(), node.rect.bottom()),
            (content.right() + 15.0, content.bottom() + 15.0)
        );
        // "pkg" in bold, the package name at 33, the tab ending 10 after it.
        let texts: Vec<&str> = node.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["pkg", "domain"]);
        assert!(node.rows[0].bold);
        assert_eq!(node.rows[1].rect.x, 43.0);
        let name = ApproxMeasure.rounded_width("domain", 12.0, false);
        assert_eq!(tab.width, 43.0 + name.max(ApproxMeasure.width("domain", 12.0, false)));
        // Clicks inside reach what it surrounds.
        let inside = scene.nodes.iter().find(|n| n.id != id).unwrap().rect.center();
        assert_ne!(hit_test(&scene, inside, 1.0), Some(id));
    }

    #[test]
    fn automatic_sizes_follow_astah() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let view = doc.model().view(d).unwrap();
        let p = view.presentations_of(ids.customer).next().unwrap().clone();
        assert_eq!(fitted_size(doc.model(), &p, &ApproxMeasure), None, "not sized automatically");
        let fitted = |doc: &umlcraft_model::Document| {
            let p = doc.model().view(d).unwrap().get(p.id).unwrap().clone();
            fitted_size(doc.model(), &p, &ApproxMeasure).unwrap()
        };
        doc.edit("auto", |tx| tx.update_presentation(d, p.id, |p| p.style.auto_size = true))
            .unwrap();
        // The widest text (its whole-pixel width, if larger) plus 10 on each side; the content
        // plus 3 high.
        let rows = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = rows.node(p.id).unwrap();
        let widest = node
            .rows
            .iter()
            .map(|r| ApproxMeasure.astah_width(&r.text, r.size, r.bold))
            .fold(0.0, f32::max);
        let size = fitted(&doc);
        assert!((size.width - (widest + 20.0)).abs() < 1e-3);
        let content = 23.09375 + (8.0 + node.rows.len() as f32 * 15.09375 - 15.09375) + 8.0;
        assert!((size.height - (content + 3.0)).abs() < 1e-3, "{size:?}");
        // An empty class is Astah's smallest box, 40 × 42.09.
        doc.edit("rename", |tx| {
            tx.rename(ids.customer, "A")?;
            for child in tx.model().get(ids.customer).unwrap().children().to_vec() {
                tx.delete(child)?;
            }
            Ok(())
        })
        .unwrap();
        let size = fitted(&doc);
        assert_eq!((size.width, size.height), (40.0, 42.09375));
    }

    #[test]
    fn long_members_wrap_and_keep_the_box_width() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        doc.edit("long", |tx| {
            crate::member::apply_member_text(
                tx,
                doc_operation(tx.model(), ids.order),
                "+ submit(first : String, second : String, third : String) : Boolean",
            )
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let order = scene.nodes.iter().find(|n| n.element == Some(ids.order)).unwrap();
        let stored = doc.model().view(d).unwrap().presentations_of(ids.order).next().unwrap();
        assert_eq!(order.rect.width, stored.bounds().unwrap().width);
        let operation = doc_operation(doc.model(), ids.order);
        let lines: Vec<&Row> = order.rows.iter().filter(|r| r.element == Some(operation)).collect();
        assert!(lines.len() >= 2, "wrapped into {} lines", lines.len());
        assert!(lines[0].text.starts_with("+ submit(first"), "{:?}", lines[0].text);
        assert!(lines.iter().all(|l| l.rect.x == order.rect.x + 10.0));
        // With the visibility in a column of its own, the further lines start under the name
        // and stay inside the box.
        let column = Displayed {
            measure: ApproxMeasure,
            display: Display { visibility_column: true, ..Display::default() },
        };
        let scene = build(doc.model(), d, &Preview::default(), &column);
        let order = scene.nodes.iter().find(|n| n.element == Some(ids.order)).unwrap();
        assert_eq!(order.rect.width, stored.bounds().unwrap().width);
        let lines: Vec<&Row> = order.rows.iter().filter(|r| r.element == Some(operation)).collect();
        assert!(lines.len() >= 2, "wrapped into {} lines", lines.len());
        let name = order.rect.x + 10.0 + ApproxMeasure.width("+ ", FONT_SIZE, false);
        assert_eq!(lines[0].rect.x, order.rect.x + 10.0);
        for l in &lines[1..] {
            assert!((l.rect.x - name).abs() < 1e-3, "{:?}", l.rect);
            let width = ApproxMeasure.width(&l.text, FONT_SIZE, false);
            assert!(l.rect.x + width <= order.rect.right() - 10.0 + 1e-3, "{:?}", l.text);
        }
    }

    #[test]
    fn template_parameters_sit_in_a_box_on_the_top_right_corner() {
        use umlcraft_model::{ElementData, TemplateParameterProps};
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let parameters = doc
            .edit("templates", |tx| {
                let mut created = Vec::new();
                for name in ["T1", "T2"] {
                    let kind = ElementKind::TemplateParameter(TemplateParameterProps::default());
                    created.push(tx.create(ids.order, ElementData::new(name, kind))?);
                }
                Ok(created)
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let order = scene.nodes.iter().find(|n| n.element == Some(ids.order)).unwrap();
        let Figure::Classifier { template: Some(t), .. } = order.figure else { panic!() };
        // As in Astah's `Pair<T1, T2>`: the text plus 4 on each side, one line plus 4 high, the
        // bottom 5 below the class's top, a fifth sticking out.
        let text_w = ApproxMeasure.width("T1, T2", FONT_SIZE, false);
        assert!((t.width - (text_w + 8.0)).abs() < 1e-3, "{t:?}");
        assert!((t.height - (line_height(FONT_SIZE) + 4.0)).abs() < 1e-3);
        assert!((t.bottom() - (order.rect.y + 5.0)).abs() < 1e-3);
        assert!((t.x - (order.rect.right() - 0.8 * t.width)).abs() < 1e-3);
        let rows: Vec<&Row> =
            order.rows.iter().filter(|r| parameters.contains(&r.element.unwrap())).collect();
        assert_eq!(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["T1, ", "T2"]);
        assert_eq!(rows[0].rect.x, t.x + 4.0);
        assert!(
            (rows[1].rect.x - (t.x + 4.0 + ApproxMeasure.width("T1, ", 12.0, false))).abs() < 1e-3
        );
        // The box belongs to the node: it is hit and counts for the drawing's extent.
        let corner = Point::new(t.right() - 1.0, t.y + 1.0);
        assert!(!order.rect.contains(corner) && order.hit(corner, 0.0));
        assert!(scene.bounds().unwrap().contains(corner));
    }

    fn doc_operation(model: &Model, class: Id) -> Id {
        model
            .children(class)
            .iter()
            .copied()
            .find(|&c| matches!(model.get(c).unwrap().kind(), ElementKind::Operation(_)))
            .unwrap()
    }

    #[test]
    fn anchors_and_placed_labels_follow_astah() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let edge = doc.model().shown_on(ids.order_customer)[0].1;
        let order = doc.model().shown_on(ids.order)[0].1;
        doc.edit("astah", |tx| {
            // Put Order right below Customer and aim both ends at x = 120.
            tx.set_bounds(d, order, Rect::new(80.0, 300.0, 160.0, 60.0))?;
            tx.update_presentation(d, edge, |p| {
                if let Shape::Edge { source_anchor, target_anchor, labels, .. } = &mut p.shape {
                    *source_anchor = Some(Point::new(0.25, 0.5));
                    *target_anchor = Some(Point::new(0.25, 0.5));
                    labels.target_role = Some(Point::new(5.0, 6.0));
                }
            })?;
            tx.update(ids.order_customer, |data| {
                if let ElementKind::Association(p) = &mut data.kind {
                    p.ends[0].navigability = Navigability::NonNavigable;
                }
            })
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let e = scene.edge(edge).unwrap();
        // Straight up from Order's top to Customer's bottom at x = 80 + 0.25 · 160.
        assert_eq!(e.points, vec![Point::new(120.0, 300.0), Point::new(120.0, 170.0)]);
        assert_eq!(e.source_marker, EndMarker::Cross);
        let role = e.labels.iter().find(|l| l.text == "+ customer").unwrap();
        assert_eq!((role.anchor, role.align), (Point::new(125.0, 176.0), LabelAlign::Left));

        // A diamond keeps the end's navigability behind it.
        let marker = |doc: &mut umlcraft_model::Document, aggregation, navigability| {
            doc.edit("end", |tx| {
                tx.update(ids.order_customer, |data| {
                    if let ElementKind::Association(p) = &mut data.kind {
                        (p.ends[0].aggregation, p.ends[0].navigability) =
                            (aggregation, navigability);
                    }
                })
            })
            .unwrap();
            let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
            scene.edge(edge).unwrap().source_marker
        };
        let cases = [
            (
                Aggregation::Composite,
                Navigability::NonNavigable,
                EndMarker::DiamondCross { filled: true },
            ),
            (
                Aggregation::Shared,
                Navigability::NonNavigable,
                EndMarker::DiamondCross { filled: false },
            ),
            (
                Aggregation::Composite,
                Navigability::Navigable,
                EndMarker::DiamondArrow { filled: true },
            ),
            (Aggregation::Shared, Navigability::Unspecified, EndMarker::HollowDiamond),
            (Aggregation::None, Navigability::Navigable, EndMarker::OpenArrow),
        ];
        for (aggregation, navigability, expected) in cases {
            assert_eq!(marker(&mut doc, aggregation, navigability), expected, "{aggregation:?}");
        }
    }

    #[test]
    fn free_labels_move_off_their_line_and_placed_ones_stay() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let edge = doc.model().shown_on(ids.order_customer)[0].1;
        let order = doc.model().shown_on(ids.order)[0].1;
        doc.edit("vertical", |tx| {
            tx.set_bounds(d, order, Rect::new(80.0, 300.0, 160.0, 60.0))?;
            tx.update_presentation(d, edge, |p| {
                if let Shape::Edge { source_anchor, target_anchor, labels, .. } = &mut p.shape {
                    *source_anchor = Some(Point::new(0.25, 0.5));
                    *target_anchor = Some(Point::new(0.25, 0.5));
                    labels.target_role = Some(Point::new(5.0, 6.0));
                }
            })?;
            tx.update(ids.order_customer, |data| data.name = "places".into())
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let e = scene.edge(edge).unwrap();
        // Astah centers the name on the line, which runs up at x = 120; it moves beside it.
        let name = e.labels.iter().find(|l| l.text == "places").unwrap();
        let width = label_width("places", &ApproxMeasure);
        assert!(name.anchor.x > 120.0 || name.anchor.x + width < 120.0, "{name:?}");
        let free = e.free_labels.iter().find(|f| f.kind == LabelKind::Name).unwrap();
        assert!(free.moved);
        // The role placed by hand is not free and stays.
        assert!(!e.free_labels.iter().any(|f| f.kind == LabelKind::Role { source: false }));
        let role = e.labels.iter().find(|l| l.text == "+ customer").unwrap();
        assert_eq!(role.anchor, Point::new(125.0, 176.0));
    }

    #[test]
    fn dragging_moves_node_and_attached_edges() {
        let (doc, ids) = order_system();
        let node = doc.model().shown_on(ids.premium)[0].1;
        let preview = Preview { moved: HashSet::from([node]), dy: 40.0, ..Preview::default() };
        let scene = build(doc.model(), ids.class_diagram, &preview, &ApproxMeasure);
        let moved = scene.nodes.iter().find(|n| n.id == node).unwrap();
        assert_eq!(moved.rect.y, 300.0);
        assert!(hit_test(&scene, Point::new(100.0, 310.0), 4.0) == Some(node));
        assert!(hit_test(&scene, Point::new(600.0, 600.0), 4.0).is_none());
    }

    #[test]
    fn handles_resize_and_respect_minimum() {
        let r = Rect::new(10.0, 10.0, 100.0, 50.0);
        assert_eq!(Handle::at(r, Point::new(111.0, 59.0), 4.0), Some(Handle::BottomRight));
        assert_eq!(Handle::at(r, Point::new(60.0, 10.0), 4.0), Some(Handle::Top));
        assert_eq!(Handle::at(r, Point::new(60.0, 35.0), 4.0), None);
        assert_eq!(
            Handle::BottomRight.resize(r, 20.0, 10.0, 20.0),
            Rect::new(10.0, 10.0, 120.0, 60.0)
        );
        assert_eq!(Handle::TopLeft.resize(r, -5.0, 100.0, 20.0), Rect::new(5.0, 40.0, 105.0, 20.0));
        assert_eq!(Handle::Top.resize(r, 30.0, 0.0, 20.0), r, "edge handles ignore the other axis");
    }

    #[test]
    fn rubber_band_and_alignment() {
        let (doc, ids) = order_system();
        let scene = build(doc.model(), ids.class_diagram, &Preview::default(), &ApproxMeasure);
        assert_eq!(nodes_in(&scene, Rect::new(0.0, 0.0, 300.0, 400.0)).len(), 2);
        let rects = [Rect::new(0.0, 0.0, 100.0, 50.0), Rect::new(200.0, 80.0, 60.0, 30.0)];
        assert_eq!(align(&rects, Alignment::Right)[1], Rect::new(40.0, 80.0, 60.0, 30.0));
        assert_eq!(align(&rects, Alignment::VerticalCenter)[1], Rect::new(200.0, 10.0, 60.0, 30.0));
        assert_eq!(align(&rects, Alignment::Top)[0], rects[0]);
    }

    #[test]
    fn activity_diagram_scene() {
        let (doc, ids) = order_system();
        let scene = build(doc.model(), ids.activity_diagram, &Preview::default(), &ApproxMeasure);
        let figure = |name: &str| {
            scene
                .nodes
                .iter()
                .find(|n| n.rows.first().is_some_and(|r| r.text == name))
                .map(|n| &n.figure)
        };
        assert!(matches!(figure("Check stock"), Some(Figure::Action)));
        assert!(matches!(figure("Clerk"), Some(Figure::Partition { .. })));
        // Control nodes show no name.
        let initial = scene.nodes.iter().find(|n| matches!(n.figure, Figure::Initial)).unwrap();
        assert!(initial.rows.is_empty());
        assert_eq!(initial.rect, Rect::new(140.0, 100.0, 20.0, 20.0));

        assert_eq!(scene.edges.len(), 6);
        assert!(scene.edges.iter().all(|e| e.target_marker == EndMarker::OpenArrow));
        let guards: Vec<&str> =
            scene.edges.iter().flat_map(|e| &e.labels).map(|l| l.text.as_str()).collect();
        assert_eq!(guards, vec!["[in stock]", "[else]"]);
        // The flow from the initial node starts on its circle, straight below the center.
        let first = scene.edges.iter().find(|e| e.points[0].y < 125.0).unwrap();
        assert!((first.points[0].x - 150.0).abs() < 0.01, "{:?}", first.points);
        assert!((first.points[0].y - 120.0).abs() < 0.01, "{:?}", first.points);
    }

    #[test]
    fn object_nodes_show_their_state_below_the_name() {
        let (mut doc, ids) = order_system();
        let d = ids.activity_diagram;
        doc.edit("object", |tx| {
            let activity = tx.model().get(d).unwrap().owner().unwrap();
            let kind = ElementKind::ActivityNode(ActivityNodeProps {
                node: ActivityNodeKind::Object,
                type_ref: Some(TypeRef::Element(ids.order)),
                in_state: "filled".into(),
                ..Default::default()
            });
            let object = tx.create(activity, ElementData::new("o", kind))?;
            tx.add_node(d, Some(object), Rect::new(500.0, 100.0, 100.0, 20.0))
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.nodes.iter().find(|n| n.rows.len() == 2).unwrap();
        let texts: Vec<&str> = node.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["o : Order", "[filled]"]);
        // The state is a line of its own, centered, and not the node's name.
        assert_eq!(node.rows[1].element, None);
        assert!(node.rows[1].rect.y >= node.rows[0].rect.bottom() - 0.01);
        assert!(node.rect.height >= 2.0 * line_height(FONT_SIZE));
        assert!((node.rows[0].rect.center().x - node.rows[1].rect.center().x).abs() < 0.01);
    }

    #[test]
    fn object_node_properties_stand_below_it() {
        let (mut doc, ids) = order_system();
        let d = ids.activity_diagram;
        let node = doc
            .edit("object", |tx| {
                let activity = tx.model().get(d).unwrap().owner().unwrap();
                let kind = ElementKind::ActivityNode(ActivityNodeProps {
                    node: ActivityNodeKind::Object,
                    ordering: Some(umlcraft_model::ObjectOrdering::Fifo),
                    upper_bound: "3".into(),
                    is_stream: true,
                    ..Default::default()
                });
                let object = tx.create(activity, ElementData::new("o", kind))?;
                tx.add_node(d, Some(object), Rect::new(500.0, 100.0, 40.0, 25.0))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.node(node).unwrap();
        let texts: Vec<&str> = node.rows.iter().map(|r| r.text.as_str()).collect();
        // Astah's order and spelling.
        assert_eq!(texts, ["o", "{ordering=FIFO}", "{upperBound=3}", "{stream}"]);
        // Outside the box, the first 5 below it, centered on it; the box keeps its size.
        assert_eq!(node.rect.height, 25.0);
        assert!((node.rows[1].rect.y - (node.rect.bottom() + 5.0)).abs() < 0.01);
        assert!((node.rows[2].rect.center().x - node.rect.center().x).abs() < 0.01);
        assert!(node.extent().bottom() > node.rect.bottom() + 3.0 * line_height(FONT_SIZE));
    }

    /// Control, effect and exception as Astah draws them (probe of 2026-11-03): `{effect}`
    /// first and `{control}` before `{stream}`, the effect last on activity parameters, and
    /// the exception triangle beside object nodes and pins on whole pixels.
    #[test]
    fn control_effect_and_exception_marks() {
        use umlcraft_model::{ObjectEffect, ObjectOrdering};
        let (mut doc, ids) = order_system();
        let d = ids.activity_diagram;
        let all = |node| ActivityNodeProps {
            node,
            ordering: Some(ObjectOrdering::Lifo),
            upper_bound: "2".into(),
            is_control: true,
            effect: Some(ObjectEffect::Read),
            is_stream: true,
            is_exception: true,
            ..Default::default()
        };
        let (object, parameter, action, pins) = doc
            .edit("objects", |tx| {
                let activity = tx.model().get(d).unwrap().owner().unwrap();
                let object = tx.create(
                    activity,
                    ElementData::new("o", ElementKind::ActivityNode(all(ActivityNodeKind::Object))),
                )?;
                let object = tx.add_node(d, Some(object), Rect::new(400.0, 200.0, 67.35, 25.09))?;
                let kind = ElementKind::ActivityNode(all(ActivityNodeKind::ActivityParameter));
                let parameter = tx.create(activity, ElementData::new("p", kind))?;
                let parameter =
                    tx.add_node(d, Some(parameter), Rect::new(600.0, 200.0, 40.0, 25.0))?;
                let a = ElementKind::activity_node(ActivityNodeKind::Action);
                let a = tx.create(activity, ElementData::new("Ship", a))?;
                let action = tx.add_node(d, Some(a), Rect::new(200.0, 200.0, 65.0, 23.09))?;
                // One exception pin on each side: top, right, bottom, left.
                let mut pins = Vec::new();
                for at in [(240.0, 185.0), (265.0, 204.0), (230.0, 223.09), (185.0, 204.0)] {
                    let mut p = ActivityNodeProps {
                        node: ActivityNodeKind::OutputPin,
                        is_exception: true,
                        ..Default::default()
                    };
                    if pins.is_empty() {
                        p.is_control = true;
                    }
                    let pin = tx.create(a, ElementData::new("x", ElementKind::ActivityNode(p)))?;
                    let r = Rect::new(at.0, at.1, PIN_SIZE, PIN_SIZE);
                    pins.push(tx.add_node(d, Some(pin), r)?);
                }
                Ok((object, parameter, action, pins))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let texts = |id| -> Vec<String> {
            scene.node(id).unwrap().rows.iter().map(|r| r.text.clone()).collect()
        };
        let lines = ["{ordering=LIFO}", "{upperBound=2}", "{control}"];
        assert_eq!(texts(object), [&["o", "{read}"][..], &lines, &["{stream}"]].concat());
        assert_eq!(texts(parameter), [&["p"][..], &lines, &["{read}", "{stream}"]].concat());
        assert_eq!(texts(pins[0]), ["x", "{control}"]);

        let mark = |id| match &scene.node(id).unwrap().figure {
            Figure::ObjectNode { exception } | Figure::Pin { exception, .. } => *exception,
            _ => None,
        };
        let p = |x: f32, y: f32| Point::new(x, y);
        // Astah's polygons: (480,189) (472,200) (487,200) beside the object node …
        assert_eq!(mark(object), Some([p(480.0, 189.0), p(472.0, 200.0), p(487.0, 200.0)]));
        // … none on the parameter …
        assert!(matches!(scene.node(parameter).unwrap().figure, Figure::Part { .. }));
        // … and left of the pins, right of one on the right, lower for one on the bottom.
        let expected = [
            [p(228.0, 174.0), p(220.0, 185.0), p(235.0, 185.0)],
            [p(293.0, 193.0), p(285.0, 204.0), p(300.0, 204.0)],
            [p(218.0, 234.0), p(210.0, 244.0), p(225.0, 244.0)],
            [p(173.0, 193.0), p(165.0, 204.0), p(180.0, 204.0)],
        ];
        for (pin, expected) in pins.iter().zip(expected) {
            let r = scene.node(*pin).unwrap().rect;
            assert_eq!(mark(*pin), Some(expected), "pin at {r:?}");
        }
        let _ = action;
        // Drawn as a filled triangle after the pin's square.
        let drawn = crate::draw::figure(scene.node(pins[0]).unwrap());
        assert!(drawn.iter().any(|d| matches!(d, crate::draw::Primitive::Polygon { points, .. }
            if points.len() == 3)));
    }

    #[test]
    fn signal_time_call_and_connector_figures() {
        let (mut doc, ids) = order_system();
        let d = ids.activity_diagram;
        let measure = ApproxMeasure;
        let mut nodes = Vec::new();
        for (i, tool) in [
            crate::palette::NodeTool::SendSignal,
            crate::palette::NodeTool::AcceptEvent,
            crate::palette::NodeTool::AcceptTimeEvent,
            crate::palette::NodeTool::CallBehavior,
            crate::palette::NodeTool::ActivityConnector,
        ]
        .into_iter()
        .enumerate()
        {
            let at = Point::new(600.0, 100.0 + 80.0 * i as f32);
            let (_, node) = crate::edit::apply(&mut doc, "node", &measure, |tx| {
                crate::palette::create_node(tx, d, tool, at, "A")
            })
            .unwrap();
            nodes.push(node);
        }
        let scene = build(doc.model(), d, &Preview::default(), &measure);
        let node = |i: usize| scene.node(nodes[i]).unwrap();
        // Signal actions say what they are above their name.
        assert!(matches!(node(0).figure, Figure::SendSignal));
        assert_eq!(node(0).rows[0].text, "<<signal sending>>");
        assert_eq!(node(0).rows[0].role, RowRole::Stereotype);
        assert_eq!(node(0).rows[1].text, "A1");
        assert!(matches!(node(1).figure, Figure::AcceptEvent));
        assert_eq!(node(1).rows[0].text, "<<signal receipt>>");
        // The hourglass keeps Astah's size and has its name below it.
        assert!(matches!(node(2).figure, Figure::Hourglass));
        assert_eq!(node(2).rect.size(), Size::new(20.0, 25.0));
        assert!(node(2).rows[0].rect.y >= node(2).rect.bottom());
        // A call behavior action keeps room for its rake below the name.
        assert!(matches!(node(3).figure, Figure::CallBehavior));
        assert!(node(3).rows[0].rect.bottom() <= node(3).rect.bottom() - 12.0);
        // A connector is a circle around its name, at least Astah's 21.5625 across.
        assert!(matches!(node(4).figure, Figure::Circle));
        assert!(node(4).rect.width >= 21.5 && node(4).rect.width == node(4).rect.height);
        assert_eq!(node(4).rows[0].text, "A5");
        let primitives = crate::draw::figure(node(3));
        assert_eq!(primitives.len(), 3, "the action and its rake");
    }

    #[test]
    fn state_machine_scene() {
        let (doc, ids) = order_system();
        let scene = build(doc.model(), ids.state_diagram, &Preview::default(), &ApproxMeasure);
        let node = |name: &str| {
            scene.nodes.iter().find(|n| n.rows.first().is_some_and(|r| r.text == name)).unwrap()
        };
        // A composite state heads its substates with its name; a state with an entry action
        // lists it below a line.
        let open = node("Open");
        let Figure::State { separator: Some(line), .. } = open.figure else { panic!() };
        assert!(open.rows[0].rect.bottom() <= line, "name above the line");
        let submitted = node("Submitted");
        assert!(matches!(submitted.figure, Figure::State { separator: Some(_), .. }));
        assert_eq!(submitted.rows[1].text, "entry / check stock");
        // A plain state, too, shows its name above a line.
        let shipped = node("Shipped");
        let Figure::State { separator: Some(line), .. } = shipped.figure else { panic!() };
        assert!(shipped.rows[0].rect.bottom() <= line);

        let labels: Vec<&str> =
            scene.edges.iter().flat_map(|e| &e.labels).map(|l| l.text.as_str()).collect();
        assert!(labels.contains(&"[in stock] / ship"), "{labels:?}");
        assert_eq!(labels.iter().filter(|&&l| l == "add item").count(), 2);
        // Moving the composite state moves its substates.
        let moved = with_contents(doc.model(), &scene, &[open.id]);
        assert_eq!(moved.len(), 4, "the state, its initial pseudostate and two substates");
    }

    #[test]
    fn states_show_their_stereotypes_above_the_name() {
        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let shipped = doc.model().elements().find(|e| e.name() == "Shipped").unwrap().id();
        let before = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let height = |scene: &Scene| {
            scene.nodes.iter().find(|n| n.element == Some(shipped)).unwrap().rect.height
        };
        let plain = height(&before);
        doc.edit("stereotype", |tx| {
            tx.update(shipped, |e| e.stereotypes = vec!["accepting".into()])
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.nodes.iter().find(|n| n.element == Some(shipped)).unwrap();
        let texts: Vec<&str> = node.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts[..2], ["<<accepting>>", "Shipped"]);
        let Figure::State { separator: Some(line), .. } = node.figure else { panic!() };
        assert!(node.rows[1].rect.bottom() <= line, "both above the line");
        assert!(height(&scene) >= plain);
    }

    #[test]
    fn submachine_states_entry_points_and_stubs() {
        use crate::palette::NodeTool;
        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let make = |doc: &mut umlcraft_model::Document, tool: NodeTool, at: Point, name: &str| {
            crate::edit::apply(doc, "create", &ApproxMeasure, |tx| {
                let made = crate::palette::create_node(tx, d, tool, at, name)?;
                tx.rename(made.0, name)?;
                Ok(made)
            })
            .unwrap()
        };
        let (_, sub) = make(&mut doc, NodeTool::SubmachineState, Point::new(900.0, 500.0), "Drive");
        let r = doc.model().view(d).unwrap().get(sub).unwrap().bounds().unwrap();
        let (_, entry) =
            make(&mut doc, NodeTool::EntryPoint, Point::new(r.x - 10.0, r.y + 10.0), "start");
        let (_, top) =
            make(&mut doc, NodeTool::ExitPoint, Point::new(r.x + 30.0, r.y - 10.0), "up");
        let (_, stub) =
            make(&mut doc, NodeTool::StubState, Point::new(r.x + 5.0, r.bottom() - 30.0), "Halt");
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        // The name, a line, `include / machine`, a second line and room for the icon.
        let state = scene.node(sub).unwrap();
        let Figure::State { separator: Some(first), submachine: Some(second), .. } = state.figure
        else {
            panic!()
        };
        assert!(state.rows[0].rect.bottom() <= first && first < second);
        assert!(state.rows[1].text.starts_with("include / "), "{}", state.rows[1].text);
        assert!(state.rows[1].rect.y > first && state.rows[1].rect.bottom() <= second);
        assert!(state.rect.bottom() >= second + SUBMACHINE_ICON_ROOM - 0.01);
        // Points are circles on the border with their name beside: below on the left side,
        // above on the top.
        let entry = scene.node(entry).unwrap();
        assert!(matches!(entry.figure, Figure::EntryPoint));
        assert_eq!(entry.rect.size(), Size::new(POINT_SIZE, POINT_SIZE));
        assert_eq!(entry.rect.center().x, state.rect.x);
        assert_eq!(entry.rows[0].text, "start");
        assert!(entry.rows[0].rect.y >= entry.rect.bottom());
        let top = scene.node(top).unwrap();
        assert!(matches!(top.figure, Figure::ExitPoint));
        assert_eq!(top.rect.center().y, state.rect.y);
        assert!(top.rows[0].rect.bottom() <= top.rect.y);
        // A stub state is a bar with its name below it.
        let stub = scene.node(stub).unwrap();
        assert!(matches!(stub.figure, Figure::Stub));
        assert_eq!(stub.rows[0].text, "Halt");
        assert!(stub.rows[0].rect.y > stub.rect.y);
    }

    #[test]
    fn substates_reaching_out_of_their_state_go_along() {
        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        fn node(scene: &Scene, name: &str) -> (Id, Rect) {
            let found = scene.nodes.iter().find(|n| n.rows.first().is_some_and(|r| r.text == name));
            found.map(|n| (n.id, n.rect)).unwrap()
        }
        let ((open, outline), (empty, rect)) = (node(&scene, "Open"), node(&scene, "Empty"));
        // Half out of its state, its center still inside: still a substate.
        let x = outline.right() - rect.width * 0.75;
        let bounds = doc.model().view(d).unwrap().get(empty).unwrap().bounds().unwrap();
        doc.edit("out", |tx| tx.set_bounds(d, empty, Rect { x, ..bounds })).unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        assert!(!outline.contains_rect(&node(&scene, "Empty").1));
        assert!(with_contents(doc.model(), &scene, &[open]).contains(&empty));
    }

    #[test]
    fn orthogonal_states_and_internal_transitions() {
        let (mut doc, ids) = order_system();
        let named = |model: &Model, name: &str| {
            model.elements().find(|e| e.name() == name).map(|e| e.id()).unwrap()
        };
        let (open, submitted) = (named(doc.model(), "Open"), named(doc.model(), "Submitted"));
        doc.edit("regions", |tx| {
            crate::state_edit::add_region(tx, open, false, None)?;
            crate::state_edit::add_internal_transition(tx, submitted, "retry")?;
            tx.update(submitted, |d| d.name = "Submitted".into())
        })
        .unwrap();
        let scene = build(doc.model(), ids.state_diagram, &Preview::default(), &ApproxMeasure);
        let node = |name: &str| {
            scene.nodes.iter().find(|n| n.rows.first().is_some_and(|r| r.text == name)).unwrap()
        };
        let open = node("Open");
        let Figure::State { separator: Some(name_line), regions, vertical: false, .. } =
            &open.figure
        else {
            panic!()
        };
        // One below the other, the first one including the name; the room below the name is
        // shared evenly.
        assert_eq!(regions.len(), 2);
        assert_eq!(regions[0].rect.y, open.rect.y);
        let below = open.rect.bottom() - name_line;
        assert!((regions[1].rect.y - (name_line + below / 2.0)).abs() < 0.01);
        assert_eq!(regions[1].rect.bottom(), open.rect.bottom());
        let dashed = crate::draw::figure(open)
            .into_iter()
            .filter(|p| {
                matches!(p, crate::draw::Primitive::Polyline { style: LineStyle::ShortDashed, .. })
            })
            .count();
        assert_eq!(dashed, 1, "a dashed line between the regions");
        let hit = region_line_at(&scene, Point::new(200.0, regions[1].rect.y + 1.0), 3.0);
        assert!(hit.is_some_and(|(n, index, vertical)| n.id == open.id && index == 0 && !vertical));

        // The internal transition is listed below the entry action and edits its element.
        let submitted = node("Submitted");
        assert_eq!(submitted.rows[2].text, "retry");
        assert_eq!(submitted.rows[2].role, RowRole::Member);
        assert_ne!(submitted.rows[2].element, submitted.element);
    }

    #[test]
    fn region_lines_keep_their_order_and_room() {
        let r = Rect::new(0.0, 0.0, 200.0, 100.0);
        let ids = [Id::from_u128(1), Id::from_u128(2), Id::from_u128(3)];
        let layout =
            |vertical, separators: &[f32]| Regions { vertical, separators: separators.to_vec() };
        // Lines out of order or too close move apart; missing ones share what is left.
        let shapes = region_shapes(r, 20.0, &layout(true, &[150.0, 10.0]), &ids);
        let xs: Vec<f32> = shapes.iter().map(|s| s.rect.x).collect();
        assert_eq!(xs, vec![0.0, 150.0, 170.0]);
        let shapes = region_shapes(r, 20.0, &layout(false, &[]), &ids[..2]);
        assert_eq!(shapes[1].rect.y, 60.0);
        assert_eq!(region_separators(r, &shapes, false), vec![60.0]);
        assert!(region_shapes(r, 20.0, &layout(false, &[]), &ids[..1]).is_empty());
    }

    #[test]
    fn components_nodes_and_instances() {
        let (doc, ids) = order_system();
        let model = doc.model();
        let scene = build(model, ids.component_diagram, &Preview::default(), &ApproxMeasure);
        fn node<'s>(scene: &'s Scene, name: &str) -> &'s NodeShape {
            scene.nodes.iter().find(|n| n.rows.iter().any(|r| r.text == name)).unwrap()
        }
        fn figure<'s>(scene: &'s Scene, name: &str) -> &'s Figure {
            &node(scene, name).figure
        }
        assert!(matches!(figure(&scene, "Shop"), Figure::Component { .. }));
        assert!(matches!(figure(&scene, "shop.jar"), Figure::Artifact { .. }));
        // Astah: regular names, rows from 4 below the top, the icon 6 below it.
        let shop = node(&scene, "Shop");
        let row = shop.rows.iter().find(|r| r.text == "Shop").unwrap();
        assert!(!row.bold);
        let Figure::Component { icon } = shop.figure else { unreachable!() };
        assert_eq!((icon.y - shop.rect.y, shop.rect.right() - icon.x), (6.0, 20.0));
        let labels: Vec<&str> =
            scene.edges.iter().flat_map(|e| &e.labels).map(|l| l.text.as_str()).collect();
        assert!(labels.contains(&"<<use>>") && labels.contains(&"<<manifest>>"), "{labels:?}");

        let scene = build(model, ids.deployment_diagram, &Preview::default(), &ApproxMeasure);
        assert!(matches!(figure(&scene, "AppServer"), Figure::Cube { .. }));
        // Instances show their classifier, underlined, in the figure of their kind.
        let web1 = node(&scene, "web1 : AppServer");
        assert!(matches!(web1.figure, Figure::Cube { depth: 4.0 }));
        assert!(web1.rows[0].underline);
        // An instance's row starts at the top of the cube's front face.
        assert_eq!(web1.rows[0].rect.y, web1.rect.y + 4.0);
        assert!(matches!(figure(&scene, ": Shop"), Figure::Component { .. }));
        // A node takes what is deployed on it along.
        assert_eq!(with_contents(model, &scene, &[web1.id]).len(), 2);
    }

    #[test]
    fn edges_end_on_circles_and_diamonds() {
        let r = Rect::new(0.0, 0.0, 20.0, 20.0);
        let center = r.center();
        let p = Outline::Ellipse.border_point(r, center, Point::new(100.0, 100.0));
        assert!((p.distance(center) - 10.0).abs() < 0.01, "{p:?}");
        let p = Outline::Diamond.border_point(r, center, Point::new(100.0, 10.0));
        assert!((p.x - 20.0).abs() < 0.01 && (p.y - 10.0).abs() < 0.01, "{p:?}");
        // On the diagonal the diamond's edge is closer than the circle.
        let p = Outline::Diamond.border_point(r, center, Point::new(100.0, 100.0));
        assert!((p.x - 15.0).abs() < 0.01, "{p:?}");
    }

    /// A class diagram with the classes `names`, each drawn by `tool`, side by side.
    fn class_diagram_with(
        tools: &[(crate::palette::NodeTool, &str, Point)],
    ) -> (umlcraft_model::Document, Id, Vec<(Id, Id)>) {
        let mut doc = umlcraft_model::Document::new(umlcraft_model::Model::new("M"));
        let root = doc.model().root();
        let mut made = Vec::new();
        let d = doc
            .edit("setup", |tx| {
                let d = tx.create(
                    root,
                    ElementData::new("D", ElementKind::diagram(DiagramKind::Class)),
                )?;
                for &(tool, name, at) in tools {
                    let (e, n) = crate::palette::create_node(tx, d, tool, at, name)?;
                    tx.rename(e, name)?;
                    made.push((e, n));
                }
                Ok(d)
            })
            .unwrap();
        (doc, d, made)
    }

    #[test]
    fn constraints_follow_members_and_stand_below_a_line_s_name() {
        use crate::palette::{EdgeTool, NodeTool};
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Class, "A", Point::new(40.0, 40.0)),
            (NodeTool::Class, "B", Point::new(440.0, 40.0)),
        ]);
        let [(a, na), (_, nb)] = made[..] else { panic!() };
        let mut edge = Id::generate();
        doc.edit("constrain", |tx| {
            let x = tx.create(a, ElementData::new("x", ElementKind::attribute(None)))?;
            tx.update(x, |data| data.constraints = vec!["x > 0".into(), "x < 9".into()])?;
            edge = crate::palette::connect(tx, d, EdgeTool::Association, na, nb)?;
            let association = tx.model().view(d).unwrap().get(edge).unwrap().element.unwrap();
            tx.rename(association, "link")?;
            tx.update(association, |data| data.constraints = vec!["xor".into(), "other".into()])?;
            // Constraints of a class itself are not drawn, as in Astah.
            tx.update(a, |data| data.constraints = vec!["class".into()])
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.nodes.iter().find(|n| n.id == na).unwrap();
        let texts: Vec<&str> = node.rows.iter().map(|r| r.text.as_str()).collect();
        assert!(texts.contains(&"+ x {x > 0}{x < 9}"), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("class")), "{texts:?}");
        let line = scene.edges.iter().find(|e| e.id == edge).unwrap();
        let name = line.labels.iter().find(|l| l.text == "link").unwrap();
        let rows: Vec<&EdgeLabel> =
            line.labels.iter().filter(|l| l.text.starts_with('{')).collect();
        assert_eq!(rows.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["{xor}", "{other}"]);
        // 22.64 below the name, one row height apart, centered on the middle of the line.
        assert!((rows[0].anchor.y - name.anchor.y - 22.64).abs() < 0.01);
        assert!((rows[1].anchor.y - rows[0].anchor.y - LABEL_HEIGHT).abs() < 0.01);
        let (p, q) = route::middle_segment(&line.points, false);
        let middle = (p.x + q.x) / 2.0;
        for row in &rows {
            let center = row.anchor.x + label_width(&row.text, &ApproxMeasure) / 2.0;
            assert!((center - middle).abs() < 0.01, "{center} vs {middle}");
        }

        // Hidden on the box and on the line.
        doc.edit("hide", |tx| {
            tx.update_presentation(d, na, |p| p.style.hide_attribute_constraints = true)?;
            tx.update_presentation(d, edge, |p| p.style.hide_constraints = true)
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = scene.nodes.iter().find(|n| n.id == na).unwrap();
        assert!(node.rows.iter().any(|r| r.text == "+ x"));
        let line = scene.edges.iter().find(|e| e.id == edge).unwrap();
        assert!(!line.labels.iter().any(|l| l.text.starts_with('{')));
    }

    #[test]
    fn a_line_s_constraint_labels_move_together_and_follow_the_line() {
        use crate::palette::{EdgeTool, NodeTool};
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Class, "A", Point::new(40.0, 40.0)),
            (NodeTool::Class, "B", Point::new(440.0, 40.0)),
        ]);
        let [(_, na), (_, nb)] = made[..] else { panic!() };
        let mut edge = Id::generate();
        doc.edit("constrain", |tx| {
            edge = crate::palette::connect(tx, d, EdgeTool::Association, na, nb)?;
            let association = tx.model().view(d).unwrap().get(edge).unwrap().element.unwrap();
            tx.rename(association, "link")?;
            let constraints = vec!["xor".into(), "other".into(), "third".into()];
            tx.update(association, |data| data.constraints = constraints)
        })
        .unwrap();
        let rows = |doc: &umlcraft_model::Document| {
            let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
            let line = scene.edges.iter().find(|e| e.id == edge).unwrap().clone();
            let mut rows: Vec<(usize, Point, Point)> = line
                .constraint_labels
                .iter()
                .map(|c| (c.constraint, line.labels[c.index].anchor, c.default))
                .collect();
            rows.sort_by_key(|r| r.0);
            (scene, rows)
        };
        let (scene, before) = rows(&doc);
        assert_eq!(before.len(), 3);
        // Not moved, each stands where the layout puts it.
        assert!(before.iter().all(|(_, at, default)| at.distance(*default) < 0.01));

        // Moved by hand, all of them go together, as Astah's editor moves them.
        doc.edit("move", |tx| {
            crate::edit::shift_line_constraints(tx, d, edge, Point::new(80.0, 40.0))
        })
        .unwrap();
        let (_, after) = rows(&doc);
        for i in 0..3 {
            assert!(after[i].1.distance(before[i].1.offset(80.0, 40.0)) < 0.01);
        }
        // The hit test finds it where it is drawn now.
        let p = after[1].1.offset(2.0, 5.0);
        let hit = line_constraint_at(&rows(&doc).0, p, &ApproxMeasure).expect("a hit");
        assert_eq!((hit.edge, hit.constraint), (edge, 1));
        assert!(line_constraint_at(&scene, p, &ApproxMeasure).is_none());

        // It keeps its offset when the line moves, as in Astah.
        doc.edit("node", |tx| {
            tx.update_presentation(d, nb, |p| {
                if let Shape::Node { bounds, .. } = &mut p.shape {
                    bounds.y += 100.0;
                }
            })
        })
        .unwrap();
        let (_, moved) = rows(&doc);
        assert!((moved[1].1.y - moved[1].2.y - 40.0).abs() < 0.01);
        assert!((moved[1].1.x - moved[1].2.x - 80.0).abs() < 0.01);
        assert!(moved[1].2.y > before[1].2.y + 10.0, "the default follows the line");

        // Offsets of their own, as imported from Astah, are shifted alike; moved back, no
        // offset is kept.
        doc.edit("own", |tx| {
            tx.update_presentation(d, edge, |p| {
                p.style.constraint_offsets = vec![None, Some(Point::new(80.0, 40.0)), None];
            })
        })
        .unwrap();
        doc.edit("shift", |tx| {
            crate::edit::shift_line_constraints(tx, d, edge, Point::new(-80.0, -40.0))
        })
        .unwrap();
        let view = doc.model().view(d).unwrap();
        let offsets = &view.get(edge).unwrap().style.constraint_offsets;
        assert_eq!(
            offsets,
            &[Some(Point::new(-80.0, -40.0)), None, Some(Point::new(-80.0, -40.0))]
        );
        doc.edit("back", |tx| {
            crate::edit::shift_line_constraints(tx, d, edge, Point::new(80.0, 40.0))
        })
        .unwrap();
        let view = doc.model().view(d).unwrap();
        let offsets = &view.get(edge).unwrap().style.constraint_offsets;
        assert_eq!(offsets, &[None, Some(Point::new(80.0, 40.0))]);
        // That one moved back too, no offset is kept.
        doc.edit("own", |tx| {
            tx.update_presentation(d, edge, |p| p.style.constraint_offsets.clear())
        })
        .unwrap();
        for by in [Point::new(5.0, 5.0), Point::new(-5.0, -5.0)] {
            doc.edit("shift", |tx| crate::edit::shift_line_constraints(tx, d, edge, by)).unwrap();
        }
        let view = doc.model().view(d).unwrap();
        assert!(view.get(edge).unwrap().style.constraint_offsets.is_empty());
    }

    #[test]
    fn constraints_stay_where_astah_puts_them_when_the_name_was_moved_by_hand() {
        use crate::palette::{EdgeTool, NodeTool};
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Class, "A", Point::new(40.0, 40.0)),
            (NodeTool::Class, "B", Point::new(440.0, 40.0)),
        ]);
        let [(_, na), (_, nb)] = made[..] else { panic!() };
        let mut edge = Id::generate();
        doc.edit("constrain", |tx| {
            edge = crate::palette::connect(tx, d, EdgeTool::Association, na, nb)?;
            let association = tx.model().view(d).unwrap().get(edge).unwrap().element.unwrap();
            tx.rename(association, "link")?;
            tx.update(association, |data| data.constraints = vec!["xor".into()])
        })
        .unwrap();
        let at = |doc: &umlcraft_model::Document| {
            let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
            let line = scene.edges.iter().find(|e| e.id == edge).unwrap();
            line.labels.iter().find(|l| l.text == "{xor}").unwrap().anchor
        };
        let before = at(&doc);
        // The name 40 lower, as Astah's `localMovement` keeps it: the constraint stays.
        doc.edit("name", |tx| {
            tx.update_presentation(d, edge, |p| {
                if let Shape::Edge { labels, .. } = &mut p.shape {
                    labels.name = Some(Point::new(-12.0, 41.45));
                }
            })
        })
        .unwrap();
        assert!(at(&doc).distance(before) < 0.01, "{:?} vs {before:?}", at(&doc));
    }

    #[test]
    fn an_association_class_hangs_on_a_dashed_line_from_the_middle_of_its_association() {
        use crate::palette::{EdgeTool, NodeTool};
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Class, "A", Point::new(40.0, 40.0)),
            (NodeTool::Class, "B", Point::new(440.0, 40.0)),
        ]);
        let [(_, na), (_, nb)] = made[..] else { panic!() };
        let edge = doc
            .edit("connect", |tx| {
                crate::palette::connect(tx, d, EdgeTool::AssociationClass, na, nb)
            })
            .unwrap();
        let model = doc.model();
        let association = model.view(d).unwrap().get(edge).unwrap().element.unwrap();
        let ElementKind::Association(a) = model.get(association).unwrap().kind() else { panic!() };
        let class = a.class.expect("a class");
        assert_eq!(model.association_of_class(class), Some(association));
        let (_, class_node) = model.shown_on(class)[0];
        let scene = build(model, d, &Preview::default(), &ApproxMeasure);
        let line = scene.edges.iter().find(|e| e.id == edge).unwrap();
        // The line carries the class's name.
        assert!(line.labels.iter().any(|l| l.text == model.get(class).unwrap().name()));
        let (p, q) = route::middle_segment(&line.points, false);
        let middle = Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0);
        let anchor = scene.edges.iter().find(|e| e.id == class_node).expect("the dashed line");
        assert_eq!(anchor.line, LineStyle::ShortDashed);
        assert!(anchor.fixed);
        let node = scene.nodes.iter().find(|n| n.id == class_node).unwrap();
        assert!(anchor.points[1].distance(middle) < 0.01);
        let from = anchor.points[0];
        let r = node.rect;
        let on_border = (from.y - r.y).abs() < 0.01
            || (from.y - r.bottom()).abs() < 0.01
            || (from.x - r.x).abs() < 0.01
            || (from.x - r.right()).abs() < 0.01;
        assert!(on_border, "{from:?} on {r:?}");

        // A second class for the same association is refused.
        let again =
            doc.edit("again", |tx| crate::palette::make_association_class(tx, d, edge, "X"));
        assert!(again.is_err());
        // Deleting the class leaves a plain association.
        doc.edit("delete", |tx| tx.delete(class)).unwrap();
        doc.model().check().unwrap();
        let ElementKind::Association(a) = doc.model().get(association).unwrap().kind() else {
            panic!()
        };
        assert_eq!(a.class, None);
    }

    #[test]
    fn robustness_classes_are_drawn_as_their_icons_with_the_name_below() {
        use crate::palette::NodeTool;
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Boundary, "Screen", Point::new(40.0, 40.0)),
            (NodeTool::Control, "Rules", Point::new(200.0, 40.0)),
            (NodeTool::Entity, "Record", Point::new(360.0, 40.0)),
        ]);
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        for (&(element, node), (icon, width)) in made.iter().zip([
            (HeadIcon::Boundary, 60.0),
            (HeadIcon::Control, 40.0),
            (HeadIcon::Entity, 40.0),
        ]) {
            let shape = scene.nodes.iter().find(|n| n.id == node).unwrap();
            assert!(matches!(shape.figure, Figure::Robustness(i) if i == icon));
            assert_eq!((shape.rect.width, shape.rect.height), (width, 40.0));
            let name = shape.rows.iter().find(|r| r.bold).unwrap();
            assert_eq!(name.text, doc.model().get(element).unwrap().name());
            assert!(name.rect.y >= shape.rect.bottom(), "{:?} below {:?}", name.rect, shape.rect);
            // No «stereotype» in icon notation.
            assert!(!shape.rows.iter().any(|r| r.text.starts_with("<<")));
        }
        // As a box, with its stereotype.
        let (_, node) = made[1];
        doc.edit("box", |tx| tx.update_presentation(d, node, |p| p.style.iconic = false)).unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let shape = scene.nodes.iter().find(|n| n.id == node).unwrap();
        assert!(!matches!(shape.figure, Figure::Robustness(_)));
        assert!(shape.rows.iter().any(|r| r.text == "<<control>>"));
    }

    #[test]
    fn shared_generalizations_meet_on_one_common_line() {
        use crate::palette::{EdgeTool, NodeTool};
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Class, "General", Point::new(200.0, 40.0)),
            (NodeTool::Class, "Left", Point::new(40.0, 300.0)),
            (NodeTool::Class, "Right", Point::new(360.0, 300.0)),
        ]);
        let [(_, general), (_, left), (_, right)] = made[..] else { panic!() };
        let lines = doc
            .edit("share", |tx| {
                let a = crate::palette::connect(tx, d, EdgeTool::Generalization, left, general)?;
                let b = crate::palette::connect(tx, d, EdgeTool::Generalization, right, general)?;
                crate::shared::set_style(tx, d, a, umlcraft_model::SharedStyle::Vertical)?;
                Ok([a, b])
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let general_rect = scene.nodes.iter().find(|n| n.id == general).unwrap().rect;
        let mut tips = Vec::new();
        for line in lines {
            let edge = scene.edges.iter().find(|e| e.id == line).unwrap();
            // Up from the specific element, across on the common line, up to the general one.
            assert_eq!(edge.points.len(), 4, "{:?}", edge.points);
            assert!((edge.points[1].y - edge.points[2].y).abs() < 0.01);
            tips.push(*edge.points.last().unwrap());
        }
        // One triangle: both lines end at the same point under the general element's middle.
        assert!(tips[0].distance(tips[1]) < 0.01, "{tips:?}");
        assert!((tips[0].x - general_rect.center().x).abs() < 0.01);
    }

    /// Realizations of one interface share a tree like generalizations, dashed with one
    /// triangle; a generalization to the same interface is a tree of its own.
    #[test]
    fn shared_realizations_meet_on_one_common_line() {
        use crate::palette::{EdgeTool, NodeTool};
        use umlcraft_model::SharedStyle;
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Interface, "Shape", Point::new(200.0, 40.0)),
            (NodeTool::Class, "Circle", Point::new(40.0, 300.0)),
            (NodeTool::Class, "Square", Point::new(360.0, 300.0)),
            (NodeTool::Interface, "Solid", Point::new(560.0, 200.0)),
        ]);
        let [(_, shape), (_, circle), (_, square), (_, solid)] = made[..] else { panic!() };
        let (lines, extends) = doc
            .edit("share", |tx| {
                let a = crate::palette::connect(tx, d, EdgeTool::Realization, circle, shape)?;
                let b = crate::palette::connect(tx, d, EdgeTool::Realization, square, shape)?;
                let g = crate::palette::connect(tx, d, EdgeTool::Generalization, solid, shape)?;
                crate::shared::set_style(tx, d, a, SharedStyle::Vertical)?;
                Ok(([a, b], g))
            })
            .unwrap();
        let view = doc.model().view(d).unwrap();
        // The whole group took the style, the generalization did not.
        for line in lines {
            assert_eq!(view.get(line).unwrap().style.shared, SharedStyle::Vertical);
        }
        assert!(view.get(extends).unwrap().style.shared.is_separate());
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let shape_rect = scene.nodes.iter().find(|n| n.id == shape).unwrap().rect;
        let mut tips = Vec::new();
        for line in lines {
            let edge = scene.edges.iter().find(|e| e.id == line).unwrap();
            assert_eq!(edge.points.len(), 4, "{:?}", edge.points);
            assert!((edge.points[1].y - edge.points[2].y).abs() < 0.01);
            assert_eq!(edge.line, LineStyle::ShortDashed);
            assert_eq!(edge.target_marker, EndMarker::HollowTriangle);
            tips.push(*edge.points.last().unwrap());
        }
        assert!(tips[0].distance(tips[1]) < 0.01, "{tips:?}");
        assert!((tips[0].x - shape_rect.center().x).abs() < 0.01);
        // The generalization keeps its own straight line and triangle.
        let edge = scene.edges.iter().find(|e| e.id == extends).unwrap();
        assert_eq!(edge.points.len(), 2, "{:?}", edge.points);
        assert!(tips.iter().all(|t| t.distance(edge.points[1]) > 1.0));
        // A realization's style can be chosen from any of its lines; separate lines are
        // straight again.
        doc.edit("separate", |tx| crate::shared::set_style(tx, d, lines[1], SharedStyle::Separate))
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        for line in lines {
            assert_eq!(scene.edges.iter().find(|e| e.id == line).unwrap().points.len(), 2);
        }
    }

    /// A node carries one shared tree, and a circle none: sharing the realizations of an
    /// interface makes its shared generalizations separate again (and back), and the
    /// realizations of an interface drawn as a circle refuse the style.
    #[test]
    fn a_node_has_one_shared_tree_and_a_circle_none() {
        use crate::palette::{EdgeTool, NodeTool, connect};
        use crate::shared::set_style;
        use umlcraft_model::SharedStyle;
        let (mut doc, d, made) = class_diagram_with(&[
            (NodeTool::Interface, "Shape", Point::new(300.0, 40.0)),
            (NodeTool::Class, "Circle", Point::new(40.0, 300.0)),
            (NodeTool::Class, "Square", Point::new(240.0, 300.0)),
            (NodeTool::Interface, "Solid", Point::new(440.0, 300.0)),
            (NodeTool::Interface, "Flat", Point::new(640.0, 300.0)),
        ]);
        let [(_, shape), (_, circle), (_, square), (_, solid), (_, flat)] = made[..] else {
            panic!()
        };
        let (realizations, generalizations) = doc
            .edit("connect", |tx| {
                let a = connect(tx, d, EdgeTool::Realization, circle, shape)?;
                let b = connect(tx, d, EdgeTool::Realization, square, shape)?;
                let g = connect(tx, d, EdgeTool::Generalization, solid, shape)?;
                let h = connect(tx, d, EdgeTool::Generalization, flat, shape)?;
                set_style(tx, d, g, SharedStyle::Vertical)?;
                Ok(([a, b], [g, h]))
            })
            .unwrap();
        let styles = |doc: &umlcraft_model::Document, lines: [Id; 2]| {
            let view = doc.model().view(d).unwrap();
            lines.map(|l| view.get(l).unwrap().style.shared)
        };
        assert_eq!(styles(&doc, generalizations), [SharedStyle::Vertical; 2]);
        doc.edit("share", |tx| set_style(tx, d, realizations[0], SharedStyle::Vertical)).unwrap();
        assert_eq!(styles(&doc, realizations), [SharedStyle::Vertical; 2]);
        assert_eq!(styles(&doc, generalizations), [SharedStyle::Separate; 2]);
        doc.edit("share", |tx| set_style(tx, d, generalizations[1], SharedStyle::Horizontal))
            .unwrap();
        assert_eq!(styles(&doc, generalizations), [SharedStyle::Horizontal; 2]);
        assert_eq!(styles(&doc, realizations), [SharedStyle::Separate; 2]);
        // As a circle, the interface has no triangle for its realizations to share.
        doc.edit("icon", |tx| tx.update_presentation(d, shape, |p| p.style.iconic = true)).unwrap();
        let view = doc.model().view(d).unwrap();
        assert!(!crate::shared::can_share(doc.model(), view, view.get(realizations[0]).unwrap()));
        assert!(crate::shared::can_share(doc.model(), view, view.get(generalizations[0]).unwrap()));
        let refused =
            doc.edit("share", |tx| set_style(tx, d, realizations[0], SharedStyle::Vertical));
        assert!(refused.is_err());
        assert_eq!(styles(&doc, realizations), [SharedStyle::Separate; 2]);
        // Separate is always allowed.
        doc.edit("separate", |tx| set_style(tx, d, realizations[0], SharedStyle::Separate))
            .unwrap();
    }

    /// GitHub issue #99: a name with a line break is drawn on two lines, one below the other,
    /// and the box grows for the second; the same name on one line draws as before.
    #[test]
    fn names_keep_their_line_breaks() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let kinds = [
            ElementKind::Node(Default::default()),
            ElementKind::Class(Default::default()),
            ElementKind::Component(Default::default()),
            ElementKind::Artifact(Default::default()),
            ElementKind::Package,
            ElementKind::Actor(Default::default()),
        ];
        let mut made = Vec::new();
        doc.edit("names", |tx| {
            let owner = tx.model().get(d).unwrap().owner().unwrap();
            for (i, kind) in kinds.iter().enumerate() {
                let x = 600.0 + 200.0 * i as f32;
                let mut pair = Vec::new();
                for (j, name) in ["Web server", "Web server\n(Linux VM)"].into_iter().enumerate() {
                    let e = tx.create(owner, ElementData::new(name, kind.clone()))?;
                    let y = 40.0 + 300.0 * j as f32;
                    tx.add_node(d, Some(e), Rect::new(x, y, 30.0, 20.0))?;
                    pair.push(e);
                }
                made.push(pair);
            }
            Ok(())
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let node = |e: Id| scene.nodes.iter().find(|n| n.element == Some(e)).unwrap();
        let names = |n: &NodeShape| -> Vec<(String, Rect)> {
            n.rows
                .iter()
                .filter(|r| r.role == RowRole::Name)
                .map(|r| (r.text.clone(), r.rect))
                .collect()
        };
        let h = line_height(FONT_SIZE);
        for (kind, pair) in kinds.iter().zip(&made) {
            let (one, two) = (node(pair[0]), node(pair[1]));
            let (one_names, two_names) = (names(one), names(two));
            assert_eq!(one_names.len(), 1, "{kind:?}");
            assert_eq!(one_names[0].0, "Web server", "{kind:?}");
            let texts: Vec<&str> = two_names.iter().map(|(t, _)| t.as_str()).collect();
            assert_eq!(texts, ["Web server", "(Linux VM)"], "{kind:?}");
            // The first line where the single one is, the second right below it, centered
            // the same way.
            let (first, second) = (two_names[0].1, two_names[1].1);
            assert!((first.y - two.rect.y - (one_names[0].1.y - one.rect.y)).abs() < 0.01);
            assert!((second.y - first.y - h).abs() < 0.01, "{kind:?}");
            assert!((second.center().x - first.center().x).abs() < 0.01, "{kind:?}");
            // A box grows for the second line, by a line at most (the smallest box has room to
            // spare); the actor's name stands below its figure.
            if !matches!(kind, ElementKind::Actor(_)) {
                let grown = two.rect.height - one.rect.height;
                assert!(grown > 1.0 && grown <= h + 0.01, "{kind:?}: {grown}");
                assert!(second.bottom() <= two.rect.bottom() + 0.01, "{kind:?}");
            }
            // As wide as the longer line needs, not the two side by side.
            assert!(two.rect.width <= one.rect.width + 0.01, "{kind:?}");
        }
    }

    /// GitHub issue #99: a state's name, its entry activity and a transition's label written
    /// on several lines are drawn on them; the state grows.
    #[test]
    fn state_texts_keep_their_line_breaks() {
        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let find = |doc: &umlcraft_model::Document, name: &str| {
            doc.model().elements().find(|e| e.name() == name).unwrap().id()
        };
        let submitted = find(&doc, "Submitted");
        let shipping = doc
            .model()
            .elements()
            .find(|e| matches!(e.kind(), ElementKind::Transition(p) if p.guard == "in stock"))
            .unwrap()
            .id();
        let height = |doc: &umlcraft_model::Document| {
            let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
            scene.nodes.iter().find(|n| n.element == Some(submitted)).unwrap().rect.height
        };
        let before = height(&doc);
        doc.edit("lines", |tx| {
            tx.rename(submitted, "Submitted\nby customer")?;
            tx.update(submitted, |data| {
                if let ElementKind::State(p) = &mut data.kind {
                    p.entry = "a;\nb;\nc".into();
                }
            })?;
            tx.update(shipping, |data| {
                if let ElementKind::Transition(p) = &mut data.kind {
                    p.trigger = "paid\nin full".into();
                    p.effect = "ship;\nnotify".into();
                }
            })
        })
        .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let state = scene.nodes.iter().find(|n| n.element == Some(submitted)).unwrap();
        let texts: Vec<&str> = state.rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["Submitted", "by customer", "entry / a;", "b;", "c"]);
        let Figure::State { separator: Some(line), .. } = state.figure else { panic!() };
        assert!(state.rows[1].rect.bottom() <= line && state.rows[2].rect.y >= line);
        let h = line_height(FONT_SIZE);
        for pair in state.rows.windows(2).skip(2) {
            assert!((pair[1].rect.y - pair[0].rect.y - h).abs() < 0.01);
        }
        // The state grows for one more line of the name and two more of the entry activity.
        assert!(height(&doc) > before + h, "{before} {}", height(&doc));
        assert!(state.rows.last().unwrap().rect.bottom() <= state.rect.bottom());

        // The trigger's lines, then the guard and effect's, each below the one before,
        // left-aligned with the first.
        let edge = scene.edges.iter().find(|e| e.labels.iter().any(|l| l.text == "paid")).unwrap();
        let texts: Vec<&str> = edge.labels.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["paid", "in full", "[in stock] / ship;", "notify"]);
        for pair in edge.labels.windows(2) {
            assert!((pair[1].anchor.y - pair[0].anchor.y - h).abs() < 0.01, "{texts:?}");
            assert!((pair[1].anchor.x - pair[0].anchor.x).abs() < 0.01, "{texts:?}");
        }
    }

    /// A name without a line break draws as it did before line breaks were kept.
    /// Texts written with Windows line breaks are laid out as with `\n` alone: the `\r` adds
    /// no space that would widen the lines and the box.
    #[test]
    fn crlf_lays_out_like_lf() {
        let style = Style::default();
        let bounds = Rect::new(10.0, 10.0, 20.0, 20.0);
        let lf = layout_text("Web\nserver", &style, bounds, &ApproxMeasure);
        let crlf = layout_text("Web\r\nserver", &style, bounds, &ApproxMeasure);
        assert_eq!(crlf.0, lf.0);
        assert_eq!(crlf.2, lf.2);

        let mut doc = umlcraft_model::Document::new(Model::new("m"));
        let root = doc.model().root();
        let kinds = [
            ElementKind::UseCase(Default::default()),
            ElementKind::ErEntity(Default::default()),
            ElementKind::ErAttribute(Default::default()),
        ];
        for kind in kinds {
            let [a, b] = doc
                .edit("make", |tx| {
                    let a = tx.create(root, ElementData::new("Place\norder", kind.clone()))?;
                    let b = tx.create(root, ElementData::new("Place\r\norder", kind.clone()))?;
                    Ok([a, b])
                })
                .unwrap();
            let model = doc.model();
            let layout = |id: Id| {
                let e = model.get(id).unwrap();
                let (rect, _, rows) = layout_element(
                    model,
                    e,
                    &style,
                    None,
                    Rect::new(0.0, 0.0, 10.0, 10.0),
                    None,
                    &ApproxMeasure,
                );
                (rect, rows.into_iter().map(|r| (r.text, r.rect)).collect::<Vec<_>>())
            };
            assert_eq!(layout(b), layout(a), "{:?}", model.get(a).unwrap().kind());
        }
    }

    /// A state invariant is drawn in front of the messages: a click on it selects it, not a
    /// message that passes beneath.
    #[test]
    fn a_state_invariant_is_hit_before_the_message_beneath() {
        use crate::palette::{EdgeTool, NodeTool, connect_message, create_node};
        let (mut doc, ids) = order_system();
        let interaction = doc.model().get(ids.sequence_diagram).unwrap().owner().unwrap();
        let d = doc
            .edit("diagram", |tx| {
                let kind = ElementKind::diagram(DiagramKind::Sequence);
                tx.create(interaction, ElementData::new("d", kind))
            })
            .unwrap();
        let mut lanes = Vec::new();
        for x in [40.0, 240.0, 440.0] {
            let at = Point::new(x, 40.0);
            let lane = doc
                .edit("lifeline", |tx| create_node(tx, d, NodeTool::Lifeline, at, "l"))
                .unwrap()
                .1;
            lanes.push(lane);
        }
        let slot = crate::sequence::Slot { y: 200.0, owner: interaction, index: 0 };
        let message = doc
            .edit("message", |tx| {
                connect_message(tx, d, EdgeTool::AsyncMessage, lanes[0], lanes[2], Some(slot))
            })
            .unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let middle = scene.node(lanes[1]).unwrap().rect.center().x;
        let y = scene.edge(message).unwrap().points[0].y;
        let (_, invariant) = doc
            .edit("invariant", |tx| {
                let at = Point::new(middle, y - 10.0);
                crate::sequence_edit::create_on_lifeline(tx, d, false, at, "x > 0")
            })
            .unwrap();
        doc.edit("tidy", |tx| crate::sequence_edit::tidy(tx, d)).unwrap();
        let scene = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let rect = scene.node(invariant).unwrap().rect;
        let path = scene.edge(message).unwrap().path();
        let y = path[0].y;
        // Tidying leaves the message beneath the invariant.
        assert!(rect.y < y && y < rect.bottom(), "{rect:?} at {y}");
        let p = Point::new(rect.center().x, y);
        assert_eq!(hit_test(&scene, p, 4.0), Some(invariant));
        // Beside the invariant the message is hit.
        assert_eq!(hit_test(&scene, Point::new(rect.x - 20.0, y), 4.0), Some(message));
    }

    #[test]
    fn text_lines_split_only_at_line_breaks() {
        assert_eq!(text_lines("Web server"), ["Web server"]);
        assert_eq!(text_lines("Web server\r\n(Linux VM)\n"), ["Web server", "(Linux VM)", ""]);
        assert_eq!(text_lines("a\tb\u{1}"), ["a b"]);
    }

    /// Requirements and test cases at the sizes Astah gives them, measured from its SVG of a
    /// probe made through its API (2026-12-04).
    #[test]
    fn requirements_are_sized_and_broken_as_astah_draws_them() {
        use umlcraft_model::{Document, RequirementProps, TestCaseProps};
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let cases: [(&str, &str, &str, f32, f32); 7] = [
            ("A", "", "", 115.0, 76.375),
            ("B", "A-very-long-identifier-0001", "Short", 115.0, 91.469),
            ("C", "R-2", "Supercalifragilisticexpialidociousness", 115.0, 121.656),
            (
                "D",
                "R-3",
                "one two three four five six seven eight nine ten eleven twelve thirteen",
                115.0,
                136.75,
            ),
            ("E", "R-4", "line one\nline two", 115.0, 91.469),
            ("F", "R-5", "The system shall do it.", 115.0, 106.5625),
            ("A rather long requirement name here", "R-1", "Short", 230.72, 76.375),
        ];
        let ids = doc
            .edit("make", |tx| {
                let mut ids = Vec::new();
                for (name, identifier, text, _, _) in cases {
                    let kind = ElementKind::Requirement(RequirementProps {
                        identifier: identifier.into(),
                        text: text.into(),
                    });
                    ids.push(tx.create(root, ElementData::new(name, kind))?);
                }
                for name in ["T", "A rather long test case name here"] {
                    let kind = ElementKind::TestCase(TestCaseProps { identifier: "TC-9".into() });
                    ids.push(tx.create(root, ElementData::new(name, kind))?);
                }
                Ok(ids)
            })
            .unwrap();
        let measure = crate::arial::ArialMeasure;
        let size = |id: Id| {
            let e = doc.model().get(id).unwrap();
            let bounds = Rect::new(0.0, 0.0, 10.0, 10.0);
            let (r, _, rows) = layout_requirement(e, &Style::default(), bounds, true, &measure);
            (r.size(), rows)
        };
        for (i, (name, _, _, width, height)) in cases.iter().enumerate() {
            let (s, _) = size(ids[i]);
            assert!((s.width - width).abs() < 1.0, "{name}: width {}", s.width);
            assert!((s.height - height).abs() < 0.01, "{name}: height {}", s.height);
        }
        // Where Astah breaks the lines.
        let texts = |i: usize| -> Vec<String> {
            size(ids[i]).1.into_iter().skip(2).map(|r| r.text).collect()
        };
        assert_eq!(texts(1), ["Id = A-very-long-", "identifier-0001", "text = Short"]);
        assert_eq!(
            texts(2),
            ["Id = R-2", "text =", "Supercalifragilisti", "cexpialidociousne", "ss"]
        );
        assert_eq!(texts(5), ["Id = R-5", "text = The", "system shall do", "it."]);
        // A test case keeps its compartment empty, 30 high.
        let (s, rows) = size(ids[7]);
        assert_eq!((s.width, s.height), (98.0, 68.1875));
        assert_eq!(rows.len(), 2);
        let (s, _) = size(ids[8]);
        assert!((s.width - 213.0).abs() <= 1.0, "{}", s.width);
    }

    /// Astah centers a requirement relation's stereotype right above the middle of its line, a
    /// name below it where every line's name goes (measured: baselines 2.09 above and 14.55
    /// below the middle, both centered).
    #[test]
    fn requirement_relations_show_their_stereotype_above_the_name() {
        use umlcraft_model::{DirectedProps, Document, RequirementProps, RequirementRelation};
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let (d, lines) = doc
            .edit("make", |tx| {
                let requirement = |name: &str| {
                    let props = RequirementProps::default();
                    ElementData::new(name, ElementKind::Requirement(props))
                };
                let d = tx.create(
                    root,
                    ElementData::new("R", ElementKind::diagram(DiagramKind::Requirement)),
                )?;
                let mut nodes = Vec::new();
                for (i, y) in [100.0, 300.0].into_iter().enumerate() {
                    let a = tx.create(root, requirement(&format!("A{i}")))?;
                    let b = tx.create(root, requirement(&format!("B{i}")))?;
                    let na = tx.add_node(d, Some(a), Rect::new(100.0, y, 115.0, 76.375))?;
                    let nb = tx.add_node(d, Some(b), Rect::new(400.0, y, 115.0, 76.375))?;
                    nodes.push((a, b, na, nb));
                }
                let mut lines = Vec::new();
                for (i, (a, b, na, nb)) in nodes.into_iter().enumerate() {
                    let name = if i == 0 { "" } else { "named" };
                    let props = DirectedProps { client: b, supplier: a };
                    let data = ElementData::new(name, ElementKind::Dependency(props))
                        .with_stereotype(RequirementRelation::Trace.stereotype());
                    let dependency = tx.create(root, data)?;
                    lines.push(tx.add_edge(d, Some(dependency), nb, na, vec![])?);
                }
                Ok((d, lines))
            })
            .unwrap();
        let measure = crate::arial::ArialMeasure;
        // Where Astah puts them; drawn, they keep a few pixels from the line (`labels::place`).
        let scene = build_geometry(doc.model(), d, &measure);
        let labels = |line: Id| -> Vec<(String, f32, f32)> {
            let edge = scene.edges.iter().find(|e| e.id == line).unwrap();
            edge.labels
                .iter()
                .map(|l| {
                    let middle = l.anchor.x + label_width(&l.text, &measure) / 2.0;
                    (l.text.clone(), middle, l.anchor.y)
                })
                .collect()
        };
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;
        // The line runs from x 400 to 215 at y 138.19, its middle at 307.5.
        let unnamed = labels(lines[0]);
        assert_eq!(unnamed.len(), 1, "{unnamed:?}");
        assert_eq!(unnamed[0].0, "<<trace>>");
        assert!(
            close(unnamed[0].1, 307.5) && close(unnamed[0].2, 138.1875 - LABEL_HEIGHT),
            "{unnamed:?}"
        );
        let named = labels(lines[1]);
        assert_eq!(named.len(), 2, "{named:?}");
        assert_eq!((named[0].0.as_str(), named[1].0.as_str()), ("<<trace>>", "named"));
        assert!(close(named[0].2, 338.1875 - LABEL_HEIGHT), "{named:?}");
        assert!(close(named[1].1, 307.5) && close(named[1].2, 338.1875 + 9.0 - LABEL_HEIGHT / 2.0));
    }

    #[test]
    fn spare_row_grows_classifier_downward_without_shifting_existing_rows() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        // Fit Customer to its stored content first, as `edit::apply` leaves an auto-sized box.
        let p_id = doc
            .model()
            .view(d)
            .unwrap()
            .presentations()
            .iter()
            .find(|p| p.element == Some(ids.customer))
            .unwrap()
            .id;
        doc.edit("auto", |tx| tx.update_presentation(d, p_id, |p| p.style.auto_size = true))
            .unwrap();
        let (fitted, _) = fitted_box(
            doc.model(),
            doc.model().view(d).unwrap().get(p_id).unwrap(),
            &ApproxMeasure,
        )
        .unwrap();
        doc.edit("fit", |tx| {
            let b = tx.model().view(d).unwrap().get(p_id).unwrap().bounds().unwrap();
            tx.set_bounds(d, p_id, Rect::from_origin_size(b.origin(), fitted))
        })
        .unwrap();

        let plain = build(doc.model(), d, &Preview::default(), &ApproxMeasure);
        let with_spare = build(
            doc.model(),
            d,
            &Preview { spare_row: Some((p_id, Compartment::Attributes)), ..Preview::default() },
            &ApproxMeasure,
        );
        let a = plain.node(p_id).unwrap();
        let b = with_spare.node(p_id).unwrap();
        let h = line_height(FONT_SIZE);

        // Top-left and width stay fixed; height grows downward by one row.
        assert!((b.rect.x - a.rect.x).abs() < 0.01);
        assert!((b.rect.y - a.rect.y).abs() < 0.01);
        assert!((b.rect.width - a.rect.width).abs() < 0.01);
        assert!((b.rect.height - (a.rect.height + h)).abs() < 0.01);

        // No fake empty row is inserted; every existing row stays in place.
        assert_eq!(b.rows.len(), a.rows.len());
        for (ra, rb) in a.rows.iter().zip(&b.rows) {
            assert_eq!(ra.rect, rb.rect);
        }

        // The operations separator moves down by one row, leaving clear room for `new_row`.
        let (Figure::Classifier { separators: sa, .. }, Figure::Classifier { separators: sb, .. }) =
            (&a.figure, &b.figure)
        else {
            panic!()
        };
        assert!((sb[0] - sa[0]).abs() < 0.01);
        assert!((sb[1] - (sa[1] + h)).abs() < 0.01);

        let hit_a = compartment_of(&plain, p_id, Compartment::Attributes).unwrap();
        let hit_b = compartment_of(&with_spare, p_id, Compartment::Attributes).unwrap();
        assert_eq!(hit_a.last, hit_b.last);
        assert_eq!(hit_a.new_row, hit_b.new_row);
        assert!(hit_b.new_row.bottom() + BOX_PAD_Y <= sb[1] + 0.01);
    }
}
