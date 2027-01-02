//! Properties panel for the selected element and, if one node is selected, its presentation.
//!
//! Text fields commit on Enter or when they lose focus, so typing is one undo step, and always
//! into the element shown when editing began. Selects and checkboxes apply immediately.

use std::collections::HashMap;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme, IndexPath, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use umlcraft_model::{
    ActivityNodeKind, AssociationEnd, AssociationProps, Color, DfdNotation, DiagramKind,
    ElementData, ElementKind, ErAction, ErDisplay, ErIndex, ErKey, ErNotation, Id, InstanceKind,
    InstanceProps, InteractionOperator, LifelineProps, LinkEnd, LinkProps, MessageSort, Model,
    Multiplicity, ObjectEffect, ObjectOrdering, ParameterDirections, Presentation, Shape, Style,
    TableOrder, TemplateParameterKind, TypeRef, Visibility,
};
use umlcraft_notation::er::CardinalityReading;
use umlcraft_notation::member::{self, member_text};
use umlcraft_notation::object;
use umlcraft_notation::sequence::operator_keyword;

use crate::labels::{self, AGGREGATIONS, NAVIGABILITIES, VISIBILITIES};
use crate::nsd::{NsdProperties, NsdView};
use crate::workspace::Workspace;

type Choice = SelectState<Vec<SharedString>>;

/// Subscribes to `state`, a choice of the values in `table`: the picked one goes into the
/// field `field` of the shown element's `ElementKind::Kind` props, written `Kind.field`.
macro_rules! pick_kind {
    ($cx:expr, $window:expr, $state:expr, $table:expr, $kind:ident . $field:ident) => {
        Self::on_pick($window, $cx, $state, |this, ix, cx| {
            let Some(v) = $table.get(ix).copied() else { return };
            this.apply_shown(cx, move |data| {
                if let ElementKind::$kind(p) = &mut data.kind {
                    p.$field = v;
                }
            });
        })
    };
}

/// A [`style_flag`] for the boolean `field` of the presentation's style.
macro_rules! style_flag {
    ($ws:expr, $p:expr, $id:literal, $key:literal, $field:ident) => {
        style_flag($id, t!($key).into(), $p.style.$field, $ws.clone(), $p.id, |s, v| s.$field = v)
    };
}

/// A [`flag`] for the boolean `field` of the element's `ElementKind::Kind` props, written
/// `Kind.field`; `!Kind.field` for one that is stored the other way round.
macro_rules! kind_flag {
    ($ws:expr, $element:expr, $id:literal, $key:literal, $checked:expr, $kind:ident . $field:ident) => {
        flag($id, t!($key).into(), $checked, $ws.clone(), $element, |d, v| {
            if let ElementKind::$kind(p) = &mut d.kind {
                p.$field = v;
            }
        })
    };
    ($ws:expr, $element:expr, $id:literal, $key:literal, $checked:expr, !$kind:ident . $field:ident) => {
        flag($id, t!($key).into(), $checked, $ws.clone(), $element, |d, v| {
            if let ElementKind::$kind(p) = &mut d.kind {
                p.$field = !v;
            }
        })
    };
}

const SORTS: [MessageSort; 5] = [
    MessageSort::Synchronous,
    MessageSort::Asynchronous,
    MessageSort::Reply,
    MessageSort::Create,
    MessageSort::Destroy,
];
const OPERATORS: [InteractionOperator; 12] = [
    InteractionOperator::Alt,
    InteractionOperator::Opt,
    InteractionOperator::Loop,
    InteractionOperator::Par,
    InteractionOperator::Break,
    InteractionOperator::Critical,
    InteractionOperator::Neg,
    InteractionOperator::Assert,
    InteractionOperator::Strict,
    InteractionOperator::Seq,
    InteractionOperator::Ignore,
    InteractionOperator::Consider,
];
const PARAMETER_KINDS: [TemplateParameterKind; 2] =
    [TemplateParameterKind::Type, TemplateParameterKind::Value];
const DIRECTIONS: [ParameterDirections; 3] =
    [ParameterDirections::Explicit, ParameterDirections::Hidden, ParameterDirections::All];
/// Colors offered first for names and lines: black, grays and the plain colors of diagrams.
pub(crate) const FEATURED_COLORS: [Color; 12] = [
    Color::rgb(0x00, 0x00, 0x00),
    Color::rgb(0x80, 0x80, 0x80),
    Color::rgb(0xc0, 0xc0, 0xc0),
    Color::rgb(0xff, 0x00, 0x00),
    Color::rgb(0x80, 0x00, 0x00),
    Color::rgb(0xff, 0x80, 0x00),
    Color::rgb(0x00, 0x80, 0x00),
    Color::rgb(0x00, 0x80, 0x80),
    Color::rgb(0x00, 0x00, 0xff),
    Color::rgb(0x00, 0x00, 0x80),
    Color::rgb(0x80, 0x00, 0x80),
    Color::rgb(0xff, 0x00, 0xff),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    Name,
    Declaration,
    Stereotypes,
    Text,
    Role(usize),
    Multiplicity(usize),
    Constraints(usize),
    Condition,
    Arguments,
    ReturnValue,
    Guard,
    Trigger,
    Effect,
    Entry,
    DoActivity,
    Exit,
    ValueType,
    Bounds,
    Default,
    MemberMultiplicity,
    Slots,
    /// The element's own constraints, one per line.
    ElementConstraints,
    InState,
    UpperBound,
    Rate,
    Probability,
    Binding,
    PhysicalName,
    Datatype,
    LengthPrecision,
    Cardinality,
    /// An ER attribute's or domain's condition.
    ErCheck,
    /// An ER domain's values, comma-separated.
    ErValues,
    /// An ER entity's conditions and indexes, one per line.
    ErChecks,
    ErIndexes,
    /// A requirement's or test case's identifier.
    Identifier,
    /// A requirement's text.
    RequirementText,
    /// A data flow process's operation.
    DfdOperation,
    /// Timing diagrams: a lifeline's states, one per line; the axis's tick labels and unit; when
    /// a message is sent and received.
    TimingStates,
    TimingTicks,
    TimingUnit,
    SendTime,
    ReceiveTime,
}

/// Inputs for one association end.
struct EndFields {
    role: Entity<InputState>,
    multiplicity: Entity<InputState>,
    constraints: Entity<InputState>,
    navigability: Entity<Choice>,
    aggregation: Entity<Choice>,
}

pub struct PropertiesPanel {
    workspace: Entity<Workspace>,
    name: Entity<InputState>,
    declaration: Entity<InputState>,
    condition: Entity<InputState>,
    stereotypes: Entity<InputState>,
    text: Entity<TextareaState>,
    /// An object's slots, one `name = value` per line.
    slots: Entity<TextareaState>,
    /// The element's constraints, one per line, without braces.
    constraints: Entity<TextareaState>,
    visibility: Entity<Choice>,
    ends: [EndFields; 2],
    arguments: Entity<InputState>,
    return_value: Entity<InputState>,
    guard: Entity<InputState>,
    trigger: Entity<InputState>,
    effect: Entity<InputState>,
    entry: Entity<InputState>,
    do_activity: Entity<InputState>,
    exit: Entity<InputState>,
    /// Template parameters: the type of a value parameter, the bounds and the default. Object
    /// nodes: the type of their objects. Attributes: their type and initial value; operations:
    /// their return type.
    value_type: Entity<InputState>,
    /// An attribute's multiplicity.
    member_multiplicity: Entity<InputState>,
    /// Object nodes: the states their objects are in, without brackets.
    in_state: Entity<InputState>,
    /// Object nodes: how many objects they hold at most.
    upper_bound: Entity<InputState>,
    rate: Entity<InputState>,
    probability: Entity<InputState>,
    /// Object nodes: the order objects leave in, or none.
    ordering: Entity<Choice>,
    /// Object nodes: what the action does to the objects, or nothing said.
    object_effect: Entity<Choice>,
    bounds: Entity<InputState>,
    default: Entity<InputState>,
    /// Classes: the template they bind, with its arguments (`Pair<int,Holder>`).
    binding: Entity<InputState>,
    /// ER entities and attributes: their names in the database, and an attribute's column.
    physical_name: Entity<InputState>,
    datatype: Entity<InputState>,
    length_precision: Entity<InputState>,
    /// ER participations: how often the entity takes part, `[0,n]`.
    cardinality: Entity<InputState>,
    /// ER attributes and domains: their condition; domains: their values.
    er_check: Entity<InputState>,
    er_values: Entity<InputState>,
    /// ER entities: their conditions and indexes, one per line.
    er_checks: Entity<TextareaState>,
    er_indexes: Entity<TextareaState>,
    /// Requirements and test cases: their identifier; requirements: their text.
    identifier: Entity<InputState>,
    requirement_text: Entity<TextareaState>,
    /// ER attributes: no key, key or partial key.
    er_key: Entity<Choice>,
    /// IS-A: subtypes not stated, disjoint or overlapping.
    disjoint: Entity<Choice>,
    /// ER relationships: what their foreign keys do on deleting and updating.
    on_delete: Entity<Choice>,
    on_update: Entity<Choice>,
    /// ER diagrams: Chen, IE or IDEF1X, what IE and IDEF1X tables list, and how Chen writes
    /// cardinalities.
    er_notation: Entity<Choice>,
    er_display: Entity<Choice>,
    er_cardinalities: Entity<Choice>,
    /// Data flow diagrams: DeMarco or Gane and Sarson; processes: their operation.
    dfd_notation: Entity<Choice>,
    /// Requirement tables: how the rows are sorted, and how many levels of nesting are listed.
    table_order: Entity<Choice>,
    table_levels: Entity<Choice>,
    /// Traceability maps: how many steps they go.
    trace_depth: Entity<Choice>,
    dfd_operation: Entity<InputState>,
    /// Timing diagrams: a lifeline's states, the axis's tick labels and unit, a message's times.
    timing_states: Entity<TextareaState>,
    timing_ticks: Entity<InputState>,
    timing_unit: Entity<InputState>,
    send_time: Entity<InputState>,
    receive_time: Entity<InputState>,
    parameter_kind: Entity<Choice>,
    sort: Entity<Choice>,
    operator: Entity<Choice>,
    /// Operations a message can invoke, with their ids (`None` for "no operation").
    operation: Entity<Choice>,
    operation_ids: Vec<Option<Id>>,
    /// Classifiers a lifeline can represent, with their ids (`None` for "none").
    represents: Entity<Choice>,
    represents_ids: Vec<Option<Id>>,
    /// Associations a link can be an instance of, with their ids (`None` for "none").
    association: Entity<Choice>,
    association_ids: Vec<Option<Id>>,
    /// Classifier boxes: which parameter directions the operations show.
    directions: Entity<Choice>,
    /// The name's color of the selected node or line, the line's color and a node's fill.
    font_color: Entity<ColorPickerState>,
    line_color: Entity<ColorPickerState>,
    fill_color: Entity<ColorPickerState>,
    /// Undo depth before a color was picked and after its last change: while the picker stays
    /// open, its further changes (dragging a slider) join that one undo step.
    color_step: Option<(usize, usize)>,
    /// Element, selected presentation, document revision, how the active diagram writes ER
    /// cardinalities and locale the fields currently show.
    shown: Option<(Id, Option<Id>, u64, CardinalityReading, String)>,
    /// Text fields the user has typed into, each with the element shown at the first keystroke.
    /// An edit always goes back to that element, even if the selection has changed by the time
    /// the field loses focus; fields nobody typed into are never written back.
    editing: HashMap<Field, Id>,
    /// How the cardinality being typed was written when the typing began: the text is read
    /// that way, even if the diagram's reading changed before it is written back.
    typed_reading: Option<CardinalityReading>,
    /// The structogram's fields, shown instead while something of the structogram shown is
    /// selected.
    structogram: Entity<NsdProperties>,
    _subscriptions: Vec<Subscription>,
}

fn navigability_items() -> Vec<SharedString> {
    NAVIGABILITIES.iter().map(|(_, k)| t!(*k).to_string().into()).collect()
}

fn aggregation_items() -> Vec<SharedString> {
    AGGREGATIONS.iter().map(|(_, k)| t!(*k).to_string().into()).collect()
}

fn visibility_items() -> Vec<SharedString> {
    VISIBILITIES.iter().map(|&v| labels::visibility_label(v).into()).collect()
}

fn sort_items() -> Vec<SharedString> {
    ["synchronous", "asynchronous", "reply", "create", "destroy"]
        .map(|k| t!(format!("message_sort.{k}")).to_string().into())
        .to_vec()
}

fn parameter_kind_items() -> Vec<SharedString> {
    ["template_kind.type", "template_kind.value"].map(|k| t!(k).to_string().into()).to_vec()
}

fn direction_items() -> Vec<SharedString> {
    ["explicit", "hidden", "all"]
        .map(|k| t!(format!("prop.parameter_directions_{k}")).to_string().into())
        .to_vec()
}

const ER_KEYS: [Option<ErKey>; 3] = [None, Some(ErKey::Primary), Some(ErKey::Partial)];
/// An IS-A's subtypes: not stated, disjoint, overlapping.
const DISJOINT: [Option<bool>; 3] = [None, Some(true), Some(false)];

fn er_key_items() -> Vec<SharedString> {
    ["prop.er_key_none", "prop.er_key_primary", "prop.er_key_partial"]
        .map(|k| t!(k).to_string().into())
        .to_vec()
}

const ER_DISPLAYS: [ErDisplay; 3] = [ErDisplay::Attributes, ErDisplay::Keys, ErDisplay::Name];

fn er_notation_items() -> Vec<SharedString> {
    ["ribbon.notation.chen", "ribbon.notation.ie", "ribbon.notation.idef1x"]
        .map(|k| t!(k).to_string().into())
        .to_vec()
}

fn dfd_notation_items() -> Vec<SharedString> {
    ["ribbon.notation.demarco", "ribbon.notation.gane_sarson"]
        .map(|k| t!(k).to_string().into())
        .to_vec()
}

fn table_order_items() -> Vec<SharedString> {
    TableOrder::ALL
        .map(|o| {
            let key = match o {
                TableOrder::Structure => "prop.table_order_structure",
                TableOrder::IdAscending => "prop.table_order_id_ascending",
                TableOrder::IdDescending => "prop.table_order_id_descending",
                TableOrder::NameAscending => "prop.table_order_name_ascending",
                TableOrder::NameDescending => "prop.table_order_name_descending",
                TableOrder::TextAscending => "prop.table_order_text_ascending",
                TableOrder::TextDescending => "prop.table_order_text_descending",
            };
            t!(key).to_string().into()
        })
        .to_vec()
}

/// How many levels of nested requirements a table lists: all, or 1 to [`TABLE_LEVELS`].
const TABLE_LEVELS: u8 = 5;

fn table_levels_items() -> Vec<SharedString> {
    std::iter::once(t!("prop.table_levels_all").to_string().into())
        .chain((1..=TABLE_LEVELS).map(|n| n.to_string().into()))
        .collect()
}

/// A [`flag`] for the boolean `field` of a requirement table's settings.
macro_rules! table_flag {
    ($ws:expr, $element:expr, $id:literal, $key:literal, $checked:expr, $field:ident) => {
        flag($id, t!($key).into(), $checked, $ws.clone(), $element, |d, v| {
            if let ElementKind::Diagram(p) = &mut d.kind {
                p.requirement_table.$field = v;
            }
        })
    };
}

/// How many steps a traceability map may go in the panel; the MCP server allows more.
const TRACE_DEPTHS: u8 = 10;

fn trace_depth_items() -> Vec<SharedString> {
    (1..=TRACE_DEPTHS).map(|n| n.to_string().into()).collect()
}

/// A [`flag`] for the boolean `field` of a traceability map's settings.
macro_rules! trace_flag {
    ($ws:expr, $element:expr, $id:literal, $key:literal, $checked:expr, $field:ident) => {
        flag($id, t!($key).into(), $checked, $ws.clone(), $element, |d, v| {
            if let ElementKind::Diagram(p) = &mut d.kind {
                p.trace.$field = v;
            }
        })
    };
}

/// A [`flag`] for the boolean `field` of a CRUD matrix's settings.
macro_rules! crud_flag {
    ($ws:expr, $element:expr, $id:literal, $key:literal, $checked:expr, $field:ident) => {
        flag($id, t!($key).into(), $checked, $ws.clone(), $element, |d, v| {
            if let ElementKind::Diagram(p) = &mut d.kind {
                p.crud.$field = v;
            }
        })
    };
}

fn er_display_items() -> Vec<SharedString> {
    ["prop.er_display_attributes", "prop.er_display_keys", "prop.er_display_name"]
        .map(|k| t!(k).to_string().into())
        .to_vec()
}

const CARDINALITY_READINGS: [CardinalityReading; 3] =
    [CardinalityReading::LookAcross, CardinalityReading::LookHere, CardinalityReading::Ratios];

fn er_cardinalities_items() -> Vec<SharedString> {
    ["prop.er_look_across", "prop.er_look_here", "prop.er_ratios"]
        .map(|k| t!(k).to_string().into())
        .to_vec()
}

/// A foreign key's actions: the database's default, then SQL's.
const ER_ACTIONS: [Option<ErAction>; 6] = [
    None,
    Some(ErAction::Cascade),
    Some(ErAction::SetNull),
    Some(ErAction::SetDefault),
    Some(ErAction::Restrict),
    Some(ErAction::NoAction),
];

fn er_action_items() -> Vec<SharedString> {
    [
        "prop.er_action_default",
        "prop.er_action_cascade",
        "prop.er_action_set_null",
        "prop.er_action_set_default",
        "prop.er_action_restrict",
        "prop.er_action_no_action",
    ]
    .map(|k| t!(k).to_string().into())
    .to_vec()
}

fn disjoint_items() -> Vec<SharedString> {
    ["prop.er_disjoint_unspecified", "prop.er_disjoint_yes", "prop.er_disjoint_no"]
        .map(|k| t!(k).to_string().into())
        .to_vec()
}

/// A picked color as the model keeps it.
fn model_color(color: Hsla) -> Color {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color { r: byte(c.r), g: byte(c.g), b: byte(c.b), a: byte(c.a) }
}

/// Splits `text` at the commas that are not inside `<…>`: "A, Map<K, V>" is two types.
fn split_types(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// "—" for no ordering, then UML's orderings as UML writes them.
fn ordering_items() -> Vec<SharedString> {
    std::iter::once("—")
        .chain(ObjectOrdering::ALL.iter().map(|o| o.as_str()))
        .map(SharedString::from)
        .collect()
}

/// "—" for no effect, then UML's effects as UML writes them.
fn effect_items() -> Vec<SharedString> {
    std::iter::once("—")
        .chain(ObjectEffect::ALL.iter().map(|o| o.as_str()))
        .map(SharedString::from)
        .collect()
}

fn operator_items() -> Vec<SharedString> {
    OPERATORS.iter().map(|&o| operator_keyword(o).into()).collect()
}

/// Choices for a reference: "—" for none, then `targets` by name.
fn reference_items(model: &Model, targets: &[Option<Id>]) -> Vec<SharedString> {
    targets
        .iter()
        .map(|t| match t.and_then(|t| model.get(t)) {
            // An unnamed association reads as the classes it connects: "Customer – Order".
            Some(e) if e.name().is_empty() && matches!(e.kind(), ElementKind::Association(_)) => {
                let ElementKind::Association(p) = e.kind() else { unreachable!() };
                let name = |end: &AssociationEnd| {
                    model.get(end.participant).map(labels::display_name).unwrap_or_default()
                };
                format!("{} – {}", name(&p.ends[0]), name(&p.ends[1])).into()
            }
            Some(e) => labels::display_name(e).into(),
            None => "—".into(),
        })
        .collect()
}

/// The associations a link can be an instance of: those between the classifiers of its
/// objects, either way round.
fn associations_for(model: &Model, link: &LinkProps) -> Vec<Option<Id>> {
    let classifier = |end: &LinkEnd| match model.get(end.instance).map(|e| e.kind()) {
        Some(ElementKind::Instance(p)) => p.classifier,
        _ => None,
    };
    let (a, b) = (classifier(&link.ends[0]), classifier(&link.ends[1]));
    let fits = |p: &AssociationProps| {
        let (x, y) = (Some(p.ends[0].participant), Some(p.ends[1].participant));
        (x == a && y == b) || (x == b && y == a)
    };
    let found = model.elements().filter_map(|e| match e.kind() {
        ElementKind::Association(p) if fits(p) => Some(Some(e.id())),
        _ => None,
    });
    std::iter::once(None).chain(found).collect()
}

/// The operations a message can call: those of the classifier its receiver represents.
fn operations_for(model: &Model, message: Id) -> Vec<Option<Id>> {
    let classifier = model.get(message).and_then(|m| match m.kind() {
        ElementKind::Message(p) => model.get(p.to).and_then(|l| match l.kind() {
            ElementKind::Lifeline(l) => l.represents,
            _ => None,
        }),
        _ => None,
    });
    let operations = classifier.into_iter().flat_map(|c| model.children(c).iter().copied());
    std::iter::once(None)
        .chain(
            operations
                .filter(|&o| {
                    model.get(o).is_some_and(|e| matches!(e.kind(), ElementKind::Operation(_)))
                })
                .map(Some),
        )
        .collect()
}

/// The lifelines a combined fragment or interaction use covers.
fn covered_of(kind: &ElementKind) -> Option<&[Id]> {
    match kind {
        ElementKind::CombinedFragment(p) => Some(&p.covered),
        ElementKind::InteractionUse(p) => Some(&p.covered),
        _ => None,
    }
}

fn covered_of_mut(kind: &mut ElementKind) -> Option<&mut Vec<Id>> {
    match kind {
        ElementKind::CombinedFragment(p) => Some(&mut p.covered),
        ElementKind::InteractionUse(p) => Some(&mut p.covered),
        _ => None,
    }
}

/// The interactions an interaction use can refer to, or the activities a call behavior action
/// can call: the elements whose kind `pick` accepts, by name.
fn behaviors(model: &Model, pick: impl Fn(&ElementKind) -> bool) -> Vec<Option<Id>> {
    let mut all: Vec<(&str, Id)> =
        model.elements().filter(|e| pick(e.kind())).map(|e| (e.name(), e.id())).collect();
    all.sort_by(|a, b| a.0.cmp(b.0));
    std::iter::once(None).chain(all.into_iter().map(|(_, id)| Some(id))).collect()
}

/// The state machines the submachine state `state` can stand for, by name: all but the one it
/// belongs to.
fn submachines(model: &Model, state: Id) -> Vec<Option<Id>> {
    let own = model
        .ancestors(state)
        .into_iter()
        .find(|&a| model.get(a).is_some_and(|a| matches!(a.kind(), ElementKind::StateMachine)));
    behaviors(model, |k| matches!(k, ElementKind::StateMachine))
        .into_iter()
        .filter(|m| m.is_some() && *m != own)
        .collect()
}

impl PropertiesPanel {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            |window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx));
        let name = input(window, cx);
        let declaration = input(window, cx);
        let condition = input(window, cx);
        // Placeholders from the locales are set by `set_placeholders`, again after a language
        // switch.
        let stereotypes = input(window, cx);
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12));
        let slots = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 12));
        let constraints = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8));
        let visibility = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let end = |window: &mut Window, cx: &mut Context<Self>| EndFields {
            role: cx.new(|cx| InputState::new(window, cx)),
            multiplicity: cx.new(|cx| InputState::new(window, cx).placeholder("0..*")),
            constraints: cx.new(|cx| InputState::new(window, cx)),
            navigability: cx.new(|cx| SelectState::new(Vec::new(), None, window, cx)),
            aggregation: cx.new(|cx| SelectState::new(Vec::new(), None, window, cx)),
        };
        let ends = [end(window, cx), end(window, cx)];
        let arguments = input(window, cx);
        let return_value = input(window, cx);
        let guard = input(window, cx);
        let trigger = input(window, cx);
        let effect = input(window, cx);
        let entry = input(window, cx);
        let do_activity = input(window, cx);
        let exit = input(window, cx);
        let value_type = input(window, cx);
        let in_state = input(window, cx);
        let upper_bound = cx.new(|cx| InputState::new(window, cx).placeholder("*"));
        let rate = cx.new(|cx| InputState::new(window, cx).placeholder("5/s"));
        let probability = cx.new(|cx| InputState::new(window, cx).placeholder("0.5"));
        let ordering = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let object_effect = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let bounds = cx.new(|cx| InputState::new(window, cx).placeholder("Number, Comparable<T>"));
        let default = input(window, cx);
        let member_multiplicity = cx.new(|cx| InputState::new(window, cx).placeholder("0..*"));
        let binding = cx.new(|cx| InputState::new(window, cx).placeholder("List<String>"));
        let physical_name = input(window, cx);
        let datatype = cx.new(|cx| InputState::new(window, cx).placeholder("VARCHAR"));
        let length_precision = cx.new(|cx| InputState::new(window, cx).placeholder("10,2"));
        let cardinality = cx.new(|cx| InputState::new(window, cx).placeholder("[0,n]"));
        let er_check = input(window, cx);
        let er_values = input(window, cx);
        let er_checks = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8));
        let er_indexes = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8));
        let identifier = cx.new(|cx| InputState::new(window, cx).placeholder("REQ-1"));
        let requirement_text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8));
        let er_key = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let disjoint = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let on_delete = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let on_update = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let er_notation = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let er_display = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let dfd_notation = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let table_order = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let table_levels = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let trace_depth = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let dfd_operation = input(window, cx);
        let timing_states = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 10));
        let timing_ticks = input(window, cx);
        let timing_unit = cx.new(|cx| InputState::new(window, cx).placeholder("ms"));
        let send_time = input(window, cx);
        let receive_time = input(window, cx);
        let er_cardinalities = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let parameter_kind = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let sort = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let operator = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let operation = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let represents = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let association = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let directions = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let font_color = cx.new(|cx| ColorPickerState::new(window, cx));
        let line_color = cx.new(|cx| ColorPickerState::new(window, cx));
        let fill_color = cx.new(|cx| ColorPickerState::new(window, cx));

        let structogram = cx.new(|cx| NsdProperties::new(workspace.clone(), window, cx));
        let mut subscriptions =
            vec![cx.observe_in(&workspace, window, |this, _, window, cx| this.sync(window, cx))];
        // The structogram's selection decides what the panel shows.
        subscriptions.push(cx.observe(&structogram, |_, _, cx| cx.notify()));
        let mut watch = |state: &Entity<InputState>, field: Field, cx: &mut Context<Self>| {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |this, _, ev: &InputEvent, _, cx| {
                    this.on_input(field, ev, cx);
                },
            ));
        };
        watch(&name, Field::Name, cx);
        watch(&declaration, Field::Declaration, cx);
        watch(&condition, Field::Condition, cx);
        watch(&stereotypes, Field::Stereotypes, cx);
        watch(&arguments, Field::Arguments, cx);
        watch(&return_value, Field::ReturnValue, cx);
        watch(&guard, Field::Guard, cx);
        watch(&trigger, Field::Trigger, cx);
        watch(&effect, Field::Effect, cx);
        watch(&entry, Field::Entry, cx);
        watch(&do_activity, Field::DoActivity, cx);
        watch(&exit, Field::Exit, cx);
        watch(&value_type, Field::ValueType, cx);
        watch(&in_state, Field::InState, cx);
        watch(&upper_bound, Field::UpperBound, cx);
        watch(&rate, Field::Rate, cx);
        watch(&probability, Field::Probability, cx);
        watch(&bounds, Field::Bounds, cx);
        watch(&default, Field::Default, cx);
        watch(&member_multiplicity, Field::MemberMultiplicity, cx);
        watch(&binding, Field::Binding, cx);
        watch(&physical_name, Field::PhysicalName, cx);
        watch(&datatype, Field::Datatype, cx);
        watch(&length_precision, Field::LengthPrecision, cx);
        watch(&cardinality, Field::Cardinality, cx);
        watch(&er_check, Field::ErCheck, cx);
        watch(&er_values, Field::ErValues, cx);
        watch(&identifier, Field::Identifier, cx);
        watch(&dfd_operation, Field::DfdOperation, cx);
        watch(&timing_ticks, Field::TimingTicks, cx);
        watch(&timing_unit, Field::TimingUnit, cx);
        watch(&send_time, Field::SendTime, cx);
        watch(&receive_time, Field::ReceiveTime, cx);
        for (i, end) in ends.iter().enumerate() {
            watch(&end.role, Field::Role(i), cx);
            watch(&end.multiplicity, Field::Multiplicity(i), cx);
            watch(&end.constraints, Field::Constraints(i), cx);
        }
        let areas = [
            (&text, Field::Text),
            (&slots, Field::Slots),
            (&constraints, Field::ElementConstraints),
            (&er_checks, Field::ErChecks),
            (&er_indexes, Field::ErIndexes),
            (&requirement_text, Field::RequirementText),
            (&timing_states, Field::TimingStates),
        ];
        for (state, field) in areas {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |this, _, ev: &InputEvent, _, cx| {
                    // Enter makes a new line in a text area; only leaving it commits.
                    if !matches!(ev, InputEvent::PressEnter { .. }) {
                        this.on_input(field, ev, cx);
                    }
                },
            ));
        }
        subscriptions.push(Self::on_pick(window, cx, &association, |this, ix, cx| {
            let Some(&target) = this.association_ids.get(ix) else { return };
            this.apply_shown(cx, move |data| {
                if let ElementKind::Link(p) = &mut data.kind {
                    p.association = target;
                }
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &visibility, |this, ix, cx| {
            let Some(v) = VISIBILITIES.get(ix).copied() else { return };
            this.apply_shown(cx, move |data| data.visibility = v);
        }));
        subscriptions.push(pick_kind!(cx, window, &sort, SORTS, Message.sort));
        subscriptions.push(pick_kind!(
            cx,
            window,
            &parameter_kind,
            PARAMETER_KINDS,
            TemplateParameter.parameter
        ));
        subscriptions.push(pick_kind!(cx, window, &operator, OPERATORS, CombinedFragment.operator));
        subscriptions.push(Self::on_pick(window, cx, &ordering, |this, ix, cx| {
            let ordering = ix.checked_sub(1).and_then(|i| ObjectOrdering::ALL.get(i).copied());
            this.apply_shown(cx, move |data| {
                if let ElementKind::ActivityNode(p) = &mut data.kind {
                    p.ordering = ordering;
                }
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &object_effect, |this, ix, cx| {
            let effect = ix.checked_sub(1).and_then(|i| ObjectEffect::ALL.get(i).copied());
            this.apply_shown(cx, move |data| {
                if let ElementKind::ActivityNode(p) = &mut data.kind {
                    p.effect = effect;
                }
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &operation, |this, ix, cx| {
            let Some(&target) = this.operation_ids.get(ix) else { return };
            this.apply_shown(cx, move |data| {
                if let ElementKind::Message(p) = &mut data.kind {
                    p.operation = target;
                }
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &represents, |this, ix, cx| {
            let Some(&target) = this.represents_ids.get(ix) else { return };
            this.apply_shown(cx, move |data| match &mut data.kind {
                ElementKind::Lifeline(p) => p.represents = target,
                ElementKind::Instance(p) => p.classifier = target,
                ElementKind::InteractionUse(p) => p.refers_to = target,
                ElementKind::ActivityNode(p) => p.behavior = target,
                ElementKind::DfdProcess(p) => p.detail = target,
                // A submachine state always stands for a state machine.
                ElementKind::State(p) if target.is_some() => p.submachine = target,
                _ => {}
            });
        }));
        subscriptions.push(pick_kind!(cx, window, &er_key, ER_KEYS, ErAttribute.key));
        subscriptions.push(Self::on_pick(window, cx, &er_notation, |this, ix, cx| {
            let Some(n) = ErNotation::ALL.get(ix).copied() else { return };
            let Some(diagram) = this.shown_id() else { return };
            // Switching converts what the diagram shows, which a plain change does not.
            this.workspace.update(cx, |ws, cx| {
                ws.set_er_notation(diagram, n);
                cx.notify();
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &dfd_notation, |this, ix, cx| {
            let Some(n) = DfdNotation::ALL.get(ix).copied() else { return };
            let Some(diagram) = this.shown_id() else { return };
            this.workspace.update(cx, |ws, cx| {
                ws.set_dfd_notation(diagram, n);
                cx.notify();
            });
        }));
        subscriptions.push(pick_kind!(cx, window, &er_display, ER_DISPLAYS, Diagram.er_display));
        subscriptions.push(Self::on_pick(window, cx, &table_order, |this, ix, cx| {
            let Some(order) = TableOrder::ALL.get(ix).copied() else { return };
            this.apply_shown(cx, move |data| {
                if let ElementKind::Diagram(p) = &mut data.kind {
                    p.requirement_table.order = order;
                }
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &table_levels, |this, ix, cx| {
            let levels = u8::try_from(ix).ok().filter(|&n| n > 0);
            this.apply_shown(cx, move |data| {
                if let ElementKind::Diagram(p) = &mut data.kind {
                    p.requirement_table.levels = levels;
                }
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &trace_depth, |this, ix, cx| {
            let depth = u8::try_from(ix + 1).unwrap_or(1);
            this.apply_shown(cx, move |data| {
                if let ElementKind::Diagram(p) = &mut data.kind {
                    p.trace.depth = depth;
                }
            });
        }));
        subscriptions.push(Self::on_pick(window, cx, &er_cardinalities, |this, ix, cx| {
            let Some(r) = CARDINALITY_READINGS.get(ix).copied() else { return };
            this.apply_shown(cx, move |data| {
                if let ElementKind::Diagram(p) = &mut data.kind {
                    p.look_here = r == CardinalityReading::LookHere;
                    p.ratios = r == CardinalityReading::Ratios;
                }
            });
        }));
        subscriptions.push(pick_kind!(cx, window, &disjoint, DISJOINT, ErIsA.disjoint));
        for (state, delete) in [(&on_delete, true), (&on_update, false)] {
            subscriptions.push(Self::on_pick(window, cx, state, move |this, ix, cx| {
                let Some(a) = ER_ACTIONS.get(ix).copied() else { return };
                this.apply_shown(cx, move |data| {
                    if let ElementKind::ErRelationship(p) = &mut data.kind {
                        if delete {
                            p.on_delete = a;
                        } else {
                            p.on_update = a;
                        }
                    }
                });
            }));
        }
        subscriptions.push(Self::on_pick(window, cx, &directions, |this, ix, cx| {
            let Some(d) = DIRECTIONS.get(ix).copied() else { return };
            this.update_style(cx, move |s| s.parameter_directions = d);
        }));
        let pickers = [
            (&font_color, ColorOf::Font),
            (&line_color, ColorOf::Line),
            (&fill_color, ColorOf::Fill),
        ];
        for (state, of) in pickers {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |this, _, ColorPickerEvent::Change(color), _, cx| {
                    this.set_color(of, color.map(model_color), cx);
                },
            ));
            // Closing the picker ends its undo step.
            subscriptions.push(cx.observe(state, |this, state, cx| {
                if !state.read(cx).is_open() {
                    this.color_step = None;
                }
            }));
        }
        for (i, end) in ends.iter().enumerate() {
            subscriptions.push(Self::on_pick(
                window,
                cx,
                &end.navigability,
                move |this, ix, cx| {
                    let Some(&(n, _)) = NAVIGABILITIES.get(ix) else { return };
                    this.apply_shown(cx, move |data| match &mut data.kind {
                        ElementKind::Association(p) => p.ends[i].navigability = n,
                        ElementKind::Link(p) => p.ends[i].navigability = n,
                        _ => {}
                    });
                },
            ));
            subscriptions.push(Self::on_pick(window, cx, &end.aggregation, move |this, ix, cx| {
                let Some(&(a, _)) = AGGREGATIONS.get(ix) else { return };
                this.apply_shown(cx, move |data| match &mut data.kind {
                    ElementKind::Association(p) => p.ends[i].aggregation = a,
                    ElementKind::Link(p) => p.ends[i].aggregation = a,
                    _ => {}
                });
            }));
        }

        let mut panel = Self {
            workspace,
            name,
            declaration,
            condition,
            stereotypes,
            text,
            slots,
            constraints,
            visibility,
            ends,
            arguments,
            return_value,
            guard,
            trigger,
            effect,
            entry,
            do_activity,
            exit,
            value_type,
            member_multiplicity,
            in_state,
            upper_bound,
            rate,
            probability,
            ordering,
            object_effect,
            bounds,
            default,
            binding,
            physical_name,
            datatype,
            length_precision,
            cardinality,
            er_check,
            er_values,
            er_checks,
            er_indexes,
            identifier,
            requirement_text,
            er_key,
            disjoint,
            on_delete,
            on_update,
            er_notation,
            er_display,
            er_cardinalities,
            dfd_notation,
            table_order,
            table_levels,
            trace_depth,
            dfd_operation,
            timing_states,
            timing_ticks,
            timing_unit,
            send_time,
            receive_time,
            parameter_kind,
            sort,
            operator,
            operation,
            operation_ids: Vec::new(),
            represents,
            represents_ids: Vec::new(),
            association,
            association_ids: Vec::new(),
            directions,
            font_color,
            line_color,
            fill_color,
            color_step: None,
            shown: None,
            editing: HashMap::new(),
            typed_reading: None,
            structogram,
            _subscriptions: subscriptions,
        };
        panel.set_placeholders(window, cx);
        panel.set_choice_items(window, cx);
        panel.sync(window, cx);
        panel
    }

    /// Subscribes to the choice `state`: `f` gets the index of what is picked.
    fn on_pick(
        window: &mut Window,
        cx: &mut Context<Self>,
        state: &Entity<Choice>,
        f: impl Fn(&mut Self, usize, &mut Context<Self>) + 'static,
    ) -> Subscription {
        cx.subscribe_in(
            state,
            window,
            move |this, state, _: &SelectEvent<Vec<SharedString>>, _, cx| {
                if let Some(ix) = selected(state, cx) {
                    f(this, ix, cx);
                }
            },
        )
    }

    /// Sets the placeholders that come from the locales, in the current language.
    fn set_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let inputs = [
            (&self.stereotypes, "prop.stereotypes_placeholder"),
            (&self.ends[0].constraints, "prop.constraints_placeholder"),
            (&self.ends[1].constraints, "prop.constraints_placeholder"),
            (&self.in_state, "prop.in_state_placeholder"),
            (&self.er_check, "prop.er_check_placeholder"),
            (&self.er_values, "prop.er_values_placeholder"),
        ];
        for (state, key) in inputs {
            state.update(cx, |s, cx| s.set_placeholder(t!(key), window, cx));
        }
        let areas = [
            (&self.constraints, "prop.element_constraints_placeholder"),
            (&self.er_checks, "prop.er_checks_placeholder"),
            (&self.er_indexes, "prop.er_indexes_placeholder"),
        ];
        for (state, key) in areas {
            state.update(cx, |s, cx| s.set_placeholder(t!(key), window, cx));
        }
    }

    /// Fills every select whose choices are fixed, in the current language: again after a
    /// language switch, whatever element is shown then. `sync` sets only what is picked.
    fn set_choice_items(&self, window: &mut Window, cx: &mut Context<Self>) {
        let [first, second] = &self.ends;
        let selects = [
            (&self.visibility, visibility_items()),
            (&self.directions, direction_items()),
            (&self.sort, sort_items()),
            (&self.operator, operator_items()),
            (&first.navigability, navigability_items()),
            (&first.aggregation, aggregation_items()),
            (&second.navigability, navigability_items()),
            (&second.aggregation, aggregation_items()),
            (&self.ordering, ordering_items()),
            (&self.object_effect, effect_items()),
            (&self.parameter_kind, parameter_kind_items()),
            (&self.dfd_notation, dfd_notation_items()),
            (&self.table_order, table_order_items()),
            (&self.table_levels, table_levels_items()),
            (&self.trace_depth, trace_depth_items()),
            (&self.er_key, er_key_items()),
            (&self.er_notation, er_notation_items()),
            (&self.er_display, er_display_items()),
            (&self.er_cardinalities, er_cardinalities_items()),
            (&self.disjoint, disjoint_items()),
            (&self.on_delete, er_action_items()),
            (&self.on_update, er_action_items()),
        ];
        for (state, items) in selects {
            state.update(cx, |s, cx| s.set_items(items, window, cx));
        }
    }

    /// Edits the structogram `editor` edits while it is shown.
    pub fn show_structogram(
        &mut self,
        editor: Option<Entity<NsdView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.structogram.update(cx, |s, cx| s.show(editor, window, cx));
    }

    /// What the panel's heading names while it shows the structogram's selection.
    pub fn structogram_heading(&self, cx: &App) -> Option<String> {
        let s = self.structogram.read(cx);
        s.is_active(cx).then(|| s.heading()).flatten()
    }

    /// Puts the cursor into the name (or declaration) field of `element`, e.g. for "Rename".
    /// Decided by the element, as the panel may still show the one selected before.
    pub fn focus_name(&self, element: Id, window: &mut Window, cx: &mut Context<Self>) {
        let is_member =
            self.workspace.read(cx).doc.model().get(element).is_some_and(|e| is_member(e.kind()));
        let field = if is_member { &self.declaration } else { &self.name };
        field.update(cx, |state, cx| state.focus(window, cx));
    }

    fn shown_id(&self) -> Option<Id> {
        self.shown.as_ref().map(|(id, ..)| *id)
    }

    /// Changes the display options of the selected node or line as one undo step.
    fn update_style(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Style)) {
        self.workspace.update(cx, |ws, cx| {
            let Some(p) = ws.selected_presentation().map(|p| p.id) else { return };
            ws.update_style(p, f);
            cx.notify();
        });
    }

    /// Sets the color `of` the selected node or line; `None` goes back to the theme's. What one
    /// opened picker changes is one undo step.
    fn set_color(&mut self, of: ColorOf, color: Option<Color>, cx: &mut Context<Self>) {
        let step = self.color_step;
        self.color_step = self.workspace.update(cx, |ws, cx| {
            let p = ws.selected_presentation()?.id;
            let depth = ws.doc.undo_depth();
            let start = match step {
                Some((start, end)) if end == depth => start,
                _ => depth,
            };
            ws.update_style(p, |s| {
                *match of {
                    ColorOf::Font => &mut s.font_color,
                    ColorOf::Line => &mut s.stroke,
                    ColorOf::Fill => &mut s.fill,
                } = color;
            });
            ws.doc.squash_since(start, t!("edit.properties"));
            cx.notify();
            Some((start, ws.doc.undo_depth()))
        });
    }

    fn on_input(&mut self, field: Field, ev: &InputEvent, cx: &mut Context<Self>) {
        // Loading values into the fields emits no events, so `Change` means the user typed.
        match ev {
            InputEvent::Change => {
                if let Some(id) = self.shown_id() {
                    if field == Field::Cardinality && !self.editing.contains_key(&field) {
                        self.typed_reading = self.shown.as_ref().map(|shown| shown.3);
                    }
                    self.editing.entry(field).or_insert(id);
                }
            }
            InputEvent::PressEnter { .. } | InputEvent::Blur => {
                if let Some(id) = self.editing.remove(&field) {
                    self.commit(field, id, cx);
                }
            }
            InputEvent::Focus => {}
        }
    }

    /// Writes back whatever has been typed but not yet committed, e.g. before saving.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        for (field, id) in std::mem::take(&mut self.editing) {
            self.commit(field, id, cx);
        }
    }

    /// Lets go of what was typed but not written back, when another document replaces the
    /// one shown: its ids may name elements of the new document. The fields load anew.
    pub fn forget_document(&mut self, cx: &mut Context<Self>) {
        self.editing.clear();
        self.typed_reading = None;
        self.color_step = None;
        self.shown = None;
        cx.notify();
    }

    fn value(state: &Entity<InputState>, cx: &App) -> String {
        state.read(cx).value().trim().to_owned()
    }

    /// Writes one field back to element `id`.
    fn commit(&mut self, field: Field, id: Id, cx: &mut Context<Self>) {
        match field {
            Field::Name => {
                let value = Self::value(&self.name, cx);
                // A class drawn anew and named like an existing one shows that one.
                let class_like = self.workspace.read(cx).doc.model().get(id).is_some_and(|e| {
                    matches!(
                        e.kind(),
                        ElementKind::Class(_)
                            | ElementKind::Interface(_)
                            | ElementKind::Enumeration(_)
                            | ElementKind::DataType(_)
                    ) && e.name() != value
                });
                if class_like {
                    self.workspace.update(cx, |ws, cx| {
                        ws.rename(id, &value);
                        cx.notify();
                    });
                } else {
                    self.apply(id, cx, move |data| data.name = value);
                }
            }
            Field::Declaration => {
                let value = Self::value(&self.declaration, cx);
                let current = member_text(self.workspace.read(cx).doc.model(), id);
                if value != current {
                    self.workspace.update(cx, |ws, cx| {
                        ws.apply_text(id, &value);
                        cx.notify();
                    });
                }
            }
            Field::Stereotypes => {
                let list: Vec<String> = Self::value(&self.stereotypes, cx)
                    .split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                self.apply(id, cx, move |data| data.stereotypes = list);
            }
            Field::Text => {
                let value = self.text.read(cx).value().to_string();
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::Comment(p) => p.body = value,
                    _ => data.documentation = value,
                });
            }
            Field::Condition => {
                let value = Self::value(&self.condition, cx);
                self.apply(id, cx, move |data| {
                    if let ElementKind::Extend(p) = &mut data.kind {
                        p.condition = value;
                    }
                });
            }
            Field::Arguments => {
                let value = Self::value(&self.arguments, cx);
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::Message(p) => p.arguments = value,
                    ElementKind::InteractionUse(p) => p.arguments = value,
                    _ => {}
                });
            }
            Field::ReturnValue => {
                // Shared by a call and the reply answering it.
                let value = Self::value(&self.return_value, cx);
                self.workspace.update(cx, |ws, cx| {
                    ws.set_return_value(id, &value);
                    cx.notify();
                });
            }
            Field::Guard => {
                let value = Self::value(&self.guard, cx);
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::InteractionOperand(p) => p.guard = value,
                    ElementKind::ActivityEdge(p) => p.guard = value,
                    ElementKind::Transition(p) => p.guard = value,
                    ElementKind::InternalTransition(p) => p.guard = value,
                    ElementKind::Message(p) => p.guard = value,
                    _ => {}
                });
            }
            Field::Trigger | Field::Effect => {
                let state = if field == Field::Trigger { &self.trigger } else { &self.effect };
                let value = Self::value(state, cx);
                self.apply(id, cx, move |data| {
                    let (trigger, effect) = match &mut data.kind {
                        ElementKind::Transition(p) => (&mut p.trigger, &mut p.effect),
                        ElementKind::InternalTransition(p) => (&mut p.trigger, &mut p.effect),
                        _ => return,
                    };
                    *(if field == Field::Trigger { trigger } else { effect }) = value;
                });
            }
            Field::Entry | Field::DoActivity | Field::Exit => {
                let state = match field {
                    Field::Entry => &self.entry,
                    Field::DoActivity => &self.do_activity,
                    _ => &self.exit,
                };
                let value = Self::value(state, cx);
                self.apply(id, cx, move |data| {
                    if let ElementKind::State(p) = &mut data.kind {
                        let target = match field {
                            Field::Entry => &mut p.entry,
                            Field::DoActivity => &mut p.do_activity,
                            _ => &mut p.exit,
                        };
                        *target = value;
                    }
                });
            }
            Field::ValueType | Field::Bounds | Field::Default => {
                let state = match field {
                    Field::ValueType => &self.value_type,
                    Field::Bounds => &self.bounds,
                    _ => &self.default,
                };
                let text = Self::value(state, cx);
                // Names resolve as in a declaration, so `T` finds a sibling parameter.
                let model = self.workspace.read(cx).doc.model();
                let types: Vec<TypeRef> = split_types(&text)
                    .into_iter()
                    .map(|t| member::parse_type(model, id, t))
                    .collect();
                let single = (!text.is_empty()).then(|| member::parse_type(model, id, &text));
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::TemplateParameter(p) => match field {
                        Field::ValueType => p.type_ref = single,
                        Field::Bounds => p.bounds = types,
                        _ => p.default = single,
                    },
                    ElementKind::ActivityNode(p) if field == Field::ValueType => {
                        p.type_ref = single;
                    }
                    ElementKind::Attribute(p) => match field {
                        Field::ValueType => p.type_ref = single,
                        Field::Default => p.default_value = text,
                        _ => {}
                    },
                    ElementKind::Operation(p) if field == Field::ValueType => {
                        p.return_type = single;
                    }
                    ElementKind::ErAttribute(p) if field == Field::Default => {
                        p.default_value = text;
                    }
                    ElementKind::ErDomain(p) if field == Field::Default => {
                        p.default_value = text;
                    }
                    _ => {}
                });
            }
            Field::Identifier => {
                let value = Self::value(&self.identifier, cx);
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::Requirement(p) => p.identifier = value,
                    ElementKind::TestCase(p) => p.identifier = value,
                    ElementKind::DfdProcess(p) => p.identifier = value,
                    _ => {}
                });
            }
            Field::DfdOperation => {
                let value = Self::value(&self.dfd_operation, cx);
                self.apply(id, cx, move |data| {
                    if let ElementKind::DfdProcess(p) = &mut data.kind {
                        p.operation = value;
                    }
                });
            }
            Field::RequirementText => {
                let value = self.requirement_text.read(cx).value().to_string();
                self.apply(id, cx, move |data| {
                    if let ElementKind::Requirement(p) = &mut data.kind {
                        p.text = value;
                    }
                });
            }
            Field::PhysicalName | Field::Datatype | Field::LengthPrecision => {
                let state = match field {
                    Field::PhysicalName => &self.physical_name,
                    Field::Datatype => &self.datatype,
                    _ => &self.length_precision,
                };
                let value = Self::value(state, cx);
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::ErEntity(p) if field == Field::PhysicalName => {
                        p.physical_name = value;
                    }
                    ElementKind::ErAttribute(p) => match field {
                        Field::PhysicalName => p.physical_name = value,
                        Field::Datatype => p.datatype = value,
                        _ => p.length_precision = value,
                    },
                    ElementKind::ErDomain(p) => match field {
                        Field::Datatype => p.datatype = value,
                        Field::LengthPrecision => p.length_precision = value,
                        _ => {}
                    },
                    _ => {}
                });
            }
            Field::ErCheck | Field::ErValues => {
                let state = if field == Field::ErCheck { &self.er_check } else { &self.er_values };
                let value = Self::value(state, cx);
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::ErAttribute(p) if field == Field::ErCheck => p.check = value,
                    ElementKind::ErDomain(p) if field == Field::ErCheck => p.check = value,
                    ElementKind::ErDomain(p) => {
                        p.values = value
                            .split(',')
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(str::to_owned)
                            .collect();
                    }
                    _ => {}
                });
            }
            Field::ErChecks | Field::ErIndexes => {
                let state =
                    if field == Field::ErChecks { &self.er_checks } else { &self.er_indexes };
                let text = state.read(cx).value().to_string();
                let lines: Vec<&str> =
                    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                let checks: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
                let indexes: Vec<ErIndex> = lines.iter().filter_map(|l| parse_index(l)).collect();
                self.apply(id, cx, move |data| {
                    if let ElementKind::ErEntity(p) = &mut data.kind {
                        if field == Field::ErChecks {
                            p.checks = checks;
                        } else {
                            p.indexes = indexes;
                        }
                    }
                });
            }
            Field::Cardinality => {
                let text = Self::value(&self.cardinality, cx);
                let typed = self.typed_reading.take();
                self.workspace.update(cx, |ws, cx| {
                    let reading = typed.unwrap_or_else(|| ws.cardinality_reading());
                    match ws.read_cardinality(id, &text, reading) {
                        Ok(c) => ws.set_cardinality(id, c, reading),
                        Err(message) => ws.complain(message),
                    }
                    cx.notify();
                });
            }
            Field::MemberMultiplicity => {
                let text = Self::value(&self.member_multiplicity, cx);
                self.commit_multiplicity(&text, id, cx, |kind, m| {
                    if let ElementKind::Attribute(p) = kind {
                        p.multiplicity = m;
                    }
                });
            }
            Field::Binding => {
                // A template with its arguments, linked as a declaration links its types; text
                // that names no template is ignored.
                let text = Self::value(&self.binding, cx);
                let model = self.workspace.read(cx).doc.model();
                let current = match model.get(id).map(|e| e.kind()) {
                    Some(ElementKind::Class(p)) => p.binding.clone(),
                    _ => return,
                };
                let binding = (!text.is_empty()).then(|| member::parse_type(model, id, &text));
                let names_template = matches!(&binding, Some(TypeRef::Expr(e)) if matches!(e.base, TypeRef::Element(_)));
                if binding != current && (binding.is_none() || names_template) {
                    self.workspace.update(cx, |ws, cx| {
                        ws.set_binding(id, binding);
                        cx.notify();
                    });
                }
            }
            Field::InState => {
                let value = Self::value(&self.in_state, cx);
                let value = value.strip_prefix('[').unwrap_or(&value);
                let value = value.strip_suffix(']').unwrap_or(value).trim().to_owned();
                self.apply(id, cx, move |data| {
                    if let ElementKind::ActivityNode(p) = &mut data.kind {
                        p.in_state = value;
                    }
                });
            }
            Field::Rate => {
                let value = Self::value(&self.rate, cx).trim().to_owned();
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::ActivityNode(p) => p.rate = value,
                    ElementKind::ActivityEdge(p) => p.rate = value,
                    _ => {}
                });
            }
            Field::Probability => {
                let value = Self::value(&self.probability, cx).trim().to_owned();
                self.apply(id, cx, move |data| {
                    if let ElementKind::ActivityEdge(p) = &mut data.kind {
                        p.probability = value;
                    }
                });
            }
            Field::UpperBound => {
                let value = Self::value(&self.upper_bound, cx).trim().to_owned();
                self.apply(id, cx, move |data| {
                    if let ElementKind::ActivityNode(p) = &mut data.kind {
                        p.upper_bound = value;
                    }
                });
            }
            Field::Role(i) => {
                let value = Self::value(&self.ends[i].role, cx);
                self.apply(id, cx, move |data| match &mut data.kind {
                    ElementKind::Association(p) => p.ends[i].role = value,
                    ElementKind::Link(p) => p.ends[i].role = value,
                    ElementKind::ErParticipation(p) => p.role = value,
                    _ => {}
                });
            }
            Field::ElementConstraints => {
                // One per line; braces typed around one are dropped.
                let text = self.constraints.read(cx).value().to_string();
                let list: Vec<String> = text
                    .lines()
                    .map(|line| line.trim().trim_start_matches('{').trim_end_matches('}').trim())
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect();
                self.apply(id, cx, move |data| data.constraints = list);
            }
            Field::Slots => {
                // One `name = value` per line; names that are no slot of the object are ignored.
                let text = self.slots.read(cx).value().to_string();
                let values: Vec<(String, String)> = text
                    .lines()
                    .filter_map(|line| line.split_once('='))
                    .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
                    .collect();
                self.workspace.update(cx, |ws, cx| {
                    ws.set_slots(id, &values);
                    cx.notify();
                });
            }
            Field::Multiplicity(i) => {
                let text = Self::value(&self.ends[i].multiplicity, cx);
                self.commit_multiplicity(&text, id, cx, move |kind, m| {
                    if let ElementKind::Association(p) = kind {
                        p.ends[i].multiplicity = m;
                    }
                });
            }
            Field::TimingStates => {
                let text = self.timing_states.read(cx).value().to_string();
                let names: Vec<String> = text
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned)
                    .collect();
                self.workspace.update(cx, |ws, cx| {
                    ws.set_timing_states(id, names);
                    cx.notify();
                });
            }
            Field::TimingTicks => {
                let labels = crate::timing::parse_ticks(&Self::value(&self.timing_ticks, cx));
                self.workspace.update(cx, |ws, cx| {
                    ws.set_tick_labels(id, labels);
                    cx.notify();
                });
            }
            Field::TimingUnit => {
                let unit = Self::value(&self.timing_unit, cx);
                self.workspace.update(cx, |ws, cx| {
                    ws.set_timing_unit(id, Some(unit), None);
                    cx.notify();
                });
            }
            Field::SendTime | Field::ReceiveTime => {
                let send = field == Field::SendTime;
                let state = if send { &self.send_time } else { &self.receive_time };
                let Some(time) = crate::timing::parse_time(&Self::value(state, cx)) else {
                    // Not a time: the field shows the stored one again.
                    self.shown = None;
                    self.workspace.update(cx, |_, cx| cx.notify());
                    return;
                };
                let (s, r) = if send { (Some(time), None) } else { (None, Some(time)) };
                self.workspace.update(cx, |ws, cx| {
                    ws.set_timing_message_times(id, s, r);
                    cx.notify();
                });
            }
            Field::Constraints(i) => {
                // Written without braces, separated by commas: "ordered, unique".
                let list: Vec<String> = Self::value(&self.ends[i].constraints, cx)
                    .split(',')
                    .map(|c| {
                        c.trim().trim_start_matches('{').trim_end_matches('}').trim().to_owned()
                    })
                    .filter(|c| !c.is_empty())
                    .collect();
                self.apply(id, cx, move |data| {
                    if let ElementKind::Association(p) = &mut data.kind {
                        p.ends[i].constraints = list;
                    }
                });
            }
        }
    }

    fn apply_shown(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ElementData)) {
        if let Some(id) = self.shown_id() {
            self.apply(id, cx, f);
        }
    }

    /// Sets a multiplicity of element `id` with `set` to the one `text` writes (none if empty),
    /// or complains that `text` writes none.
    fn commit_multiplicity(
        &mut self,
        text: &str,
        id: Id,
        cx: &mut Context<Self>,
        set: impl FnOnce(&mut ElementKind, Option<Multiplicity>),
    ) {
        match (!text.is_empty()).then(|| text.parse::<Multiplicity>()).transpose() {
            Ok(m) => self.apply(id, cx, move |data| set(&mut data.kind, m)),
            Err(err) => self.workspace.update(cx, |ws, cx| {
                ws.complain(crate::errors::multiplicity_error(&err));
                cx.notify();
            }),
        }
    }

    /// Changes element `id` as one undo step, if the change changes anything.
    fn apply(&mut self, id: Id, cx: &mut Context<Self>, f: impl FnOnce(&mut ElementData)) {
        self.workspace.update(cx, |ws, cx| {
            let Some(element) = ws.doc.model().get(id) else { return };
            let mut data = element.data().clone();
            f(&mut data);
            if data != *element.data() {
                ws.update_element(id, |d| *d = data);
                cx.notify();
            }
        });
    }

    /// Loads the selected element into the fields when it, the document or the language
    /// changed.
    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = |this: &Self, cx: &App| {
            let ws = this.workspace.read(cx);
            let presentation = ws.selected_presentation().map(|p| p.id);
            (ws.shown_element(), presentation, ws.doc.revision(), ws.cardinality_reading())
        };
        // The selection moved away while a field was being edited: save that edit first.
        let (before, ..) = selected(self, cx);
        let pending: Vec<(Field, Id)> = self
            .editing
            .iter()
            .filter(|(_, id)| before != Some(**id))
            .map(|(f, id)| (*f, *id))
            .collect();
        for (field, id) in pending {
            self.editing.remove(&field);
            self.commit(field, id, cx);
        }
        // Those commits may have deleted the selection, e.g. a «bind» dependency.
        let (selected, presentation, revision, reading) = selected(self, cx);
        let Some(id) = selected else {
            self.shown = None;
            cx.notify();
            return;
        };
        let locale = rust_i18n::locale().to_string();
        let key = (id, presentation, revision, reading, locale.clone());
        if self.shown.as_ref() == Some(&key) {
            return;
        }
        let locale_changed = self.shown.as_ref().is_none_or(|(.., l)| *l != locale);
        if locale_changed {
            self.set_placeholders(window, cx);
            self.set_choice_items(window, cx);
        }
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let data = model.get(id).expect("checked above").data().clone();
        let style = ws.selected_presentation().map(|p| p.style.clone()).unwrap_or_default();
        let declaration = member_text(model, id);
        // A message's return value, shared by a call and the reply answering it.
        let return_value = umlcraft_notation::sequence_edit::return_value(model, id);
        // An ER participation's cardinality as the active diagram reads it.
        let cardinality = ws.shown_cardinality(id).map_or_else(String::new, |c| reading.text(c));
        // A template parameter's value type, bounds and default as text.
        let parameter_texts = match &data.kind {
            ElementKind::TemplateParameter(p) => {
                let text = |t: &Option<TypeRef>| member::type_label(model, t).unwrap_or_default();
                let bounds: Vec<String> =
                    p.bounds.iter().map(|b| member::type_text(model, b)).collect();
                [text(&p.type_ref), bounds.join(", "), text(&p.default)]
            }
            ElementKind::ActivityNode(p) => {
                let text = member::type_label(model, &p.type_ref).unwrap_or_default();
                [text, String::new(), String::new()]
            }
            // An attribute's type, multiplicity and initial value; an operation's return type.
            ElementKind::Attribute(p) => [
                member::type_label(model, &p.type_ref).unwrap_or_default(),
                p.multiplicity.map(|m| m.to_string()).unwrap_or_default(),
                p.default_value.clone(),
            ],
            ElementKind::Operation(p) => {
                let text = member::type_label(model, &p.return_type).unwrap_or_default();
                [text, String::new(), String::new()]
            }
            _ => Default::default(),
        };
        let binding_text = match &data.kind {
            ElementKind::Class(p) => {
                p.binding.as_ref().map(|b| member::type_text(model, b)).unwrap_or_default()
            }
            _ => String::new(),
        };
        // What a message, lifeline or instance may refer to.
        let references = match &data.kind {
            ElementKind::Message(_) => operations_for(model, id),
            // The classifiers a lifeline or object can stand for.
            ElementKind::Lifeline(_) | ElementKind::Instance(_) => {
                behaviors(model, ElementKind::is_classifier)
            }
            ElementKind::InteractionUse(_) => {
                behaviors(model, |k| matches!(k, ElementKind::Interaction))
            }
            ElementKind::ActivityNode(p) if p.node == ActivityNodeKind::CallBehavior => {
                behaviors(model, |k| matches!(k, ElementKind::Activity))
            }
            ElementKind::State(p) if p.submachine.is_some() => submachines(model, id),
            ElementKind::Link(p) => associations_for(model, p),
            // The data flow diagrams that may show a process's inside.
            ElementKind::DfdProcess(_) => behaviors(
                model,
                |k| matches!(k, ElementKind::Diagram(d) if d.diagram == DiagramKind::DataFlow),
            ),
            _ => Vec::new(),
        };
        let slots = match &data.kind {
            ElementKind::Instance(_) => object::slots(model, id)
                .into_iter()
                .map(|(attribute, value)| {
                    let name = model.get(attribute).map(|a| a.name()).unwrap_or_default();
                    format!("{name} = {value}")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        let reference_labels = reference_items(model, &references);
        let message_times = ws.timing_message_times(id);
        // The same element, changed elsewhere (undo, a background import) while something
        // typed is not written back yet: the field being typed in keeps its text and stays
        // pending, the others take the new values. After Enter nothing is pending, so the field
        // shows the text as written back.
        let same = self.shown_id() == Some(id);
        let typing = same && !self.editing.is_empty();
        self.shown = Some(key);
        if !same {
            // The fields are overwritten below, so nothing typed into them is pending any more.
            self.editing.clear();
            self.typed_reading = None;
        }

        let set = |state: &Entity<InputState>,
                   value: String,
                   window: &mut Window,
                   cx: &mut Context<Self>| {
            if typing && state.focus_handle(cx).is_focused(window) {
                return;
            }
            state.update(cx, |s, cx| s.set_value(value, window, cx));
        };
        // The same for the multi-line fields.
        let set_area = |state: &Entity<TextareaState>,
                        value: String,
                        window: &mut Window,
                        cx: &mut Context<Self>| {
            if typing && state.focus_handle(cx).is_focused(window) {
                return;
            }
            state.update(cx, |s, cx| s.set_value(value, window, cx));
        };
        set(&self.name, data.name.clone(), window, cx);
        set(&self.declaration, declaration, window, cx);
        let condition = match &data.kind {
            ElementKind::Extend(p) => p.condition.clone(),
            _ => String::new(),
        };
        set(&self.condition, condition, window, cx);
        set(&self.stereotypes, data.stereotypes.join(", "), window, cx);
        let text = match &data.kind {
            ElementKind::Comment(p) => p.body.clone(),
            _ => data.documentation.clone(),
        };
        set_area(&self.text, text, window, cx);
        set_area(&self.slots, slots, window, cx);
        set_area(&self.constraints, data.constraints.join("\n"), window, cx);
        // The fixed lists come from `set_choice_items`.
        let choose = |state: &Entity<Choice>,
                      ix: Option<usize>,
                      window: &mut Window,
                      cx: &mut Context<Self>| {
            state.update(cx, |s, cx| s.set_selected_index(ix.map(IndexPath::new), window, cx));
        };
        // A list of what the model holds, e.g. the operations a message may call.
        let offer = |state: &Entity<Choice>,
                     ix: Option<usize>,
                     items: Vec<SharedString>,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            state.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                s.set_selected_index(ix.map(IndexPath::new), window, cx);
            });
        };
        let vis = VISIBILITIES.iter().position(|&v| v == data.visibility);
        choose(&self.visibility, vis, window, cx);
        let d = DIRECTIONS.iter().position(|&d| d == style.parameter_directions);
        choose(&self.directions, d, window, cx);
        // Only a color that differs: writing back the one just picked would fight a slider drag.
        let colors = [
            (&self.font_color, style.font_color),
            (&self.line_color, style.stroke),
            (&self.fill_color, style.fill),
        ];
        for (state, color) in colors {
            state.update(cx, |s, cx| {
                if s.value().map(model_color) != color {
                    match color {
                        Some(c) => s.set_value(crate::canvas::hsla(c), window, cx),
                        None => s.clear_value(window, cx),
                    }
                }
            });
        }
        match &data.kind {
            ElementKind::Message(p) => {
                set(&self.arguments, p.arguments.clone(), window, cx);
                set(&self.return_value, return_value.clone(), window, cx);
                set(&self.guard, p.guard.clone(), window, cx);
                let s = SORTS.iter().position(|&s| s == p.sort);
                choose(&self.sort, s, window, cx);
                let ix = references.iter().position(|&o| o == p.operation);
                offer(&self.operation, ix, reference_labels, window, cx);
                self.operation_ids = references;
            }
            ElementKind::InteractionUse(p) => {
                set(&self.arguments, p.arguments.clone(), window, cx);
                let ix = references.iter().position(|r| *r == p.refers_to);
                offer(&self.represents, ix, reference_labels, window, cx);
                self.represents_ids = references;
            }
            ElementKind::Lifeline(LifelineProps { represents: classifier, .. })
            | ElementKind::Instance(InstanceProps { classifier, .. }) => {
                let ix = references.iter().position(|c| c == classifier);
                offer(&self.represents, ix, reference_labels, window, cx);
                self.represents_ids = references;
            }
            ElementKind::Link(p) => {
                let ix = references.iter().position(|a| *a == p.association);
                offer(&self.association, ix, reference_labels, window, cx);
                self.association_ids = references;
                for (i, end) in p.ends.iter().enumerate() {
                    set(&self.ends[i].role, end.role.clone(), window, cx);
                    let n = NAVIGABILITIES.iter().position(|&(x, _)| x == end.navigability);
                    choose(&self.ends[i].navigability, n, window, cx);
                    let a = AGGREGATIONS.iter().position(|&(x, _)| x == end.aggregation);
                    choose(&self.ends[i].aggregation, a, window, cx);
                }
            }
            ElementKind::CombinedFragment(p) => {
                let ix = OPERATORS.iter().position(|&o| o == p.operator);
                choose(&self.operator, ix, window, cx);
            }
            ElementKind::InteractionOperand(p) => set(&self.guard, p.guard.clone(), window, cx),
            ElementKind::ActivityEdge(p) => {
                set(&self.guard, p.guard.clone(), window, cx);
                set(&self.rate, p.rate.clone(), window, cx);
                set(&self.probability, p.probability.clone(), window, cx);
            }
            ElementKind::Transition(p) => {
                set(&self.trigger, p.trigger.clone(), window, cx);
                set(&self.guard, p.guard.clone(), window, cx);
                set(&self.effect, p.effect.clone(), window, cx);
            }
            ElementKind::InternalTransition(p) => {
                set(&self.trigger, p.trigger.clone(), window, cx);
                set(&self.guard, p.guard.clone(), window, cx);
                set(&self.effect, p.effect.clone(), window, cx);
            }
            ElementKind::State(p) => {
                set(&self.entry, p.entry.clone(), window, cx);
                set(&self.do_activity, p.do_activity.clone(), window, cx);
                set(&self.exit, p.exit.clone(), window, cx);
                if p.submachine.is_some() {
                    let ix = references.iter().position(|r| *r == p.submachine);
                    offer(&self.represents, ix, reference_labels, window, cx);
                    self.represents_ids = references;
                }
            }
            ElementKind::ActivityNode(p) => {
                let [object_type, _, _] = parameter_texts;
                set(&self.value_type, object_type, window, cx);
                set(&self.in_state, p.in_state.clone(), window, cx);
                set(&self.upper_bound, p.upper_bound.clone(), window, cx);
                set(&self.rate, p.rate.clone(), window, cx);
                let ordering =
                    p.ordering.and_then(|o| ObjectOrdering::ALL.iter().position(|&x| x == o));
                choose(&self.ordering, Some(ordering.map_or(0, |i| i + 1)), window, cx);
                let effect = p.effect.and_then(|o| ObjectEffect::ALL.iter().position(|&x| x == o));
                choose(&self.object_effect, Some(effect.map_or(0, |i| i + 1)), window, cx);
                if p.node == ActivityNodeKind::CallBehavior {
                    let ix = references.iter().position(|r| *r == p.behavior);
                    offer(&self.represents, ix, reference_labels, window, cx);
                    self.represents_ids = references;
                }
            }
            ElementKind::Class(_) => set(&self.binding, binding_text, window, cx),
            ElementKind::Attribute(_) => {
                let [type_text, multiplicity, default] = parameter_texts;
                set(&self.value_type, type_text, window, cx);
                set(&self.member_multiplicity, multiplicity, window, cx);
                set(&self.default, default, window, cx);
            }
            ElementKind::Operation(_) => {
                let [return_type, _, _] = parameter_texts;
                set(&self.value_type, return_type, window, cx);
            }
            ElementKind::TemplateParameter(p) => {
                let [value_type, bounds, default] = parameter_texts;
                set(&self.value_type, value_type, window, cx);
                set(&self.bounds, bounds, window, cx);
                set(&self.default, default, window, cx);
                let k = PARAMETER_KINDS.iter().position(|&k| k == p.parameter);
                choose(&self.parameter_kind, k, window, cx);
            }
            ElementKind::ErEntity(p) => {
                set(&self.physical_name, p.physical_name.clone(), window, cx);
                let checks = p.checks.join("\n");
                let indexes: Vec<String> = p.indexes.iter().map(index_text).collect();
                let indexes = indexes.join("\n");
                set_area(&self.er_checks, checks, window, cx);
                set_area(&self.er_indexes, indexes, window, cx);
            }
            ElementKind::Requirement(p) => {
                set(&self.identifier, p.identifier.clone(), window, cx);
                set_area(&self.requirement_text, p.text.clone(), window, cx);
            }
            ElementKind::TestCase(p) => set(&self.identifier, p.identifier.clone(), window, cx),
            ElementKind::DfdProcess(p) => {
                set(&self.identifier, p.identifier.clone(), window, cx);
                set(&self.dfd_operation, p.operation.clone(), window, cx);
                let ix = references.iter().position(|r| *r == p.detail);
                offer(&self.represents, ix, reference_labels, window, cx);
                self.represents_ids = references;
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::DataFlow => {
                let n = DfdNotation::ALL.iter().position(|&n| n == p.dfd_notation);
                choose(&self.dfd_notation, n, window, cx);
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::RequirementTable => {
                let t = p.requirement_table;
                let order = TableOrder::ALL.iter().position(|&o| o == t.order);
                choose(&self.table_order, order, window, cx);
                let levels = Some(t.levels.map_or(0, usize::from));
                choose(&self.table_levels, levels, window, cx);
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::TraceabilityMap => {
                let depth = Some(usize::from(p.trace.depth.clamp(1, TRACE_DEPTHS)) - 1);
                choose(&self.trace_depth, depth, window, cx);
            }
            ElementKind::ErDomain(p) => {
                set(&self.datatype, p.datatype.clone(), window, cx);
                set(&self.length_precision, p.length_precision.clone(), window, cx);
                set(&self.default, p.default_value.clone(), window, cx);
                set(&self.er_check, p.check.clone(), window, cx);
                set(&self.er_values, p.values.join(", "), window, cx);
            }
            ElementKind::ErAttribute(p) => {
                set(&self.er_check, p.check.clone(), window, cx);
                set(&self.physical_name, p.physical_name.clone(), window, cx);
                set(&self.datatype, p.datatype.clone(), window, cx);
                set(&self.length_precision, p.length_precision.clone(), window, cx);
                set(&self.default, p.default_value.clone(), window, cx);
                let k = ER_KEYS.iter().position(|&k| k == p.key);
                choose(&self.er_key, k, window, cx);
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::EntityRelationship => {
                let n = ErNotation::ALL.iter().position(|&n| n == p.notation);
                choose(&self.er_notation, n, window, cx);
                let d = ER_DISPLAYS.iter().position(|&d| d == p.er_display);
                choose(&self.er_display, d, window, cx);
                let r = CARDINALITY_READINGS.iter().position(|&r| r == CardinalityReading::of(p));
                choose(&self.er_cardinalities, r, window, cx);
            }
            ElementKind::ErIsA(p) => {
                let d = DISJOINT.iter().position(|&d| d == p.disjoint);
                choose(&self.disjoint, d, window, cx);
            }
            ElementKind::ErRelationship(p) => {
                for (state, action) in
                    [(&self.on_delete, p.on_delete), (&self.on_update, p.on_update)]
                {
                    let a = ER_ACTIONS.iter().position(|&a| a == action);
                    choose(state, a, window, cx);
                }
            }
            ElementKind::ErParticipation(p) => {
                set(&self.cardinality, cardinality.clone(), window, cx);
                set(&self.ends[0].role, p.role.clone(), window, cx);
            }
            _ => {}
        }
        // Timing diagrams: a lifeline's states, the axis, a message's times.
        match &data.kind {
            ElementKind::Lifeline(p) => {
                set_area(&self.timing_states, p.timing.states.join("\n"), window, cx);
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::Timing => {
                let ticks = crate::timing::ticks_text(&p.timing.ticks);
                set(&self.timing_ticks, ticks, window, cx);
                set(&self.timing_unit, p.timing.unit.clone(), window, cx);
            }
            _ => {}
        }
        if let Some((send, receive)) = message_times {
            set(&self.send_time, crate::timing::time_text(send), window, cx);
            set(&self.receive_time, crate::timing::time_text(receive), window, cx);
        }
        if let ElementKind::Association(p) = &data.kind {
            for (i, end) in p.ends.iter().enumerate() {
                set(&self.ends[i].role, end.role.clone(), window, cx);
                let m = end.multiplicity.map(|m| m.to_string()).unwrap_or_default();
                set(&self.ends[i].multiplicity, m, window, cx);
                set(&self.ends[i].constraints, end.constraints.join(", "), window, cx);
                let n = NAVIGABILITIES.iter().position(|&(x, _)| x == end.navigability);
                choose(&self.ends[i].navigability, n, window, cx);
                let a = AGGREGATIONS.iter().position(|&(x, _)| x == end.aggregation);
                choose(&self.ends[i].aggregation, a, window, cx);
            }
        }
        cx.notify();
    }
}

fn selected(state: &Entity<Choice>, cx: &App) -> Option<usize> {
    state.read(cx).selected_index(cx).map(|ix| ix.row)
}

/// Elements whose own constraints the panel offers: what class diagrams show constraints of
/// (members and lines) and the classifiers and packages Astah keeps them for.
fn has_constraints(kind: &ElementKind) -> bool {
    kind.is_classifier()
        || matches!(
            kind,
            ElementKind::Package
                | ElementKind::Attribute(_)
                | ElementKind::Operation(_)
                | ElementKind::Association(_)
                | ElementKind::Generalization(_)
                | ElementKind::Realization(_)
                | ElementKind::Dependency(_)
                | ElementKind::Include(_)
                | ElementKind::Extend(_)
        )
}

fn is_member(kind: &ElementKind) -> bool {
    matches!(
        kind,
        ElementKind::Attribute(_) | ElementKind::Operation(_) | ElementKind::EnumerationLiteral
    )
}

/// A link-like button that shows `element` in the panel, for the parts of an element.
fn select_button(
    id: impl Into<ElementId>,
    label: String,
    workspace: Entity<Workspace>,
    element: Id,
) -> Button {
    Button::new(id).ghost().small().label(label).on_click(move |_, _, cx| {
        workspace.update(cx, |ws, cx| {
            ws.selected_element = Some(element);
            cx.notify();
        });
    })
}

/// A button that deletes `element`, for parts that have no place on the canvas.
fn delete_button(
    id: &'static str,
    label: String,
    workspace: Entity<Workspace>,
    element: Id,
) -> Button {
    Button::new(id).small().label(label).on_click(move |_, _, cx| {
        workspace.update(cx, |ws, cx| {
            ws.delete_element(element);
            cx.notify();
        });
    })
}

/// An index as the panel lists it: `UNIQUE name (a, b)`.
fn index_text(i: &ErIndex) -> String {
    let unique = if i.unique { "UNIQUE " } else { "" };
    let name = if i.name.is_empty() { String::new() } else { format!("{} ", i.name) };
    format!("{unique}{name}({})", i.columns.join(", "))
}

/// A line of the indexes field: `[UNIQUE] [name] (a, b)`; without columns it is none.
fn parse_index(line: &str) -> Option<ErIndex> {
    let (head, rest) = line.split_once('(')?;
    let columns: Vec<String> = rest
        .trim_end()
        .trim_end_matches(')')
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
        .collect();
    if columns.is_empty() {
        return None;
    }
    let mut head = head.trim();
    // `head` is typed text: compare by `get`, which never cuts a character in two.
    let unique = head.get(..6).is_some_and(|w| w.eq_ignore_ascii_case("unique"))
        && head[6..].chars().next().is_none_or(char::is_whitespace);
    if unique {
        head = head[6..].trim();
    }
    Some(ErIndex { name: head.to_owned(), columns, unique })
}

/// A field of the panel: `label` in small muted type above `content`.
fn field(muted: Hsla, label: impl Into<SharedString>, content: impl IntoElement) -> Div {
    v_flex().gap_1().child(div().text_xs().text_color(muted).child(label.into())).child(content)
}

/// A heading above a group of fields.
fn heading(muted: Hsla, label: impl Into<SharedString>) -> Div {
    div().pt_2().text_xs().font_semibold().text_color(muted).child(label.into())
}

/// A one-line text field labelled by the text of `key`.
fn input(muted: Hsla, key: &str, state: &Entity<InputState>) -> Div {
    let label = t!(key);
    field(
        muted,
        label.clone(),
        Input::new(state).small().accessibility_id(key.to_owned()).aria_label(label),
    )
}

/// A one-line text field for one end of an association or link (`i` is 0 or 1).
fn input_end(muted: Hsla, key: &str, i: usize, state: &Entity<InputState>) -> Div {
    let end = ["A", "B"][i];
    let aria = format!("{} {end} – {}", t!("prop.end"), t!(key));
    let id = format!("{key}-{}", ["a", "b"][i]);
    field(muted, t!(key), Input::new(state).small().accessibility_id(id).aria_label(aria))
}

/// A choice labelled by the text of `key`.
fn select(muted: Hsla, key: &str, state: &Entity<Choice>) -> Div {
    field(muted, t!(key), Select::new(state).small())
}

/// A text area labelled by the text of `key`.
fn area(muted: Hsla, key: &str, state: &Entity<TextareaState>) -> Div {
    let label = t!(key);
    field(
        muted,
        label.clone(),
        Textarea::new(state).small().accessibility_id(key.to_owned()).aria_label(label),
    )
}

/// A checkbox that flips one boolean of the element via `set`.
fn flag(
    id: &'static str,
    label: String,
    checked: bool,
    workspace: Entity<Workspace>,
    element: Id,
    set: fn(&mut ElementData, bool),
) -> Checkbox {
    Checkbox::new(id).label(label).checked(checked).on_click(move |checked: &bool, _, cx| {
        let checked = *checked;
        workspace.update(cx, |ws, cx| {
            ws.update_element(element, |d| set(d, checked));
            cx.notify();
        });
    })
}

/// A checkbox that flips one display option of a presentation via `set`.
fn style_flag(
    id: &'static str,
    label: String,
    checked: bool,
    workspace: Entity<Workspace>,
    presentation: Id,
    set: fn(&mut Style, bool),
) -> Checkbox {
    Checkbox::new(id).label(label).checked(checked).on_click(move |checked: &bool, _, cx| {
        let checked = *checked;
        workspace.update(cx, |ws, cx| {
            ws.update_style(presentation, |s| set(s, checked));
            cx.notify();
        });
    })
}

impl Render for PropertiesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let body = v_flex().gap_3().p_3();
        if self.structogram.read(cx).is_active(cx) {
            return body.child(self.structogram.clone());
        }
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        // A free text or line has no element; its own options are shown instead.
        let free = match &ws.selection[..] {
            [only] => ws.active_diagram.and_then(|d| model.view(d)?.get(*only)),
            _ => None,
        };
        match free.map(|p| (p.id, &p.shape)) {
            Some((_, Shape::Text { text, .. })) => {
                return body
                    .child(field(
                        muted,
                        t!("prop.type"),
                        div().text_sm().child(t!("kind.text").to_string()),
                    ))
                    .child(div().text_sm().whitespace_normal().child(text.clone()));
            }
            Some((presentation, &Shape::Line { dashed, start_arrow, end_arrow, .. })) => {
                let workspace = self.workspace.clone();
                let flag = move |id: &'static str, label: String, checked: bool, which: usize| {
                    let workspace = workspace.clone();
                    Checkbox::new(id).label(label).checked(checked).on_click(
                        move |checked: &bool, _, cx| {
                            let checked = *checked;
                            workspace.update(cx, |ws, cx| {
                                ws.update_free_line(presentation, |dashed, start, end| {
                                    *[dashed, start, end][which] = checked;
                                });
                                cx.notify();
                            });
                        },
                    )
                };
                return body
                    .child(field(
                        muted,
                        t!("prop.type"),
                        div().text_sm().child(t!("tool.line").to_string()),
                    ))
                    .children(
                        [
                            ("line-dashed", "prop.dashed", dashed),
                            ("line-start-arrow", "prop.start_arrow", start_arrow),
                            ("line-end-arrow", "prop.end_arrow", end_arrow),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(which, (id, key, checked))| {
                            flag(id, t!(key).into(), checked, which)
                        }),
                    );
            }
            Some((topic, Shape::Topic { text, parent, folded, boundary, left, .. })) => {
                let (folded, boundary, left) = (*folded, *boundary, *left);
                // Only main topics choose their side.
                let main = parent
                    .and_then(|p| free.and_then(|_| model.view(ws.active_diagram?)?.get(p)))
                    .is_some_and(|p| matches!(p.shape, Shape::Topic { parent: None, .. }));
                let workspace = self.workspace.clone();
                let flag = move |id: &'static str, label: String, checked: bool, which: usize| {
                    let workspace = workspace.clone();
                    Checkbox::new(id).label(label).checked(checked).on_click(
                        move |checked: &bool, _, cx| {
                            let checked = *checked;
                            workspace.update(cx, |ws, cx| {
                                ws.update_topic(topic, |folded, boundary, left| {
                                    *[folded, boundary, left][which] = checked;
                                });
                                cx.notify();
                            });
                        },
                    )
                };
                let body = body
                    .child(field(
                        muted,
                        t!("prop.type"),
                        div().text_sm().child(t!("kind.topic").to_string()),
                    ))
                    .child(div().text_sm().whitespace_normal().child(text.clone()))
                    .children(
                        [
                            ("topic-folded", "prop.topic_folded", folded),
                            ("topic-cloud", "prop.topic_cloud", boundary),
                            ("topic-left", "prop.topic_left", left),
                        ]
                        .into_iter()
                        .enumerate()
                        // Only main topics choose their side.
                        .take(if main { 3 } else { 2 })
                        .map(|(which, (id, key, checked))| {
                            flag(id, t!(key).into(), checked, which)
                        }),
                    );
                return body;
            }
            _ => {}
        }
        let Some(e) = ws.shown_element().and_then(|id| model.get(id)) else {
            return body
                .child(div().text_sm().text_color(muted).child(t!("prop.nothing_selected")));
        };
        let id = e.id();
        let kind = e.kind().clone();
        let workspace = self.workspace.clone();

        let mut body =
            body.child(field(muted, t!("prop.type"), div().text_sm().child(labels::kind_label(e))));
        let unnamed = matches!(
            kind,
            ElementKind::Comment(_)
                | ElementKind::CombinedFragment(_)
                | ElementKind::InteractionOperand(_)
                | ElementKind::InternalTransition(_)
                | ElementKind::Termination(_)
                // Its title is the text of its root, edited in the structogram itself.
                | ElementKind::Structogram(_)
        );
        match &kind {
            _ if unnamed => {}
            k if is_member(k) => {
                body = body.child(input(muted, "prop.declaration", &self.declaration));
            }
            // Visibility matters where code is made of it: packages and classifiers. Objects,
            // actors, use cases, states and lines have it in the metamodel only.
            ElementKind::Package
            | ElementKind::Class(_)
            | ElementKind::Interface(_)
            | ElementKind::Enumeration(_)
            | ElementKind::DataType(_)
            | ElementKind::Component(_) => {
                body = body.child(input(muted, "prop.name", &self.name)).child(select(
                    muted,
                    "prop.visibility",
                    &self.visibility,
                ));
            }
            // Their name is the text they show.
            ElementKind::StateInvariant(_) => {
                body = body.child(input(muted, "prop.condition", &self.name));
            }
            ElementKind::DurationConstraint(_) | ElementKind::TimeConstraint(_) => {
                body = body.child(input(muted, "prop.constraint", &self.name));
            }
            _ => {
                body = body.child(input(muted, "prop.name", &self.name));
            }
        }
        if !unnamed {
            body = body.child(input(muted, "prop.stereotypes", &self.stereotypes));
        }

        if let ElementKind::Diagram(p) = &kind
            && p.diagram.has_sysml_form()
        {
            let workspace = self.workspace.clone();
            body = body.child(
                Checkbox::new("sysml")
                    .label(t!("prop.sysml").to_string())
                    .checked(p.sysml)
                    .on_click(move |on: &bool, _, cx| {
                        let on = *on;
                        workspace.update(cx, |ws, cx| {
                            ws.change("edit.properties", |tx| {
                                umlcraft_notation::sysml::set_sysml(tx, id, on)
                            });
                            cx.notify();
                        });
                    }),
            );
        }
        body = self.kind_options(body, &kind, id, model, cx);

        // The lifelines a frame covers; none ticked means "as its messages need".
        if let Some(covered) = covered_of(&kind) {
            let interaction = model.ancestors(id).into_iter().find(|&a| {
                model.get(a).is_some_and(|e| matches!(e.kind(), ElementKind::Interaction))
            });
            let lifelines: Vec<(Id, String)> = interaction
                .into_iter()
                .flat_map(|i| model.children(i).iter().copied())
                .filter_map(|c| model.get(c))
                .filter(|c| matches!(c.kind(), ElementKind::Lifeline(_)))
                .map(|c| (c.id(), labels::display_name(c)))
                .collect();
            body = body.child(heading(muted, t!("prop.covered")));
            if covered.is_empty() {
                body = body
                    .child(div().text_xs().text_color(muted).child(t!("prop.covered_automatic")));
            }
            for (ix, (lifeline, name)) in lifelines.into_iter().enumerate() {
                let workspace = workspace.clone();
                body = body.child(
                    Checkbox::new(("covered", ix))
                        .label(name)
                        .checked(covered.contains(&lifeline))
                        .on_click(move |checked: &bool, _, cx| {
                            let checked = *checked;
                            workspace.update(cx, |ws, cx| {
                                ws.update_element(id, |d| {
                                    if let Some(covered) = covered_of_mut(&mut d.kind) {
                                        covered.retain(|&l| l != lifeline);
                                        if checked {
                                            covered.push(lifeline);
                                        }
                                    }
                                });
                                cx.notify();
                            });
                        }),
                );
            }
        }

        if has_constraints(&kind) {
            body = body.child(area(muted, "prop.element_constraints", &self.constraints));
        }
        let text_key = if matches!(kind, ElementKind::Comment(_)) {
            "prop.text"
        } else {
            "prop.documentation"
        };
        body = body.child(area(muted, text_key, &self.text)).child(field(
            muted,
            t!("prop.owner"),
            div().text_sm().child(labels::owner_path(model, id)),
        ));

        // Display options of the one selected node.
        // Fragments size themselves, so they have no display options.
        let is_fragment = |p: &umlcraft_model::Presentation| {
            p.element
                .and_then(|e| model.get(e))
                .is_some_and(|e| matches!(e.kind(), ElementKind::CombinedFragment(_)))
        };
        let presentation = ws.selected_presentation().filter(|p| !is_fragment(p)).cloned();
        if let Some(p) = presentation.as_ref().filter(|p| matches!(p.shape, Shape::Edge { .. })) {
            body = body
                .child(heading(muted, t!("prop.display")))
                .child(field(
                    muted,
                    t!("prop.font_color"),
                    self.color_select(
                        &self.font_color,
                        p.style.font_color.is_some(),
                        ColorOf::Font,
                        cx,
                    ),
                ))
                .child(field(
                    muted,
                    t!("prop.line_color"),
                    self.color_select(
                        &self.line_color,
                        p.style.stroke.is_some(),
                        ColorOf::Line,
                        cx,
                    ),
                ));
        }
        if let Some(p) = presentation.filter(|p| !p.is_edge()) {
            body = self.node_options(body, p, model, cx);
        }
        body
    }
}

/// Which color of the selected node or line a picker sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorOf {
    /// The text's.
    Font,
    /// A line's.
    Line,
    /// A node's inside.
    Fill,
}

// The render function is split up: built in one piece, its frame in a debug build outgrew the
// main thread's 1 MB stack on Windows.
impl PropertiesPanel {
    /// The fields of the element's kind.
    fn kind_options(
        &self,
        body: Div,
        kind: &ElementKind,
        id: Id,
        model: &Model,
        cx: &Context<Self>,
    ) -> Div {
        match kind {
            ElementKind::Diagram(_)
            | ElementKind::Class(_)
            | ElementKind::TemplateParameter(_)
            | ElementKind::Attribute(_)
            | ElementKind::Operation(_)
            | ElementKind::Extend(_)
            | ElementKind::Association(_) => self.structure_options(body, kind, id, model, cx),
            ElementKind::ErEntity(_)
            | ElementKind::ErAttribute(_)
            | ElementKind::ErRelationship(_)
            | ElementKind::ErIsA(_)
            | ElementKind::ErDomain(_)
            | ElementKind::ErParticipation(_) => self.er_options(body, kind, id, cx),
            ElementKind::Requirement(_) => {
                let muted = cx.theme().muted_foreground;
                body.child(input(muted, "prop.identifier", &self.identifier)).child(area(
                    muted,
                    "prop.requirement_text",
                    &self.requirement_text,
                ))
            }
            ElementKind::TestCase(_) => {
                body.child(input(cx.theme().muted_foreground, "prop.identifier", &self.identifier))
            }
            ElementKind::DfdProcess(_) => {
                let muted = cx.theme().muted_foreground;
                body.child(input(muted, "prop.identifier", &self.identifier))
                    .child(input(muted, "prop.dfd_operation", &self.dfd_operation))
                    .child(select(muted, "prop.dfd_detail", &self.represents))
            }
            ElementKind::DataFlow(p) => body.child(kind_flag!(
                self.workspace,
                id,
                "dfd-both-ways",
                "prop.both_ways",
                p.both_ways,
                DataFlow.both_ways
            )),
            _ => self.behavior_options(body, kind, id, model, cx),
        }
    }

    /// Fields of classifiers, members and their lines.
    fn structure_options(
        &self,
        mut body: Div,
        kind: &ElementKind,
        id: Id,
        model: &Model,
        cx: &Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let workspace = self.workspace.clone();
        match kind {
            ElementKind::Diagram(p) if p.diagram == DiagramKind::DataFlow => {
                body = body.child(select(muted, "prop.er_notation", &self.dfd_notation));
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::TraceabilityMap => {
                let t = p.trace;
                let root = t.root.and_then(|r| model.get(r)).map(labels::display_name);
                body = body
                    .child(field(
                        muted,
                        t!("prop.trace_root"),
                        div().text_sm().child(root.unwrap_or_else(|| "–".into())),
                    ))
                    .child(select(muted, "prop.trace_depth", &self.trace_depth))
                    .child(trace_flag!(
                        workspace,
                        id,
                        "trace-targets",
                        "prop.trace_targets",
                        t.targets,
                        targets
                    ))
                    .child(trace_flag!(
                        workspace,
                        id,
                        "trace-sources",
                        "prop.trace_sources",
                        t.sources,
                        sources
                    ))
                    .child(trace_flag!(
                        workspace,
                        id,
                        "trace-diagrams",
                        "prop.trace_diagrams",
                        t.diagrams,
                        diagrams
                    ))
                    .child(
                        div().text_xs().text_color(muted).child(t!("prop.trace_hint").to_string()),
                    );
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::CrudMatrix => {
                let c = &p.crud;
                body = body
                    .child(crud_flag!(
                        workspace,
                        id,
                        "crud-row-groups",
                        "prop.crud_row_groups",
                        c.row_groups,
                        row_groups
                    ))
                    .child(crud_flag!(
                        workspace,
                        id,
                        "crud-column-groups",
                        "prop.crud_column_groups",
                        c.column_groups,
                        column_groups
                    ))
                    .child(crud_flag!(
                        workspace,
                        id,
                        "crud-row-totals",
                        "prop.crud_row_totals",
                        c.row_totals,
                        row_totals
                    ))
                    .child(crud_flag!(
                        workspace,
                        id,
                        "crud-column-totals",
                        "prop.crud_column_totals",
                        c.column_totals,
                        column_totals
                    ))
                    .child(crud_flag!(
                        workspace,
                        id,
                        "crud-process-ids",
                        "prop.crud_process_ids",
                        c.process_ids,
                        process_ids
                    ))
                    .child(crud_flag!(
                        workspace,
                        id,
                        "crud-physical-names",
                        "prop.er_physical_names",
                        c.physical_names,
                        physical_names
                    ))
                    .child(
                        div().text_xs().text_color(muted).child(t!("prop.crud_hint").to_string()),
                    );
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::RequirementTable => {
                let t = p.requirement_table;
                body = body
                    .child(table_flag!(
                        workspace,
                        id,
                        "table-id",
                        "prop.table_show_id",
                        t.show_id,
                        show_id
                    ))
                    .child(table_flag!(
                        workspace,
                        id,
                        "table-name",
                        "prop.table_show_name",
                        t.show_name,
                        show_name
                    ))
                    .child(table_flag!(
                        workspace,
                        id,
                        "table-text",
                        "prop.table_show_text",
                        t.show_text,
                        show_text
                    ))
                    .child(select(muted, "prop.table_order", &self.table_order))
                    .child(table_flag!(
                        workspace,
                        id,
                        "table-subpackages",
                        "prop.table_subpackages",
                        t.subpackages,
                        subpackages
                    ))
                    .child(select(muted, "prop.table_levels", &self.table_levels));
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::EntityRelationship => {
                body = body.child(select(muted, "prop.er_notation", &self.er_notation));
                if p.notation.lists_attributes() {
                    body = body.child(select(muted, "prop.er_display", &self.er_display)).child(
                        kind_flag!(
                            workspace,
                            id,
                            "er-physical-names",
                            "prop.er_physical_names",
                            p.physical_names,
                            Diagram.physical_names
                        ),
                    );
                } else {
                    body =
                        body.child(select(muted, "prop.er_cardinalities", &self.er_cardinalities));
                }
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::Sequence => {
                body = body
                    .child(kind_flag!(
                        workspace,
                        id,
                        "message-numbers",
                        "prop.message_numbers",
                        !p.hide_message_numbers,
                        !Diagram.hide_message_numbers
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "flat-message-numbers",
                        "prop.flat_message_numbers",
                        p.flat_message_numbers,
                        Diagram.flat_message_numbers
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "return-values",
                        "prop.return_values",
                        !p.hide_return_values,
                        !Diagram.hide_return_values
                    ));
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::Timing => {
                let visible = p.timing.unit_visible;
                let workspace = workspace.clone();
                body = body
                    .child(input(muted, "prop.timing_ticks", &self.timing_ticks))
                    .child(input(muted, "prop.timing_unit", &self.timing_unit))
                    .child(
                        Checkbox::new("timing-unit")
                            .label(t!("prop.timing_show_unit").to_string())
                            .checked(visible)
                            .on_click(move |checked: &bool, _, cx| {
                                let checked = *checked;
                                workspace.update(cx, |ws, cx| {
                                    ws.set_timing_unit(id, None, Some(checked));
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        div().text_xs().text_color(muted).child(t!("prop.timing_hint").to_string()),
                    );
            }
            ElementKind::Diagram(p) if p.diagram == DiagramKind::StateMachine => {
                body = body.child(kind_flag!(
                    workspace,
                    id,
                    "simple-states",
                    "prop.simple_states",
                    p.simple_states,
                    Diagram.simple_states
                ));
            }
            ElementKind::Class(p) => {
                body = body
                    .child(kind_flag!(
                        workspace,
                        id,
                        "abstract",
                        "prop.abstract",
                        p.is_abstract,
                        Class.is_abstract
                    ))
                    .child(kind_flag!(workspace, id, "leaf", "prop.leaf", p.is_leaf, Class.is_leaf))
                    .child(input(muted, "prop.binding", &self.binding));
            }
            ElementKind::TemplateParameter(p) => {
                body = body.child(select(muted, "prop.parameter_kind", &self.parameter_kind));
                if p.parameter == TemplateParameterKind::Value {
                    body = body.child(input(muted, "prop.value_type", &self.value_type));
                }
                body = body
                    .child(input(muted, "prop.type_bounds", &self.bounds))
                    .child(input(muted, "prop.default", &self.default))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "variadic",
                        "prop.variadic",
                        p.is_variadic,
                        TemplateParameter.is_variadic
                    ));
            }
            ElementKind::Attribute(p) => {
                body = body
                    .child(input(muted, "prop.name", &self.name))
                    .child(input(muted, "prop.object_type", &self.value_type))
                    .child(input(muted, "prop.multiplicity", &self.member_multiplicity))
                    .child(input(muted, "prop.initial_value", &self.default))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "static",
                        "prop.static",
                        p.is_static,
                        Attribute.is_static
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "read-only",
                        "prop.read_only",
                        p.is_read_only,
                        Attribute.is_read_only
                    ));
            }
            ElementKind::Operation(p) => {
                body = body
                    .child(input(muted, "prop.name", &self.name))
                    .child(input(muted, "prop.return_type", &self.value_type))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "static",
                        "prop.static",
                        p.is_static,
                        Operation.is_static
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "abstract",
                        "prop.abstract",
                        p.is_abstract,
                        Operation.is_abstract
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "leaf",
                        "prop.leaf",
                        p.is_leaf,
                        Operation.is_leaf
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "query",
                        "prop.query",
                        p.is_query,
                        Operation.is_query
                    ));
            }
            ElementKind::Extend(p) => {
                body = body.child(input(muted, "prop.condition", &self.condition));
                // The extension points of the extended use case, ticked where this extends.
                let points: Vec<(Id, String)> = model
                    .children(p.extended)
                    .iter()
                    .filter_map(|&c| model.get(c))
                    .filter(|c| matches!(c.kind(), ElementKind::ExtensionPoint))
                    .map(|c| (c.id(), c.name().to_owned()))
                    .collect();
                if !points.is_empty() {
                    body = body.child(heading(muted, t!("prop.extension_points")));
                }
                for (ix, (point, name)) in points.into_iter().enumerate() {
                    let workspace = workspace.clone();
                    let checked = p.extension_points.contains(&point);
                    body = body.child(
                        Checkbox::new(("extension-point", ix))
                            .label(name)
                            .checked(checked)
                            .on_click(move |checked: &bool, _, cx| {
                                let checked = *checked;
                                workspace.update(cx, |ws, cx| {
                                    ws.update_element(id, |d| {
                                        if let ElementKind::Extend(p) = &mut d.kind {
                                            p.extension_points.retain(|&e| e != point);
                                            if checked {
                                                p.extension_points.push(point);
                                            }
                                        }
                                    });
                                    cx.notify();
                                });
                            }),
                    );
                }
            }
            ElementKind::Association(p) => {
                for (i, end) in p.ends.iter().enumerate() {
                    let participant =
                        model.get(end.participant).map(labels::display_name).unwrap_or_default();
                    let fields = &self.ends[i];
                    body = body
                        .child(heading(
                            muted,
                            format!("{} {} – {participant}", t!("prop.end"), ["A", "B"][i]),
                        ))
                        .child(input_end(muted, "prop.role", i, &fields.role))
                        .child(input_end(muted, "prop.multiplicity", i, &fields.multiplicity))
                        .child(input_end(muted, "prop.constraints", i, &fields.constraints))
                        .child(select(muted, "prop.navigability", &fields.navigability))
                        .child(select(muted, "prop.aggregation", &fields.aggregation));
                }
            }
            _ => {}
        }
        body
    }

    /// Fields of the elements of ER diagrams.
    fn er_options(&self, mut body: Div, kind: &ElementKind, id: Id, cx: &Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let workspace = self.workspace.clone();
        match kind {
            ElementKind::ErEntity(p) => {
                body = body
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-weak",
                        "prop.er_weak",
                        p.weak,
                        ErEntity.weak
                    ))
                    .child({
                        // Refused while entities take part in it.
                        let workspace = workspace.clone();
                        Checkbox::new("er-associative")
                            .label(t!("prop.er_associative").to_string())
                            .checked(p.associative)
                            .on_click(move |checked: &bool, _, cx| {
                                let checked = *checked;
                                workspace.update(cx, |ws, cx| {
                                    ws.set_er_associative(id, checked);
                                    cx.notify();
                                });
                            })
                    })
                    .child(heading(muted, t!("prop.er_database")))
                    .child(input(muted, "prop.er_physical_name", &self.physical_name))
                    .child(area(muted, "prop.er_checks", &self.er_checks))
                    .child(area(muted, "prop.er_indexes", &self.er_indexes));
            }
            ElementKind::ErDomain(p) => {
                body = body
                    .child(input(muted, "prop.er_datatype", &self.datatype))
                    .child(input(muted, "prop.er_length_precision", &self.length_precision))
                    .child(input(muted, "prop.er_values", &self.er_values))
                    .child(input(muted, "prop.er_default_value", &self.default))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-domain-not-null",
                        "prop.er_not_null",
                        p.not_null,
                        ErDomain.not_null
                    ))
                    .child(input(muted, "prop.er_check", &self.er_check));
            }
            ElementKind::ErAttribute(p) => {
                body = body
                    .child(select(muted, "prop.er_key", &self.er_key))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-derived",
                        "prop.er_derived",
                        p.derived,
                        ErAttribute.derived
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-multivalued",
                        "prop.er_multivalued",
                        p.multivalued,
                        ErAttribute.multivalued
                    ))
                    .child(heading(muted, t!("prop.er_database")))
                    .child(input(muted, "prop.er_physical_name", &self.physical_name))
                    .child(input(muted, "prop.er_datatype", &self.datatype))
                    .child(input(muted, "prop.er_length_precision", &self.length_precision))
                    .child(input(muted, "prop.er_default_value", &self.default))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-not-null",
                        "prop.er_not_null",
                        p.not_null,
                        ErAttribute.not_null
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-unique",
                        "prop.er_unique",
                        p.unique,
                        ErAttribute.unique
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-auto-increment",
                        "prop.er_auto_increment",
                        p.auto_increment,
                        ErAttribute.auto_increment
                    ))
                    .child(input(muted, "prop.er_check", &self.er_check));
                // A derived column's expression is its default: stored or computed when read.
                if p.derived {
                    body = body.child(kind_flag!(
                        workspace,
                        id,
                        "er-virtual",
                        "prop.er_virtual",
                        p.virtual_column,
                        ErAttribute.virtual_column
                    ));
                }
                // A foreign key column: of which relationship, by its name.
                let model = self.workspace.read(cx).doc.model();
                if let Some(by) = p.foreign_key.and_then(|r| model.get(r)) {
                    let name = match by.name() {
                        "" => t!("prop.er_unnamed").to_string(),
                        name => name.to_owned(),
                    };
                    body = body.child(field(
                        muted,
                        t!("prop.er_foreign_key"),
                        div().text_sm().child(name),
                    ));
                }
            }
            ElementKind::ErRelationship(p) => {
                // Its foreign key columns move into or out of the child's key with it.
                let identifying = Checkbox::new("er-identifying")
                    .label(t!("prop.er_identifying").to_string())
                    .checked(p.identifying)
                    .on_click(move |checked: &bool, _, cx| {
                        let checked = *checked;
                        workspace.update(cx, |ws, cx| {
                            ws.set_er_identifying(id, checked);
                            cx.notify();
                        });
                    });
                body = body
                    .child(identifying)
                    .child(heading(muted, t!("prop.er_database")))
                    .child(select(muted, "prop.er_on_delete", &self.on_delete))
                    .child(select(muted, "prop.er_on_update", &self.on_update));
            }
            ElementKind::ErIsA(p) => {
                body = body.child(select(muted, "prop.er_disjoint", &self.disjoint)).child(
                    kind_flag!(
                        workspace,
                        id,
                        "er-total-specialization",
                        "prop.er_total_specialization",
                        p.total,
                        ErIsA.total
                    ),
                );
            }
            ElementKind::ErParticipation(p) => {
                body = body
                    .child(input(muted, "prop.er_cardinality", &self.cardinality))
                    .child(input(muted, "prop.role", &self.ends[0].role))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "er-total-participation",
                        "prop.er_total_participation",
                        p.total,
                        ErParticipation.total
                    ));
            }
            _ => {}
        }
        body
    }

    /// Fields of interactions, activities and state machines.
    fn behavior_options(
        &self,
        mut body: Div,
        kind: &ElementKind,
        id: Id,
        model: &Model,
        cx: &Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let workspace = self.workspace.clone();
        // SysML's settings show on its diagrams, and wherever they are set.
        let ws = self.workspace.read(cx);
        let sysml = ws
            .active_diagram
            .and_then(|d| ws.doc.model().get(d))
            .is_some_and(|d| matches!(d.kind(), ElementKind::Diagram(p) if p.sysml));
        match kind {
            ElementKind::Message(_) => {
                body = body
                    .child(select(muted, "prop.message_sort", &self.sort))
                    .child(input(muted, "prop.guard", &self.guard))
                    .child(input(muted, "prop.arguments", &self.arguments))
                    .child(input(muted, "prop.return_value", &self.return_value))
                    .child(select(muted, "prop.operation", &self.operation));
                // On a timing diagram: when it is sent and received.
                if workspace.read(cx).timing_message_times(id).is_some() {
                    body = body
                        .child(input(muted, "prop.send_time", &self.send_time))
                        .child(input(muted, "prop.receive_time", &self.receive_time));
                }
            }
            ElementKind::Lifeline(_) => {
                body = body.child(select(muted, "prop.represents", &self.represents));
                // On a timing diagram: the states it can be in.
                if workspace.read(cx).active_timing().is_some() {
                    body =
                        body.child(area(muted, "prop.timing_states", &self.timing_states)).child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t!("prop.timing_hint").to_string()),
                        );
                }
            }
            ElementKind::Instance(p) => {
                body = body.child(select(muted, "prop.classifier", &self.represents));
                // Objects give their classifier's attributes values.
                if p.instance == InstanceKind::Object && p.classifier.is_some() {
                    body = body.child(area(muted, "prop.slots", &self.slots));
                }
            }
            ElementKind::Link(p) => {
                body = body.child(select(muted, "prop.instance_of_association", &self.association));
                for (i, end) in p.ends.iter().enumerate() {
                    let object =
                        model.get(end.instance).map(labels::display_name).unwrap_or_default();
                    let fields = &self.ends[i];
                    body = body
                        .child(heading(
                            muted,
                            format!("{} {} – {object}", t!("prop.end"), ["A", "B"][i]),
                        ))
                        .child(input_end(muted, "prop.role", i, &fields.role))
                        .child(select(muted, "prop.navigability", &fields.navigability))
                        .child(select(muted, "prop.aggregation", &fields.aggregation));
                }
            }
            ElementKind::InteractionUse(_) => {
                body = body.child(select(muted, "prop.refers_to", &self.represents)).child(input(
                    muted,
                    "prop.arguments",
                    &self.arguments,
                ));
            }
            ElementKind::CombinedFragment(_) => {
                body = body
                    .child(select(muted, "prop.operator", &self.operator))
                    .child(heading(muted, t!("prop.operands")));
                for (ix, &operand) in model.children(id).iter().enumerate() {
                    let Some(ElementKind::InteractionOperand(o)) =
                        model.get(operand).map(|e| e.kind())
                    else {
                        continue;
                    };
                    let label = match o.guard.trim() {
                        "" => format!("{} {}", t!("kind.interactionOperand"), ix + 1),
                        guard => format!("[{guard}]"),
                    };
                    let workspace = workspace.clone();
                    body = body.child(
                        Button::new(("operand", ix)).ghost().small().label(label).on_click(
                            move |_, _, cx| {
                                workspace.update(cx, |ws, cx| {
                                    ws.selected_element = Some(operand);
                                    cx.notify();
                                });
                            },
                        ),
                    );
                }
                let add = workspace.clone();
                body = body.child(
                    Button::new("add-operand").small().label(t!("prop.add_operand")).on_click(
                        move |_, _, cx| {
                            add.update(cx, |ws, cx| {
                                ws.add_operand(id);
                                cx.notify();
                            });
                        },
                    ),
                );
            }
            ElementKind::InteractionOperand(_) => {
                let delete = workspace.clone();
                body = body.child(input(muted, "prop.guard", &self.guard)).child(
                    Button::new("delete-operand")
                        .small()
                        .label(t!("prop.delete_operand"))
                        .on_click(move |_, _, cx| {
                            delete.update(cx, |ws, cx| {
                                ws.delete_element(id);
                                cx.notify();
                            });
                        }),
                );
            }
            ElementKind::ActivityNode(p) if p.node.is_object() => {
                body = body
                    .child(input(muted, "prop.object_type", &self.value_type))
                    .child(input(muted, "prop.in_state", &self.in_state))
                    .child(select(muted, "prop.ordering", &self.ordering))
                    .child(input(muted, "prop.upper_bound", &self.upper_bound))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "object-stream",
                        "prop.stream",
                        p.is_stream,
                        ActivityNode.is_stream
                    ))
                    .child(select(muted, "prop.object_effect", &self.object_effect))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "object-control",
                        "prop.object_control",
                        p.is_control,
                        ActivityNode.is_control
                    ))
                    .child(kind_flag!(
                        workspace,
                        id,
                        "object-exception",
                        "prop.object_exception",
                        p.is_exception,
                        ActivityNode.is_exception
                    ));
                if sysml || !p.rate.is_empty() {
                    body = body.child(input(muted, "prop.rate", &self.rate));
                }
            }
            ElementKind::ActivityNode(p) if p.node == ActivityNodeKind::CallBehavior => {
                body = body.child(select(muted, "prop.calls", &self.represents));
            }
            ElementKind::ActivityEdge(p) => {
                body = body.child(input(muted, "prop.guard", &self.guard));
                if sysml || !p.rate.is_empty() {
                    body = body.child(input(muted, "prop.rate", &self.rate));
                }
                if sysml || !p.probability.is_empty() {
                    body = body.child(input(muted, "prop.probability", &self.probability));
                }
            }
            ElementKind::Transition(_) | ElementKind::InternalTransition(_) => {
                for (label, state) in [
                    ("prop.trigger", &self.trigger),
                    ("prop.guard", &self.guard),
                    ("prop.effect", &self.effect),
                ] {
                    body = body.child(input(muted, label, state));
                }
                if matches!(kind, ElementKind::InternalTransition(_)) {
                    body = body.child(delete_button(
                        "delete-internal-transition",
                        t!("prop.delete_internal_transition").into(),
                        workspace.clone(),
                        id,
                    ));
                }
            }
            ElementKind::Region => {
                body = body.child(delete_button(
                    "delete-region",
                    t!("prop.delete_region").into(),
                    workspace.clone(),
                    id,
                ));
            }
            ElementKind::State(p) => {
                if p.submachine.is_some() {
                    body = body.child(select(muted, "prop.submachine", &self.represents));
                }
                for (label, state) in [
                    ("prop.entry", &self.entry),
                    ("prop.do_activity", &self.do_activity),
                    ("prop.exit", &self.exit),
                ] {
                    body = body.child(input(muted, label, state));
                }
                // Internal transitions and regions, each selectable, and buttons to add more.
                let children = |pick: fn(&ElementKind) -> bool| -> Vec<(Id, String)> {
                    model
                        .children(id)
                        .iter()
                        .filter_map(|&c| model.get(c))
                        .filter(|c| pick(c.kind()))
                        .map(|c| (c.id(), labels::tree_name(model, c)))
                        .collect()
                };
                let internal = children(|k| matches!(k, ElementKind::InternalTransition(_)));
                let regions = children(|k| matches!(k, ElementKind::Region));
                body = body.child(heading(muted, t!("prop.internal_transitions")));
                for (ix, (transition, label)) in internal.into_iter().enumerate() {
                    body = body.child(select_button(
                        ("internal-transition", ix),
                        label,
                        workspace.clone(),
                        transition,
                    ));
                }
                let add = workspace.clone();
                body = body.child(
                    Button::new("add-internal-transition")
                        .small()
                        .label(t!("prop.add_internal_transition"))
                        .on_click(move |_, _, cx| {
                            add.update(cx, |ws, cx| {
                                ws.add_internal_transition(id);
                                cx.notify();
                            });
                        }),
                );
                body = body.child(heading(muted, t!("prop.regions")));
                let has_regions = !regions.is_empty();
                for (ix, (region, label)) in regions.into_iter().enumerate() {
                    let label = if model.get(region).is_some_and(|r| r.name().is_empty()) {
                        format!("{} {}", t!("kind.region"), ix + 1)
                    } else {
                        label
                    };
                    body =
                        body.child(select_button(("region", ix), label, workspace.clone(), region));
                }
                // The first division picks the direction; later regions follow it.
                let directions: &[(bool, &str)] = if has_regions {
                    &[(false, "prop.add_region")]
                } else {
                    &[(false, "prop.add_regions_stacked"), (true, "prop.add_regions_side_by_side")]
                };
                for &(vertical, key) in directions {
                    let add = workspace.clone();
                    body = body.child(
                        Button::new(("add-region", usize::from(vertical)))
                            .small()
                            .label(t!(key))
                            .on_click(move |_, _, cx| {
                                add.update(cx, |ws, cx| {
                                    ws.add_region(id, vertical);
                                    cx.notify();
                                });
                            }),
                    );
                }
            }
            _ => {}
        }
        body
    }

    /// The display options of the one selected node.
    fn node_options(
        &self,
        mut body: Div,
        p: Presentation,
        model: &Model,
        cx: &Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let workspace = self.workspace.clone();
        let shown = p.element.and_then(|e| model.get(e)).map(|e| e.kind().clone());
        body = body.child(heading(muted, t!("prop.display")));
        if matches!(p.shape, Shape::Node { .. }) {
            body = body
                .child(field(
                    muted,
                    t!("prop.font_color"),
                    self.color_select(
                        &self.font_color,
                        p.style.font_color.is_some(),
                        ColorOf::Font,
                        cx,
                    ),
                ))
                .child(field(
                    muted,
                    t!("prop.fill_color"),
                    self.color_select(&self.fill_color, p.style.fill.is_some(), ColorOf::Fill, cx),
                ));
        }
        let boxed = matches!(
            shown,
            Some(
                ElementKind::Class(_)
                    | ElementKind::Interface(_)
                    | ElementKind::Enumeration(_)
                    | ElementKind::DataType(_)
            )
        );
        if boxed && !p.style.iconic {
            body = body
                .child(style_flag!(
                    workspace,
                    p,
                    "hide-attributes",
                    "prop.hide_attributes",
                    hide_attributes
                ))
                .child(style_flag!(
                    workspace,
                    p,
                    "hide-operations",
                    "prop.hide_operations",
                    hide_operations
                ));
            // What the box leaves out of its members, as Astah offers it per box.
            type Flag = (&'static str, &'static str, fn(&Style) -> bool, fn(&mut Style, bool));
            const MEMBERS: [Flag; 9] = [
                (
                    "hide-stereotypes",
                    "prop.hide_stereotypes",
                    |s| s.hide_stereotypes,
                    |s, v| s.hide_stereotypes = v,
                ),
                (
                    "hide-member-visibility",
                    "prop.hide_member_visibility",
                    |s| s.hide_member_visibility,
                    |s, v| s.hide_member_visibility = v,
                ),
                (
                    "hide-attribute-types",
                    "prop.hide_attribute_types",
                    |s| s.hide_attribute_types,
                    |s, v| s.hide_attribute_types = v,
                ),
                (
                    "hide-initial-values",
                    "prop.hide_initial_values",
                    |s| s.hide_initial_values,
                    |s, v| s.hide_initial_values = v,
                ),
                (
                    "hide-parameters",
                    "prop.hide_parameters",
                    |s| s.hide_parameters,
                    |s, v| s.hide_parameters = v,
                ),
                (
                    "hide-parameter-types",
                    "prop.hide_parameter_types",
                    |s| s.hide_parameter_types,
                    |s, v| s.hide_parameter_types = v,
                ),
                (
                    "hide-return-types",
                    "prop.hide_return_types",
                    |s| s.hide_return_types,
                    |s, v| s.hide_return_types = v,
                ),
                (
                    "hide-attribute-stereotypes",
                    "prop.hide_attribute_stereotypes",
                    |s| s.hide_attribute_stereotypes,
                    |s, v| s.hide_attribute_stereotypes = v,
                ),
                (
                    "hide-operation-stereotypes",
                    "prop.hide_operation_stereotypes",
                    |s| s.hide_operation_stereotypes,
                    |s, v| s.hide_operation_stereotypes = v,
                ),
            ];
            for (id, key, get, set) in MEMBERS {
                body = body.child(style_flag(
                    id,
                    t!(key).into(),
                    get(&p.style),
                    workspace.clone(),
                    p.id,
                    set,
                ));
            }
            body = body.child(select(muted, "prop.parameter_directions", &self.directions));
            // The members shown by visibility; the box leaves out those not ticked.
            type Hidden = fn(&mut Style) -> &mut Vec<Visibility>;
            let filters: [(&str, &str, &[Visibility], Hidden); 2] = [
                ("shown-attributes", "prop.shown_attributes", &p.style.hidden_attributes, |s| {
                    &mut s.hidden_attributes
                }),
                ("shown-operations", "prop.shown_operations", &p.style.hidden_operations, |s| {
                    &mut s.hidden_operations
                }),
            ];
            for (id, key, hidden, list) in filters {
                let boxes = VISIBILITIES.iter().map(|&v| {
                    let workspace = workspace.clone();
                    let presentation = p.id;
                    Checkbox::new(SharedString::from(format!("{id}-{}", v.symbol())))
                        .label(labels::visibility_label(v))
                        .checked(!hidden.contains(&v))
                        .on_click(move |checked: &bool, _, cx| {
                            let shown = *checked;
                            workspace.update(cx, |ws, cx| {
                                ws.update_style(presentation, |s| {
                                    let hidden = list(s);
                                    hidden.retain(|&h| h != v);
                                    if !shown {
                                        hidden.push(v);
                                        hidden.sort_by_key(|h| {
                                            VISIBILITIES.iter().position(|x| x == h)
                                        });
                                    }
                                });
                                cx.notify();
                            });
                        })
                });
                body = body.child(field(
                    muted,
                    t!(key),
                    h_flex().flex_wrap().gap_x_3().gap_y_1().children(boxes),
                ));
            }
            // Each member by itself: the box leaves out those not ticked, whatever their
            // visibility. They stay in the model.
            let members: Vec<Id> = p
                .element
                .map(|e| model.children(e))
                .unwrap_or_default()
                .iter()
                .copied()
                .filter(|&c| {
                    model.get(c).is_some_and(|m| {
                        matches!(m.kind(), ElementKind::Attribute(_) | ElementKind::Operation(_))
                    })
                })
                .collect();
            if !members.is_empty() {
                let boxes = members.into_iter().map(|m| {
                    let workspace = workspace.clone();
                    let presentation = p.id;
                    Checkbox::new(SharedString::from(format!("shown-member-{m}")))
                        .label(member_text(model, m))
                        .checked(!p.style.hidden_members.contains(&m))
                        .on_click(move |checked: &bool, _, cx| {
                            let shown = *checked;
                            workspace.update(cx, |ws, cx| {
                                ws.update_style(presentation, |s| {
                                    s.hidden_members.retain(|&h| h != m);
                                    if !shown {
                                        s.hidden_members.push(m);
                                    }
                                });
                                cx.notify();
                            });
                        })
                });
                body = body.child(field(
                    muted,
                    t!("prop.shown_members"),
                    v_flex().gap_1().children(boxes),
                ));
            }
        }
        if matches!(&shown, Some(ElementKind::Lifeline(_) | ElementKind::Instance(_))) {
            body = body
                .child(style_flag!(
                    workspace,
                    p,
                    "hide-instance-name",
                    "prop.hide_instance_name",
                    hide_instance_name
                ))
                .child(style_flag!(
                    workspace,
                    p,
                    "hide-instance-type",
                    "prop.hide_instance_type",
                    hide_instance_type
                ));
        }
        // A lifeline that stands for an actor or a robustness class: its icon as the head.
        if matches!(&shown, Some(ElementKind::Lifeline(_)))
            && p.element.is_some_and(|l| umlcraft_notation::sequence::has_head_icon(model, l))
        {
            body = body.child(style_flag!(
                workspace,
                p,
                "lifeline-icon",
                "prop.robustness_icon",
                iconic
            ));
        }
        if let Some(ElementKind::Instance(instance)) = &shown
            && instance.instance == umlcraft_model::InstanceKind::Object
        {
            body = body
                .child(style_flag!(workspace, p, "hide-slots", "prop.hide_slots", hide_attributes))
                .child(style_flag!(
                    workspace,
                    p,
                    "hide-empty-slots",
                    "prop.hide_empty_slots",
                    hide_empty_slots
                ));
        }
        // A class whose first stereotype is «boundary», «control» or «entity».
        let robustness = p
            .element
            .and_then(|e| model.get(e))
            .is_some_and(|e| umlcraft_notation::scene::robustness_icon(e).is_some());
        if robustness {
            body = body.child(style_flag!(
                workspace,
                p,
                "robustness-icon",
                "prop.robustness_icon",
                iconic
            ));
        }
        if matches!(shown, Some(ElementKind::Class(_) | ElementKind::Interface(_)))
            && !p.style.iconic
        {
            body = body
                .child(style_flag!(
                    workspace,
                    p,
                    "hide-attribute-constraints",
                    "prop.hide_attribute_constraints",
                    hide_attribute_constraints
                ))
                .child(style_flag!(
                    workspace,
                    p,
                    "hide-operation-constraints",
                    "prop.hide_operation_constraints",
                    hide_operation_constraints
                ));
        }
        if matches!(p.shape, umlcraft_model::Shape::Edge { .. })
            && shown.as_ref().is_some_and(has_constraints)
        {
            body = body.child(style_flag!(
                workspace,
                p,
                "hide-constraints",
                "prop.hide_constraints",
                hide_constraints
            ));
        }
        if matches!(shown, Some(ElementKind::Interface(_))) {
            body = body.child(style_flag!(workspace, p, "iconic", "prop.iconic", iconic));
            // A required interface: a half circle instead of the circle.
            if p.style.iconic {
                body = body.child(style_flag!(workspace, p, "socket", "prop.socket", socket));
            }
        }
        if let Some(b) = p.bounds() {
            body = body.child(field(
                muted,
                t!("prop.bounds"),
                div().text_sm().child(
                    t!("prop.bounds_value", x = b.x, y = b.y, width = b.width, height = b.height)
                        .to_string(),
                ),
            ));
        }
        body
    }

    /// A color picker with a button back to the theme's color.
    fn color_select(
        &self,
        state: &Entity<ColorPickerState>,
        set: bool,
        of: ColorOf,
        cx: &Context<Self>,
    ) -> AnyElement {
        let panel = cx.entity();
        let featured = FEATURED_COLORS.map(crate::canvas::hsla).to_vec();
        h_flex()
            .gap_1()
            .child(
                ColorSelect::new(state)
                    .small()
                    .featured_colors(featured.clone())
                    .placeholder(t!("prop.default_color"))
                    .flex_1(),
            )
            .when(set, |row| {
                row.child(
                    Button::new(("reset-color", of as usize))
                        .ghost()
                        .small()
                        .label(t!("prop.reset_color"))
                        .on_click(move |_, _, cx| {
                            panel.update(cx, |this, cx| this.set_color(of, None, cx));
                        }),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::parse_index;

    #[test]
    fn indexes_read_unique_and_any_name() {
        let index = parse_index("UNIQUE idx_kunde (kunde_id, datum)").unwrap();
        assert!(index.unique);
        assert_eq!(index.name, "idx_kunde");
        assert_eq!(index.columns, ["kunde_id", "datum"]);
        // A multi-byte character across the sixth byte, and a name that only starts with
        // the word.
        let index = parse_index("idx_für_kunde (kunde_id)").unwrap();
        assert!(!index.unique);
        assert_eq!(index.name, "idx_für_kunde");
        let index = parse_index("uniquely (a)").unwrap();
        assert!(!index.unique);
        assert_eq!(index.name, "uniquely");
        assert!(parse_index("unique (a)").unwrap().unique);
        assert!(parse_index("a索引 (x)").is_some());
    }
}
