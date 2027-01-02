//! The diagram editor surface: paints a [`Scene`] and handles tools, selection, dragging,
//! waypoints, in-place editing and elements dropped from the model tree.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use umlcraft_model::{
    AssociationEnd, Cardinality, CardinalityMax, Color, ElementKind, Id, LineShape, Model,
    Multiplicity, Point as MPoint, Rect, Shape, SharedStyle, TypeRef,
};
use umlcraft_notation::draw::{self, Paint, Primitive};
use umlcraft_notation::er;
use umlcraft_notation::member::{self, member_text};
use umlcraft_notation::object;
use umlcraft_notation::palette::{self, EdgeTool, NodeTool, Tool};
use umlcraft_notation::route::{self, Route};
use umlcraft_notation::scene::{
    self, Compartment, CompartmentHit, EdgeHandle, EdgeShape, EndLabelHit, FONT_SIZE, Figure,
    Handle, LabelAlign, LineStyle, NodeShape, PORT_SIZE, Preview, Row, RowRole, Scene, TextMeasure,
};
use umlcraft_notation::sequence::SequenceLayout;
use umlcraft_notation::timing::Layout as TimingLayout;

use crate::align;
use crate::dark_colors;
use crate::nsd::NsdView;
use crate::workspace::{EndChange, NewItem, Workspace, member_moves};
use crate::{
    AddAttribute, AddExtensionPoint, AddLiteral, AddOperation, AddSiblingTopic, AddSubtopic,
    BringForward, BringToFront, Cancel, ChangeRelationship, ConnectAs, DeleteMember,
    DeleteSelection, EditTick, LINE_SHAPES, MakeAssociationClass, MoveMemberDown, MoveMemberUp,
    RemoveFromDiagram, ResetLabels, ResetLineEnds, SelectAll, SendBackward, SendToBack,
    SetAssociationEnd, SetLineShape, SetMemberType, SetSharedStyle, SetTimingState, Tidy,
    ToggleFold,
};

const MIN_ZOOM: f32 = 0.25;
/// Astah's shared styles of generalizations (and UmlCraft's of realizations) in menu order,
/// with their labels.
const SHARED_STYLES: [(SharedStyle, &str); 3] = [
    (SharedStyle::Separate, "menu.shared_separate"),
    (SharedStyle::Vertical, "menu.shared_vertical"),
    (SharedStyle::Horizontal, "menu.shared_horizontal"),
];
/// The fonts for diagram texts, by preference. Astah uses Java's "Dialog", which is Arial on
/// Windows; Liberation Sans and Arimo have Arial's metrics, for Linux without Arial.
const DIAGRAM_FONTS: [&str; 3] = ["Arial", "Liberation Sans", "Arimo"];
static DIAGRAM_FONT: OnceLock<SharedString> = OnceLock::new();

/// Picks the diagram font from the installed families, once at startup. False when none of
/// [`DIAGRAM_FONTS`] is installed: the text system then substitutes another font, and texts
/// are measured wider or narrower than Astah draws them.
pub fn choose_diagram_font(cx: &App) -> bool {
    let installed = cx.text_system().all_font_names();
    let found = DIAGRAM_FONTS.iter().find(|f| installed.iter().any(|i| i == *f));
    DIAGRAM_FONT.get_or_init(|| found.copied().unwrap_or(DIAGRAM_FONTS[0]).into());
    found.is_some()
}

fn diagram_font() -> SharedString {
    DIAGRAM_FONT.get().cloned().unwrap_or(DIAGRAM_FONTS[0].into())
}
/// Where GPUI puts the baseline below the top of its line, relative to the font size. It
/// centers ascent plus descent in the line: (15.09375 − 10.86328 − 2.54297) / 2 + 10.86328 =
/// 11.70703 for Arial's 1854 and 434 units per 2048 at 12 px in a line of
/// `scene::line_height(12)`. Texts are moved down to Astah's baseline (`draw::baseline`).
pub(crate) const GPUI_BASELINE: f32 = 11.70703 / 12.0;
const MAX_ZOOM: f32 = 4.0;
/// Height of a hover handle and the gap between handles, in screen pixels.
const HANDLE_SIZE: f32 = 20.0;
const HANDLE_GAP: f32 = 3.0;
/// How wide the column of handles right of a box is taken to be: the mouse keeps the handles
/// while it moves onto them.
const HANDLE_COLUMN: f32 = 120.0;
/// How far, in screen pixels, the mouse may move between press and release for a click.
const CLICK_SLOP: f32 = 6.0;
/// A top left corner (x, y) and an area (left, top, right, bottom), in canvas-local pixels.
type Corner = (f32, f32);
type Area = (f32, f32, f32, f32);
const GRID: f32 = 20.0;
/// Smallest node edge when resizing.
const MIN_NODE: f32 = 20.0;
/// How close (in screen pixels) the pointer must be to grab a handle.
const HANDLE_GRAB: f32 = 6.0;
/// How near, in screen pixels, the pointer must come to a line or figure to hit it.
const HIT_TOLERANCE: f32 = 4.0;

/// Snaps a logical coordinate or distance to half the grid.
fn snap(v: f32) -> f32 {
    (v / GRID * 2.0).round() * GRID / 2.0
}

fn snap_point(p: MPoint) -> MPoint {
    MPoint::new(snap(p.x), snap(p.y))
}

/// The pan along one axis that keeps content from `lo` to `hi` (logical) in a view `view`
/// pixels long at `zoom`: at least a quarter of the view, or all of the content if it is
/// shorter, stays inside the view.
fn keep_axis(pan: f32, zoom: f32, view: f32, lo: f32, hi: f32) -> f32 {
    let keep = ((hi - lo) * zoom).clamp(0.0, view / 4.0);
    let (least, most) = (keep - hi * zoom, view - keep - lo * zoom);
    if least <= most { pan.clamp(least, most) } else { pan }
}

/// One end of an association as the context menu shows it.
struct EndEntry {
    /// The end's index in the association.
    index: usize,
    label: String,
    end: AssociationEnd,
}

/// The association `edge` shows, with a menu label for each end: the participant's name and its
/// role, if any. The end drawn nearer to `click` comes first and is marked as the clicked one,
/// so that a change made from the menu lands where the user clicked.
fn association_ends(
    model: &Model,
    diagram: Option<Id>,
    edge: &EdgeShape,
    click: Option<MPoint>,
) -> Option<(Id, Vec<EndEntry>)> {
    let view = model.view(diagram?)?;
    let presentation = view.get(edge.id)?;
    let element = presentation.element?;
    let ElementKind::Association(p) = model.get(element)?.kind() else { return None };
    let Shape::Edge { source, target, .. } = &presentation.shape else { return None };
    let mut ends: Vec<EndEntry> = p
        .ends
        .iter()
        .enumerate()
        .map(|(index, end)| {
            let name = model.get(end.participant).map(|e| e.name().to_owned()).unwrap_or_default();
            let label = if end.role.is_empty() { name } else { format!("{name} ({})", end.role) };
            EndEntry { index, label, end: end.clone() }
        })
        .collect();
    if let Some(click) = click {
        let [from, to] = edge.node_tips;
        let near_target = click.distance(to) < click.distance(from);
        let node = if near_target { *target } else { *source };
        let participant = view.get(node).and_then(|n| n.element);
        // A reflexive association has the same participant at both ends: the line's own end
        // then decides, as the source shows the first end.
        let near = match p.ends.iter().position(|e| Some(e.participant) == participant) {
            Some(i) if p.ends[0].participant != p.ends[1].participant => i,
            _ => usize::from(near_target),
        };
        ends.swap(0, near);
        ends[0].label = t!("menu.clicked_end", end = ends[0].label).to_string();
    }
    Some((element, ends))
}

/// The choices of one submenu for an end: label, whether the end has it, the change.
type EndChoices = fn(&AssociationEnd) -> Vec<(String, bool, EndChange)>;

fn navigability_choices(end: &AssociationEnd) -> Vec<(String, bool, EndChange)> {
    crate::labels::NAVIGABILITIES
        .into_iter()
        .map(|(n, key)| (t!(key).to_string(), end.navigability == n, EndChange::Navigability(n)))
        .collect()
}

fn aggregation_choices(end: &AssociationEnd) -> Vec<(String, bool, EndChange)> {
    crate::labels::AGGREGATIONS
        .into_iter()
        .map(|(a, key)| (t!(key).to_string(), end.aggregation == a, EndChange::Aggregation(a)))
        .collect()
}

fn multiplicity_choices(end: &AssociationEnd) -> Vec<(String, bool, EndChange)> {
    [
        None,
        Some(Multiplicity::OPTIONAL),
        Some(Multiplicity::ONE),
        Some(Multiplicity::MANY),
        Some(Multiplicity::ONE_OR_MORE),
    ]
    .into_iter()
    .map(|m| {
        let label = m.map_or_else(|| t!("menu.unspecified").to_string(), |m| m.to_string());
        (label, end.multiplicity == m, EndChange::Multiplicity(m))
    })
    .collect()
}

/// The cardinalities the context menu offers for an ER participation that shows `shown`,
/// written as `reading` writes them: as ratios the maximum alone (`1`, `n`, `m`, and the shown
/// one's letter if it is another, such as `q`), which keeps the minimum.
fn cardinality_choices(
    shown: Option<Cardinality>,
    reading: er::CardinalityReading,
) -> Vec<(String, bool, Option<Cardinality>)> {
    let offered: Vec<_> = match reading {
        er::CardinalityReading::Ratios => {
            let other_letter = shown.map(|s| s.max).filter(|max| {
                max.is_many() && ![CardinalityMax::N, CardinalityMax::M].contains(max)
            });
            [CardinalityMax::Count(1), CardinalityMax::N, CardinalityMax::M]
                .into_iter()
                .chain(other_letter)
                .map(|max| {
                    let c = Cardinality::with_ratio(shown, max);
                    (c.ratio(), shown.is_some_and(|s| s.max == max), Some(c))
                })
                .collect()
        }
        _ => [
            Cardinality::ZERO_ONE,
            Cardinality::ONE_ONE,
            Cardinality::ZERO_MANY,
            Cardinality::ONE_MANY,
        ]
        .into_iter()
        .map(|c| (reading.text(c), shown == Some(c), Some(c)))
        .collect(),
    };
    let unspecified = (t!("menu.unspecified").to_string(), shown.is_none(), None);
    std::iter::once(unspecified).chain(offered).collect()
}

/// Astah's submenus for an association: navigability, aggregation and multiplicity, each with
/// a section per end.
fn association_menu(
    menu: PopupMenu,
    association: Id,
    ends: Vec<EndEntry>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let ends = Rc::new(ends);
    let submenus: [(&str, EndChoices); 3] = [
        ("menu.navigability", navigability_choices),
        ("menu.aggregation", aggregation_choices),
        ("menu.multiplicity", multiplicity_choices),
    ];
    submenus.into_iter().fold(menu, |menu, (title, choices)| {
        let ends = ends.clone();
        menu.submenu(t!(title), window, cx, move |menu, _, _| {
            ends.iter().enumerate().fold(menu, |mut menu, (i, entry)| {
                if i > 0 {
                    menu = menu.separator();
                }
                menu = menu.label(entry.label.clone());
                choices(&entry.end).into_iter().fold(menu, |menu, (label, checked, change)| {
                    let action = SetAssociationEnd { association, end: entry.index, change };
                    menu.menu_with_check(label, checked, Box::new(action))
                })
            })
        })
    })
}

/// Where a lifeline's line runs: its x, top and bottom; `None` for other nodes.
fn lifeline_end(node: &NodeShape) -> Option<(f32, f32, f32)> {
    match node.figure {
        Figure::Lifeline { head, line: (top, bottom), .. } => Some((head.center().x, top, bottom)),
        _ => None,
    }
}

/// The types the "Type" submenu offers for an attribute or operation `member`: basic types,
/// then the model's classes, interfaces, enumerations and data types by name (a `None` between
/// them), each with whether the member has it.
fn member_types(model: &Model, member: Id) -> Option<Vec<Option<(String, TypeRef, bool)>>> {
    let (current, operation) = match model.get(member)?.kind() {
        ElementKind::Attribute(p) => (p.type_ref.clone(), false),
        ElementKind::Operation(p) => (p.return_type.clone(), true),
        _ => return None,
    };
    let entry = |label: String, type_ref: TypeRef| {
        let checked = current.as_ref() == Some(&type_ref);
        Some((label, type_ref, checked))
    };
    let basic = member::basic_types(model, operation);
    let mut types: Vec<_> =
        basic.iter().map(|name| entry(name.clone(), member::resolve_type(model, name))).collect();
    let mut own: Vec<(String, Id)> = model
        .elements()
        .filter(|e| {
            matches!(
                e.kind(),
                ElementKind::Class(_)
                    | ElementKind::Interface(_)
                    | ElementKind::Enumeration(_)
                    | ElementKind::DataType(_)
            )
        })
        .filter(|e| !e.name().is_empty() && !basic.iter().any(|b| b == e.name()))
        .map(|e| (e.name().to_owned(), e.id()))
        .collect();
    own.sort();
    if !own.is_empty() {
        types.push(None);
        types.extend(own.into_iter().map(|(name, id)| entry(name, TypeRef::Element(id))));
    }
    Some(types)
}

/// The context menu's entry that deletes a member of kind `kind`, if it is one.
fn delete_member_key(kind: &ElementKind) -> Option<&'static str> {
    match kind {
        ElementKind::Attribute(_) => Some("menu.delete_attribute"),
        ElementKind::Operation(_) => Some("menu.delete_operation"),
        ElementKind::EnumerationLiteral => Some("menu.delete_literal"),
        _ => None,
    }
}

/// An element dragged from the model tree.
#[derive(Clone)]
pub struct DraggedElement {
    pub id: Id,
    pub label: SharedString,
}

impl Render for DraggedElement {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .text_sm()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .child(self.label.clone())
    }
}

#[derive(Clone)]
enum Drag {
    /// Moving the selected nodes; `start` is the logical grab point. `reselect` is a node that
    /// was already part of a multi-selection: a click without movement selects just it.
    /// `moved` is the selection with the contents of its containers, taken from the scene as it
    /// was before the drag, so nodes a container passes over are not picked up.
    /// `align` is what the nodes may line up with (none when that is switched off), `guides`
    /// the lines showing what they line up with now.
    Move {
        start: MPoint,
        dx: f32,
        dy: f32,
        reselect: Option<Id>,
        moved: Vec<Id>,
        align: Option<align::Targets>,
        guides: Vec<[MPoint; 2]>,
    },
    Resize {
        presentation: Id,
        handle: Handle,
        original: Rect,
        start: MPoint,
        rect: Rect,
    },
    /// Dragging a grip of an edge, `original` as drawn when the drag started.
    Waypoint {
        handle: EdgeHandle,
        original: Rc<EdgeShape>,
        current: MPoint,
    },
    RubberBand {
        start: MPoint,
        current: MPoint,
        extend: bool,
    },
    /// Drawing a new connection from `source`. Survives a click on the source itself, so both
    /// drag-and-drop and click-click work.
    Connect {
        source: Id,
        start: MPoint,
        current: MPoint,
    },
    /// Dragging a message or fragment of a sequence diagram up or down to another place.
    Reorder {
        element: Id,
        start: MPoint,
        current: MPoint,
    },
    /// Dragging the label of a sequence message; `origin` is its top left corner at the start.
    MessageLabel {
        message: Id,
        origin: MPoint,
        start: MPoint,
        current: MPoint,
    },
    /// Dragging the label of the duration or time constraint `constraint`.
    ConstraintLabel {
        constraint: Id,
        start: MPoint,
        current: MPoint,
    },
    /// Dragging a constraint label of the line `edge`, which takes the line's other constraint
    /// labels along, as in Astah.
    LineConstraint {
        edge: Id,
        start: MPoint,
        current: MPoint,
    },
    /// Dragging the «include» or «extend» of `edge`; `origin` is its top left corner at the
    /// start, `middle` the middle of the line.
    KeywordLabel {
        edge: Id,
        origin: MPoint,
        middle: MPoint,
        start: MPoint,
        current: MPoint,
    },
    /// Dragging line `index` between the regions of the orthogonal state `presentation`, drawn
    /// at `state`; `vertical` lines move sideways.
    RegionLine {
        presentation: Id,
        index: usize,
        state: Rect,
        vertical: bool,
        current: MPoint,
    },
    Pan {
        last: Point<Pixels>,
    },
    /// The right button held since `start`: moving it pans, releasing it where it was pressed
    /// opens the context menu there.
    RightPan {
        start: Point<Pixels>,
        last: Point<Pixels>,
        panning: bool,
    },
    /// Drawing a free line from `start`.
    FreeLine {
        start: MPoint,
        current: MPoint,
    },
    /// Dragging end `end` (0 start, 1 end) of the free line `line`.
    LineEnd {
        line: Id,
        end: usize,
        current: MPoint,
    },
    /// Dragging the open end of the found or lost message `message`, at height `y` beside the
    /// lifeline at `x`.
    Gate {
        message: Id,
        x: f32,
        y: f32,
        current: MPoint,
    },
    /// Dragging the end of the lifeline `presentation`, whose line runs down from `top` at `x`.
    LifelineEnd {
        presentation: Id,
        x: f32,
        top: f32,
        current: MPoint,
    },
    /// Drawing a line from a hover handle of `source`, or a message from its lifeline.
    HandleLine {
        source: Id,
        start: MPoint,
        current: MPoint,
        message: bool,
    },
    /// Timing diagrams: drawing a message (to the lane where it ends) or a duration constraint
    /// (along the lane) with `tool` from `start` on the lane `lane`. Survives a click, so that
    /// a second click can end it.
    TimingLine {
        tool: EdgeTool,
        lane: Id,
        start: MPoint,
        current: MPoint,
    },
}

/// What the context menu offers on a timing diagram, from where it was opened.
struct TimingMenu {
    /// The tick whose interval was clicked; none past the axis, where a tick is added.
    tick: Option<usize>,
    ticks: usize,
    /// On a lane, right of the first tick: the lifeline, its states, which one it is in at
    /// that tick and whether it changes there.
    cell: Option<TimingCell>,
}

struct TimingCell {
    lifeline: Id,
    tick: u32,
    states: Vec<String>,
    current: Option<u32>,
    changes: bool,
}

enum Editor {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

/// Text being edited in place, over the row it replaces.
/// How the text under the in-place editor is drawn, so the editor matches it.
#[derive(Clone, Copy)]
struct EditStyle {
    size: f32,
    bold: bool,
    italic: bool,
    align: LabelAlign,
    color: Option<Color>,
    node_fill: Option<Color>,
}

impl Default for EditStyle {
    fn default() -> Self {
        Self {
            size: FONT_SIZE,
            bold: false,
            italic: false,
            align: LabelAlign::Left,
            color: None,
            node_fill: None,
        }
    }
}

struct InlineEdit {
    /// The diagram active when the editing began: what is typed is written back there, even
    /// if another diagram is shown by then.
    diagram: Option<Id>,
    /// The element edited; for a free text, its presentation.
    element: Id,
    /// For a slot row: the object whose slot for the attribute `element` is edited.
    slot_of: Option<Id>,
    /// `element` is a free text's presentation.
    free_text: bool,
    /// Logical rectangle of the edited text.
    rect: Rect,
    /// Typography of the drawn row this editor replaces.
    style: EditStyle,
    /// The text the editor opened with; committing it unchanged changes nothing.
    original: String,
    /// A member not made yet: the text becomes one on committing.
    new_member: Option<NewMember>,
    /// An association end of `element`, by index, whose role (or, if true, multiplicity) is
    /// edited, with how the diagram wrote ER cardinalities when the editing began: the text
    /// is read that way even if the diagram's reading changes before it is written back.
    end: Option<(usize, bool, er::CardinalityReading)>,
    /// A requirement's identifier (`RowRole::RequirementId`) or text (`RequirementText`)
    /// typed in its row.
    requirement: Option<RowRole>,
    /// A cell of a CRUD matrix: `element` is its data, `slot_of` its function.
    crud: bool,
    editor: Editor,
    _subscription: Subscription,
}

/// Where a member typed into an empty row goes.
#[derive(Clone, Copy)]
struct NewMember {
    /// The classifier's box and the classifier.
    node: Id,
    owner: Id,
    compartment: Compartment,
    /// The member it follows; none puts it at the end.
    after: Option<Id>,
}

/// What a handle beside the node under the mouse does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum HoverHandle {
    /// Dragged to another node, draws a line to it.
    Connect,
    /// Opens an empty row for a new member at the end of the compartment.
    AddMember(Compartment),
    /// Dragged to a lifeline, draws a message from `lifeline` at the height `y`.
    Message { lifeline: Id, y: f32 },
}

/// The node under the mouse and the handles it shows beside it.
#[derive(Clone, Debug, PartialEq)]
struct Hover {
    node: Id,
    handles: Vec<HoverHandle>,
}

/// A line dragged from a handle onto a node it can reach in several ways: the menu offering
/// them, at `position` (window pixels), built on the next render.
struct Offer {
    source: Id,
    target: Id,
    start: MPoint,
    end: MPoint,
    tools: Vec<EdgeTool>,
    position: Point<Pixels>,
    menu: Option<(Entity<PopupMenu>, Subscription)>,
}

/// How far the pointer may move with the right button down before it pans instead of
/// opening the context menu on release.
const RIGHT_PAN_SLOP: f32 = 4.0;

pub struct DiagramCanvas {
    workspace: Entity<Workspace>,
    focus_handle: FocusHandle,
    zoom: f32,
    /// Screen offset of the logical origin, relative to the canvas bounds.
    pan: MPoint,
    /// Zoom and pan of diagrams that are not active right now.
    viewports: HashMap<Id, (f32, MPoint)>,
    shown_diagram: Option<Id>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The corner radius of the card the canvas fills; background and grid keep inside the
    /// corners.
    pub corner_radius: f32,
    /// A diagram shown for the first time waits for the layout to know where its origin goes.
    home_pending: bool,
    /// A rectangle (diagram units) to bring into view once the canvas is drawn ([`Self::reveal`]).
    reveal_pending: Option<Rect>,
    /// The scene as last painted; mouse handling works on what the user sees.
    scene: Rc<Scene>,
    drag: Option<Drag>,
    /// The swimlanes as they stood when a drag began, before the preview moved any; how far a
    /// lane may go and where it lands are measured from there.
    lanes_at_start: Option<Vec<(Id, Rect)>>,
    /// Where the last right click went, for the context menu.
    right_click: Option<MPoint>,
    /// The context menu, from the release of a right click until it closes.
    menu_at: Option<crate::shell::MenuAt>,
    /// The member row the last right click hit, for the context menu.
    right_member: Option<Id>,
    editing: Option<InlineEdit>,
    /// An element whose row is edited inline once the next scene shows it.
    edit_when_drawn: Option<Id>,
    /// The next editor opens with its text selected.
    select_when_drawn: bool,
    /// A compartment of a box (its presentation) that gets an empty row for the next member
    /// once the next scene shows the one just added.
    new_member_when_drawn: Option<(Id, Compartment)>,
    /// How the diagram is drawn beyond what it stores (settings).
    pub display: Display,
    /// Moved nodes line up with the others when they come close (settings).
    pub align_to_nodes: bool,
    /// The hand: the left button moves the view instead of selecting and drawing.
    pub hand: bool,
    /// What the scene was built from: revision, diagram, display settings and locale. Without a
    /// drag the scene is only built again when one of them changes, not on every pan, zoom or
    /// caret blink.
    scene_key: Option<(u64, Id, Display, String)>,
    /// The node under the mouse with its handles (Select tool, nothing dragged or edited).
    hover: Option<Hover>,
    /// The kinds of line a line dragged from a handle can become.
    offer: Option<Offer>,
    /// The editor of the structogram shown, if one is: the canvas paints it and hands it the
    /// mouse and the commands instead of drawing a diagram.
    structogram: Option<(Id, Entity<NsdView>)>,
    _structogram_watch: Option<Subscription>,
    /// Where the parts of the timing diagram shown are, measured as the scene was.
    timing: Option<Rc<TimingLayout>>,
    /// The pictures of the diagram shown, rasterized at the size drawn.
    images: Rc<std::cell::RefCell<crate::images::Images>>,
}

/// Space between the canvas's corner and a structogram, at 100 % and when fitted.
const STRUCTOGRAM_MARGIN: f32 = 20.0;

thread_local! {
    /// Widths measured by [`FontMeasure`], by font size and boldness, then text: shaping is the
    /// expensive part of building a scene, and the texts stay the same from frame to frame.
    /// Looking a text up needs no copy of it.
    static MEASURED: RefCell<HashMap<(u32, bool), HashMap<String, f32>>> =
        RefCell::new(HashMap::new());
}

/// Measured widths kept at most, so that typing in long texts cannot fill the memory.
const MAX_MEASURED: usize = 50_000;

/// How diagrams are drawn beyond what they store: the user's settings.
pub use umlcraft_notation::scene::{Display, Displayed};

/// Measures text with the window's font system, at 100 % zoom.
pub struct FontMeasure<'a> {
    window: &'a Window,
    family: SharedString,
}

impl<'a> FontMeasure<'a> {
    /// Measures in the diagram font, for drawing as `display` says.
    pub fn new(window: &'a Window, display: Display) -> Displayed<Self> {
        Displayed { measure: Self { window, family: diagram_font() }, display }
    }
}

impl TextMeasure for FontMeasure<'_> {
    fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let font_key = (font_size.to_bits(), bold);
        let cached =
            MEASURED.with(|m| m.borrow().get(&font_key).and_then(|t| t.get(text)).copied());
        if let Some(width) = cached {
            return width;
        }
        let mut f = font(self.family.clone());
        if bold {
            f = f.bold();
        }
        let run = TextRun { len: text.len(), font: f, ..Default::default() };
        let line = self.window.text_system().shape_line(
            text.to_owned().into(),
            px(font_size),
            &[run],
            None,
        );
        let width = f32::from(line.width());
        MEASURED.with(|m| {
            let mut m = m.borrow_mut();
            if m.values().map(HashMap::len).sum::<usize>() >= MAX_MEASURED {
                m.clear();
            }
            m.entry(font_key).or_default().insert(text.to_owned(), width);
        });
        width
    }
}

/// Measures text with the app's font system by adding up the advances of the characters, as
/// Java does without kerning. It needs no window, so the workspace keeps one for sizing boxes.
pub struct AppMeasure {
    text: Arc<TextSystem>,
    regular: FontId,
    bold: FontId,
}

impl AppMeasure {
    /// Measures for drawing as `display` says.
    pub fn new(cx: &App, display: Display) -> Displayed<Self> {
        let text = cx.text_system().clone();
        let regular = text.resolve_font(&font(diagram_font()));
        let bold = text.resolve_font(&font(diagram_font()).bold());
        Displayed { measure: Self { text, regular, bold }, display }
    }
}

// The SQL import lays out its diagram on another thread, measuring with the app's fonts.
const _: fn() = || {
    fn on_any_thread<T: Send + 'static>() {}
    on_any_thread::<AppMeasure>();
};

impl TextMeasure for AppMeasure {
    fn width(&self, text: &str, font_size: f32, bold: bool) -> f32 {
        let font = if bold { self.bold } else { self.regular };
        let advance =
            |c| self.text.advance(font, px(font_size), c).map_or(0.0, |s| f32::from(s.width));
        text.chars().map(advance).sum()
    }
}

impl DiagramCanvas {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        cx.observe(&workspace, |this, _, cx| {
            this.commit_if_switched(cx);
            cx.notify();
        })
        .detach();
        Self {
            workspace,
            focus_handle: cx.focus_handle(),
            zoom: 1.0,
            pan: MPoint::new(0.0, 0.0),
            viewports: HashMap::new(),
            shown_diagram: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
            corner_radius: 0.0,
            home_pending: false,
            reveal_pending: None,
            lanes_at_start: None,
            scene: Rc::new(Scene::empty()),
            drag: None,
            right_click: None,
            menu_at: None,
            right_member: None,
            editing: None,
            edit_when_drawn: None,
            select_when_drawn: false,
            new_member_when_drawn: None,
            display: Display::default(),
            align_to_nodes: true,
            hand: false,
            scene_key: None,
            hover: None,
            offer: None,
            structogram: None,
            _structogram_watch: None,
            timing: None,
            images: Rc::default(),
        }
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Shows the structogram `editor` edits (`id`) while it is the active diagram.
    pub fn show_structogram(
        &mut self,
        editor: Option<(Id, Entity<NsdView>)>,
        cx: &mut Context<Self>,
    ) {
        if self.structogram.as_ref().map(|(id, _)| *id) == editor.as_ref().map(|(id, _)| *id) {
            return;
        }
        self._structogram_watch =
            editor.as_ref().map(|(_, e)| cx.observe(e, |_, _, cx| cx.notify()));
        self.structogram = editor;
        cx.notify();
    }

    /// The editor of the structogram shown, if a structogram is shown.
    fn shown_structogram(&self) -> Option<Entity<NsdView>> {
        self.structogram
            .as_ref()
            .filter(|(id, _)| Some(*id) == self.shown_diagram)
            .map(|(_, e)| e.clone())
    }

    /// A window position in a structogram's whole pixels.
    fn structogram_px(&self, position: Point<Pixels>) -> (i32, i32) {
        let p = self.to_logical(position);
        (p.x.floor() as i32, p.y.floor() as i32)
    }

    /// The whole canvas, relative to itself.
    fn view_area(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), self.bounds.get().size)
    }

    /// The pan at 100 %: the diagram's origin at the top left of the canvas, a
    /// structogram's a margin into it.
    fn home(&self) -> MPoint {
        let origin = self.view_area().origin;
        let margin = if self.shown_structogram().is_some() { STRUCTOGRAM_MARGIN } else { 0.0 };
        MPoint::new(f32::from(origin.x) + margin, f32::from(origin.y) + margin)
    }

    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.zoom = 1.0;
        self.pan = self.home();
        cx.notify();
    }

    /// Zooms by `factor`, keeping the center of the canvas fixed.
    pub fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        let center = self.view_area().center() + self.bounds.get().origin;
        self.zoom_at(center, factor, cx);
        cx.notify();
    }

    /// What the canvas shows, in diagram units: the structogram shown, else the diagram's
    /// scene; and whether it is a structogram.
    fn content_rect(&self, cx: &App) -> Option<(Rect, bool)> {
        match self.shown_structogram() {
            Some(e) => {
                let (width, height) = e.read(cx).size();
                Some((Rect::new(0.0, 0.0, width, height), true))
            }
            None => self.scene.bounds().map(|r| (r, false)),
        }
    }

    /// Fits the whole diagram into the canvas (at most 150 %).
    pub fn zoom_to_fit(&mut self, cx: &mut Context<Self>) {
        let area = self.view_area();
        let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
        let content = self.content_rect(cx);
        let Some((content, structogram)) = content.filter(|_| w > 0.0 && h > 0.0) else { return };
        let margin = if structogram { STRUCTOGRAM_MARGIN } else { 40.0 };
        let fit_w = (w - 2.0 * margin) / content.width.max(1.0);
        let fit_h = (h - 2.0 * margin) / content.height.max(1.0);
        self.zoom = fit_w.min(fit_h).clamp(MIN_ZOOM, 1.5);
        let c = content.center();
        let center = area.center();
        self.pan = MPoint::new(
            f32::from(center.x) - c.x * self.zoom,
            f32::from(center.y) - c.y * self.zoom,
        );
        cx.notify();
    }

    /// Brings `rect` (diagram units) into view when the canvas is drawn next, after a diagram
    /// it opens has its zoom and pan: centered, unless it is wholly visible already.
    pub fn reveal(&mut self, rect: Rect, cx: &mut Context<Self>) {
        self.reveal_pending = Some(rect);
        cx.notify();
    }

    fn pan_to(&mut self, rect: Rect) {
        let area = self.view_area();
        let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
        let (left, top) = (
            (f32::from(area.origin.x) - self.pan.x) / self.zoom,
            (f32::from(area.origin.y) - self.pan.y) / self.zoom,
        );
        let inside = rect.x >= left
            && rect.y >= top
            && rect.x + rect.width <= left + w / self.zoom
            && rect.y + rect.height <= top + h / self.zoom;
        if inside {
            return;
        }
        let c = rect.center();
        let center = area.center();
        self.pan = MPoint::new(
            f32::from(center.x) - c.x * self.zoom,
            f32::from(center.y) - c.y * self.zoom,
        );
    }

    /// The middle of the view, in diagram units.
    pub fn view_center(&self) -> MPoint {
        snap_point(self.to_logical(self.view_area().center() + self.bounds.get().origin))
    }

    /// Where a paste lands: under the pointer if it is over the canvas, else the view center.
    pub fn paste_position(&self, window: &Window) -> MPoint {
        let mouse = window.mouse_position();
        if self.bounds.get().contains(&mouse) {
            return snap_point(self.to_logical(mouse));
        }
        self.view_center()
    }

    fn zoom_at(&mut self, screen: Point<Pixels>, factor: f32, cx: &App) {
        let anchor = self.to_logical(screen);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let local = self.local(screen);
        self.pan = MPoint::new(local.x - anchor.x * self.zoom, local.y - anchor.y * self.zoom);
        self.keep_in_view(cx);
    }

    /// Keeps the diagram in view: scrolling and panning stop where a quarter of the view,
    /// or all of the diagram if it is smaller, still shows it, so that it cannot get lost.
    fn keep_in_view(&mut self, cx: &App) {
        let area = self.view_area();
        let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
        let Some((content, _)) = self.content_rect(cx) else { return };
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.pan = MPoint::new(
            keep_axis(self.pan.x, self.zoom, w, content.x, content.right()),
            keep_axis(self.pan.y, self.zoom, h, content.y, content.bottom()),
        );
    }

    fn local(&self, screen: Point<Pixels>) -> MPoint {
        let origin = self.bounds.get().origin;
        MPoint::new(f32::from(screen.x - origin.x), f32::from(screen.y - origin.y))
    }

    fn to_logical(&self, screen: Point<Pixels>) -> MPoint {
        Transform { origin: self.bounds.get().origin, pan: self.pan, zoom: self.zoom }
            .to_logical(screen)
    }

    /// [`HIT_TOLERANCE`] in diagram units at the current zoom.
    fn hit_tolerance(&self) -> f32 {
        HIT_TOLERANCE / self.zoom
    }

    /// Forgets everything about the document shown, when another one replaces it: the same file
    /// opened again has the same ids and revision 0, so neither the scene's key nor the
    /// diagram shown would notice.
    pub fn forget_document(&mut self, cx: &mut Context<Self>) {
        self.viewports.clear();
        self.shown_diagram = None;
        self.scene_key = None;
        self.scene = Rc::new(Scene::empty());
        self.drag = None;
        self.lanes_at_start = None;
        self.editing = None;
        self.edit_when_drawn = None;
        self.select_when_drawn = false;
        self.new_member_when_drawn = None;
        self.right_click = None;
        self.right_member = None;
        self.menu_at = None;
        self.hover = None;
        self.offer = None;
        self.structogram = None;
        self._structogram_watch = None;
        self.timing = None;
        cx.notify();
    }

    /// Keeps a separate zoom and pan per diagram.
    fn switch_viewport(&mut self, diagram: Option<Id>, cx: &mut Context<Self>) {
        if diagram == self.shown_diagram {
            return;
        }
        // Normally done already when the workspace changed.
        self.commit_if_switched(cx);
        if let Some(old) = self.shown_diagram {
            self.viewports.insert(old, (self.zoom, self.pan));
        }
        let stored = diagram.and_then(|d| self.viewports.get(&d).copied());
        self.home_pending = stored.is_none();
        // First, so that the home knows whether a structogram is shown.
        self.shown_diagram = diagram;
        (self.zoom, self.pan) = stored.unwrap_or((1.0, self.home()));
        self.drag = None;
        self.editing = None;
        self.new_member_when_drawn = None;
    }

    fn preview(&self) -> Preview {
        let spare_row = self.spare_row();
        let preview = self.drag_preview();
        Preview { spare_row, ..preview }
    }

    /// The compartment a member is typed into, which needs a row of its own while it is.
    fn spare_row(&self) -> Option<(Id, Compartment)> {
        self.editing
            .as_ref()
            .and_then(|e| e.new_member)
            .map(|n| (n.node, n.compartment))
            .or(self.new_member_when_drawn)
    }

    fn drag_preview(&self) -> Preview {
        match &self.drag {
            Some(Drag::Move { dx, dy, moved, .. }) => Preview {
                moved: moved.iter().copied().collect(),
                dx: *dx,
                dy: *dy,
                ..Preview::default()
            },
            Some(Drag::Resize { presentation, rect, .. }) => {
                Preview { resized: Some((*presentation, *rect)), ..Preview::default() }
            }
            Some(Drag::Waypoint { handle, original, current }) => Preview {
                route: Some((original.id, scene::drag_handle(original, *handle, *current))),
                ..Preview::default()
            },
            Some(Drag::LineEnd { line, end, current }) => {
                Preview { line_end: Some((*line, *end, *current)), ..Preview::default() }
            }
            _ => Preview::default(),
        }
    }

    /// What the nodes `moved` may line up with while dragged: the other nodes, without diagram
    /// frames. None when lining up is switched off, and on sequence diagrams, which place
    /// their parts themselves.
    fn align_targets(&self, moved: &[Id]) -> Option<align::Targets> {
        if !self.align_to_nodes || self.scene.sequence.is_some() {
            return None;
        }
        let nodes =
            || self.scene.nodes.iter().filter(|n| !matches!(n.figure, Figure::Frame { .. }));
        let others = nodes().filter(|n| !moved.contains(&n.id)).map(|n| n.rect).collect();
        align::Targets::new(nodes().filter(|n| moved.contains(&n.id)).map(|n| n.rect), others)
    }

    /// The node under `p` for connecting. Fragment frames and swimlanes only count at their
    /// border, so messages and flows can be drawn between what lies inside them.
    fn node_at(&self, p: MPoint) -> Option<Id> {
        let tolerance = self.hit_tolerance();
        self.scene
            .nodes
            .iter()
            .rev()
            .find(|n| match n.figure {
                Figure::Fragment { .. } | Figure::Partition { .. } => n.hit(p, tolerance),
                _ => n.rect.contains(p),
            })
            .map(|n| n.id)
    }

    /// The compartments that take members in the one selected box, with the box.
    fn selected_compartments(&self, cx: &App) -> Option<(Id, Vec<Compartment>)> {
        let ws = self.workspace.read(cx);
        let [single] = ws.selection[..] else { return None };
        let Figure::Classifier { compartments, .. } = &self.scene.node(single)?.figure else {
            return None;
        };
        let takes = compartments
            .iter()
            .copied()
            .filter(|&c| {
                !matches!(c, Compartment::Slots | Compartment::Equations | Compartment::Ports)
            })
            .collect();
        Some((single, takes))
    }

    /// Opens an empty row at the end of `compartment` of the selected box for a new member.
    fn add_member_row(
        &mut self,
        compartment: Compartment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if compartment == Compartment::Attributes
            && let Some(owner) = self.selected_er_owner(cx)
        {
            // An IE or IDEF1X table lists its attributes: a new row there.
            if let Some(Figure::ErTable { compartments, .. }) =
                self.scene.node(owner).map(|n| &n.figure)
            {
                let last = compartments.last().copied();
                if let Some(hit) = last.and_then(|c| scene::compartment_of(&self.scene, owner, c)) {
                    self.open_new_member(hit, window, cx);
                }
                return;
            }
            // An ER attribute is a node of its own: made, then named in place.
            self.edit_when_drawn = self.workspace.update(cx, |ws, cx| {
                cx.notify();
                ws.add_er_attribute(owner)
            });
            return;
        }
        let Some((node, _)) = self.selected_compartments(cx) else { return };
        if let Some(hit) = scene::compartment_of(&self.scene, node, compartment) {
            self.open_new_member(hit, window, cx);
        }
    }

    /// The one selected node, if it shows what an ER attribute can belong to.
    fn selected_er_owner(&self, cx: &App) -> Option<Id> {
        let ws = self.workspace.read(cx);
        let [single] = ws.selection[..] else { return None };
        let model = ws.doc.model();
        let element = model.view(ws.active_diagram?)?.get(single)?.element?;
        matches!(
            model.get(element)?.kind(),
            ElementKind::ErEntity(_) | ElementKind::ErRelationship(_) | ElementKind::ErAttribute(_)
        )
        .then_some(single)
    }

    /// The extend the one selected line stands for.
    fn selected_extend(&self, cx: &App) -> Option<Id> {
        let ws = self.workspace.read(cx);
        ws.selected_element_if(|k| matches!(k, ElementKind::Extend(_)))
    }

    /// The use case of the one selected node, if it shows one.
    fn selected_use_case(&self, cx: &App) -> Option<Id> {
        let ws = self.workspace.read(cx);
        ws.selected_element_if(|k| matches!(k, ElementKind::UseCase(_)))
    }

    /// What a line drawn with `tool` connects to at `p`: a node, or for note anchors also a
    /// relationship's line (not another anchor), as in Astah. An activation bar, state
    /// invariant or termination stands for its lifeline. Duration and time constraints go on
    /// messages only, constraints between associations on association lines only.
    /// The mind map topic under `p`.
    fn topic_at(&self, p: MPoint, cx: &App) -> Option<Id> {
        let ws = self.workspace.read(cx);
        let view = ws.active_diagram.and_then(|d| ws.doc.model().view(d))?;
        self.node_at(p)
            .filter(|&id| view.get(id).is_some_and(|q| matches!(q.shape, Shape::Topic { .. })))
    }

    fn connect_target(&self, tool: EdgeTool, p: MPoint, cx: &App) -> Option<Id> {
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let view = ws.active_diagram.and_then(|d| model.view(d))?;
        let is_message = |edge: Id| {
            view.get(edge)
                .and_then(|p| model.get(p.element?))
                .is_some_and(|e| matches!(e.kind(), ElementKind::Message(_)))
        };
        if matches!(tool, EdgeTool::DurationConstraint | EdgeTool::TimeConstraint) {
            return scene::edge_at(&self.scene, p, self.hit_tolerance()).filter(|&e| is_message(e));
        }
        // A constraint such as {xor} goes between the lines of two associations.
        if tool == EdgeTool::Constraint {
            let is_association = |edge: Id| {
                view.get(edge)
                    .and_then(|p| model.get(p.element?))
                    .is_some_and(|e| matches!(e.kind(), ElementKind::Association(_)))
            };
            return scene::edge_at(&self.scene, p, self.hit_tolerance())
                .filter(|&e| is_association(e));
        }
        let line = (tool == EdgeTool::NoteAnchor)
            .then(|| scene::edge_at(&self.scene, p, self.hit_tolerance()))
            .flatten()
            .filter(|&edge| view.get(edge).is_some_and(|p| p.element.is_some()));
        line.or_else(|| self.node_at(p)).map(|id| palette::lifeline_of(model, view, id))
    }

    /// The message behind a message edge, if `presentation` is one: messages move up and down
    /// instead of freely.
    fn reorderable(&self, presentation: Id, cx: &App) -> Option<Id> {
        self.scene.sequence.as_ref()?;
        if !self.scene.edge(presentation).is_some_and(|e| e.fixed) {
            return None;
        }
        let ws = self.workspace.read(cx);
        ws.doc.model().view(ws.active_diagram?)?.get(presentation)?.element
    }

    /// Whether `presentation` is a free line, which moves like a node.
    fn is_free_line(&self, presentation: Id, cx: &App) -> bool {
        let ws = self.workspace.read(cx);
        ws.active_diagram
            .and_then(|d| ws.doc.model().view(d)?.get(presentation))
            .is_some_and(|p| matches!(p.shape, umlcraft_model::Shape::Line { .. }))
    }

    /// The lane of the timing diagram shown at `p`, as its presentation.
    fn timing_lane_at(&self, p: MPoint) -> Option<Id> {
        self.timing.as_ref()?.lane_at(p.y).map(|l| l.presentation)
    }

    /// The time on the axis of the timing diagram shown at `x`, to a tenth of a tick.
    fn timing_time_at(&self, x: f32) -> f32 {
        self.timing.as_ref().map_or(0.0, |l| crate::timing::snap_time(l.time_at(x)))
    }

    /// Whether `presentation` is a message of the timing diagram shown: it moves along the
    /// axis when dragged.
    fn is_timing_message(&self, presentation: Id) -> bool {
        self.timing.is_some() && self.scene.edge(presentation).is_some_and(|e| e.fixed)
    }

    /// The state row of a lane at `p` on the timing diagram shown, right of the first tick:
    /// the lifeline, the tick whose interval holds `p` and the state.
    fn timing_cell(&self, p: MPoint) -> Option<(Id, u32, u32)> {
        match self.timing.as_ref()?.cell_at(p)? {
            (lane, Some(tick), Some(state)) => Some((lane.lifeline, tick, state)),
            _ => None,
        }
    }

    /// What the context menu offers on the timing diagram shown, opened at `p`.
    fn timing_menu(&self, p: MPoint, cx: &App) -> Option<TimingMenu> {
        let layout = self.timing.as_ref()?;
        let ws = self.workspace.read(cx);
        ws.active_timing()?;
        let first = layout.ticks.first().copied().unwrap_or(layout.end);
        let tick = (p.x >= first && p.x < layout.end).then(|| layout.time_at(p.x).floor() as usize);
        let cell = layout.cell_at(p).and_then(|(lane, tick, _)| {
            let tick = tick?;
            let timing = umlcraft_notation::timing::lifeline_timing(ws.doc.model(), lane.lifeline)?;
            Some(TimingCell {
                lifeline: lane.lifeline,
                tick,
                states: timing.states.clone(),
                current: timing.at(tick).map(|c| c.state),
                changes: timing.changes.iter().any(|c| c.tick == tick),
            })
        });
        Some(TimingMenu { tick, ticks: layout.ticks.len(), cell })
    }

    /// Ends a message or duration constraint drawn on the timing diagram shown from `start`
    /// on lane `lane` at `end`: a message goes to the lane there, a duration constraint
    /// along its own lane, at the height it started.
    fn finish_timing_line(
        &mut self,
        tool: EdgeTool,
        lane: Id,
        start: MPoint,
        end: MPoint,
        cx: &mut Context<Self>,
    ) {
        let (from, to) = (self.timing_time_at(start.x), self.timing_time_at(end.x));
        if tool == EdgeTool::DurationConstraint {
            if from == to {
                return;
            }
            let created = self.workspace.update(cx, |ws, cx| {
                ws.tool = Tool::Select;
                cx.notify();
                ws.add_timing_duration(lane, from, to, start.y)
            });
            // Its text is typed over at once.
            self.edit_when_drawn = created;
        } else if let Some(target) = self.timing_lane_at(end) {
            self.update_workspace(cx, |ws| {
                ws.connect_timing(tool, lane, target, from, to);
                ws.tool = Tool::Select;
            });
        }
        cx.notify();
    }

    fn on_left_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.focus_handle.focus(window, cx);
        // A drag cancelled with Escape leaves its lanes behind; this one measures afresh.
        self.lanes_at_start = None;
        // Without a diagram the canvas is only its grid: the left button pans it, as it does
        // everywhere with the hand.
        if self.shown_diagram.is_none() || self.hand {
            self.drag = Some(Drag::Pan { last: ev.position });
            cx.notify();
            return;
        }
        // A structogram selects and drags itself; beside it the left button pans.
        if let Some(editor) = self.shown_structogram() {
            let (at, position, count, shift) =
                (self.structogram_px(ev.position), ev.position, ev.click_count, ev.modifiers.shift);
            let hit =
                editor.update(cx, |e, cx| e.mouse_down(at, position, count, shift, window, cx));
            if !hit {
                self.drag = Some(Drag::Pan { last: ev.position });
            }
            cx.notify();
            return;
        }
        let p = self.to_logical(ev.position);
        // The second click of a line started from a handle: on an element it connects (on the
        // source itself, a loop or a message to self), elsewhere it gives up.
        if let Some(Drag::HandleLine { source, start, message, .. }) = self.drag.clone() {
            self.drag = None;
            let tool = if message { EdgeTool::Message } else { EdgeTool::Association };
            if let Some(target) = self.connect_target(tool, p, cx) {
                self.offer_connections(source, target, start, ev.position, cx);
            }
            cx.notify();
            return;
        }
        // The second click of a message or duration constraint on a timing diagram ends it.
        if let Some(Drag::TimingLine { tool, lane, start, .. }) = self.drag.clone() {
            self.drag = None;
            self.finish_timing_line(tool, lane, start, p, cx);
            return;
        }
        let (tool, selection) = {
            let ws = self.workspace.read(cx);
            (ws.tool, ws.selection.clone())
        };
        let extend = ev.modifiers.shift || ev.modifiers.control;

        match tool {
            // On a timing diagram, messages and duration constraints are drawn on the lanes,
            // a time constraint goes where a lane is clicked.
            Tool::Edge(edge_tool) if self.timing.is_some() && edge_tool != EdgeTool::NoteAnchor => {
                self.drag = None;
                if let Some(lane) = self.timing_lane_at(p) {
                    if edge_tool == EdgeTool::TimeConstraint {
                        let at = self.timing_time_at(p.x);
                        let created = self.workspace.update(cx, |ws, cx| {
                            ws.tool = Tool::Select;
                            cx.notify();
                            ws.add_timing_time(lane, at)
                        });
                        self.edit_when_drawn = created;
                    } else {
                        self.drag =
                            Some(Drag::TimingLine { tool: edge_tool, lane, start: p, current: p });
                    }
                }
            }
            Tool::Node(node_tool) => {
                // A port goes where it is clicked, on the border there.
                let origin = match node_tool {
                    tool if tool.is_port() => {
                        MPoint::new(p.x - PORT_SIZE / 2.0, p.y - PORT_SIZE / 2.0)
                    }
                    // These go on the lifeline clicked, at the height clicked.
                    NodeTool::StateInvariant | NodeTool::Termination => p,
                    _ => snap_point(p),
                };
                // A fragment goes where it is placed in the sequence, around the lifelines there.
                let place = self
                    .scene
                    .sequence
                    .as_ref()
                    .filter(|_| {
                        matches!(node_tool, NodeTool::CombinedFragment | NodeTool::InteractionUse)
                    })
                    .map(|l| (l.slot_at(p.y), l.lanes_around(p.x)));
                let created = self.workspace.update(cx, |ws, cx| {
                    let created = match place {
                        Some((slot, covered)) => {
                            ws.create_fragment(node_tool, slot, covered, origin);
                            None
                        }
                        None => ws.create_node(node_tool, origin),
                    };
                    ws.tool = Tool::Select;
                    cx.notify();
                    created
                });
                // Its name is edited at once, the default name selected for typing over (a node
                // without a name row, like a start state, opens nothing).
                self.edit_when_drawn = created;
            }
            Tool::Text => {
                let origin = snap_point(p);
                let text = self.workspace.update(cx, |ws, cx| {
                    ws.tool = Tool::Select;
                    cx.notify();
                    ws.create_free_text(origin)
                });
                self.edit_when_drawn = text;
                cx.notify();
            }
            Tool::Line => {
                let start = snap_point(p);
                self.drag = Some(Drag::FreeLine { start, current: start });
            }
            // A subtopic of the topic clicked, else a floating topic; its text is edited at once.
            Tool::Topic => {
                let parent = self.topic_at(p, cx);
                let created = self.workspace.update(cx, |ws, cx| {
                    ws.tool = Tool::Select;
                    cx.notify();
                    match parent {
                        Some(parent) => ws.add_subtopic(parent),
                        None => ws.add_floating_topic(snap_point(p)),
                    }
                });
                self.edit_when_drawn = created;
                cx.notify();
            }
            Tool::TopicLink => match (self.drag.clone(), self.topic_at(p, cx)) {
                (Some(Drag::Connect { source, .. }), Some(target)) => {
                    self.drag = None;
                    self.update_workspace(cx, |ws| {
                        ws.link_topics(source, target);
                        ws.tool = Tool::Select;
                    });
                }
                (_, Some(source)) => {
                    self.drag = Some(Drag::Connect { source, start: p, current: p });
                }
                _ => self.drag = None,
            },
            // Found and lost messages have one lifeline: a click on it draws them. A time
            // constraint has one message.
            Tool::Edge(
                edge_tool @ (EdgeTool::FoundMessage
                | EdgeTool::LostMessage
                | EdgeTool::TimeConstraint),
            ) => {
                self.drag = None;
                if let Some(lifeline) = self.connect_target(edge_tool, p, cx) {
                    self.finish_connect(edge_tool, lifeline, lifeline, p, p, cx);
                }
            }
            Tool::Edge(edge_tool) => {
                match (self.drag.clone(), self.connect_target(edge_tool, p, cx)) {
                    // Second click of click-click mode; a second click on the source makes a loop.
                    (Some(Drag::Connect { source, start, .. }), Some(target)) => {
                        self.drag = None;
                        self.finish_connect(edge_tool, source, target, start, p, cx);
                    }
                    (_, Some(source)) => {
                        self.drag = Some(Drag::Connect { source, start: p, current: p });
                    }
                    (_, None) => self.drag = None,
                }
            }
            Tool::Select => {
                if self.grab_handle(&selection, p, ev.click_count, cx) {
                    cx.notify();
                    return;
                }
                // Role names and multiplicities lie over everything else.
                if ev.click_count == 2
                    && let Some(hit) = scene::end_label_at(
                        &self.scene,
                        p,
                        self.hit_tolerance(),
                        &FontMeasure::new(window, self.display),
                    )
                {
                    self.open_end_editor(hit, window, cx);
                    return;
                }
                // On a state row of a timing diagram's lane, a double click puts the lifeline
                // into that state from the tick there on; with Shift its line moves from there
                // gradually to the next change.
                if ev.click_count == 2
                    && let Some((lifeline, tick, state)) = self.timing_cell(p)
                {
                    let gradual = ev.modifiers.shift;
                    self.update_workspace(cx, |ws| {
                        ws.set_timing_state(lifeline, tick, Some(state), gradual);
                    });
                    return;
                }
                if ev.click_count == 2 && self.start_edit_at(p, window, cx) {
                    return;
                }
                // Below the members of a compartment, a double click starts a new one.
                if ev.click_count == 2
                    && let Some(hit) = scene::compartment_at(&self.scene, p)
                {
                    self.open_new_member(hit, window, cx);
                    return;
                }
                // The lines between the regions of a state can be moved.
                let line = scene::region_line_at(&self.scene, p, self.hit_tolerance())
                    .filter(|_| !extend)
                    .map(|(n, index, vertical)| (n.id, index, n.rect, vertical));
                if let Some((presentation, index, state, vertical)) = line {
                    self.workspace.update(cx, |ws, _| ws.select(vec![presentation]));
                    self.drag =
                        Some(Drag::RegionLine { presentation, index, state, vertical, current: p });
                    cx.notify();
                    return;
                }
                // A message's label can be moved away from its line.
                let label = scene::message_label_at(
                    &self.scene,
                    p,
                    &FontMeasure::new(window, self.display),
                );
                if let Some((message, origin)) = label.filter(|_| !extend) {
                    self.workspace.update(cx, |ws, _| ws.select(vec![message]));
                    self.drag = Some(Drag::MessageLabel { message, origin, start: p, current: p });
                    cx.notify();
                    return;
                }
                // So can a duration or time constraint's.
                let constraint = scene::constraint_label_at(&self.scene, p).filter(|_| !extend);
                if let Some(constraint) = constraint {
                    self.workspace.update(cx, |ws, _| ws.select(vec![constraint]));
                    self.drag = Some(Drag::ConstraintLabel { constraint, start: p, current: p });
                    cx.notify();
                    return;
                }
                // So can the constraints of a line, all together.
                let hit = scene::line_constraint_at(
                    &self.scene,
                    p,
                    &FontMeasure::new(window, self.display),
                );
                if let Some(hit) = hit.filter(|_| !extend) {
                    self.workspace.update(cx, |ws, _| ws.select(vec![hit.edge]));
                    self.drag = Some(Drag::LineConstraint { edge: hit.edge, start: p, current: p });
                    cx.notify();
                    return;
                }
                // So can «include» and «extend».
                let label = scene::keyword_label_at(
                    &self.scene,
                    p,
                    &FontMeasure::new(window, self.display),
                );
                if let Some((edge, origin, middle)) = label.filter(|_| !extend) {
                    self.workspace.update(cx, |ws, _| ws.select(vec![edge]));
                    self.drag =
                        Some(Drag::KeywordLabel { edge, origin, middle, start: p, current: p });
                    cx.notify();
                    return;
                }
                match scene::hit_test(&self.scene, p, self.hit_tolerance()) {
                    Some(id) => {
                        let already = selection.contains(&id);
                        // A click on a member row selects the member for the properties panel.
                        let member = scene::row_at(&self.scene, p)
                            .filter(|(n, r)| n.id == id && r.role == RowRole::Member)
                            .and_then(|(_, r)| r.element);
                        self.workspace.update(cx, |ws, cx| {
                            if extend {
                                ws.toggle(id);
                            } else if !already || ws.selection.len() == 1 {
                                // Selected alone already, it is selected again: a click beside
                                // its members takes the properties panel back from a member.
                                ws.select(vec![id]);
                            }
                            if let Some(member) = member.filter(|_| !extend) {
                                ws.selected_element = Some(member);
                            }
                            cx.notify();
                        });
                        let selected = self.workspace.read(cx).selection.contains(&id);
                        let reorder = self.reorderable(id, cx).filter(|_| selected && !extend);
                        if let Some(element) = reorder {
                            self.drag = Some(Drag::Reorder { element, start: p, current: p });
                        } else if (self.scene.node(id).is_some()
                            || self.is_free_line(id, cx)
                            || self.is_timing_message(id))
                            && selected
                            // The rows of a table stay where the table puts them.
                            && !self.workspace.read(cx).active_is_derived()
                        {
                            let reselect =
                                (already && !extend && selection.len() > 1).then_some(id);
                            // Containers (boundaries, packages, states) take the nodes drawn
                            // inside them along.
                            let ws = self.workspace.read(cx);
                            let moved =
                                scene::with_contents(ws.doc.model(), &self.scene, &ws.selection);
                            let align = self.align_targets(&moved);
                            self.drag = Some(Drag::Move {
                                start: p,
                                dx: 0.0,
                                dy: 0.0,
                                reselect,
                                moved,
                                align,
                                guides: Vec::new(),
                            });
                        }
                    }
                    None => {
                        if !extend {
                            self.workspace.update(cx, |ws, cx| {
                                ws.clear_selection();
                                cx.notify();
                            });
                        }
                        self.drag = Some(Drag::RubberBand { start: p, current: p, extend });
                    }
                }
            }
        }
        cx.notify();
    }

    /// Starts dragging a resize handle or an edge grip of the single selected item. A double
    /// click on a waypoint removes it.
    fn grab_handle(
        &mut self,
        selection: &[Id],
        p: MPoint,
        clicks: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let [single] = selection[..] else { return false };
        let tolerance = HANDLE_GRAB / self.zoom;
        if let Some((x, top, bottom)) = self.scene.node(single).and_then(lifeline_end)
            && (p.x - x).abs() <= tolerance
            && (p.y - bottom).abs() <= tolerance
        {
            self.drag = Some(Drag::LifelineEnd { presentation: single, x, top, current: p });
            return true;
        }
        if let Some(node) = self.scene.node(single).filter(|n| n.resizable())
            && let Some(handle) = Handle::at(node.rect, p, tolerance)
        {
            self.drag = Some(Drag::Resize {
                presentation: single,
                handle,
                original: node.rect,
                start: p,
                rect: node.rect,
            });
            return true;
        }
        if let Some((gate, x)) = self.gate_of(single, cx)
            && (p.x - gate.x).abs() <= tolerance
            && (p.y - gate.y).abs() <= tolerance
        {
            self.drag = Some(Drag::Gate { message: single, x, y: gate.y, current: gate });
            return true;
        }
        let Some(edge) = self.scene.edge(single) else { return false };
        if self.is_free_line(single, cx) {
            let near =
                |q: &MPoint| (q.x - p.x).abs() <= tolerance && (q.y - p.y).abs() <= tolerance;
            let Some(end) = edge.points.iter().position(near) else { return false };
            self.drag = Some(Drag::LineEnd { line: single, end, current: edge.points[end] });
            return true;
        }
        let Some(handle) = edge.handle_at(p, tolerance) else { return false };
        match (handle, clicks) {
            (EdgeHandle::Waypoint(i), 2) => {
                let mut route = edge.route();
                route.waypoints.remove(i);
                self.workspace.update(cx, |ws, cx| {
                    ws.set_route(single, route);
                    cx.notify();
                });
            }
            _ => {
                let original = Rc::new(edge.clone());
                self.drag = Some(Drag::Waypoint { handle, original, current: p });
            }
        }
        true
    }

    /// The open end of the found or lost message `presentation` on the active diagram, and the
    /// x of its lifeline.
    fn gate_of(&self, presentation: Id, cx: &App) -> Option<(MPoint, f32)> {
        let ws = self.workspace.read(cx);
        let view = ws.doc.model().view(ws.active_diagram?)?;
        let Shape::Message { source, y, gate_x: Some(gx), .. } = view.get(presentation)?.shape
        else {
            return None;
        };
        let (x, _, _) = self.scene.node(source).and_then(lifeline_end)?;
        Some((MPoint::new(gx, y), x))
    }

    // ----- Hover handles -------------------------------------------------------------------

    /// Shows the handles of the node under the mouse, if they change.
    fn update_hover(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let hover = self.hover_at(position, cx);
        if hover != self.hover {
            self.hover = hover;
            cx.notify();
        }
    }

    /// The node under `position` and its handles: a line handle on classes, interfaces,
    /// enumerations, data types, actors, use cases, objects and the elements of ER diagrams
    /// (entities, relationships, attributes, IS-A triangles), one for each compartment that
    /// takes members, and on a sequence diagram a message handle on activation bars and
    /// lifelines. Over the handles shown, they stay.
    fn hover_at(&self, position: Point<Pixels>, cx: &App) -> Option<Hover> {
        let ws = self.workspace.read(cx);
        if ws.tool != Tool::Select
            || self.drag.is_some()
            || self.editing.is_some()
            || self.offer.is_some()
        {
            return None;
        }
        let origin = self.bounds.get().origin;
        let (x, y) = (f32::from(position.x - origin.x), f32::from(position.y - origin.y));
        if let Some(old) = &self.hover
            && let Some((_, (left, top, right, bottom))) = self.hover_layout(old)
            && (left..=right).contains(&x)
            && (top..=bottom).contains(&y)
        {
            return Some(old.clone());
        }
        let p = self.to_logical(position);
        let model = ws.doc.model();
        let view = model.view(ws.active_diagram?)?;
        let tolerance = self.hit_tolerance();
        if self.scene.sequence.is_some() {
            let bars = self.scene.nodes.iter().rev();
            let bar = bars
                .filter(|n| matches!(n.figure, Figure::Activation))
                .find(|n| n.rect.inflate(tolerance).contains(p));
            let line = || {
                self.scene.nodes.iter().rev().find(|n| {
                    lifeline_end(n).is_some_and(|(lx, top, bottom)| {
                        (p.x - lx).abs() <= tolerance && p.y > top && p.y < bottom
                    })
                })
            };
            let node = bar.or_else(line)?;
            let lifeline = palette::lifeline_of(model, view, node.id);
            let handles = vec![HoverHandle::Message { lifeline, y: p.y }];
            return Some(Hover { node: node.id, handles });
        }
        let node = self.scene.nodes.iter().rev().find(|n| n.hit(p, tolerance))?;
        use ElementKind as K;
        let connects = matches!(
            model.get(node.element?)?.kind(),
            K::Class(_)
                | K::Interface(_)
                | K::Enumeration(_)
                | K::DataType(_)
                | K::Actor(_)
                | K::UseCase(_)
                | K::Instance(_)
                | K::ErEntity(_)
                | K::ErRelationship(_)
                | K::ErAttribute(_)
                | K::ErIsA(_)
        );
        let mut handles = Vec::new();
        if connects {
            handles.push(HoverHandle::Connect);
        }
        if let Figure::Classifier { compartments, .. } = &node.figure {
            let takes = compartments.iter().filter(|&&c| {
                !matches!(c, Compartment::Slots | Compartment::Equations | Compartment::Ports)
            });
            handles.extend(takes.map(|&c| HoverHandle::AddMember(c)));
        }
        (!handles.is_empty()).then_some(Hover { node: node.id, handles })
    }

    /// Where the handles of `hover` go, in canvas-local pixels: the top left corner of the
    /// first, and the area (left, top, right, bottom) that keeps them while the mouse is on
    /// it. A box has them in a column at its right, a lifeline one beside its line or bar.
    fn hover_layout(&self, hover: &Hover) -> Option<(Corner, Area)> {
        let node = self.scene.node(hover.node)?;
        let screen = |q: MPoint| (self.pan.x + q.x * self.zoom, self.pan.y + q.y * self.zoom);
        if let [HoverHandle::Message { y, .. }] = hover.handles[..] {
            let right = match node.figure {
                Figure::Activation => node.rect.right(),
                _ => lifeline_end(node)?.0,
            };
            let (x, y) = screen(MPoint::new(right, y));
            let at = (x + HANDLE_GAP, y - HANDLE_SIZE / 2.0);
            let area = (x, at.1 - 2.0, at.0 + HANDLE_SIZE + 2.0, at.1 + HANDLE_SIZE + 2.0);
            return Some((at, area));
        }
        let (x, y) = screen(MPoint::new(node.rect.right(), node.rect.y));
        let at = (x + HANDLE_GAP, y);
        let height = hover.handles.len() as f32 * (HANDLE_SIZE + HANDLE_GAP);
        Some((at, (x, y, at.0 + HANDLE_COLUMN, y + height)))
    }

    /// The handles of the node under the mouse, as buttons over the canvas.
    fn hover_handles(&self, cx: &mut Context<Self>) -> Option<Div> {
        let hover = self.hover.clone()?;
        if self.drag.is_some() || self.editing.is_some() || self.offer.is_some() {
            return None;
        }
        let ((x, y), _) = self.hover_layout(&hover)?;
        let theme = cx.theme();
        let (border, fill, ink, accent) =
            (theme.input, theme.popover, theme.popover_foreground, theme.accent);
        let mut column = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(HANDLE_GAP));
        for (i, handle) in hover.handles.iter().copied().enumerate() {
            let (icon, label, tip) = match handle {
                HoverHandle::Connect => ("arrow_right", None, t!("canvas.handle_connect")),
                HoverHandle::Message { .. } => ("arrow_right", None, t!("canvas.handle_message")),
                HoverHandle::AddMember(c) => {
                    let (kind, tip) = match c {
                        Compartment::Operations => ("kind.operation", "menu.add_operation"),
                        Compartment::Literals => ("kind.enumerationLiteral", "menu.add_literal"),
                        _ => ("kind.attribute", "menu.add_attribute"),
                    };
                    ("add", Some(t!(kind)), t!(tip))
                }
            };
            let tip = SharedString::from(tip.to_string());
            let button = div()
                .id(("hover-handle", i))
                .h(px(HANDLE_SIZE))
                .min_w(px(HANDLE_SIZE))
                .px(px(3.0))
                .flex()
                .items_center()
                .justify_center()
                .gap_1()
                .rounded(px(4.0))
                .border_1()
                .border_color(border)
                .bg(fill)
                .text_color(ink)
                .text_xs()
                .cursor_pointer()
                .hover(move |s| s.bg(accent))
                .child(crate::shell::icon(crate::icons::fluent(icon)).xsmall())
                .when_some(label, |b, label| b.pr(px(6.0)).child(label.to_string()))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.grab_hover_handle(handle, ev.position, window, cx);
                    }),
                );
            column = column.child(button);
        }
        Some(column)
    }

    /// A press on a handle: a new member row, or a line or message drawn from there.
    fn grab_hover_handle(
        &mut self,
        handle: HoverHandle,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_edit(cx);
        self.focus_handle.focus(window, cx);
        let Some(hover) = self.hover.take() else { return };
        let p = self.to_logical(position);
        match handle {
            HoverHandle::AddMember(compartment) => {
                if let Some(hit) = scene::compartment_of(&self.scene, hover.node, compartment) {
                    self.open_new_member(hit, window, cx);
                }
            }
            HoverHandle::Connect => {
                let source = hover.node;
                self.drag = Some(Drag::HandleLine { source, start: p, current: p, message: false });
            }
            HoverHandle::Message { lifeline, y } => {
                let start = MPoint::new(p.x, y);
                self.drag =
                    Some(Drag::HandleLine { source: lifeline, start, current: p, message: true });
            }
        }
        cx.notify();
    }

    /// A line dragged from a handle of `source` dropped on `target`: drawn at once if only one
    /// kind of line fits, else a menu at `position` offers the kinds that do.
    fn offer_connections(
        &mut self,
        source: Id,
        target: Id,
        start: MPoint,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let end = self.to_logical(position);
        let tools = {
            let ws = self.workspace.read(cx);
            let model = ws.doc.model();
            let Some(diagram) = ws.active_diagram else { return };
            let Some(ElementKind::Diagram(props)) = model.get(diagram).map(|d| d.kind()) else {
                return;
            };
            let Some(view) = model.view(diagram) else { return };
            let element = |p: Id| view.get(p).and_then(|p| p.element);
            let (Some(s), Some(t)) = (element(source), element(target)) else { return };
            let (Some(sk), Some(tk)) = (model.get(s), model.get(t)) else { return };
            palette::connections(props, sk.kind(), tk.kind(), s == t)
        };
        match tools[..] {
            [] => {}
            [only] => self.finish_connect(only, source, target, start, end, cx),
            _ => {
                let menu = None;
                self.offer = Some(Offer { source, target, start, end, tools, position, menu });
                cx.notify();
            }
        }
    }

    /// The menu of [`Offer`], built on the first render after the drop.
    fn offer_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let focus = self.focus_handle.clone();
        let offer = self.offer.as_mut()?;
        if offer.menu.is_none() {
            let (source, target, start, end) = (offer.source, offer.target, offer.start, offer.end);
            let tools = offer.tools.clone();
            let menu = PopupMenu::build(window, cx, move |menu, _, _| {
                tools
                    .iter()
                    .fold(menu, |menu, &tool| {
                        let label = crate::ribbon::tool_label(Tool::Edge(tool));
                        let icon = crate::shell::icon(crate::icons::tool_icon(Tool::Edge(tool)));
                        let action = Box::new(ConnectAs { tool, source, target, start, end });
                        menu.menu_with_icon(label, icon, action)
                    })
                    .action_context(focus)
            });
            let subscription =
                cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
                    this.offer = None;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                });
            let focus = menu.focus_handle(cx);
            cx.defer_in(window, move |_, window, cx| focus.focus(window, cx));
            offer.menu = Some((menu, subscription));
        }
        let (menu, _) = offer.menu.as_ref()?;
        Some(
            deferred(
                anchored()
                    .position(offer.position)
                    .snap_to_window_with_margin(px(8.0))
                    .child(menu.clone()),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    /// Connects `source` to `target`. Messages go where the drawing started (`start`).
    fn finish_connect(
        &mut self,
        tool: EdgeTool,
        source: Id,
        target: Id,
        start: MPoint,
        end: MPoint,
        cx: &mut Context<Self>,
    ) {
        let slot = self.scene.sequence.as_ref().and_then(|l| l.slot_at(start.y));
        self.workspace.update(cx, |ws, cx| {
            if tool.message_sort().is_some() {
                ws.connect_message(tool, source, target, slot, Some(end.x));
            } else {
                ws.connect(tool, source, target);
            }
            ws.tool = Tool::Select;
            cx.notify();
        });
    }

    /// The right button pans while it is held and moved; released where it was pressed, it
    /// opens the context menu (`end_drag`).
    fn on_right_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.focus_handle.focus(window, cx);
        if self.drag.is_some() {
            return;
        }
        let start = ev.position;
        self.drag = Some(Drag::RightPan { start, last: start, panning: false });
    }

    /// A right click selects what it hits (unless that is selected already), so that the
    /// context menu acts on it, and opens the menu at `position`.
    fn open_context_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        // Without a diagram there is nothing to act on.
        if self.shown_diagram.is_none() {
            return;
        }
        if let Some(editor) = self.shown_structogram() {
            let at = self.structogram_px(position);
            editor.update(cx, |e, cx| e.select_for_menu(at, cx));
            self.menu_at = Some(crate::shell::MenuAt::new(position));
            return;
        }
        let p = self.to_logical(position);
        self.right_click = Some(p);
        let hit = scene::hit_test(&self.scene, p, self.hit_tolerance());
        // On a member row, the member is selected too, for the properties panel and the menu.
        let member = scene::row_at(&self.scene, p)
            .filter(|(n, r)| Some(n.id) == hit && r.role == RowRole::Member)
            .and_then(|(_, r)| r.element);
        self.right_member = member;
        self.update_workspace(cx, |ws| {
            match hit {
                // Selected alone already, it is selected again, taking the panel back from a
                // member.
                Some(id) if ws.selection.contains(&id) && ws.selection.len() > 1 => {}
                Some(id) => ws.select(vec![id]),
                None => ws.clear_selection(),
            }
            if member.is_some() {
                ws.selected_element = member;
            }
        });
        self.menu_at = Some(crate::shell::MenuAt::new(position));
    }

    /// The context menu while it is open. It is built (`context_menu`) after the frame that
    /// asks for it: the builder reads the canvas, which is being updated during its render.
    fn open_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let structogram = self.shown_structogram();
        let at = self.menu_at.as_mut()?;
        if at.menu.is_none() && !at.building {
            at.building = true;
            let owner = cx.entity();
            window.defer(cx, move |window, cx| {
                let builder = owner.clone();
                let menu =
                    PopupMenu::build(window, cx, move |menu, window, cx| match &structogram {
                        Some(editor) => NsdView::context_menu(editor, menu, window, cx),
                        None => Self::context_menu(&builder, menu, window, cx),
                    });
                owner.update(cx, |this, cx| {
                    let Some(at) = this.menu_at.as_mut() else { return };
                    let subscription =
                        cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
                            this.menu_at = None;
                            this.focus_handle.focus(window, cx);
                            cx.notify();
                        });
                    menu.focus_handle(cx).focus(window, cx);
                    at.menu = Some((menu, subscription));
                    cx.notify();
                });
            });
        }
        at.overlay()
    }

    /// The selected edges that can be routed by hand (not sequence messages).
    fn selected_edges(&self, cx: &App) -> Vec<&EdgeShape> {
        let ws = self.workspace.read(cx);
        ws.selection.iter().filter_map(|&id| self.scene.edge(id)).filter(|e| !e.fixed).collect()
    }

    /// Gives the selected edges a line style.
    pub fn set_line_shape(&mut self, shape: LineShape, cx: &mut Context<Self>) {
        let edges: Vec<(Id, Route)> =
            self.selected_edges(cx).into_iter().map(|e| (e.id, scene::restyle(e, shape))).collect();
        self.update_workspace(cx, |ws| ws.set_line_shape(shape, edges));
    }

    /// The canvas's context menu: line styles for selected edges, then deleting.
    fn context_menu(
        canvas: &Entity<Self>,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let (
            (current, labeled, association, use_case, compartments),
            (member, kinds, nothing, focus, class_line),
        ) = {
            let this = canvas.read(cx);
            let ws = this.workspace.read(cx);
            // A generalization or realization (with its shared style) or an association
            // without a class.
            let class_line = match (&ws.selection[..], ws.active_diagram) {
                (&[single], Some(diagram)) => {
                    let model = ws.doc.model();
                    let view = model.view(diagram);
                    let p = view.and_then(|v| v.get(single));
                    // Not for realizations of an interface drawn as a circle.
                    let shares =
                        |p| view.is_some_and(|v| umlcraft_notation::shared::can_share(model, v, p));
                    match p.and_then(|p| Some((p, model.get(p.element?)?.kind()))) {
                        Some((p, ElementKind::Generalization(_) | ElementKind::Realization(_))) => {
                            shares(p).then_some((single, Some(p.style.shared)))
                        }
                        Some((_, ElementKind::Association(a))) if a.class.is_none() => {
                            Some((single, None))
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            let kinds = match (&ws.selection[..], ws.active_diagram) {
                (&[single], Some(diagram)) => {
                    palette::relationship_kinds(ws.doc.model(), diagram, single)
                        .map(|kinds| (single, kinds))
                }
                _ => None,
            };
            // The member right-clicked: its types and how deleting it is labeled.
            let model = ws.doc.model();
            let member = this.right_member.and_then(|m| {
                let delete = delete_member_key(model.get(m)?.kind())?;
                Some((m, member_types(model, m), member_moves(model, m), delete))
            });
            // A use case, or an extend for the use case it extends.
            let use_case =
                this.selected_use_case(cx).is_some() || this.selected_extend(cx).is_some();
            let compartments = this.selected_compartments(cx).map(|(_, c)| c).unwrap_or_default();
            let current: Vec<LineShape> = this.selected_edges(cx).iter().map(|e| e.shape).collect();
            let labeled = ws.selection.iter().any(|&id| this.scene.edge(id).is_some());
            let association = match ws.selection[..] {
                [single] => this.scene.edge(single).filter(|e| !e.fixed).and_then(|edge| {
                    association_ends(ws.doc.model(), ws.active_diagram, edge, this.right_click)
                }),
                _ => None,
            };
            let nothing = ws.selection.is_empty();
            let focus = this.focus_handle.clone();
            (
                (current, labeled, association, use_case, compartments),
                (member, kinds, nothing, focus, class_line),
            )
        };
        let er_owner = canvas.read(cx).selected_er_owner(cx).is_some();
        // An ER participation: its cardinality and whether it is total.
        let participation = {
            let ws = canvas.read(cx).workspace.read(cx);
            let model = ws.doc.model();
            let element = match (&ws.selection[..], ws.active_diagram) {
                (&[single], Some(d)) => model.view(d).and_then(|v| v.get(single)?.element),
                _ => None,
            };
            element.and_then(|e| match model.get(e)?.kind() {
                ElementKind::ErParticipation(p) => Some((e, ws.shown_cardinality(e), p.total)),
                _ => None,
            })
        };
        let reading = canvas.read(cx).workspace.read(cx).cardinality_reading();
        let tidy = {
            let ws = canvas.read(cx).workspace.read(cx);
            ws.active_diagram
                .and_then(|d| ws.doc.model().diagram_kind(d))
                .is_some_and(umlcraft_notation::tidy::can_tidy)
        };
        let timing = {
            let this = canvas.read(cx);
            this.right_click.and_then(|p| this.timing_menu(p, cx))
        };
        let mut menu = menu.action_context(focus);
        if let Some(timing) = timing {
            menu = Self::timing_entries(menu, timing, window, cx);
        }
        if canvas.read(cx).workspace.read(cx).selected_topic().is_some() {
            menu = menu
                .menu(t!("menu.add_subtopic"), Box::new(AddSubtopic))
                .menu(t!("menu.add_sibling_topic"), Box::new(AddSiblingTopic))
                .menu(t!("menu.toggle_fold"), Box::new(ToggleFold))
                .separator();
        }
        if er_owner {
            menu = menu.menu(t!("menu.add_attribute"), Box::new(AddAttribute)).separator();
        }
        if let Some((participation, cardinality, total)) = participation {
            let set = move |change| {
                Box::new(SetAssociationEnd { association: participation, end: 0, change })
            };
            let choices = cardinality_choices(cardinality, reading);
            menu = menu
                .submenu(t!("menu.cardinality"), window, cx, move |menu, _, _| {
                    choices.iter().fold(menu, |menu, (label, checked, c)| {
                        menu.menu_with_check(
                            label.clone(),
                            *checked,
                            set(EndChange::Cardinality(*c)),
                        )
                    })
                })
                .menu_with_check(
                    t!("menu.total_participation"),
                    total,
                    set(EndChange::Total(!total)),
                )
                .separator();
        }
        if let Some((member, types, moves, delete)) = member {
            if let Some(types) = types {
                menu = menu.submenu(t!("menu.type"), window, cx, move |menu, _, _| {
                    types.iter().fold(menu, |menu, choice| match choice {
                        None => menu.separator(),
                        Some((label, type_ref, checked)) => {
                            let action = SetMemberType { member, type_ref: type_ref.clone() };
                            menu.menu_with_check(label.clone(), *checked, Box::new(action))
                        }
                    })
                });
            }
            // They act on the member selected, which a right click makes this one.
            if let Some([up, down]) = moves {
                menu = menu
                    .menu_with_disabled(t!("menu.move_up"), Box::new(MoveMemberUp), !up)
                    .menu_with_disabled(t!("menu.move_down"), Box::new(MoveMemberDown), !down);
            }
            menu = menu.menu(t!(delete), Box::new(DeleteMember { member })).separator();
        }
        if !compartments.is_empty() {
            for compartment in &compartments {
                menu = match compartment {
                    Compartment::Attributes => {
                        menu.menu(t!("menu.add_attribute"), Box::new(AddAttribute))
                    }
                    Compartment::Operations => {
                        menu.menu(t!("menu.add_operation"), Box::new(AddOperation))
                    }
                    Compartment::Literals => {
                        menu.menu(t!("menu.add_literal"), Box::new(AddLiteral))
                    }
                    // "Add attribute" above covers the rows of an ER table.
                    Compartment::Slots
                    | Compartment::ErKeys
                    | Compartment::ErColumns
                    | Compartment::Equations
                    | Compartment::Ports => menu,
                };
            }
            menu = menu.separator();
        }
        if use_case {
            menu =
                menu.menu(t!("menu.add_extension_point"), Box::new(AddExtensionPoint)).separator();
        }
        if let Some((edge, (current, kinds))) = kinds {
            menu = menu
                .submenu(t!("menu.change_kind"), window, cx, move |menu, _, _| {
                    kinds.iter().fold(menu, |menu, &(tool, allowed)| {
                        let label = t!(format!("tool.{}", tool.key()));
                        let action = Box::new(ChangeRelationship { edge, tool });
                        if tool == current {
                            menu.menu_with_check(label, true, action)
                        } else {
                            menu.menu_with_disabled(label, action, !allowed)
                        }
                    })
                })
                .separator();
        }
        match class_line {
            Some((edge, Some(shared))) => {
                menu = menu
                    .submenu(t!("menu.shared_style"), window, cx, move |menu, _, _| {
                        SHARED_STYLES.iter().fold(menu, |menu, &(style, key)| {
                            let action = Box::new(SetSharedStyle { edge, style });
                            menu.menu_with_check(t!(key), shared == style, action)
                        })
                    })
                    .separator();
            }
            Some((edge, None)) => {
                let action = Box::new(MakeAssociationClass { edge });
                menu = menu.menu(t!("menu.make_association_class"), action).separator();
            }
            None => {}
        }
        if let Some((association, ends)) = association {
            menu = association_menu(menu, association, ends, window, cx).separator();
        }
        let routed = !current.is_empty();
        if routed {
            // Checked when all selected edges have that style.
            menu = menu.submenu(t!("menu.line_style"), window, cx, move |menu, _, _| {
                LINE_SHAPES.iter().fold(menu, |menu, &(shape, key)| {
                    let checked = current.iter().all(|&s| s == shape);
                    menu.menu_with_check(t!(key), checked, Box::new(SetLineShape { shape }))
                })
            });
            menu = menu.menu(t!("menu.reset_line_ends"), Box::new(ResetLineEnds));
        }
        if labeled {
            menu = menu.menu(t!("menu.reset_labels"), Box::new(ResetLabels));
        }
        if labeled || routed {
            menu = menu.separator();
        }
        if !nothing {
            menu = menu
                .submenu(t!("menu.order"), window, cx, |menu, _, _| {
                    menu.menu(t!("menu.bring_to_front"), Box::new(BringToFront))
                        .menu(t!("menu.bring_forward"), Box::new(BringForward))
                        .menu(t!("menu.send_backward"), Box::new(SendBackward))
                        .menu(t!("menu.send_to_back"), Box::new(SendToBack))
                })
                .separator();
        }
        menu.menu_with_disabled(t!("menu.delete"), Box::new(DeleteSelection), nothing)
            .menu_with_disabled(
                t!("menu.remove_from_diagram"),
                Box::new(RemoveFromDiagram),
                nothing,
            )
            .separator()
            .menu_with_disabled(t!("menu.tidy"), Box::new(Tidy), !tidy)
            .menu(t!("menu.select_all"), Box::new(SelectAll))
    }

    /// The context menu's entries on a timing diagram: on a lane, the states to put its
    /// lifeline into from the tick clicked on; anywhere, inserting and removing ticks.
    fn timing_entries(
        mut menu: PopupMenu,
        timing: TimingMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        if let Some(cell) = timing.cell {
            let (lifeline, tick, current) = (cell.lifeline, cell.tick, cell.current);
            let states = Rc::new(cell.states);
            for (key, continuous) in
                [("menu.set_state", false), ("menu.set_state_continuous", true)]
            {
                if states.is_empty() {
                    break;
                }
                let states = states.clone();
                menu = menu.submenu(t!(key), window, cx, move |menu, _, _| {
                    states.iter().enumerate().fold(menu, |menu, (i, name)| {
                        let state = Some(i as u32);
                        let action = SetTimingState { lifeline, tick, state, continuous };
                        let checked = !continuous && current == state;
                        menu.menu_with_check(name.clone(), checked, Box::new(action))
                    })
                });
            }
            if cell.changes {
                let action = SetTimingState { lifeline, tick, state: None, continuous: false };
                menu = menu.menu(t!("menu.clear_state"), Box::new(action));
            }
            if !states.is_empty() || cell.changes {
                menu = menu.separator();
            }
        }
        menu = match timing.tick {
            Some(index) => menu
                .menu(t!("menu.insert_tick"), Box::new(EditTick { index, remove: false }))
                .menu(t!("menu.remove_tick"), Box::new(EditTick { index, remove: true })),
            None => {
                let index = timing.ticks;
                menu.menu(t!("menu.append_tick"), Box::new(EditTick { index, remove: false }))
            }
        };
        menu.separator()
    }

    fn on_middle_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        self.drag = Some(Drag::Pan { last: ev.position });
        cx.notify();
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let p = self.to_logical(position);
        // The first move of a drag still sees the scene without a preview.
        let lanes = self.lanes_at_start.get_or_insert_with(|| lanes_of(&self.scene));
        let Some(drag) = self.drag.as_mut() else { return };
        match drag {
            Drag::Move { start, dx, dy, moved, align, guides, .. } => {
                *dx = snap(p.x - start.x);
                *dy = snap(p.y - start.y);
                guides.clear();
                // Swimlanes move sideways only, within their row.
                if let Some((left, right)) = lane_room(lanes, moved) {
                    *dx = dx.clamp(left, right);
                    *dy = 0.0;
                } else if let Some(targets) = align {
                    // Lined up from where the mouse is, not from the grid, so that a center a
                    // few pixels beside an edge can be reached; the grid where nothing lines up.
                    let (raw_x, raw_y) = (p.x - start.x, p.y - start.y);
                    let (sx, sy, lines) = targets.snap(raw_x, raw_y, align::REACH / self.zoom);
                    (*dx, *dy, *guides) = (sx.unwrap_or(*dx), sy.unwrap_or(*dy), lines);
                }
            }
            Drag::Resize { handle, original, start, rect, .. } => {
                *rect =
                    handle.resize(*original, snap(p.x - start.x), snap(p.y - start.y), MIN_NODE);
            }
            Drag::Waypoint { current, .. } => *current = snap_point(p),
            Drag::RubberBand { current, .. }
            | Drag::Connect { current, .. }
            | Drag::Reorder { current, .. }
            | Drag::MessageLabel { current, .. }
            | Drag::ConstraintLabel { current, .. }
            | Drag::LineConstraint { current, .. }
            | Drag::KeywordLabel { current, .. }
            | Drag::HandleLine { current, .. }
            | Drag::TimingLine { current, .. } => *current = p,
            Drag::RegionLine { current, .. }
            | Drag::FreeLine { current, .. }
            | Drag::LineEnd { current, .. }
            | Drag::LifelineEnd { current, .. }
            | Drag::Gate { current, .. } => *current = snap_point(p),
            Drag::Pan { last } => {
                let delta = position - *last;
                *last = position;
                self.pan = self.pan.offset(f32::from(delta.x), f32::from(delta.y));
            }
            Drag::RightPan { start, last, panning } => {
                // A hand that shakes a little while clicking does not pan yet.
                let moved = position - *start;
                *panning |= f32::from(moved.x).hypot(f32::from(moved.y)) > RIGHT_PAN_SLOP;
                if *panning {
                    let delta = position - *last;
                    self.pan = self.pan.offset(f32::from(delta.x), f32::from(delta.y));
                }
                *last = position;
            }
        }
        if matches!(self.drag, Some(Drag::Pan { .. } | Drag::RightPan { panning: true, .. })) {
            self.keep_in_view(cx);
        }
        cx.notify();
    }

    fn end_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let p = self.to_logical(position);
        let lanes = self.lanes_at_start.take().unwrap_or_default();
        match self.drag.take() {
            Some(Drag::Move { dx: 0.0, dy: 0.0, reselect: Some(id), .. }) => {
                self.update_workspace(cx, |ws| ws.select(vec![id]));
            }
            Some(Drag::Move { dx, dy, moved, .. }) => {
                // A swimlane dropped beside others takes its place in their row.
                let lanes = {
                    let ws = self.workspace.read(cx);
                    lane_order(ws.doc.model(), &self.scene, &lanes, &moved, dx)
                };
                match lanes {
                    Some(groups) => self.update_workspace(cx, |ws| ws.move_groups(&groups)),
                    None => self.update_workspace(cx, |ws| ws.move_nodes(&moved, dx, dy)),
                }
            }
            Some(Drag::Resize { presentation, original, rect, .. }) if rect != original => {
                self.update_workspace(cx, |ws| ws.set_bounds(presentation, rect));
            }
            Some(Drag::Waypoint { handle, original, current }) => {
                let route = scene::drag_handle(&original, handle, current);
                if route != original.route() {
                    self.update_workspace(cx, |ws| ws.set_route(original.id, route));
                }
            }
            Some(Drag::FreeLine { start, .. }) => {
                let end = snap_point(p);
                // A click without dragging draws nothing.
                if (end.x - start.x).abs() + (end.y - start.y).abs() > 4.0 {
                    self.update_workspace(cx, |ws| {
                        ws.create_free_line(start, end);
                        ws.tool = Tool::Select;
                    });
                }
            }
            Some(Drag::LineEnd { line, end, current }) => {
                self.update_workspace(cx, |ws| ws.set_free_line_end(line, end, current));
            }
            Some(Drag::LifelineEnd { presentation, current, .. }) => {
                self.update_workspace(cx, |ws| ws.set_lifeline_end(presentation, current.y));
            }
            Some(Drag::Gate { message, current, .. }) => {
                self.update_workspace(cx, |ws| ws.set_gate(message, current.x));
            }
            Some(Drag::RubberBand { start, extend, .. }) => {
                let area = Rect::from_corners(start, p);
                let mut hits = scene::nodes_in(&self.scene, area);
                // Free lines count like nodes when both ends lie inside.
                let lines: Vec<Id> = self
                    .scene
                    .edges
                    .iter()
                    .filter(|e| e.points.iter().all(|&q| area.contains(q)))
                    .filter(|e| self.is_free_line(e.id, cx))
                    .map(|e| e.id)
                    .collect();
                hits.extend(lines);
                self.update_workspace(cx, |ws| {
                    if extend {
                        let mut selection = ws.selection.clone();
                        selection.extend(hits.into_iter().filter(|h| !ws.selection.contains(h)));
                        ws.select(selection);
                    } else {
                        ws.select(hits);
                    }
                });
            }
            Some(Drag::Connect { source, start, current })
                if self.workspace.read(cx).tool == Tool::TopicLink =>
            {
                match self.topic_at(p, cx) {
                    Some(target) if target != source => self.update_workspace(cx, |ws| {
                        ws.link_topics(source, target);
                        ws.tool = Tool::Select;
                    }),
                    // Released on the source: wait for the second click.
                    Some(_) => self.drag = Some(Drag::Connect { source, start, current }),
                    None => {}
                }
            }
            Some(Drag::Connect { source, start, current }) => {
                let tool = self.workspace.read(cx).tool;
                let target = match tool {
                    Tool::Edge(edge_tool) => self.connect_target(edge_tool, p, cx),
                    _ => None,
                };
                match (tool, target) {
                    (Tool::Edge(edge_tool), Some(target)) if target != source => {
                        self.finish_connect(edge_tool, source, target, start, p, cx);
                    }
                    // Released on the source: wait for the second click.
                    (Tool::Edge(_), Some(_)) => {
                        self.drag = Some(Drag::Connect { source, start, current });
                    }
                    _ => {}
                }
            }
            Some(Drag::HandleLine { source, start, current, message }) => {
                let tool = if message { EdgeTool::Message } else { EdgeTool::Association };
                match self.connect_target(tool, p, cx) {
                    Some(target) if target != source => {
                        self.offer_connections(source, target, start, position, cx);
                    }
                    // Released on its own element, or clicked without dragging: the next click
                    // picks the target, as with the tools.
                    Some(_) => {
                        self.drag = Some(Drag::HandleLine { source, start, current, message });
                    }
                    None if start.distance(p) * self.zoom < CLICK_SLOP => {
                        self.drag = Some(Drag::HandleLine { source, start, current, message });
                    }
                    None => {}
                }
            }
            Some(Drag::Reorder { element, start, current })
                if (current.y - start.y).abs() > 6.0 =>
            {
                if let Some(slot) = self.scene.sequence.as_ref().and_then(|l| l.slot_at(current.y))
                {
                    self.update_workspace(cx, |ws| ws.move_to_slot(element, slot));
                }
            }
            Some(Drag::MessageLabel { message, origin, start, current })
                if start.distance(current) > 2.0 =>
            {
                let to = origin.offset(current.x - start.x, current.y - start.y);
                self.update_workspace(cx, |ws| ws.place_message_label(message, to));
            }
            Some(Drag::ConstraintLabel { constraint, start, current })
                if start.distance(current) > 2.0 =>
            {
                let by = MPoint::new(current.x - start.x, current.y - start.y);
                self.update_workspace(cx, |ws| ws.move_constraint_label(constraint, by));
            }
            Some(Drag::LineConstraint { edge, start, current })
                if start.distance(current) > 2.0 =>
            {
                let by = MPoint::new(current.x - start.x, current.y - start.y);
                self.update_workspace(cx, |ws| ws.shift_line_constraints(edge, by));
            }
            Some(Drag::KeywordLabel { edge, origin, middle, start, current })
                if start.distance(current) > 2.0 =>
            {
                let offset = MPoint::new(
                    origin.x + current.x - start.x - middle.x,
                    origin.y + current.y - start.y - middle.y,
                );
                self.update_workspace(cx, |ws| ws.place_keyword_label(edge, offset));
            }
            Some(Drag::RegionLine { presentation, index, state, vertical, current }) => {
                let offset = if vertical { current.x - state.x } else { current.y - state.y };
                self.update_workspace(cx, |ws| ws.move_region_line(presentation, index, offset));
            }
            Some(Drag::RightPan { start, panning: false, .. }) => self.open_context_menu(start, cx),
            // Clicked without dragging: the next click ends it.
            Some(Drag::TimingLine { tool, lane, start, current })
                if start.distance(p) * self.zoom < CLICK_SLOP =>
            {
                self.drag = Some(Drag::TimingLine { tool, lane, start, current });
            }
            Some(Drag::TimingLine { tool, lane, start, .. }) => {
                self.finish_timing_line(tool, lane, start, p, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.hover = None;
        let delta = ev.delta.pixel_delta(px(16.0));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if ev.modifiers.control {
            self.zoom_at(ev.position, (1.0 + dy * 0.002).clamp(0.5, 2.0), cx);
        } else if ev.modifiers.shift {
            self.pan = self.pan.offset(dy, dx);
        } else {
            self.pan = self.pan.offset(dx, dy);
        }
        self.keep_in_view(cx);
        cx.notify();
    }

    /// Two fingers spread or pinched on a touchpad zoom about the point between them.
    fn on_pinch(&mut self, ev: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.delta != 0.0 {
            self.hover = None;
            self.zoom_at(ev.position, (1.0 + ev.delta).clamp(0.5, 2.0), cx);
            cx.notify();
        }
    }

    fn on_drop(&mut self, dragged: &DraggedElement, window: &mut Window, cx: &mut Context<Self>) {
        // Model elements cannot be shown on a structogram, nor without a diagram.
        if self.shown_diagram.is_none() || self.shown_structogram().is_some() {
            return;
        }
        let at = snap_point(self.to_logical(window.mouse_position()));
        let id = dragged.id;
        self.update_workspace(cx, |ws| ws.show_element(id, at));
    }

    /// SVG files dropped on a diagram become pictures where they were dropped, each a little
    /// below and right of the one before.
    fn on_drop_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown_diagram.is_none() || self.shown_structogram().is_some() {
            return;
        }
        let at = snap_point(self.to_logical(window.mouse_position()));
        let paths = paths.paths().to_vec();
        self.update_workspace(cx, |ws| {
            let mut offset = 0.0;
            let mut added = Vec::new();
            for path in &paths {
                if ws.add_picture(path, at.offset(offset, offset)) {
                    added.extend(ws.selection.iter().copied());
                    offset += 20.0;
                }
            }
            if !added.is_empty() {
                ws.select(added);
            }
        });
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        self.drag = None;
        self.editing = None;
        self.new_member_when_drawn = None;
        self.offer = None;
        self.hand = false;
        self.update_workspace(cx, |ws| ws.tool = Tool::Select);
    }

    fn update_workspace(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Workspace)) {
        self.workspace.update(cx, |ws, cx| {
            f(ws);
            cx.notify();
        });
        cx.notify();
    }

    // ----- In-place editing ------------------------------------------------------------------

    /// Starts editing the name or member row under `p`. Returns whether there was one.
    fn start_edit_at(&mut self, p: MPoint, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let row = scene::row_at(&self.scene, p);
        let mut slot_of = None;
        // The rectangle of the row, and that of all rows of its text, for a text on several
        // lines.
        let (presentation, element, role, rect, whole, style) = match row {
            Some((node, row)) if matches!(node.figure, Figure::Text | Figure::Topic { .. }) => {
                let text = self.free_text(node.id, cx).unwrap_or_default();
                let rect = node.rect;
                let style = EditStyle { size: row.size, color: row.color, ..EditStyle::default() };
                self.workspace.update(cx, |ws, cx| {
                    ws.select(vec![node.id]);
                    cx.notify();
                });
                self.open_editor(node.id, None, true, rect, style, text, true, window, cx);
                return true;
            }
            Some((node, row)) => {
                let Some(element) = row.element else { return false };
                let rect = if row.role == RowRole::Name && matches!(node.figure, Figure::Note) {
                    node.rect.inflate(-4.0)
                } else {
                    row.rect
                };
                if matches!(row.role, RowRole::Slot | RowRole::Crud) {
                    slot_of = node.element;
                }
                let whole = node
                    .rows
                    .iter()
                    .filter(|r| r.element == row.element && r.role == row.role)
                    .map(|r| r.rect)
                    .fold(rect, |a, b| a.union(&b));
                let style = EditStyle {
                    size: row.size,
                    bold: row.bold,
                    italic: row.italic,
                    align: row.align,
                    color: row.color,
                    node_fill: node.fill,
                };
                (node.id, element, row.role, rect, whole, style)
            }
            // A message of a sequence diagram: edit its label.
            None => {
                let Some(id) = scene::hit_test(&self.scene, p, self.hit_tolerance()) else {
                    return false;
                };
                let Some(edge) = self.scene.edge(id).filter(|e| e.fixed) else { return false };
                let Some(element) = self.reorderable(id, cx) else { return false };
                let (a, b) = (edge.points[0], edge.points[1]);
                let x = if edge.points.len() > 2 { a.x } else { (a.x + b.x) / 2.0 - 70.0 };
                let rect = Rect::new(x, a.y - 20.0, 140.0, 16.0);
                (id, element, RowRole::Name, rect, rect, EditStyle::default())
            }
        };
        let model = self.workspace.read(cx).doc.model();
        let Some(e) = model.get(element) else { return false };
        let (text, multi_line) = match e.kind() {
            ElementKind::Comment(c) => (c.body.clone(), true),
            ElementKind::InteractionOperand(o) => (o.guard.clone(), false),
            // A call and the reply answering it share the return value.
            ElementKind::Message(m) if m.sort == umlcraft_model::MessageSort::Reply => {
                (umlcraft_notation::sequence_edit::return_value(model, element), false)
            }
            ElementKind::Message(m) => {
                let call = if m.arguments.is_empty() {
                    e.name().to_owned()
                } else {
                    format!("{}({})", e.name(), m.arguments)
                };
                let value = umlcraft_notation::sequence_edit::return_value(model, element);
                let text = if value.is_empty() { call } else { format!("{call} : {value}") };
                (text, false)
            }
            // A state's row `trigger [guard] / effect`, read back by `apply_text`.
            ElementKind::InternalTransition(t) => (t.label(), false),
            // A transition's label as drawn: a name it may have, then `trigger [guard] / effect`.
            ElementKind::Transition(t) => {
                let label = t.label();
                let parts = [e.name(), label.as_str()];
                (
                    parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" "),
                    false,
                )
            }
            // A requirement's rows `Id = …` and `text = …` edit what follows the `=`.
            ElementKind::Requirement(r) if role == RowRole::RequirementId => {
                (r.identifier.clone(), false)
            }
            ElementKind::Requirement(r) if role == RowRole::RequirementText => {
                (r.text.clone(), true)
            }
            _ if role == RowRole::Member => (member_text(model, element), false),
            // A CRUD cell's letters.
            _ if role == RowRole::Crud => {
                let function = slot_of.unwrap_or(element);
                let access = umlcraft_notation::crud::accesses(model)
                    .get(&(function, element))
                    .copied()
                    .unwrap_or_default();
                (access.to_string(), false)
            }
            // A slot shows as `name = value`; only the value is taken back.
            _ if role == RowRole::Slot => {
                let value = slot_of
                    .and_then(|o| object::slots(model, o).into_iter().find(|(a, _)| *a == element))
                    .map(|(_, v)| v)
                    .unwrap_or_default();
                (format!("{} = {value}", e.name()), false)
            }
            _ => (e.name().to_owned(), false),
        };
        // A text with a line break opens the editor for several lines, which keeps the break,
        // over all its lines.
        let multi_line = multi_line || text.contains('\n');
        let rect = if multi_line && !matches!(e.kind(), ElementKind::Comment(_)) {
            let lines = text.split('\n').count() as f32;
            Rect::new(whole.x, whole.y, whole.width, whole.height.max(lines * scene::LABEL_HEIGHT))
        } else {
            rect
        };
        let node_id = presentation;
        self.workspace.update(cx, |ws, cx| {
            ws.select(vec![node_id]);
            ws.selected_element = Some(element);
            cx.notify();
        });
        self.open_editor(element, slot_of, false, rect, style, text, multi_line, window, cx);
        if let Some(edit) = &mut self.editing
            && matches!(role, RowRole::RequirementId | RowRole::RequirementText)
        {
            edit.requirement = Some(role);
        }
        if let Some(edit) = &mut self.editing
            && role == RowRole::Crud
        {
            edit.crud = true;
        }
        true
    }

    /// The text of the free text `presentation` on the active diagram.
    fn free_text(&self, presentation: Id, cx: &App) -> Option<String> {
        let ws = self.workspace.read(cx);
        match &ws.doc.model().view(ws.active_diagram?)?.get(presentation)?.shape {
            umlcraft_model::Shape::Text { text, .. }
            | umlcraft_model::Shape::Topic { text, .. } => Some(text.clone()),
            _ => None,
        }
    }

    /// Opens the in-place editor for `element` over `rect`, holding `text`.
    #[allow(clippy::too_many_arguments)]
    fn open_editor(
        &mut self,
        element: Id,
        slot_of: Option<Id>,
        free_text: bool,
        rect: Rect,
        style: EditStyle,
        text: String,
        multi_line: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Focus once the editor is on screen; the click itself still focuses the canvas. The
        // default name of something just made is selected, so typing replaces it.
        let original = text.clone();
        let select = std::mem::take(&mut self.select_when_drawn);
        // Opened by a double click, the cursor goes to the end of the text, not the start.
        let last_line = text.matches('\n').count() as u32;
        // The same for a line and an area, whose states are of different types.
        macro_rules! focus_when_drawn {
            ($state:expr) => {{
                let focus = $state.clone();
                window.on_next_frame(move |window, cx| {
                    focus.update(cx, |s, cx| {
                        s.focus(window, cx);
                        if select {
                            s.select_all(window, cx);
                        } else {
                            let mut end = s.cursor_position();
                            (end.line, end.character) = (last_line, u32::MAX);
                            s.set_cursor_position(end, window, cx);
                        }
                    });
                });
            }};
        }
        let editor = if multi_line {
            let state = cx.new(|cx| TextareaState::new(window, cx).default_value(text));
            focus_when_drawn!(state);
            let subscription =
                cx.subscribe_in(&state, window, |this, _, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Blur) {
                        this.commit_edit(cx);
                    }
                });
            (Editor::Area(state), subscription)
        } else {
            let state = cx.new(|cx| InputState::new(window, cx).default_value(text));
            focus_when_drawn!(state);
            let subscription =
                cx.subscribe_in(&state, window, |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => {
                        // The field goes away with the focus in it, and with no focus commands
                        // reach nothing; a row that follows takes it when it is drawn.
                        this.focus_handle.focus(window, cx);
                        this.finish_edit(true, cx);
                    }
                    InputEvent::Blur => this.commit_edit(cx),
                    _ => {}
                });
            (Editor::Line(state), subscription)
        };
        self.editing = Some(InlineEdit {
            diagram: self.workspace.read(cx).active_diagram,
            element,
            slot_of,
            free_text,
            rect,
            style,
            original,
            new_member: None,
            end: None,
            requirement: None,
            crud: false,
            editor: editor.0,
            _subscription: editor.1,
        });
        cx.notify();
    }

    /// Opens an editor for the role or multiplicity of the association end `hit` names.
    fn open_end_editor(&mut self, hit: EndLabelHit, window: &mut Window, cx: &mut Context<Self>) {
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let reading = ws.cardinality_reading();
        let Some(view) = ws.active_diagram.and_then(|d| model.view(d)) else { return };
        let Some(mut association) = view.get(hit.edge).and_then(|p| p.element) else { return };
        let mut end = hit.end;
        // An IE or IDEF1X relationship line: each end is a participation's.
        if let Some(ElementKind::ErRelationship(_)) = model.get(association).map(|e| e.kind()) {
            let diagram = ws.active_diagram;
            let part = diagram.and_then(|d| er::line_participation(model, d, hit.edge, hit.end));
            let Some(part) = part else { return };
            (association, end) = (part, 0);
        }
        let text = match model.get(association).map(|e| e.kind()) {
            Some(ElementKind::Association(p)) => {
                let Some(end) = p.ends.get(hit.end) else { return };
                if hit.multiplicity {
                    end.multiplicity.map(|m| m.to_string()).unwrap_or_default()
                } else {
                    member::role_text(end)
                }
            }
            Some(ElementKind::ErParticipation(_)) if hit.multiplicity => {
                let shown = ws.shown_cardinality(association);
                shown.map(|c| reading.text(c)).unwrap_or_default()
            }
            Some(ElementKind::ErParticipation(p)) => p.role.clone(),
            _ => return,
        };
        self.workspace.update(cx, |ws, cx| {
            ws.select(vec![hit.edge]);
            ws.selected_element = Some(association);
            cx.notify();
        });
        let rect = Rect::new(hit.rect.x, hit.rect.y, hit.rect.width.max(80.0), hit.rect.height);
        self.open_editor(
            association,
            None,
            false,
            rect,
            EditStyle::default(),
            text,
            false,
            window,
            cx,
        );
        if let Some(edit) = &mut self.editing {
            edit.end = Some((end, hit.multiplicity, reading));
        }
    }

    /// Opens an empty row where `hit` says a new member goes; what is typed there becomes the
    /// member on committing, nothing if the row stays empty.
    fn open_new_member(
        &mut self,
        hit: CompartmentHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workspace.update(cx, |ws, cx| {
            ws.select(vec![hit.node]);
            cx.notify();
        });
        let style = EditStyle {
            size: hit.new_row.height / scene::LINE_SPACING,
            node_fill: self.scene.node(hit.node).and_then(|n| n.fill),
            ..EditStyle::default()
        };
        self.open_editor(
            hit.element,
            None,
            false,
            hit.new_row,
            style,
            String::new(),
            false,
            window,
            cx,
        );
        if let Some(edit) = &mut self.editing {
            edit.new_member = Some(NewMember {
                node: hit.node,
                owner: hit.element,
                compartment: hit.compartment,
                after: hit.last,
            });
        }
    }

    /// Writes the in-place edit back, if one is open.
    pub fn commit_edit(&mut self, cx: &mut Context<Self>) {
        self.finish_edit(false, cx);
    }

    /// Writes the in-place edit back once another diagram is active than the one it began on
    /// (a tab, the model tree or an MCP tool switched), before switching drops the editor.
    fn commit_if_switched(&mut self, cx: &mut Context<Self>) {
        let active = self.workspace.read(cx).active_diagram;
        if self.editing.as_ref().is_some_and(|edit| edit.diagram != active) {
            self.commit_edit(cx);
        }
    }

    /// Changes the workspace as [`DiagramCanvas::update_workspace`] does, on `diagram`: see
    /// [`on_diagram`].
    fn update_on<R>(
        &mut self,
        diagram: Option<Id>,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Workspace) -> R,
    ) -> R {
        self.workspace.update(cx, |ws, cx| {
            let result = on_diagram(ws, diagram, f);
            cx.notify();
            result
        })
    }

    /// Writes the in-place edit back; with `enter`, a new member is followed by an empty row
    /// for the next one, as long as rows are filled in.
    fn finish_edit(&mut self, enter: bool, cx: &mut Context<Self>) {
        let Some(edit) = self.editing.take() else { return };
        // After a switch to another diagram, still to the diagram the editing began on.
        let diagram = edit.diagram;
        let text = match &edit.editor {
            Editor::Line(s) => s.read(cx).value().to_string(),
            Editor::Area(s) => s.read(cx).value().to_string(),
        };
        if let Some((end, multiplicity, reading)) = edit.end {
            if text != edit.original {
                self.update_on(diagram, cx, |ws| {
                    ws.set_end_text_read(edit.element, end, multiplicity, &text, reading)
                });
            }
            cx.notify();
            return;
        }
        if let Some(new) = edit.new_member {
            let added = self.update_on(diagram, cx, |ws| {
                ws.add_member(new.owner, new.compartment, new.after, &text)
            });
            if enter && added.is_some() {
                self.new_member_when_drawn = Some((new.node, new.compartment));
            }
            cx.notify();
            return;
        }
        if text == edit.original {
            cx.notify();
            return;
        }
        let element = edit.element;
        if let (true, Some(function)) = (edit.crud, edit.slot_of) {
            self.update_on(diagram, cx, |ws| ws.set_crud(function, element, &text));
            return;
        }
        if let Some(role) = edit.requirement {
            let text_row = role == RowRole::RequirementText;
            self.update_on(diagram, cx, |ws| ws.set_requirement_field(element, text_row, &text));
            return;
        }
        match edit.slot_of {
            _ if edit.free_text => {
                self.update_on(diagram, cx, |ws| ws.set_free_text(element, &text))
            }
            Some(object) => self.update_on(diagram, cx, |ws| ws.set_slot(object, element, &text)),
            None => self.update_on(diagram, cx, |ws| ws.apply_text(element, &text)),
        }
    }
}

impl DiagramCanvas {
    /// The commands of diagrams, which the canvas handles itself.
    fn diagram_actions(&self, element: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        element
            // Deleting, selecting all, line shapes and zooming bubble up to the main view.
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(|this, _: &ResetLineEnds, _, cx| {
                let edges: Vec<Id> = this.selected_edges(cx).iter().map(|e| e.id).collect();
                this.update_workspace(cx, |ws| ws.reset_line_ends(&edges));
            }))
            .on_action(cx.listener(|this, _: &AddSubtopic, _, cx| {
                let Some(topic) = this.workspace.read(cx).selected_topic() else { return };
                this.edit_when_drawn = this.workspace.update(cx, |ws, _| ws.add_subtopic(topic));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &AddSiblingTopic, _, cx| {
                let Some(topic) = this.workspace.read(cx).selected_topic() else { return };
                this.edit_when_drawn =
                    this.workspace.update(cx, |ws, _| ws.add_sibling_topic(topic));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFold, _, cx| {
                let Some(topic) = this.workspace.read(cx).selected_topic() else { return };
                this.update_workspace(cx, |ws| ws.update_topic(topic, |f, _, _| *f = !*f));
            }))
            .on_action(cx.listener(|this, _: &AddAttribute, window, cx| {
                this.add_member_row(Compartment::Attributes, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AddOperation, window, cx| {
                this.add_member_row(Compartment::Operations, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AddLiteral, window, cx| {
                this.add_member_row(Compartment::Literals, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AddExtensionPoint, _, cx| {
                let point = match (this.selected_use_case(cx), this.selected_extend(cx)) {
                    (Some(use_case), _) => this
                        .workspace
                        .update(cx, |ws, _| ws.add_item(use_case, NewItem::ExtensionPoint)),
                    (_, Some(extend)) => {
                        this.workspace.update(cx, |ws, _| ws.add_extension_point_for(extend))
                    }
                    _ => return,
                };
                this.edit_when_drawn = point;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ResetLabels, _, cx| {
                let selection = this.workspace.read(cx).selection.clone();
                let edges: Vec<Id> =
                    selection.into_iter().filter(|&id| this.scene.edge(id).is_some()).collect();
                this.update_workspace(cx, |ws| ws.reset_labels(&edges));
            }))
            .on_action(cx.listener(|this, a: &ConnectAs, _, cx| {
                this.offer = None;
                this.finish_connect(a.tool, a.source, a.target, a.start, a.end, cx);
            }))
            .on_action(cx.listener(|this, a: &ChangeRelationship, _, cx| {
                this.update_workspace(cx, |ws| ws.change_relationship(a.edge, a.tool));
            }))
            .on_action(cx.listener(|this, a: &SetSharedStyle, _, cx| {
                this.update_workspace(cx, |ws| ws.set_shared_style(a.edge, a.style));
            }))
            .on_action(cx.listener(|this, a: &MakeAssociationClass, _, cx| {
                this.update_workspace(cx, |ws| ws.make_association_class(a.edge));
            }))
            .on_action(cx.listener(|this, a: &DeleteMember, _, cx| {
                this.update_workspace(cx, |ws| ws.delete_element(a.member));
            }))
            .on_action(cx.listener(|this, a: &SetMemberType, _, cx| {
                this.update_workspace(cx, |ws| ws.set_member_type(a.member, a.type_ref.clone()));
            }))
            .on_action(cx.listener(|this, a: &SetTimingState, _, cx| {
                let a = a.clone();
                this.update_workspace(cx, |ws| {
                    ws.set_timing_state(a.lifeline, a.tick, a.state, a.continuous);
                });
            }))
            .on_action(cx.listener(|this, a: &EditTick, _, cx| {
                let a = a.clone();
                this.update_workspace(cx, |ws| {
                    if let Some(diagram) = ws.active_timing() {
                        ws.edit_tick(diagram, a.index, a.remove);
                    }
                });
            }))
            .on_action(cx.listener(|this, a: &SetAssociationEnd, _, cx| {
                this.update_workspace(cx, |ws| {
                    ws.set_association_end(a.association, a.end, a.change)
                });
            }))
    }
}

impl Focusable for DiagramCanvas {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// How far the swimlanes among `moved` may go to the left (as a negative) and to the right:
/// within the row of lanes side by side with them, over their neighbours, whose places they
/// take when dropped ([`lane_order`]); `None` when no swimlane moves.
fn lane_room(lanes: &[(Id, Rect)], moved: &[Id]) -> Option<(f32, f32)> {
    let (moving, staying): (Vec<Rect>, Vec<Rect>) = {
        let (moving, staying): (Vec<_>, Vec<_>) =
            lanes.iter().partition(|(id, _)| moved.contains(id));
        let rects = |l: Vec<&(Id, Rect)>| l.into_iter().map(|(_, r)| *r).collect();
        (rects(moving), rects(staying))
    };
    if moving.is_empty() {
        return None;
    }
    let (mut left, mut right) = (f32::NEG_INFINITY, f32::INFINITY);
    for m in &moving {
        let row: Vec<Rect> = staying.iter().copied().filter(|s| side_by_side(*m, *s)).collect();
        if row.is_empty() {
            continue;
        }
        let start = row.iter().map(|s| s.x).fold(m.x, f32::min);
        let end = row.iter().map(|s| s.right()).fold(m.right(), f32::max);
        left = left.max(start - m.x);
        right = right.min(end - m.right());
    }
    Some((left.min(0.0), right.max(0.0)))
}

/// The swimlanes of `scene` and where they are drawn.
fn lanes_of(scene: &Scene) -> Vec<(Id, Rect)> {
    scene
        .nodes
        .iter()
        .filter(|n| matches!(n.figure, Figure::Partition { .. }))
        .map(|n| (n.id, n.rect))
        .collect()
}

/// Whether two swimlanes stand side by side: their heights overlap.
fn side_by_side(a: Rect, b: Rect) -> bool {
    a.y < b.bottom() && b.y < a.bottom()
}

/// Where the lanes of a row go when the one swimlane among `moved` (with what lies in it) is
/// dropped `dx` from where it stood: in the order of their centres, next to each other from
/// the row's left edge, each keeping its width. `lanes` are where they stood when the drag
/// began; `scene` finds what lies in the others. One group per lane that moves, with what lies
/// in it and how far; `None` unless one swimlane and only its contents moved beside others.
fn lane_order(
    model: &Model,
    scene: &Scene,
    lanes: &[(Id, Rect)],
    moved: &[Id],
    dx: f32,
) -> Option<Vec<(Vec<Id>, f32)>> {
    let mut moving = lanes.iter().filter(|(id, _)| moved.contains(id));
    let &(lane, rect) = moving.next()?;
    if moving.next().is_some() {
        return None;
    }
    let mut row: Vec<(Id, Rect)> =
        lanes.iter().copied().filter(|&(id, r)| id != lane && side_by_side(rect, r)).collect();
    if row.is_empty() {
        return None;
    }
    row.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let start = row.iter().map(|(_, r)| r.x).fold(rect.x, f32::min);
    let centre = rect.center().x + dx;
    let at = row.iter().filter(|(_, r)| r.center().x < centre).count();
    row.insert(at, (lane, rect));
    let mut x = start;
    let mut groups = Vec::new();
    for (id, r) in row {
        let shift = x - r.x;
        x += r.width;
        if shift == 0.0 {
            continue;
        }
        let members = if id == lane {
            moved.to_vec()
        } else {
            // What the dragged lane carries may lie over this one by now.
            scene::with_contents(model, scene, &[id])
                .into_iter()
                .filter(|p| !moved.contains(p))
                .collect()
        };
        groups.push((members, shift));
    }
    Some(groups)
}

/// Logical → screen mapping for one frame.
#[derive(Clone, Copy)]
struct Transform {
    origin: Point<Pixels>,
    pan: MPoint,
    zoom: f32,
}

impl Transform {
    fn pt(&self, p: MPoint) -> Point<Pixels> {
        self.origin + point(px(self.pan.x + p.x * self.zoom), px(self.pan.y + p.y * self.zoom))
    }

    fn len(&self, v: f32) -> Pixels {
        px(v * self.zoom)
    }

    fn rect(&self, r: Rect) -> Bounds<Pixels> {
        Bounds::new(self.pt(r.origin()), size(self.len(r.width), self.len(r.height)))
    }

    fn to_logical(self, p: Point<Pixels>) -> MPoint {
        MPoint::new(
            (f32::from(p.x - self.origin.x) - self.pan.x) / self.zoom,
            (f32::from(p.y - self.origin.y) - self.pan.y) / self.zoom,
        )
    }
}

#[derive(Clone, Copy)]
struct Colors {
    background: Hsla,
    grid: Hsla,
    fill: Hsla,
    line: Hsla,
    text: Hsla,
    muted: Hsla,
    selection: Hsla,
}

struct Painter<'a> {
    t: Transform,
    c: Colors,
    font_family: SharedString,
    window: &'a mut Window,
    cx: &'a mut App,
    /// The fill color chosen for the node being painted, as drawn in this theme.
    node_fill: Option<Hsla>,
    /// The line color chosen for the edge being painted, likewise.
    edge_line: Option<Hsla>,
    /// Members show their visibility in UmlCraft's own column.
    column: bool,
    images: &'a mut crate::images::Images,
}

pub(crate) fn hsla(c: Color) -> Hsla {
    Hsla::from(Rgba {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: f32::from(c.a) / 255.0,
    })
}

impl Painter<'_> {
    fn line(&mut self, points: &[MPoint], width: f32, color: Hsla, style: LineStyle) {
        if points.len() < 2 {
            return;
        }
        let mut path = PathBuilder::stroke(self.t.len(width));
        let dashes: Vec<Pixels> = style.dashes().iter().map(|&d| px(d * self.t.zoom)).collect();
        if !dashes.is_empty() {
            path = path.dash_array(&dashes);
        }
        path.move_to(self.t.pt(points[0]));
        for &p in &points[1..] {
            path.line_to(self.t.pt(p));
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn polygon(&mut self, points: &[MPoint], fill: Hsla, stroke: Hsla) {
        let screen: Vec<_> = points.iter().map(|&p| self.t.pt(p)).collect();
        let mut path = PathBuilder::fill();
        path.add_polygon(&screen, true);
        if let Ok(path) = path.build() {
            self.window.paint_path(path, fill);
        }
        let mut path = PathBuilder::stroke(self.t.len(1.0));
        path.add_polygon(&screen, true);
        if let Ok(path) = path.build() {
            self.window.paint_path(path, stroke);
        }
    }

    fn ellipse(&mut self, center: MPoint, rx: f32, ry: f32, fill: Hsla, stroke: Hsla, width: f32) {
        let build = |mut path: PathBuilder, t: &Transform| {
            let radii = point(t.len(rx), t.len(ry));
            path.move_to(t.pt(center.offset(rx, 0.0)));
            path.arc_to(radii, px(0.0), false, true, t.pt(center.offset(-rx, 0.0)));
            path.arc_to(radii, px(0.0), false, true, t.pt(center.offset(rx, 0.0)));
            path.close();
            path.build()
        };
        if let Ok(path) = build(PathBuilder::fill(), &self.t) {
            self.window.paint_path(path, fill);
        }
        if let Ok(path) = build(PathBuilder::stroke(self.t.len(width)), &self.t) {
            self.window.paint_path(path, stroke);
        }
    }

    fn paint(&self, paint: Paint) -> Hsla {
        let c = self.c;
        match paint {
            Paint::Fill => self.node_fill.unwrap_or(c.fill),
            Paint::Line => self.edge_line.unwrap_or(c.line),
            Paint::Background => c.background,
            Paint::Translucent => Hsla { a: 0.35, ..c.fill },
            Paint::Muted => c.muted,
            Paint::None => transparent_black(),
        }
    }

    fn primitive(&mut self, primitive: &Primitive) {
        let line = self.paint(Paint::Line);
        match primitive {
            Primitive::Polyline { points, width, style } => self.line(points, *width, line, *style),
            Primitive::Curve { points, width, style } => {
                self.line(&route::flatten(points), *width, line, *style)
            }
            Primitive::Polygon { points, fill } => self.polygon(points, self.paint(*fill), line),
            Primitive::Ellipse { center, rx, ry, fill, width } => {
                self.ellipse(*center, *rx, *ry, self.paint(*fill), line, *width)
            }
            Primitive::Frame { rect, width, radius, fill, border, style } => {
                let style = match style {
                    LineStyle::Solid => BorderStyle::Solid,
                    _ => BorderStyle::Dashed,
                };
                let (fill, border) = (self.paint(*fill), self.paint(*border));
                self.frame(*rect, *width, *radius, fill, border, style);
            }
        }
    }

    /// A rectangle with a border of `width`, centered on its outline like a Java stroke, and
    /// corners rounded by `radius`.
    fn frame(
        &mut self,
        r: Rect,
        width: f32,
        radius: f32,
        fill: Hsla,
        border: Hsla,
        style: BorderStyle,
    ) {
        let outer = self.t.rect(r.inflate(width / 2.0));
        let corners = if radius > 0.0 { self.t.len(radius + width / 2.0) } else { px(0.0) };
        self.window.paint_quad(quad(outer, corners, fill, self.t.len(width), border, style));
    }

    /// Draws one line of text inside `area` and returns the logical text width.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        area: Rect,
        font_size: f32,
        bold: bool,
        italic: bool,
        color: Hsla,
        align: LabelAlign,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let mut f = font(self.font_family.clone());
        if bold {
            f = f.bold();
        }
        if italic {
            f = f.italic();
        }
        let text: SharedString = text.to_owned().into();
        let run = TextRun { len: text.len(), font: f, color, ..Default::default() };
        let line = self.window.text_system().shape_line(text, self.t.len(font_size), &[run], None);
        let line_height = self.t.len(scene::line_height(font_size));
        let measured = f32::from(line.width()) / self.t.zoom;
        let (align, width) = match align {
            LabelAlign::Left => (TextAlign::Left, None),
            LabelAlign::Center => (TextAlign::Center, Some(self.t.len(area.width))),
            LabelAlign::Right => (TextAlign::Right, Some(self.t.len(area.width))),
        };
        let shift = umlcraft_notation::draw::baseline(font_size) - font_size * GPUI_BASELINE;
        let origin = area.origin().offset(0.0, shift);
        line.paint(self.t.pt(origin), line_height, align, width, self.window, self.cx).ok();
        measured
    }

    /// Whether the canvas is light, where a diagram's own colors are drawn as they are stored.
    /// The dark canvas draws their counterparts (see `dark_colors`).
    fn light(&self) -> bool {
        self.c.background.l > 0.5
    }

    /// A text color of its own, as drawn in this theme.
    fn ink(&self, color: Option<Color>) -> Hsla {
        match color.map(hsla) {
            None => self.c.text,
            Some(c) if self.light() => c,
            Some(c) => dark_colors::ink(
                c,
                self.c.text,
                &[self.node_fill.unwrap_or(self.c.fill), self.c.background],
                dark_colors::TEXT_CONTRAST,
            ),
        }
    }

    /// A node's fill color of its own, as drawn in this theme.
    fn own_fill(&self, color: Option<Color>) -> Option<Hsla> {
        let c = hsla(color?);
        Some(if self.light() { c } else { dark_colors::fill(c, self.c.fill, self.c.text) })
    }

    /// An edge's line color of its own, as drawn in this theme.
    fn own_line(&self, color: Option<Color>) -> Option<Hsla> {
        let c = hsla(color?);
        Some(if self.light() {
            c
        } else {
            dark_colors::ink(c, self.c.line, &[self.c.background], dark_colors::LINE_CONTRAST)
        })
    }

    fn row(&mut self, row: &Row) {
        let color = self.ink(row.color);
        let column = scene::visibility_column(&row.text).filter(|_| {
            self.column && row.role == RowRole::Member && row.align == LabelAlign::Left
        });
        let width = match column {
            // The visibility symbol centered in a column as wide as a "+", the rest after it.
            Some((symbol, rest)) => {
                let slot =
                    AppMeasure::new(self.cx, Display::default()).width("+", row.size, row.bold);
                let r = row.rect;
                let cell = Rect::new(r.x, r.y, slot, r.height);
                self.text(symbol, cell, row.size, row.bold, row.italic, color, LabelAlign::Center);
                let after = Rect::new(r.x + slot, r.y, r.width - slot, r.height);
                slot + self.text(
                    rest,
                    after,
                    row.size,
                    row.bold,
                    row.italic,
                    color,
                    LabelAlign::Left,
                )
            }
            None => {
                self.text(&row.text, row.rect, row.size, row.bold, row.italic, color, row.align)
            }
        };
        if row.underline {
            let x = draw::text_left(row.rect, width, row.align);
            let y = row.rect.y + row.size * draw::UNDERLINE;
            self.line(
                &[MPoint::new(x, y), MPoint::new(x + width, y)],
                1.0,
                color,
                LineStyle::Solid,
            );
        }
    }

    /// The grid, kept inside the corners rounded by `corner`.
    fn grid(&mut self, bounds: Bounds<Pixels>, corner: f32) {
        let step = GRID * self.t.zoom;
        if step < 8.0 {
            return;
        }
        // How far a line `inset` from an edge must stay off the perpendicular edge to keep
        // inside the corner's arc.
        let cut = |inset: f32| {
            if inset >= corner {
                0.0
            } else {
                let d = corner - inset.max(0.0);
                corner - (corner * corner - d * d).sqrt()
            }
        };
        let (left, right) = (f32::from(bounds.origin.x), f32::from(bounds.right()));
        let (top, bottom) = (f32::from(bounds.origin.y), f32::from(bounds.bottom()));
        let top_left = self.t.to_logical(bounds.origin);
        let bottom_right = self.t.to_logical(bounds.bottom_right());
        let mut x = (top_left.x / GRID).floor() * GRID;
        while x <= bottom_right.x {
            let sx = f32::from(self.t.pt(MPoint::new(x, 0.0)).x);
            let shorten = cut((sx - left).min(right - sx - 1.0));
            self.window.paint_quad(fill(
                Bounds::new(
                    point(px(sx), px(top + shorten)),
                    size(px(1.0), px(bottom - top - 2.0 * shorten)),
                ),
                self.c.grid,
            ));
            x += GRID;
        }
        let mut y = (top_left.y / GRID).floor() * GRID;
        while y <= bottom_right.y {
            let sy = f32::from(self.t.pt(MPoint::new(0.0, y)).y);
            let shorten = cut((sy - top).min(bottom - sy - 1.0));
            self.window.paint_quad(fill(
                Bounds::new(
                    point(px(left + shorten), px(sy)),
                    size(px(right - left - 2.0 * shorten), px(1.0)),
                ),
                self.c.grid,
            ));
            y += GRID;
        }
    }

    /// Paints a node's outline and its rows, except the row being edited in place.
    fn node(&mut self, node: &NodeShape, editing: Option<Id>) {
        self.node_fill = self.own_fill(node.fill);
        self.edge_line = self.own_line(node.stroke);
        for primitive in draw::figure(node) {
            self.primitive(&primitive);
        }
        if let Figure::Image { svg } = &node.figure {
            let bounds = self.t.rect(node.rect);
            self.images.paint(node.id, svg, bounds, self.window, self.cx);
        }
        self.edge_line = None;
        // The rows' own colors keep their contrast to the node's own fill.
        if !draw::rows_on_backdrop(node) {
            for row in &node.rows {
                if editing.is_some() && row.element == editing {
                    continue;
                }
                self.row(row);
            }
        }
        self.node_fill = None;
    }

    /// The rows of a node that stand on a backdrop, over the nodes drawn before: the labels of
    /// combined fragments, which lifelines and bars run beneath, in their opaque tab.
    fn rows_on_backdrop(&mut self, node: &NodeShape, editing: Option<Id>) {
        if let Some(tab) = draw::tab_backdrop(node) {
            self.primitive(&tab);
        }
        for row in &node.rows {
            if editing.is_some() && row.element == editing {
                continue;
            }
            self.backdrop(&row.text, row.rect, row.size, row.bold, row.align);
            self.row(row);
        }
    }

    /// The background behind a text, so that lines passing beneath it do not cross it.
    fn backdrop(&mut self, text: &str, area: Rect, size: f32, bold: bool, align: LabelAlign) {
        if text.is_empty() {
            return;
        }
        let width = AppMeasure::new(self.cx, Display::default()).width(text, size, bold);
        self.primitive(&draw::backdrop(area, width, size, align));
    }

    /// The backdrops of the labels of `edges` on a sequence diagram, painted before the lines
    /// so that lifelines passing beneath the labels do not cross them and no backdrop covers
    /// an arrowhead.
    fn label_backdrops(&mut self, edges: &[EdgeShape]) {
        for label in edges.iter().flat_map(|e| &e.labels) {
            self.backdrop(&label.text, draw::label_area(label), FONT_SIZE, false, label.align);
        }
    }

    /// Paints an edge with its labels.
    fn edge(&mut self, edge: &EdgeShape, selected: bool) {
        self.edge_line = self.own_line(edge.stroke);
        let color = if selected { self.c.selection } else { self.paint(Paint::Line) };
        let width = if selected { 2.0 } else { 1.0 };
        if edge.double {
            for side in draw::double_line(&edge.path()) {
                self.line(&side, width, color, edge.line);
            }
        } else {
            self.line(&edge.path(), width, color, edge.line);
        }
        for primitive in draw::end_markers(edge) {
            self.primitive(&primitive);
        }
        self.edge_line = None;
        if let Some(primitive) = draw::name_arrow(edge) {
            self.primitive(&primitive);
        }
        for label in &edge.labels {
            let text = self.ink(label.color);
            let area = draw::label_area(label);
            let width = self.text(&label.text, area, FONT_SIZE, false, false, text, label.align);
            if label.underline {
                let x = draw::text_left(area, width, label.align);
                let y = area.y + FONT_SIZE * draw::UNDERLINE;
                let points = [MPoint::new(x, y), MPoint::new(x + width, y)];
                self.line(&points, 1.0, text, LineStyle::Solid);
            }
        }
        for (rect, rows) in &edge.qualifiers {
            self.primitive(&draw::qualifier_box(*rect));
            for row in rows {
                self.row(row);
            }
        }
    }

    /// A square grip centered on `at`, as large at every zoom, filled with `fill` and framed
    /// in the selection color `border` wide.
    fn grip(&mut self, at: MPoint, fill: Hsla, border: f32) {
        let half = 3.5 / self.t.zoom;
        let square = self.t.rect(Rect::new(at.x - half, at.y - half, 2.0 * half, 2.0 * half));
        let s = self.c.selection;
        self.window.paint_quad(quad(square, px(1.0), fill, px(border), s, BorderStyle::Solid));
    }

    fn edge_handles(&mut self, edge: &EdgeShape) {
        for (handle, p) in edge.handles() {
            let fill = match handle {
                EdgeHandle::Waypoint(_) | EdgeHandle::Segment(_) => self.c.selection,
                EdgeHandle::Insert(_) => self.c.background,
            };
            self.grip(p, fill, 1.0);
        }
    }

    /// Filled square grips at `points`.
    fn grips(&mut self, points: &[MPoint]) {
        for &p in points {
            self.grip(p, self.c.selection, 1.0);
        }
    }

    fn selection(&mut self, r: Rect, handles: bool) {
        let s = self.c.selection;
        self.window.paint_quad(quad(
            self.t.rect(r.inflate(3.0)),
            px(2.0),
            transparent_black(),
            px(1.5),
            s,
            BorderStyle::Solid,
        ));
        if handles {
            for handle in Handle::ALL {
                self.grip(handle.position(r), self.c.background, 1.5);
            }
        }
    }

    /// Activation bars and the crosses of destroyed lifelines.
    fn sequence(&mut self, layout: &SequenceLayout) {
        for primitive in draw::sequence(layout) {
            self.primitive(&primitive);
        }
    }

    /// Line labels moved by `dx`, `dy`, where a drag would put them.
    fn label_preview<'l>(
        &mut self,
        labels: impl IntoIterator<Item = &'l scene::EdgeLabel>,
        dx: f32,
        dy: f32,
    ) {
        let s = self.c.selection;
        for label in labels {
            let moved = scene::EdgeLabel { anchor: label.anchor.offset(dx, dy), ..label.clone() };
            self.text(
                &moved.text,
                draw::label_area(&moved),
                FONT_SIZE,
                false,
                false,
                s,
                moved.align,
            );
        }
    }

    /// Where a dragged message or fragment would land.
    fn insertion_line(&mut self, layout: &SequenceLayout, y: f32) {
        let line = [MPoint::new(layout.left - 20.0, y), MPoint::new(layout.right + 20.0, y)];
        let s = self.c.selection;
        self.line(&line, 2.0, s, LineStyle::Solid);
    }

    /// A region selected on its own (in the properties panel), inside its selected state.
    fn region(&mut self, area: Rect) {
        let s = self.c.selection;
        self.window.paint_quad(quad(
            self.t.rect(area.inflate(-2.0)),
            px(0.0),
            Hsla { a: 0.10, ..s },
            px(1.5),
            s,
            BorderStyle::Solid,
        ));
    }

    fn rubber_band(&mut self, area: Rect) {
        let s = self.c.selection;
        self.window.paint_quad(quad(
            self.t.rect(area),
            px(0.0),
            Hsla { a: 0.08, ..s },
            px(1.0),
            s,
            BorderStyle::Dashed,
        ));
    }
}

impl Render for DiagramCanvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (active, tool) = {
            let ws = self.workspace.read(cx);
            (ws.active_diagram, ws.tool)
        };
        self.switch_viewport(active, cx);
        let structogram = self.shown_structogram();
        if self.home_pending && !self.bounds.get().is_empty() {
            self.home_pending = false;
            self.pan = self.home();
        }
        if !self.bounds.get().is_empty()
            && let Some(rect) = self.reveal_pending.take()
        {
            self.pan_to(rect);
        }
        let font_family = diagram_font();
        let key = {
            let ws = self.workspace.read(cx);
            ws.active_diagram
                .map(|d| (ws.doc.revision(), d, self.display, rust_i18n::locale().to_string()))
        };
        // While dragging or holding a spare row for a new member, the preview changes the scene.
        let has_spare = self.spare_row().is_some();
        let reuse = self.drag.is_none() && !has_spare && key.is_some() && key == self.scene_key;
        let scene = if reuse {
            self.scene.clone()
        } else {
            let ws = self.workspace.read(cx);
            let measure = FontMeasure::new(window, self.display);
            let scene = match ws.active_diagram {
                Some(d) if structogram.is_none() => {
                    scene::build(ws.doc.model(), d, &self.preview(), &measure)
                }
                _ => Scene::empty(),
            };
            Rc::new(scene)
        };
        // A scene with a drag or spare-row preview is not the plain one of this key.
        self.scene_key = if self.drag.is_none() && !has_spare { key } else { None };
        self.scene = scene.clone();
        if !reuse {
            let ws = self.workspace.read(cx);
            let measure = FontMeasure::new(window, self.display);
            self.timing = ws
                .active_timing()
                .filter(|_| structogram.is_none())
                .and_then(|d| TimingLayout::of(ws.doc.model(), d, &measure))
                .map(Rc::new);
        }
        // After a member typed into an empty row, the next empty row opens below it.
        if let Some((node, compartment)) = self.new_member_when_drawn.take()
            && let Some(hit) = scene::compartment_of(&scene, node, compartment)
        {
            cx.defer_in(window, move |this, window, cx| this.open_new_member(hit, window, cx));
        }
        // A row just added from the context menu is edited as soon as it is drawn.
        if let Some(element) = self.edit_when_drawn.take() {
            let row = scene.nodes.iter().flat_map(|n| &n.rows).find(|r| r.element == Some(element));
            let text = scene.node(element).filter(|n| {
                matches!(n.figure, Figure::Text | Figure::Topic { .. } | Figure::ErAttribute { .. })
            });
            if let Some(at) = row.map(|r| r.rect.center()).or(text.map(|n| n.rect.center())) {
                cx.defer_in(window, move |this, window, cx| {
                    this.select_when_drawn = true;
                    this.start_edit_at(at, window, cx);
                    this.select_when_drawn = false;
                });
            }
        }
        let selection = self.workspace.read(cx).selection.clone();
        let selected_element = self.workspace.read(cx).selected_element;
        // A single selected free line shows grips at its ends, a lifeline one at its end.
        let line_ends = match selection[..] {
            [single] if self.is_free_line(single, cx) => {
                scene.edge(single).map(|e| e.points.clone()).unwrap_or_default()
            }
            [single] => {
                let end = scene.node(single).and_then(lifeline_end);
                let end = end.map(|(x, _, bottom)| MPoint::new(x, bottom));
                // The open end of a found or lost message can be dragged.
                let gate = self.gate_of(single, cx).map(|(gate, _)| gate);
                end.into_iter().chain(gate).collect()
            }
            _ => Vec::new(),
        };
        let theme = cx.theme();
        // In the light theme diagrams look like Astah's: black on white.
        let (fill, ink) = if theme.is_dark() {
            (theme.secondary, theme.foreground)
        } else {
            (gpui_kit::white(), gpui_kit::black())
        };
        let colors = Colors {
            // As the card it fills, #1e1e1e in the dark theme.
            background: crate::shell::card_background(cx),
            // 12 steps off the background in both themes: #2a2a2a on #1e1e1e when dark.
            grid: if theme.is_dark() {
                gpui_kit::rgb(0x2a2a2a).into()
            } else {
                Hsla { a: 0.45, ..theme.border }
            },
            fill,
            line: ink,
            text: ink,
            muted: theme.muted_foreground,
            selection: theme.blue,
        };
        let (pan, zoom, drag) = (self.pan, self.zoom, self.drag.clone());
        let column = self.display.visibility_column;
        let corner = self.corner_radius;
        let images = self.images.clone();
        // The row under the editor is hidden; a new member's empty row covers none.
        let editing_element =
            self.editing.as_ref().filter(|e| e.new_member.is_none()).map(|e| e.element);
        let bounds_cell = self.bounds.clone();
        let this = cx.entity();
        let cursor = match tool {
            // Windows has no open and closed hand of its own, only the pointing one.
            _ if self.hand && cfg!(windows) => CursorStyle::PointingHand,
            _ if self.hand && matches!(self.drag, Some(Drag::Pan { .. })) => {
                CursorStyle::ClosedHand
            }
            _ if self.hand => CursorStyle::OpenHand,
            _ if structogram.is_some() => CursorStyle::Arrow,
            Tool::Select => CursorStyle::Arrow,
            _ => CursorStyle::Crosshair,
        };
        // What an import of the structogram could not show, along the bottom.
        let notes =
            structogram.as_ref().and_then(|e| e.update(cx, |e, cx| e.notes_bar(cx))).map(|bar| {
                div().absolute().left_0().right_0().bottom_0().bg(cx.theme().background).child(bar)
            });

        let handles = self.hover_handles(cx).filter(|_| tool == Tool::Select && !self.hand);
        let offer_menu = self.offer_menu(window, cx);
        let context_menu = self.open_menu(window, cx);

        // The in-place editor sits over the edited text, in canvas-local pixels.
        let editor = self.editing.as_ref().map(|edit| {
            // For a new member, read the live row from this frame's scene so the editor always
            // tracks where `spare_row` made room for it.
            let r = edit
                .new_member
                .and_then(|n| scene::compartment_of(&scene, n.node, n.compartment))
                .map_or(edit.rect, |hit| hit.new_row);
            let style = edit.style;
            let font_model = style.size;
            let font = px(font_model * zoom);
            let line_exact = scene::line_height(font_model) * zoom;
            // GPUI's `TextStyle::line_height_in_pixels` rounds the line height to whole logical
            // pixels. Giving the frame that exact height keeps `items_center()` from shifting
            // the text, and half the rounding difference keeps the baseline on the drawn row's.
            let line_h = line_exact.round().max(1.0);
            let shift =
                (umlcraft_notation::draw::baseline(font_model) - font_model * GPUI_BASELINE) * zoom
                    + (line_exact - line_h) / 2.0;
            let width = (r.width * zoom).max(120.0);
            let x = match style.align {
                LabelAlign::Left => pan.x + r.x * zoom,
                LabelAlign::Center => pan.x + r.center().x * zoom - width / 2.0,
                LabelAlign::Right => pan.x + r.right() * zoom - width,
            };
            let y = pan.y + r.y * zoom + shift;
            let light = colors.background.l > 0.5;
            let node_fill = style
                .node_fill
                .map(hsla)
                .map(|c| if light { c } else { dark_colors::fill(c, colors.fill, colors.text) });
            let text_color = match style.color.map(hsla) {
                None => colors.text,
                Some(c) if light => c,
                Some(c) => dark_colors::ink(
                    c,
                    colors.text,
                    &[node_fill.unwrap_or(colors.fill), colors.background],
                    dark_colors::TEXT_CONTRAST,
                ),
            };
            // The same look for a line and an area, which are of different types.
            macro_rules! styled {
                ($field:expr) => {
                    $field
                        .xsmall()
                        .appearance(false)
                        .px_0()
                        .py_0()
                        .text_size(font)
                        .font_family(diagram_font())
                        .font_weight(if style.bold { FontWeight::BOLD } else { FontWeight::NORMAL })
                        .when(style.italic, |this| this.italic())
                        .line_height(px(line_h))
                        .text_color(text_color)
                };
            }
            let (box_h, field) = match &edit.editor {
                Editor::Line(state) => {
                    let input = styled!(Input::new(state));
                    let input = match style.align {
                        LabelAlign::Left => input.text_left(),
                        LabelAlign::Center => input.text_center(),
                        LabelAlign::Right => input.text_right(),
                    };
                    // `Input::h` is an inherent multi-line-only method that shadows `Styled::h`;
                    // call `Styled::h` so it overrides `input_h(Size::XSmall)` on the frame.
                    (line_h, Styled::h(input, px(line_h)).into_any_element())
                }
                Editor::Area(state) => {
                    let area_h = (r.height * zoom).max(line_h);
                    let area = styled!(Textarea::new(state)).h(px(area_h));
                    (area_h, area.into_any_element())
                }
            };
            div().absolute().left(px(x)).top(px(y)).w(px(width)).h(px(box_h)).child(field)
        });

        let element = div()
            .id("diagram-canvas")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .rounded(px(corner))
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_left_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_middle_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_down))
            // Window-wide listeners (see the paint closure) follow drags outside the canvas,
            // but only exist from the next frame on; these catch very quick drags.
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.drag.is_some() {
                    this.drag_to(ev.position, cx);
                } else if let Some(editor) = this.shown_structogram() {
                    let at = this.structogram_px(ev.position);
                    let pressed = ev.pressed_button == Some(MouseButton::Left);
                    let copy = ev.modifiers.secondary(cx);
                    editor.update(cx, |e, cx| e.mouse_move(at, ev.position, pressed, copy, cx));
                } else {
                    this.update_hover(ev.position, cx);
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.hover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| match this.shown_structogram() {
                    // Dragged elements of a structogram: copied with Ctrl (Cmd), else moved.
                    Some(editor) if this.drag.is_none() => {
                        let copy = ev.modifiers.secondary(cx);
                        editor.update(cx, |e, cx| e.mouse_up(copy, cx));
                    }
                    _ => this.end_drag(ev.position, cx),
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| this.end_drag(ev.position, cx)),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| this.end_drag(ev.position, cx)),
            )
            .on_scroll(cx.listener(Self::on_scroll))
            .on_pinch(cx.listener(Self::on_pinch))
            .on_drop(cx.listener(Self::on_drop))
            .on_drop(cx.listener(Self::on_drop_files));
        // A structogram's commands go to its editor, a diagram's to the canvas.
        let element = match &structogram {
            Some(editor) => crate::nsd::bind_actions(element.key_context("NsdView"), editor),
            None => self.diagram_actions(element.key_context("Canvas"), cx),
        };
        element
            .child(
                canvas(
                    move |bounds, _, _| bounds_cell.set(bounds),
                    move |bounds, (), window, cx| {
                        if drag.is_some() {
                            let target = this.clone();
                            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    target.update(cx, |c, cx| c.drag_to(ev.position, cx));
                                }
                            });
                            let target = this.clone();
                            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble
                                    && matches!(
                                        ev.button,
                                        MouseButton::Left
                                            | MouseButton::Middle
                                            | MouseButton::Right
                                    )
                                {
                                    target.update(cx, |c, cx| c.end_drag(ev.position, cx));
                                }
                            });
                        }
                        let t = Transform { origin: bounds.origin, pan, zoom };
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            let accent = colors.selection;
                            let mut images = images.borrow_mut();
                            let mut p = Painter {
                                t,
                                c: colors,
                                font_family,
                                window,
                                cx,
                                node_fill: None,
                                edge_line: None,
                                column,
                                images: &mut images,
                            };
                            p.grid(bounds, corner);
                            if let Some(editor) = &structogram {
                                // A structogram is drawn by its editor, over the grid.
                                let origin = t.pt(MPoint::new(0.0, 0.0));
                                let window = &mut *p.window;
                                editor.update(p.cx, |e, cx| {
                                    e.paint(origin, zoom, accent, window, cx)
                                });
                                return;
                            }
                            let (front, behind): (Vec<_>, Vec<_>) =
                                scene.nodes.iter().partition(|n| draw::in_front_of_lines(n));
                            for node in behind {
                                p.node(node, editing_element);
                            }
                            p.images.end_frame(p.window);
                            for node in scene.nodes.iter().filter(|n| draw::rows_on_backdrop(n)) {
                                p.rows_on_backdrop(node, editing_element);
                            }
                            if let Some(layout) = &scene.sequence {
                                p.sequence(layout);
                            }
                            if scene.sequence.is_some() {
                                p.label_backdrops(&scene.edges);
                            }
                            for edge in &scene.edges {
                                p.edge(edge, selection.contains(&edge.id));
                            }
                            for node in front {
                                p.node(node, editing_element);
                            }
                            let selected_nodes: Vec<&NodeShape> =
                                scene.nodes.iter().filter(|n| selection.contains(&n.id)).collect();
                            let single = selection.len() == 1;
                            for node in &selected_nodes {
                                p.selection(node.rect, single && node.resizable());
                                // The region selected of a selected state, if one is.
                                if let Figure::State { regions, .. } = &node.figure
                                    && let Some(r) =
                                        regions.iter().find(|r| Some(r.region) == selected_element)
                                {
                                    p.region(r.rect);
                                }
                            }
                            if single && let Some(edge) = scene.edge(selection[0]) {
                                p.edge_handles(edge);
                            }
                            p.grips(&line_ends);
                            match &drag {
                                Some(Drag::RubberBand { start, current, .. }) => {
                                    p.rubber_band(Rect::from_corners(*start, *current));
                                }
                                Some(Drag::Move { guides, .. }) => {
                                    let s = p.c.selection;
                                    for guide in guides {
                                        p.line(guide, 1.0, s, LineStyle::Dashed);
                                    }
                                }
                                Some(Drag::Reorder { start, current, .. })
                                    if (current.y - start.y).abs() > 6.0 =>
                                {
                                    let layout = scene.sequence.as_ref();
                                    if let Some((layout, slot)) =
                                        layout.and_then(|l| l.slot_at(current.y).map(|s| (l, s)))
                                    {
                                        p.insertion_line(layout, slot.y);
                                    }
                                }
                                Some(
                                    Drag::MessageLabel { message: edge, start, current, .. }
                                    | Drag::KeywordLabel { edge, start, current, .. },
                                ) => {
                                    // The labels where they will go: a message's together, an
                                    // edge's «include» or «extend» alone.
                                    let keyword = matches!(&drag, Some(Drag::KeywordLabel { .. }));
                                    let labels = scene.edge(*edge).into_iter().flat_map(|e| {
                                        e.labels.iter().filter(|l| l.keyword || !keyword)
                                    });
                                    p.label_preview(
                                        labels,
                                        current.x - start.x,
                                        current.y - start.y,
                                    );
                                }
                                Some(Drag::LineConstraint { edge, start, current }) => {
                                    // The line's constraint labels where they will go.
                                    let labels = scene.edge(*edge).into_iter().flat_map(|e| {
                                        e.constraint_labels.iter().map(|c| &e.labels[c.index])
                                    });
                                    p.label_preview(
                                        labels,
                                        current.x - start.x,
                                        current.y - start.y,
                                    );
                                }
                                Some(Drag::ConstraintLabel { constraint, start, current }) => {
                                    // The label where it will go.
                                    let (dx, dy) = (current.x - start.x, current.y - start.y);
                                    let s = p.c.selection;
                                    let rows = scene.node(*constraint).into_iter();
                                    for row in rows.flat_map(|n| n.rows.iter()) {
                                        p.text(
                                            &row.text,
                                            row.rect.translate(dx, dy),
                                            FONT_SIZE,
                                            false,
                                            false,
                                            s,
                                            LabelAlign::Left,
                                        );
                                    }
                                }
                                Some(Drag::RegionLine { state, vertical, current, .. }) => {
                                    // The line where it will go.
                                    let (a, b) = if *vertical {
                                        let x = current.x.clamp(state.x, state.right());
                                        (MPoint::new(x, state.y), MPoint::new(x, state.bottom()))
                                    } else {
                                        let y = current.y.clamp(state.y, state.bottom());
                                        (MPoint::new(state.x, y), MPoint::new(state.right(), y))
                                    };
                                    let s = p.c.selection;
                                    p.line(&[a, b], 1.5, s, LineStyle::Dashed);
                                }
                                Some(Drag::FreeLine { start, current }) => {
                                    let s = p.c.selection;
                                    p.line(&[*start, *current], 1.5, s, LineStyle::Solid);
                                }
                                Some(Drag::LifelineEnd { x, top, current, .. }) => {
                                    // The line as long as it will be.
                                    let end = MPoint::new(*x, current.y.max(*top));
                                    let s = p.c.selection;
                                    p.line(
                                        &[MPoint::new(*x, *top), end],
                                        1.5,
                                        s,
                                        LineStyle::Dashed,
                                    );
                                    p.grips(&[end]);
                                }
                                Some(Drag::Gate { x, y, current, .. }) => {
                                    // The message as long as it will be, on the side it goes.
                                    let end = MPoint::new(current.x, *y);
                                    let s = p.c.selection;
                                    p.line(&[MPoint::new(*x, *y), end], 1.5, s, LineStyle::Dashed);
                                    p.grips(&[end]);
                                }
                                Some(Drag::HandleLine { source, start, current, message }) => {
                                    // A message runs from where it starts, a line from the
                                    // border of its node.
                                    let node = scene.node(*source).filter(|_| !*message);
                                    let from = node
                                        .map_or(*start, |n| scene::border_point(n.rect, *current));
                                    let s = p.c.selection;
                                    p.line(&[from, *current], 1.5, s, LineStyle::Dashed);
                                }
                                Some(Drag::TimingLine { tool, start, current, .. }) => {
                                    // A duration constraint runs along its lane.
                                    let end = if *tool == EdgeTool::DurationConstraint {
                                        MPoint::new(current.x, start.y)
                                    } else {
                                        *current
                                    };
                                    let s = p.c.selection;
                                    p.line(&[*start, end], 1.5, s, LineStyle::Dashed);
                                }
                                Some(Drag::Connect { source, current, .. }) => {
                                    if let Some(node) = scene.node(*source) {
                                        let from = scene::border_point(node.rect, *current);
                                        let s = p.c.selection;
                                        p.line(&[from, *current], 1.5, s, LineStyle::Dashed);
                                    }
                                }
                                _ => {}
                            }
                        });
                    },
                )
                .size_full(),
            )
            .children(editor)
            .children(handles)
            .children(notes)
            .children(offer_menu)
            .children(context_menu)
    }
}

/// Runs `f` with `diagram` active, the diagram an in-place edit began on: text typed there
/// before another diagram was shown is written back to it. The diagram active before, and
/// what is selected and the tool, stay as they were. A diagram deleted meanwhile is not made
/// active: `f` runs with none.
fn on_diagram<R>(
    ws: &mut Workspace,
    diagram: Option<Id>,
    f: impl FnOnce(&mut Workspace) -> R,
) -> R {
    if ws.active_diagram == diagram {
        return f(ws);
    }
    let kept = (ws.active_diagram, ws.selected_element, ws.selection.clone(), ws.tool);
    ws.active_diagram = diagram.filter(|&d| ws.doc.model().contains(d));
    let result = f(ws);
    (ws.active_diagram, ws.selected_element, ws.selection, ws.tool) = kept;
    // What `f` wrote back may have removed what was selected.
    ws.validate();
    result
}

#[cfg(test)]
mod tests {
    // No glob import: gpui_kit's `test` macro would shadow the built-in `#[test]`.
    use umlcraft_model::Id;
    use umlcraft_model::sample::order_system;
    use umlcraft_notation::scene::{self, ApproxMeasure, Preview};

    use super::{cardinality_choices, keep_axis, lane_order, lane_room, lanes_of, on_diagram};
    use crate::workspace::Workspace;

    #[test]
    fn text_typed_before_a_diagram_switch_goes_to_its_diagram() {
        use umlcraft_model::{Point, Shape};
        let (doc, ids) = order_system();
        let (classes, activities) = (ids.class_diagram, ids.activity_diagram);
        let mut ws = Workspace::new(doc, None);
        ws.open_diagram(classes);
        let text = ws.create_free_text(Point::new(500.0, 500.0)).unwrap();
        let shown = |ws: &Workspace| match &ws.doc.model().view(classes).unwrap().get(text) {
            Some(p) => match &p.shape {
                Shape::Text { text, .. } => text.clone(),
                _ => unreachable!(),
            },
            None => unreachable!(),
        };
        // Another diagram became active while the free text was being typed into.
        ws.open_diagram(activities);
        let revision = ws.doc.revision();
        ws.set_free_text(text, "lost");
        assert_eq!(ws.doc.revision(), revision, "the active diagram does not hold the text");
        on_diagram(&mut ws, Some(classes), |ws| ws.set_free_text(text, "Typed"));
        assert_eq!(shown(&ws), "Typed");
        // The diagram shown and what is selected on it stay as they were.
        assert_eq!(ws.active_diagram, Some(activities));
        assert!(ws.selection.is_empty() && ws.selected_element.is_none());
        // Deleted meanwhile, the diagram is not made active for the commit.
        let mut deleted = None;
        ws.delete_element(classes);
        on_diagram(&mut ws, Some(classes), |ws| deleted = Some(ws.active_diagram));
        assert_eq!(deleted, Some(None));
        assert_eq!(ws.active_diagram, Some(activities));
    }

    #[test]
    fn scrolling_keeps_part_of_the_diagram_in_view() {
        // A diagram from 0 to 400 at 100 % in a view 800 wide: free in between.
        assert_eq!(keep_axis(100.0, 1.0, 800.0, 0.0, 400.0), 100.0);
        // Scrolled far off to the left or right, a quarter of the view still shows it.
        assert_eq!(keep_axis(-5000.0, 1.0, 800.0, 0.0, 400.0), -200.0);
        assert_eq!(keep_axis(5000.0, 1.0, 800.0, 0.0, 400.0), 600.0);
        // A small one stays wholly in view.
        assert_eq!(keep_axis(-5000.0, 0.25, 800.0, 0.0, 400.0), 0.0);
        assert_eq!(keep_axis(5000.0, 0.25, 800.0, 0.0, 400.0), 700.0);
    }

    #[test]
    fn ratios_offer_the_shown_letter_besides_1_n_and_m() {
        use umlcraft_notation::er::CardinalityReading;
        let offered = |shown: &str| -> Vec<(String, bool)> {
            cardinality_choices(shown.parse().ok(), CardinalityReading::Ratios)
                .into_iter()
                .skip(1)
                .map(|(text, checked, _)| (text, checked))
                .collect()
        };
        let plain = |checked: usize| -> Vec<(String, bool)> {
            ["1", "n", "m"].iter().enumerate().map(|(i, t)| (t.to_string(), i == checked)).collect()
        };
        assert_eq!(offered("[0,n]"), plain(1));
        assert_eq!(offered("[0,m]"), plain(2));
        let mut with_q = plain(usize::MAX);
        with_q.push(("q".into(), true));
        assert_eq!(offered("[1,q]"), with_q);
    }

    #[test]
    fn a_swimlane_dropped_past_its_neighbour_swaps_places_with_it() {
        let (doc, ids) = order_system();
        let d = ids.activity_diagram;
        let mut ws = Workspace::new(doc, None);
        ws.open_diagram(d);
        let model = ws.doc.model();
        let scene = scene::build(model, d, &Preview::default(), &ApproxMeasure);
        let lane = |name: &str| {
            scene.nodes.iter().find(|n| n.rows.iter().any(|r| r.text == name)).unwrap().id
        };
        let (clerk, warehouse) = (lane("Clerk"), lane("Warehouse"));
        let lanes = lanes_of(&scene);
        let moved = scene::with_contents(model, &scene, &[clerk]);
        // The clerk's lane can go as far as the row reaches, over the warehouse's.
        assert_eq!(lane_room(&lanes, &moved), Some((0.0, 220.0)));
        // Dropped short of the warehouse's middle, it goes back to its place.
        let back = lane_order(model, &scene, &lanes, &moved, 100.0).unwrap();
        assert!(back.is_empty());
        // Dropped past it, the two lanes swap, each with what lies in it.
        let groups = lane_order(model, &scene, &lanes, &moved, 250.0).unwrap();
        let shift = |id: Id| groups.iter().find(|(m, _)| m[0] == id).map(|g| g.1);
        assert_eq!((shift(clerk), shift(warehouse)), (Some(220.0), Some(-220.0)));
        let check = scene.nodes.iter().find(|n| n.rows.iter().any(|r| r.text == "Check stock"));
        let check = check.unwrap().id;
        ws.move_groups(&groups);
        let view = ws.doc.model().view(d).unwrap();
        let x = |id: Id| view.get(id).unwrap().bounds().unwrap().x;
        assert_eq!((x(clerk), x(warehouse), x(check)), (260.0, 40.0, 310.0));
    }
}
