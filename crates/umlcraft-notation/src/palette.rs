//! Diagram tools: which elements a diagram offers, which connections are allowed, and the edits
//! that create them.

use umlcraft_model::Refusal;
use umlcraft_model::{
    ActivityNodeKind, Aggregation, ClassifierProps, CombinedFragmentProps, CommentProps,
    ConnectorEnd, ConstraintProps, DataFlowProps, DfdProcessProps, DiagramKind, DiagramProps,
    DirectedProps, DurationConstraintProps, ElementData, ElementKind, ErAttributeProps,
    ErEntityProps, ErIsAProps, ErKey, ErRelationshipProps, ExtendProps, FlowShape, Id,
    IncludeProps, InstanceKind, InstanceProps, InteractionOperandProps, InteractionOperator,
    InteractionUseProps, LifelineProps, MessageGate, MessageSort, Model, ModelError, Point,
    PseudostateKind, Rect, RequirementProps, RequirementRelation, Result, Shape, Size,
    StateInvariantProps, StateProps, TerminationProps, TestCaseProps, TimeConstraintProps, Tx,
    TypeRef, View, Visibility,
};

use crate::sequence::{self, Slot};
use crate::sequence_edit;

/// The stereotype that makes a package a subsystem.
pub const SUBSYSTEM: &str = "subsystem";

/// Whether `e` is a subsystem: a package marked «subsystem».
pub fn is_subsystem(e: &umlcraft_model::Element) -> bool {
    matches!(e.kind(), ElementKind::Package) && e.data().stereotypes.iter().any(|s| s == SUBSYSTEM)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeTool {
    Class,
    /// Class diagrams: a class «boundary» drawn as Astah's robustness icon.
    Boundary,
    /// Class diagrams: a class «control» drawn as Astah's robustness icon.
    Control,
    /// Class diagrams: a class «entity» drawn as Astah's robustness icon.
    Entity,
    Interface,
    Enumeration,
    DataType,
    Package,
    /// A package marked «subsystem», drawn with Astah's fork icon in its tab.
    Subsystem,
    Note,
    Actor,
    UseCase,
    Lifeline,
    SystemBoundary,
    CombinedFragment,
    InteractionUse,
    /// Sequence diagrams: a condition on the lifeline clicked, at that height.
    StateInvariant,
    /// Sequence diagrams: a cross ending the lifeline clicked, at that height.
    Termination,
    Action,
    InitialNode,
    ActivityFinal,
    FlowFinal,
    Decision,
    Merge,
    Fork,
    Join,
    ObjectNode,
    Partition,
    /// Activity diagrams: an action calling another activity.
    CallBehavior,
    SendSignal,
    AcceptEvent,
    AcceptTimeEvent,
    /// Activity diagrams: a circle continuing a flow elsewhere.
    ActivityConnector,
    /// Activity diagrams: pins on the border of the action they are dropped on.
    InputPin,
    OutputPin,
    /// Activity diagrams: an activity parameter node on the frame.
    ActivityParameter,
    State,
    /// State machine diagrams: a state standing for another state machine.
    SubmachineState,
    FinalState,
    InitialPseudostate,
    Choice,
    Junction,
    ForkPseudostate,
    JoinPseudostate,
    ShallowHistory,
    DeepHistory,
    /// State machine diagrams: entry and exit points on the border of the state they are
    /// dropped on, or of the frame.
    EntryPoint,
    ExitPoint,
    /// State machine diagrams: a stub state in the submachine state it is dropped on.
    StubState,
    Component,
    Artifact,
    /// A deployment node; `Node` would be ambiguous among diagram tools.
    DeploymentNode,
    ComponentInstance,
    NodeInstance,
    Object,
    /// Composite structure diagrams: a part of the class drawn around it, an attribute.
    Part,
    /// Composite structure diagrams: a port on the border of a class or a part.
    Port,
    /// ER diagrams (Chen notation).
    ErEntity,
    ErWeakEntity,
    ErAssociativeEntity,
    ErAttribute,
    ErKeyAttribute,
    ErPartialKeyAttribute,
    ErMultivaluedAttribute,
    ErDerivedAttribute,
    ErRelationship,
    ErIdentifyingRelationship,
    ErIsA,
    /// Requirement diagrams (SysML).
    Requirement,
    TestCase,
    /// Flowcharts: an action with the shape's stereotype, drawn as the shape.
    Flow(FlowShape),
    /// Data flow diagrams.
    DfdProcess,
    ExternalEntity,
    DataStore,
    DfdAnchor,
    /// SysML (see [`crate::sysml`]): a class «block».
    Block,
    /// SysML: a class «constraint», whose constraints are its equations.
    ConstraintBlock,
    /// SysML: a data type «valueType».
    ValueType,
    /// SysML: a part that is a value, such as a mass.
    ValueProperty,
    /// SysML: a part typed by a constraint block.
    ConstraintProperty,
    /// SysML: a port of a constraint block, on the border of a constraint property.
    ConstraintParameter,
    /// SysML: a call behavior action «controlOperator».
    ControlOperator,
    /// SysML: a partition «allocate».
    AllocatePartition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgeTool {
    Association,
    /// An association with an association class, drawn with a dashed line to its middle.
    AssociationClass,
    Link,
    Generalization,
    Realization,
    Dependency,
    Include,
    Extend,
    NoteAnchor,
    /// Class diagrams: a constraint such as `{xor}` between two associations, from the middle
    /// of one line to the middle of the other.
    Constraint,
    Message,
    AsyncMessage,
    Reply,
    CreateMessage,
    DestroyMessage,
    FoundMessage,
    LostMessage,
    Flow,
    Transition,
    /// Composite structure diagrams: between parts and ports.
    Connector,
    /// Sequence diagrams: the time between two messages.
    DurationConstraint,
    /// Sequence diagrams: when the message clicked arrives.
    TimeConstraint,
    /// ER diagrams: one line for everything; what it becomes follows from its ends (see
    /// [`crate::er::connect`]).
    ErLine,
    /// ER diagrams in IE and IDEF1X: relationships from the parent to the child, which gets
    /// the parent's primary key as foreign key columns (in its own key when identifying), and
    /// many-to-many ones without (see [`crate::er::relate`]).
    ErIdentifying,
    ErNonIdentifying,
    ErManyToMany,
    /// ER diagrams in IE and IDEF1X: from a supertype to a subtype.
    ErSubtype,
    /// Requirement diagrams: from a requirement to one it contains, which becomes its child
    /// (likewise between test cases); drawn with a circled plus at the container.
    Containment,
    /// Requirement diagrams: a dependency with the relation's stereotype.
    Requirement(RequirementRelation),
    /// Data flow diagrams: data flowing from the source to the target.
    DataFlow,
    /// SysML: an association from a whole to its part, with a filled diamond at the whole.
    Composition,
    /// SysML: a connector «equal» between a value and a parameter.
    Binding,
    /// SysML: a flow «continuous» or «discrete».
    ContinuousFlow,
    DiscreteFlow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Select,
    Node(NodeTool),
    Edge(EdgeTool),
    /// A free text, not tied to a model element.
    Text,
    /// A free line, drawn from where the drag starts to where it ends.
    Line,
    /// Mind maps: a subtopic of the topic clicked, or a floating topic where the canvas is
    /// empty.
    Topic,
    /// Mind maps: a link from one topic to another.
    TopicLink,
}

impl Tool {
    /// Stable key, e.g. for translations (`tool.<key>`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Node(n) => n.key(),
            Self::Edge(e) => e.key(),
            Self::Text => "text",
            Self::Line => "line",
            Self::Topic => "topic",
            Self::TopicLink => "topicLink",
        }
    }
}

/// Tools offered for a diagram kind, in palette order.
pub fn palette(kind: DiagramKind) -> Vec<Tool> {
    use EdgeTool as E;
    use NodeTool as N;
    let (nodes, edges): (&[NodeTool], &[EdgeTool]) = match kind {
        DiagramKind::Class => (
            &[
                N::Class,
                N::Interface,
                N::Enumeration,
                N::DataType,
                N::Package,
                N::Subsystem,
                N::Boundary,
                N::Control,
                N::Entity,
                N::Object,
                N::Note,
            ],
            &[
                E::Association,
                E::AssociationClass,
                E::Generalization,
                E::Realization,
                E::Dependency,
                E::Link,
                E::Constraint,
                E::NoteAnchor,
            ],
        ),
        DiagramKind::UseCase => (
            &[N::Actor, N::UseCase, N::SystemBoundary, N::Note],
            &[
                E::Association,
                E::Generalization,
                E::Include,
                E::Extend,
                E::Dependency,
                E::NoteAnchor,
            ],
        ),
        DiagramKind::Sequence => (
            &[
                N::Lifeline,
                N::CombinedFragment,
                N::InteractionUse,
                N::StateInvariant,
                N::Termination,
                N::Note,
            ],
            &[
                E::Message,
                E::AsyncMessage,
                E::Reply,
                E::CreateMessage,
                E::DestroyMessage,
                E::FoundMessage,
                E::LostMessage,
                E::DurationConstraint,
                E::TimeConstraint,
                E::NoteAnchor,
            ],
        ),
        DiagramKind::Activity => (
            &[
                N::Action,
                N::CallBehavior,
                N::SendSignal,
                N::AcceptEvent,
                N::AcceptTimeEvent,
                N::InitialNode,
                N::ActivityFinal,
                N::FlowFinal,
                N::Decision,
                N::Merge,
                N::Fork,
                N::Join,
                N::ObjectNode,
                N::InputPin,
                N::OutputPin,
                N::ActivityParameter,
                N::ActivityConnector,
                N::Partition,
                N::Note,
            ],
            &[E::Flow, E::NoteAnchor],
        ),
        DiagramKind::StateMachine => (
            &[
                N::State,
                N::SubmachineState,
                N::InitialPseudostate,
                N::FinalState,
                N::Choice,
                N::Junction,
                N::ForkPseudostate,
                N::JoinPseudostate,
                N::ShallowHistory,
                N::DeepHistory,
                N::EntryPoint,
                N::ExitPoint,
                N::StubState,
                N::Note,
            ],
            &[E::Transition, E::NoteAnchor],
        ),
        DiagramKind::Component => (
            &[N::Component, N::Interface, N::Artifact, N::Class, N::Package, N::Subsystem, N::Note],
            &[E::Dependency, E::Realization, E::Association, E::Generalization, E::NoteAnchor],
        ),
        DiagramKind::Deployment => (
            &[
                N::DeploymentNode,
                N::NodeInstance,
                N::Component,
                N::ComponentInstance,
                N::Artifact,
                N::Object,
                N::Interface,
                N::Note,
            ],
            &[E::Association, E::Link, E::Dependency, E::Realization, E::NoteAnchor],
        ),
        DiagramKind::CompositeStructure => (
            &[N::Class, N::Part, N::Port, N::Interface, N::Note],
            &[E::Connector, E::Realization, E::Dependency, E::NoteAnchor],
        ),
        DiagramKind::BlockDefinition => (
            &[
                N::Block,
                N::ConstraintBlock,
                N::ValueType,
                N::Enumeration,
                N::Interface,
                N::Package,
                N::Note,
            ],
            &[
                E::Composition,
                E::Association,
                E::Generalization,
                E::Realization,
                E::Dependency,
                E::NoteAnchor,
            ],
        ),
        DiagramKind::InternalBlock => (
            &[N::Block, N::Part, N::ValueProperty, N::Port, N::Interface, N::Note],
            &[E::Connector, E::Binding, E::Realization, E::Dependency, E::NoteAnchor],
        ),
        DiagramKind::Parametric => (
            &[N::Block, N::ConstraintProperty, N::ConstraintParameter, N::ValueProperty, N::Note],
            &[E::Binding, E::NoteAnchor],
        ),
        DiagramKind::EntityRelationship => (
            &[
                N::ErEntity,
                N::ErWeakEntity,
                N::ErAssociativeEntity,
                N::ErAttribute,
                N::ErKeyAttribute,
                N::ErPartialKeyAttribute,
                N::ErMultivaluedAttribute,
                N::ErDerivedAttribute,
                N::ErRelationship,
                N::ErIdentifyingRelationship,
                N::ErIsA,
                N::Note,
            ],
            &[E::ErLine, E::NoteAnchor],
        ),
        DiagramKind::Requirement => (
            &[N::Requirement, N::TestCase, N::Package, N::Note],
            &[
                E::Containment,
                E::Requirement(RequirementRelation::DeriveReqt),
                E::Requirement(RequirementRelation::Copy),
                E::Requirement(RequirementRelation::Satisfy),
                E::Requirement(RequirementRelation::Verify),
                E::Requirement(RequirementRelation::Refine),
                E::Requirement(RequirementRelation::Trace),
                E::NoteAnchor,
            ],
        ),
        DiagramKind::DataFlow => (
            &[N::DfdProcess, N::ExternalEntity, N::DataStore, N::DfdAnchor, N::Note],
            &[E::DataFlow, E::NoteAnchor],
        ),
        // Computed from the model: nothing to draw on.
        DiagramKind::RequirementTable | DiagramKind::CrudMatrix | DiagramKind::TraceabilityMap => {
            (&[], &[])
        }
        // Topics and links have tools of their own, which create no model elements.
        DiagramKind::MindMap => (&[N::Note], &[E::NoteAnchor]),
        // Lanes, then messages between them and constraints on times.
        DiagramKind::Timing => (
            &[N::Lifeline, N::Note],
            &[
                E::Message,
                E::AsyncMessage,
                E::Reply,
                E::DurationConstraint,
                E::TimeConstraint,
                E::NoteAnchor,
            ],
        ),
        // Lifelines, the links between them and messages along the links.
        DiagramKind::Communication => (
            &[N::Lifeline, N::Note],
            &[E::Link, E::Message, E::AsyncMessage, E::Reply, E::NoteAnchor],
        ),
        // Astah's "Basic" flowchart palette: the shapes, then start, end and swimlanes.
        DiagramKind::Flowchart => (
            &[
                N::Flow(FlowShape::Process),
                N::Flow(FlowShape::PredefinedProcess),
                N::Flow(FlowShape::ManualOperation),
                N::Flow(FlowShape::Preparation),
                N::Flow(FlowShape::Decision),
                N::Flow(FlowShape::Data),
                N::Flow(FlowShape::StoredData),
                N::Flow(FlowShape::Document),
                N::Flow(FlowShape::ManualInput),
                N::Flow(FlowShape::Display),
                N::Flow(FlowShape::Card),
                N::Flow(FlowShape::InternalStorage),
                N::Flow(FlowShape::SequentialStorage),
                N::Flow(FlowShape::Disk),
                N::Flow(FlowShape::Database),
                N::Flow(FlowShape::Server),
                N::Flow(FlowShape::Machine),
                N::Flow(FlowShape::LoopStart),
                N::Flow(FlowShape::LoopEnd),
                N::ActivityConnector,
                N::Flow(FlowShape::OffPageConnector),
                N::Action,
                N::InitialNode,
                N::ActivityFinal,
                N::Partition,
                N::Note,
            ],
            &[E::Flow, E::NoteAnchor],
        ),
    };
    // A diagram computed from the model has nothing to draw on, free texts and lines neither.
    let free: &[Tool] = if kind.is_derived() { &[] } else { &[Tool::Text, Tool::Line] };
    let topics: &[Tool] =
        if kind == DiagramKind::MindMap { &[Tool::Topic, Tool::TopicLink] } else { &[] };
    std::iter::once(Tool::Select)
        .chain(topics.iter().copied())
        .chain(nodes.iter().map(|&n| Tool::Node(n)))
        .chain(edges.iter().map(|&e| Tool::Edge(e)))
        .chain(free.iter().copied())
        .collect()
}

/// Tools offered for a diagram, in palette order.
pub fn diagram_palette(props: &DiagramProps) -> Vec<Tool> {
    if props.diagram == DiagramKind::EntityRelationship && props.notation.lists_attributes() {
        return listing_palette();
    }
    if props.sysml && props.diagram == DiagramKind::Activity {
        return sysml_activity_palette();
    }
    match props.objects {
        true => object_palette(),
        false => palette(props.diagram),
    }
}

/// Tools offered for SysML's activity diagrams: UML's, each with SysML's variants after it.
fn sysml_activity_palette() -> Vec<Tool> {
    palette(DiagramKind::Activity)
        .into_iter()
        .flat_map(|tool| {
            let more: &[Tool] = match tool {
                Tool::Node(NodeTool::CallBehavior) => &[Tool::Node(NodeTool::ControlOperator)],
                Tool::Node(NodeTool::Partition) => &[Tool::Node(NodeTool::AllocatePartition)],
                Tool::Edge(EdgeTool::Flow) => {
                    &[Tool::Edge(EdgeTool::ContinuousFlow), Tool::Edge(EdgeTool::DiscreteFlow)]
                }
                _ => &[],
            };
            std::iter::once(tool).chain(more.iter().copied())
        })
        .collect()
}

/// Tools offered for an ER diagram in IE or IDEF1X: entities, whose attributes are rows added
/// to them, and the relationship and subtype lines.
fn listing_palette() -> Vec<Tool> {
    use EdgeTool as E;
    use NodeTool as N;
    let nodes = [N::ErEntity, N::ErWeakEntity, N::Note];
    let edges =
        [E::ErIdentifying, E::ErNonIdentifying, E::ErManyToMany, E::ErSubtype, E::NoteAnchor];
    std::iter::once(Tool::Select)
        .chain(nodes.map(Tool::Node))
        .chain(edges.map(Tool::Edge))
        .chain([Tool::Text, Tool::Line])
        .collect()
}

/// The lines a diagram drawn with `props` offers from an element of kind `source` to one of
/// kind `target` (`same`: both are one element), in palette order: what a line dragged from a
/// node's handle can become. Note anchors, messages with one lifeline and the flows that are
/// plain ones with a stereotype are left out.
pub fn connections(
    props: &DiagramProps,
    source: &ElementKind,
    target: &ElementKind,
    same: bool,
) -> Vec<EdgeTool> {
    diagram_palette(props)
        .into_iter()
        .filter_map(|t| match t {
            Tool::Edge(e) => Some(e),
            _ => None,
        })
        .filter(|e| {
            !matches!(
                e,
                EdgeTool::NoteAnchor
                    | EdgeTool::FoundMessage
                    | EdgeTool::LostMessage
                    | EdgeTool::ContinuousFlow
                    | EdgeTool::DiscreteFlow
            )
        })
        .filter(|e| e.accepts(source, target, same))
        .collect()
}

/// Tools offered for an object diagram: a class diagram's, with Object and Link first.
fn object_palette() -> Vec<Tool> {
    let mut tools = palette(DiagramKind::Class);
    let first = |t: &Tool| matches!(t, Tool::Node(NodeTool::Object) | Tool::Edge(EdgeTool::Link));
    tools.sort_by_key(|t| (*t != Tool::Select, !first(t)));
    tools
}

impl NodeTool {
    pub fn key(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Boundary => "boundary",
            Self::Control => "control",
            Self::Entity => "entity",
            Self::Interface => "interface",
            Self::Enumeration => "enumeration",
            Self::DataType => "dataType",
            Self::Package => "package",
            Self::Subsystem => "subsystem",
            Self::Note => "comment",
            Self::Actor => "actor",
            Self::UseCase => "useCase",
            Self::Lifeline => "lifeline",
            Self::SystemBoundary => "systemBoundary",
            Self::CombinedFragment => "combinedFragment",
            Self::InteractionUse => "interactionUse",
            Self::StateInvariant => "stateInvariant",
            Self::Termination => "termination",
            Self::Action => "action",
            Self::InitialNode => "initialNode",
            Self::ActivityFinal => "activityFinal",
            Self::FlowFinal => "flowFinal",
            Self::Decision => "decision",
            Self::Merge => "merge",
            Self::Fork => "fork",
            Self::Join => "join",
            Self::ObjectNode => "objectNode",
            Self::Partition => "partition",
            Self::CallBehavior => "callBehavior",
            Self::SendSignal => "sendSignal",
            Self::AcceptEvent => "acceptEvent",
            Self::AcceptTimeEvent => "acceptTimeEvent",
            Self::ActivityConnector => "activityConnector",
            Self::InputPin => "inputPin",
            Self::OutputPin => "outputPin",
            Self::ActivityParameter => "activityParameter",
            Self::State => "state",
            Self::SubmachineState => "submachineState",
            Self::FinalState => "finalState",
            Self::InitialPseudostate => "initialPseudostate",
            Self::Choice => "choice",
            Self::Junction => "junction",
            Self::ForkPseudostate => "forkPseudostate",
            Self::JoinPseudostate => "joinPseudostate",
            Self::ShallowHistory => "shallowHistory",
            Self::DeepHistory => "deepHistory",
            Self::EntryPoint => "entryPoint",
            Self::ExitPoint => "exitPoint",
            Self::StubState => "stubState",
            Self::Component => "component",
            Self::Artifact => "artifact",
            Self::DeploymentNode => "node",
            Self::ComponentInstance => "componentInstance",
            Self::NodeInstance => "nodeInstance",
            Self::Object => "object",
            Self::Part => "part",
            Self::Port => "port",
            Self::ErEntity => "erEntity",
            Self::ErWeakEntity => "erWeakEntity",
            Self::ErAssociativeEntity => "erAssociativeEntity",
            Self::ErAttribute => "erAttribute",
            Self::ErKeyAttribute => "erKeyAttribute",
            Self::ErPartialKeyAttribute => "erPartialKeyAttribute",
            Self::ErMultivaluedAttribute => "erMultivaluedAttribute",
            Self::ErDerivedAttribute => "erDerivedAttribute",
            Self::ErRelationship => "erRelationship",
            Self::ErIdentifyingRelationship => "erIdentifyingRelationship",
            Self::ErIsA => "erIsA",
            Self::Requirement => "requirement",
            Self::TestCase => "testCase",
            Self::Flow(s) => crate::flow::key(s),
            Self::DfdProcess => "dfdProcess",
            Self::ExternalEntity => "externalEntity",
            Self::DataStore => "dataStore",
            Self::DfdAnchor => "dfdAnchor",
            Self::Block => "block",
            Self::ConstraintBlock => "constraintBlock",
            Self::ValueType => "valueType",
            Self::ValueProperty => "valueProperty",
            Self::ConstraintProperty => "constraintProperty",
            Self::ConstraintParameter => "constraintParameter",
            Self::ControlOperator => "controlOperator",
            Self::AllocatePartition => "allocatePartition",
        }
    }

    /// Whether this tool puts an attribute into the class drawn around the point.
    pub fn is_part(self) -> bool {
        matches!(self, Self::Part | Self::ValueProperty | Self::ConstraintProperty)
    }

    /// Whether this tool puts a port on the border of a class or a part.
    pub fn is_port(self) -> bool {
        matches!(self, Self::Port | Self::ConstraintParameter)
    }

    /// The tool that creates instances of `kind`.
    pub fn for_instance(kind: InstanceKind) -> Self {
        match kind {
            InstanceKind::Object => Self::Object,
            InstanceKind::Component => Self::ComponentInstance,
            InstanceKind::Node => Self::NodeInstance,
        }
    }

    /// The kind of activity node this tool creates, `None` for other tools.
    pub fn activity_node(self) -> Option<ActivityNodeKind> {
        match self.element_kind() {
            ElementKind::ActivityNode(p) => Some(p.node),
            _ => None,
        }
    }

    /// The tool that creates activity nodes of `kind`.
    pub fn for_activity_node(kind: ActivityNodeKind) -> Self {
        match kind {
            ActivityNodeKind::Action => Self::Action,
            ActivityNodeKind::Initial => Self::InitialNode,
            ActivityNodeKind::ActivityFinal => Self::ActivityFinal,
            ActivityNodeKind::FlowFinal => Self::FlowFinal,
            ActivityNodeKind::Decision => Self::Decision,
            ActivityNodeKind::Merge => Self::Merge,
            ActivityNodeKind::Fork => Self::Fork,
            ActivityNodeKind::Join => Self::Join,
            ActivityNodeKind::Object => Self::ObjectNode,
            ActivityNodeKind::SendSignal => Self::SendSignal,
            ActivityNodeKind::AcceptEvent => Self::AcceptEvent,
            ActivityNodeKind::AcceptTimeEvent => Self::AcceptTimeEvent,
            ActivityNodeKind::CallBehavior => Self::CallBehavior,
            ActivityNodeKind::Connector => Self::ActivityConnector,
            ActivityNodeKind::InputPin => Self::InputPin,
            ActivityNodeKind::OutputPin => Self::OutputPin,
            ActivityNodeKind::ActivityParameter => Self::ActivityParameter,
        }
    }

    /// The tool that creates pseudostates of `kind`.
    pub fn for_pseudostate(kind: PseudostateKind) -> Self {
        match kind {
            PseudostateKind::Initial => Self::InitialPseudostate,
            PseudostateKind::Choice => Self::Choice,
            PseudostateKind::Junction => Self::Junction,
            PseudostateKind::Fork => Self::ForkPseudostate,
            PseudostateKind::Join => Self::JoinPseudostate,
            PseudostateKind::ShallowHistory => Self::ShallowHistory,
            PseudostateKind::DeepHistory => Self::DeepHistory,
            PseudostateKind::EntryPoint => Self::EntryPoint,
            PseudostateKind::ExitPoint => Self::ExitPoint,
            PseudostateKind::StubState => Self::StubState,
        }
    }

    /// Whether new elements of this tool get a generated name. Notes, control nodes, final
    /// states and most pseudostates stay unnamed; their names are not shown.
    pub fn is_named(self) -> bool {
        match self.element_kind() {
            ElementKind::ActivityNode(p) => p.node.is_named(),
            ElementKind::Pseudostate(p) => p.pseudostate.is_named(),
            // An IS-A reads "IS-A" until it is given a name.
            ElementKind::Comment(_)
            | ElementKind::FinalState
            | ElementKind::Termination(_)
            | ElementKind::ErIsA(_)
            | ElementKind::DfdAnchor => false,
            _ => true,
        }
    }

    pub fn element_kind(self) -> ElementKind {
        let classifier = ClassifierProps::default();
        let node = ElementKind::activity_node;
        let pseudostate = ElementKind::pseudostate;
        let instance =
            |instance| ElementKind::Instance(InstanceProps { instance, classifier: None });
        match self {
            Self::Class
            | Self::Boundary
            | Self::Control
            | Self::Entity
            | Self::Block
            | Self::ConstraintBlock => ElementKind::Class(classifier),
            Self::Interface => ElementKind::Interface(classifier),
            Self::Enumeration => ElementKind::Enumeration(classifier),
            Self::DataType | Self::ValueType => ElementKind::DataType(classifier),
            Self::Package | Self::Subsystem => ElementKind::Package,
            Self::Note => ElementKind::Comment(CommentProps::default()),
            Self::Actor => ElementKind::Actor(classifier),
            Self::UseCase => ElementKind::UseCase(classifier),
            Self::Lifeline => ElementKind::Lifeline(LifelineProps::default()),
            Self::SystemBoundary => ElementKind::SystemBoundary,
            Self::CombinedFragment => ElementKind::CombinedFragment(CombinedFragmentProps {
                operator: InteractionOperator::Opt,
                covered: Vec::new(),
            }),
            Self::InteractionUse => ElementKind::InteractionUse(InteractionUseProps::default()),
            // `sequence_edit::create_on_lifeline` puts them on the lifeline clicked.
            Self::StateInvariant => {
                ElementKind::StateInvariant(StateInvariantProps { lifeline: Id::from_u128(0) })
            }
            Self::Termination => {
                ElementKind::Termination(TerminationProps { lifeline: Id::from_u128(0) })
            }
            Self::Action => node(ActivityNodeKind::Action),
            Self::InitialNode => node(ActivityNodeKind::Initial),
            Self::ActivityFinal => node(ActivityNodeKind::ActivityFinal),
            Self::FlowFinal => node(ActivityNodeKind::FlowFinal),
            Self::Decision => node(ActivityNodeKind::Decision),
            Self::Merge => node(ActivityNodeKind::Merge),
            Self::Fork => node(ActivityNodeKind::Fork),
            Self::Join => node(ActivityNodeKind::Join),
            Self::ObjectNode => node(ActivityNodeKind::Object),
            Self::Partition | Self::AllocatePartition => ElementKind::Partition,
            Self::CallBehavior | Self::ControlOperator => node(ActivityNodeKind::CallBehavior),
            Self::SendSignal => node(ActivityNodeKind::SendSignal),
            Self::AcceptEvent => node(ActivityNodeKind::AcceptEvent),
            Self::AcceptTimeEvent => node(ActivityNodeKind::AcceptTimeEvent),
            Self::ActivityConnector => node(ActivityNodeKind::Connector),
            Self::InputPin => node(ActivityNodeKind::InputPin),
            Self::OutputPin => node(ActivityNodeKind::OutputPin),
            Self::ActivityParameter => node(ActivityNodeKind::ActivityParameter),
            // `create_node` gives a new submachine state its state machine.
            Self::State | Self::SubmachineState => ElementKind::State(StateProps::default()),
            Self::FinalState => ElementKind::FinalState,
            Self::InitialPseudostate => pseudostate(PseudostateKind::Initial),
            Self::Choice => pseudostate(PseudostateKind::Choice),
            Self::Junction => pseudostate(PseudostateKind::Junction),
            Self::ForkPseudostate => pseudostate(PseudostateKind::Fork),
            Self::JoinPseudostate => pseudostate(PseudostateKind::Join),
            Self::ShallowHistory => pseudostate(PseudostateKind::ShallowHistory),
            Self::DeepHistory => pseudostate(PseudostateKind::DeepHistory),
            Self::EntryPoint => pseudostate(PseudostateKind::EntryPoint),
            Self::ExitPoint => pseudostate(PseudostateKind::ExitPoint),
            Self::StubState => pseudostate(PseudostateKind::StubState),
            Self::Component => ElementKind::Component(classifier),
            Self::Artifact => ElementKind::Artifact(classifier),
            Self::DeploymentNode => ElementKind::Node(classifier),
            Self::ComponentInstance => instance(InstanceKind::Component),
            Self::NodeInstance => instance(InstanceKind::Node),
            Self::Object => instance(InstanceKind::Object),
            // `composite::create_node` gives a new constraint property its constraint block.
            Self::Part | Self::ValueProperty | Self::ConstraintProperty => {
                ElementKind::attribute(None)
            }
            Self::Port | Self::ConstraintParameter => ElementKind::port(None),
            Self::ErEntity => ElementKind::ErEntity(ErEntityProps::default()),
            Self::ErWeakEntity => {
                ElementKind::ErEntity(ErEntityProps { weak: true, ..Default::default() })
            }
            Self::ErAssociativeEntity => {
                ElementKind::ErEntity(ErEntityProps { associative: true, ..Default::default() })
            }
            Self::ErAttribute => ElementKind::ErAttribute(ErAttributeProps::default()),
            Self::ErKeyAttribute | Self::ErPartialKeyAttribute => {
                let key =
                    if self == Self::ErKeyAttribute { ErKey::Primary } else { ErKey::Partial };
                ElementKind::ErAttribute(ErAttributeProps { key: Some(key), ..Default::default() })
            }
            Self::ErMultivaluedAttribute => ElementKind::ErAttribute(ErAttributeProps {
                multivalued: true,
                ..Default::default()
            }),
            Self::ErDerivedAttribute => {
                ElementKind::ErAttribute(ErAttributeProps { derived: true, ..Default::default() })
            }
            Self::ErRelationship => ElementKind::ErRelationship(ErRelationshipProps::default()),
            Self::ErIdentifyingRelationship => {
                ElementKind::ErRelationship(ErRelationshipProps::new(true))
            }
            Self::ErIsA => ElementKind::ErIsA(ErIsAProps::default()),
            Self::Requirement => ElementKind::Requirement(RequirementProps::default()),
            Self::TestCase => ElementKind::TestCase(TestCaseProps::default()),
            Self::Flow(_) => node(ActivityNodeKind::Action),
            Self::DfdProcess => ElementKind::DfdProcess(DfdProcessProps::default()),
            Self::ExternalEntity => ElementKind::ExternalEntity,
            Self::DataStore => ElementKind::DataStore,
            Self::DfdAnchor => ElementKind::DfdAnchor,
        }
    }

    /// A new element of this tool named `name`. A subsystem is a package marked «subsystem», as
    /// in UML 1.
    pub fn element_data(self, name: impl Into<String>) -> ElementData {
        let mut data = ElementData::new(name, self.element_kind());
        if self == Self::Subsystem {
            data.stereotypes = vec![SUBSYSTEM.into()];
        }
        if let Some(stereotype) = self.robustness_stereotype().or(self.sysml_stereotype()) {
            data.stereotypes = vec![stereotype.into()];
        }
        if let Self::Flow(shape) = self {
            data.stereotypes = vec![shape.stereotype().into()];
        }
        data
    }

    /// Whether new elements of this tool are drawn as their stereotype's icon.
    pub fn iconic(self) -> bool {
        self.robustness_stereotype().is_some() || matches!(self, Self::Flow(_))
    }

    /// The stereotype of a robustness tool, drawn as its icon.
    fn robustness_stereotype(self) -> Option<&'static str> {
        match self {
            Self::Boundary => Some("boundary"),
            Self::Control => Some("control"),
            Self::Entity => Some("entity"),
            _ => None,
        }
    }

    /// The stereotype that makes an element one of SysML's.
    fn sysml_stereotype(self) -> Option<&'static str> {
        match self {
            Self::Block => Some(crate::sysml::BLOCK),
            Self::ConstraintBlock => Some(crate::sysml::CONSTRAINT),
            Self::ValueType => Some(crate::sysml::VALUE_TYPE),
            Self::ControlOperator => Some(crate::sysml::CONTROL_OPERATOR),
            Self::AllocatePartition => Some(crate::sysml::ALLOCATE),
            _ => None,
        }
    }

    pub fn default_size(self) -> Size {
        match self {
            Self::Class | Self::Block | Self::ConstraintBlock => Size::new(160.0, 70.0),
            // Astah's robustness icons.
            Self::Boundary => Size::new(60.0, 40.0),
            Self::Control | Self::Entity => Size::new(40.0, 40.0),
            Self::Interface | Self::Enumeration | Self::DataType | Self::ValueType => {
                Size::new(160.0, 60.0)
            }
            Self::Package | Self::Subsystem => Size::new(200.0, 140.0),
            Self::Note => Size::new(160.0, 60.0),
            Self::Actor => Size::new(40.0, 55.0),
            Self::UseCase => Size::new(90.0, 40.0),
            Self::Lifeline => Size::new(100.0, 300.0),
            Self::SystemBoundary => Size::new(300.0, 360.0),
            // The layout sizes fragments; this is only what the file keeps.
            Self::CombinedFragment | Self::InteractionUse => Size::new(200.0, 80.0),
            Self::StateInvariant => {
                Size::new(sequence_edit::INVARIANT_WIDTH, sequence_edit::INVARIANT_HEIGHT)
            }
            Self::Termination => Size::new(sequence_edit::CROSS, sequence_edit::CROSS),
            Self::Action => Size::new(120.0, 36.0),
            // Astah's control nodes: 20 px circles, 5 px bars.
            Self::InitialNode | Self::ActivityFinal | Self::FlowFinal => Size::new(20.0, 20.0),
            Self::Decision | Self::Merge => Size::new(24.0, 24.0),
            Self::Fork | Self::Join => Size::new(60.0, 5.0),
            Self::ObjectNode => Size::new(80.0, 36.0),
            Self::Partition | Self::AllocatePartition => Size::new(200.0, 400.0),
            // Astah's sizes: signal actions as wide as their stereotype and 20 on each side,
            // with room for the name below it; a call behavior action keeps 15 for its rake.
            Self::SendSignal => Size::new(150.0, 38.19),
            Self::AcceptEvent => Size::new(142.0, 38.19),
            Self::AcceptTimeEvent => Size::new(20.0, 25.0),
            Self::CallBehavior => Size::new(120.0, 38.09),
            Self::ControlOperator => Size::new(140.0, 52.0),
            Self::ActivityConnector => Size::new(21.5625, 21.5625),
            Self::InputPin | Self::OutputPin => {
                Size::new(crate::scene::PIN_SIZE, crate::scene::PIN_SIZE)
            }
            Self::ActivityParameter => Size::new(80.0, 25.09),
            Self::State => Size::new(100.0, 50.0),
            Self::FinalState | Self::InitialPseudostate => Size::new(20.0, 20.0),
            Self::Choice => Size::new(24.0, 24.0),
            Self::Junction => Size::new(14.0, 14.0),
            Self::ForkPseudostate | Self::JoinPseudostate => Size::new(60.0, 5.0),
            Self::ShallowHistory | Self::DeepHistory => Size::new(24.0, 24.0),
            // Astah's default size of submachine states; points are circles of 20, a stub state
            // is as high as its bar and name.
            Self::SubmachineState => Size::new(150.0, 60.0),
            Self::EntryPoint | Self::ExitPoint => {
                Size::new(crate::scene::POINT_SIZE, crate::scene::POINT_SIZE)
            }
            Self::StubState => Size::new(60.0, 24.09),
            Self::Component | Self::ComponentInstance => Size::new(140.0, 60.0),
            Self::Artifact => Size::new(120.0, 60.0),
            Self::DeploymentNode | Self::NodeInstance => Size::new(200.0, 140.0),
            Self::Object => Size::new(120.0, 40.0),
            Self::Part | Self::ValueProperty | Self::ConstraintProperty => Size::new(120.0, 50.0),
            Self::Port | Self::ConstraintParameter => {
                Size::new(crate::composite::PORT_SIZE, crate::composite::PORT_SIZE)
            }
            // Steven's sizes of the flight example; names that need more grow the box.
            Self::ErEntity | Self::ErWeakEntity => Size::new(100.0, 40.0),
            Self::ErAssociativeEntity => Size::new(140.0, 60.0),
            Self::ErAttribute
            | Self::ErKeyAttribute
            | Self::ErPartialKeyAttribute
            | Self::ErMultivaluedAttribute
            | Self::ErDerivedAttribute => Size::new(80.0, 30.0),
            Self::ErRelationship | Self::ErIdentifyingRelationship => Size::new(80.0, 50.0),
            Self::ErIsA => Size::new(80.0, 50.0),
            // Astah's sizes of an empty requirement and test case.
            Self::Requirement => Size::new(115.0, 76.375),
            Self::TestCase => Size::new(98.0, 68.1875),
            Self::Flow(s) => crate::flow::default_size(s),
            Self::DfdProcess => Size::new(crate::dfd::PROCESS_SIZE, crate::dfd::PROCESS_SIZE),
            // Astah's height: a line of text and 5 above and below; the width grows with the
            // name.
            Self::ExternalEntity | Self::DataStore => Size::new(80.0, crate::dfd::BOX_HEIGHT),
            Self::DfdAnchor => Size::new(crate::dfd::ANCHOR_SIZE, crate::dfd::ANCHOR_SIZE),
        }
    }
}

fn is_class_like(kind: &ElementKind) -> bool {
    matches!(
        kind,
        ElementKind::Class(_)
            | ElementKind::Interface(_)
            | ElementKind::Enumeration(_)
            | ElementKind::DataType(_)
    )
}

/// What a dependency may connect. Ports provide interfaces by realizing them and require them
/// by depending on them.
fn is_dependable(kind: &ElementKind) -> bool {
    kind.is_classifier()
        || matches!(
            kind,
            ElementKind::Package
                | ElementKind::Instance(_)
                | ElementKind::Port(_)
                | ElementKind::Requirement(_)
                | ElementKind::TestCase(_)
        )
}

impl EdgeTool {
    pub fn key(self) -> &'static str {
        match self {
            Self::Association => "association",
            Self::AssociationClass => "associationClass",
            Self::Link => "link",
            Self::Generalization => "generalization",
            Self::Realization => "realization",
            Self::Dependency => "dependency",
            Self::Include => "include",
            Self::Extend => "extend",
            Self::NoteAnchor => "noteAnchor",
            Self::Constraint => "constraint",
            Self::Message => "message",
            Self::AsyncMessage => "asyncMessage",
            Self::Reply => "reply",
            Self::CreateMessage => "createMessage",
            Self::DestroyMessage => "destroyMessage",
            Self::FoundMessage => "foundMessage",
            Self::LostMessage => "lostMessage",
            Self::Flow => "flow",
            Self::Transition => "transition",
            Self::Connector => "connector",
            Self::DurationConstraint => "durationConstraint",
            Self::TimeConstraint => "timeConstraint",
            Self::ErLine => "erLine",
            Self::ErIdentifying => "erIdentifying",
            Self::ErNonIdentifying => "erNonIdentifying",
            Self::ErManyToMany => "erManyToMany",
            Self::ErSubtype => "erSubtype",
            Self::Containment => "containment",
            Self::Requirement(r) => match r {
                RequirementRelation::DeriveReqt => "deriveReqt",
                RequirementRelation::Copy => "copyReqt",
                RequirementRelation::Satisfy => "satisfy",
                RequirementRelation::Verify => "verify",
                RequirementRelation::Refine => "refine",
                RequirementRelation::Trace => "trace",
            },
            Self::DataFlow => "dataFlow",
            Self::Composition => "composition",
            Self::Binding => "bindingConnector",
            Self::ContinuousFlow => "continuousFlow",
            Self::DiscreteFlow => "discreteFlow",
        }
    }

    /// The kind of message this tool draws, `None` for other tools.
    pub fn message_sort(self) -> Option<MessageSort> {
        match self {
            Self::Message | Self::FoundMessage => Some(MessageSort::Synchronous),
            Self::AsyncMessage => Some(MessageSort::Asynchronous),
            // A lost message mostly answers a found one: by default it is a reply.
            Self::Reply | Self::LostMessage => Some(MessageSort::Reply),
            Self::CreateMessage => Some(MessageSort::Create),
            Self::DestroyMessage => Some(MessageSort::Destroy),
            _ => None,
        }
    }

    /// Whether this tool may connect an element of kind `source` to one of kind `target`.
    /// `same` tells whether both ends are the same element.
    pub fn accepts(self, source: &ElementKind, target: &ElementKind, same: bool) -> bool {
        use ElementKind as K;
        match self {
            // From or to a sequence diagram's frame: a found or lost message.
            Self::Message | Self::AsyncMessage | Self::Reply => {
                let frame = |k: &ElementKind| matches!(k, K::Diagram(p) if p.diagram == DiagramKind::Sequence);
                match (source, target) {
                    (K::Lifeline(_), K::Lifeline(_)) => true,
                    (K::Lifeline(_), t) => frame(t),
                    (s, K::Lifeline(_)) => frame(s),
                    _ => false,
                }
            }
            // Found and lost messages have one lifeline: they are drawn from it to itself.
            Self::FoundMessage | Self::LostMessage => {
                same && matches!((source, target), (K::Lifeline(_), K::Lifeline(_)))
            }
            // A lifeline can neither create nor destroy itself.
            Self::CreateMessage | Self::DestroyMessage => {
                !same && matches!((source, target), (K::Lifeline(_), K::Lifeline(_)))
            }
            // UML has actors associated with use cases, classes and components, not with each
            // other; use cases relate to each other by include, extend and generalization.
            Self::Association => {
                source.is_classifier()
                    && target.is_classifier()
                    && !matches!((source, target), (K::Actor(_), K::Actor(_)))
                    && !matches!((source, target), (K::UseCase(_), K::UseCase(_)))
            }
            // Astah draws association classes between classes and interfaces.
            Self::AssociationClass => is_class_like(source) && is_class_like(target),
            // Between objects, or between the lifelines of a communication diagram.
            Self::Link => matches!(
                (source, target),
                (K::Instance(_), K::Instance(_)) | (K::Lifeline(_), K::Lifeline(_))
            ),
            Self::Generalization => {
                !same
                    && std::mem::discriminant(source) == std::mem::discriminant(target)
                    && (is_class_like(source)
                        || matches!(
                            source,
                            K::Actor(_)
                                | K::UseCase(_)
                                | K::Component(_)
                                | K::Artifact(_)
                                | K::Node(_)
                        ))
            }
            Self::Realization => {
                !same
                    && matches!(
                        source,
                        K::Class(_)
                            | K::Enumeration(_)
                            | K::DataType(_)
                            | K::Component(_)
                            | K::Port(_)
                    )
                    && matches!(target, K::Interface(_))
            }
            // A whole and its part: blocks, not their value types.
            Self::Composition => !same && matches!((source, target), (K::Class(_), K::Class(_))),
            Self::Connector | Self::Binding => {
                let end = |k: &ElementKind| matches!(k, K::Attribute(_) | K::Port(_));
                !same && end(source) && end(target)
            }
            Self::DurationConstraint => {
                !same && matches!((source, target), (K::Message(_), K::Message(_)))
            }
            Self::TimeConstraint => same && matches!(source, K::Message(_)),
            Self::Constraint => {
                !same && matches!((source, target), (K::Association(_), K::Association(_)))
            }
            Self::Dependency => !same && is_dependable(source) && is_dependable(target),
            Self::Include | Self::Extend => {
                !same && matches!(source, K::UseCase(_)) && matches!(target, K::UseCase(_))
            }
            // Nothing flows into an initial node or out of a final node.
            Self::Flow | Self::ContinuousFlow | Self::DiscreteFlow => match (source, target) {
                (K::ActivityNode(s), K::ActivityNode(t)) => {
                    !same && s.node.has_outgoing() && t.node.has_incoming()
                }
                _ => false,
            },
            // Nothing leaves a final state or enters an initial pseudostate; only states loop
            // back to themselves; no transition runs between two stub states (Astah refuses it).
            Self::Transition => {
                let initial = matches!(
                    target,
                    K::Pseudostate(p) if p.pseudostate == PseudostateKind::Initial
                );
                let stub = |k: &K| matches!(k, K::Pseudostate(p) if p.pseudostate == PseudostateKind::StubState);
                source.is_vertex()
                    && target.is_vertex()
                    && !matches!(source, K::FinalState)
                    && !initial
                    && !(stub(source) && stub(target))
                    && (!same || matches!(source, K::State(_)))
            }
            Self::NoteAnchor => {
                matches!(source, K::Comment(_)) != matches!(target, K::Comment(_))
                    && !matches!(source, K::Diagram(_) | K::Model)
                    && !matches!(target, K::Diagram(_) | K::Model)
            }
            Self::ErLine => !same && crate::er::joins(source, target).is_some(),
            // A plain relationship may join an entity to itself (a manager of employees).
            Self::ErNonIdentifying | Self::ErManyToMany => {
                matches!((source, target), (K::ErEntity(_), K::ErEntity(_)))
            }
            Self::ErIdentifying | Self::ErSubtype => {
                !same && matches!((source, target), (K::ErEntity(_), K::ErEntity(_)))
            }
            Self::Containment => {
                !same
                    && matches!(
                        (source, target),
                        (K::Requirement(_), K::Requirement(_)) | (K::TestCase(_), K::TestCase(_))
                    )
            }
            Self::Requirement(r) => !same && r.accepts(source, target),
            // Data moves only through a process: at least one end is one.
            Self::DataFlow => {
                !same
                    && source.is_data_flow_node()
                    && target.is_data_flow_node()
                    && (matches!(source, K::DfdProcess(_)) || matches!(target, K::DfdProcess(_)))
            }
        }
    }

    /// The relationship element this tool creates, `None` for purely graphical note anchors.
    pub fn element_kind(self, source: Id, target: Id) -> Option<ElementKind> {
        let directed = DirectedProps { client: source, supplier: target };
        match self {
            Self::Association | Self::AssociationClass => {
                // Astah makes association ends private.
                let mut kind = ElementKind::association(source, target);
                if let ElementKind::Association(p) = &mut kind {
                    p.ends.iter_mut().for_each(|end| end.visibility = Visibility::Private);
                }
                Some(kind)
            }
            Self::Composition => {
                let mut kind = Self::Association.element_kind(source, target)?;
                if let ElementKind::Association(p) = &mut kind {
                    p.ends[0].aggregation = Aggregation::Composite;
                }
                Some(kind)
            }
            Self::Link => Some(ElementKind::link(source, target)),
            Self::Generalization => Some(ElementKind::generalization(source, target)),
            Self::Realization => Some(ElementKind::Realization(directed)),
            Self::Dependency | Self::Requirement(_) => Some(ElementKind::Dependency(directed)),
            Self::Include => {
                Some(ElementKind::Include(IncludeProps { including: source, addition: target }))
            }
            Self::Extend => Some(ElementKind::Extend(ExtendProps {
                extension: source,
                extended: target,
                extension_points: Vec::new(),
                condition: String::new(),
            })),
            Self::Flow | Self::ContinuousFlow | Self::DiscreteFlow => {
                Some(ElementKind::flow(source, target))
            }
            Self::DataFlow => {
                Some(ElementKind::DataFlow(DataFlowProps { source, target, both_ways: false }))
            }
            Self::Transition => Some(ElementKind::transition(source, target)),
            // Without the diagram it cannot tell which part a port is reached through;
            // `connect` does.
            Self::Connector | Self::Binding => Some(ElementKind::connector(
                ConnectorEnd::new(source, None),
                ConnectorEnd::new(target, None),
            )),
            // What it becomes depends on the kinds of its ends; `er::connect` makes it, and
            // `er::relate` the lines of IE and IDEF1X.
            Self::NoteAnchor
            | Self::Containment
            | Self::ErLine
            | Self::ErIdentifying
            | Self::ErNonIdentifying
            | Self::ErManyToMany
            | Self::ErSubtype => None,
            Self::DurationConstraint => {
                Some(ElementKind::DurationConstraint(DurationConstraintProps {
                    from: source,
                    to: target,
                }))
            }
            Self::TimeConstraint => {
                Some(ElementKind::TimeConstraint(TimeConstraintProps { message: source }))
            }
            Self::Constraint => {
                Some(ElementKind::Constraint(ConstraintProps { constrained: [source, target] }))
            }
            Self::Message
            | Self::AsyncMessage
            | Self::Reply
            | Self::CreateMessage
            | Self::DestroyMessage => {
                Some(ElementKind::message(self.message_sort()?, source, target))
            }
            Self::FoundMessage | Self::LostMessage => {
                let mut kind = ElementKind::message(self.message_sort()?, source, target);
                if let ElementKind::Message(p) = &mut kind {
                    p.gate = if self == Self::FoundMessage {
                        MessageGate::Found
                    } else {
                        MessageGate::Lost
                    };
                }
                Some(kind)
            }
        }
    }
}

/// Whether an existing element of `kind` may be shown on a diagram of kind `diagram`.
pub fn can_show(diagram: DiagramKind, kind: &ElementKind) -> bool {
    match diagram {
        // Class diagrams may show components, nodes and instances too (object diagrams); Astah's
        // API exports component and deployment diagrams as class diagrams. Actors as well, as
        // in Astah: dragged in from the model tree, there is no tool for them here.
        DiagramKind::Class | DiagramKind::BlockDefinition => {
            is_class_like(kind)
                || matches!(
                    kind,
                    ElementKind::Package
                        | ElementKind::Actor(_)
                        | ElementKind::Comment(_)
                        | ElementKind::Component(_)
                        | ElementKind::Artifact(_)
                        | ElementKind::Node(_)
                        | ElementKind::Instance(_)
                )
        }
        DiagramKind::UseCase => matches!(
            kind,
            ElementKind::Actor(_)
                | ElementKind::UseCase(_)
                | ElementKind::SystemBoundary
                | ElementKind::Comment(_)
        ),
        DiagramKind::Sequence => matches!(
            kind,
            ElementKind::Lifeline(_)
                | ElementKind::CombinedFragment(_)
                | ElementKind::InteractionUse(_)
                | ElementKind::StateInvariant(_)
                | ElementKind::Termination(_)
                | ElementKind::DurationConstraint(_)
                | ElementKind::TimeConstraint(_)
                | ElementKind::Comment(_)
        ),
        DiagramKind::Activity | DiagramKind::Flowchart => matches!(
            kind,
            ElementKind::ActivityNode(_) | ElementKind::Partition | ElementKind::Comment(_)
        ),
        // Lifelines and the links between them; messages are drawn along the links.
        DiagramKind::Communication => matches!(
            kind,
            ElementKind::Lifeline(_) | ElementKind::Link(_) | ElementKind::Comment(_)
        ),
        DiagramKind::StateMachine => kind.is_vertex() || matches!(kind, ElementKind::Comment(_)),
        DiagramKind::Component => {
            is_class_like(kind)
                || matches!(
                    kind,
                    ElementKind::Component(_)
                        | ElementKind::Artifact(_)
                        | ElementKind::Package
                        | ElementKind::Comment(_)
                )
        }
        DiagramKind::Deployment => matches!(
            kind,
            ElementKind::Node(_)
                | ElementKind::Component(_)
                | ElementKind::Artifact(_)
                | ElementKind::Instance(_)
                | ElementKind::Interface(_)
                | ElementKind::Class(_)
                | ElementKind::Comment(_)
        ),
        DiagramKind::CompositeStructure | DiagramKind::InternalBlock | DiagramKind::Parametric => {
            matches!(
                kind,
                ElementKind::Class(_)
                    | ElementKind::Component(_)
                    | ElementKind::Interface(_)
                    | ElementKind::Attribute(_)
                    | ElementKind::Port(_)
                    | ElementKind::Comment(_)
            )
        }
        DiagramKind::EntityRelationship => matches!(
            kind,
            ElementKind::ErEntity(_)
                | ElementKind::ErAttribute(_)
                | ElementKind::ErRelationship(_)
                | ElementKind::ErIsA(_)
                | ElementKind::Comment(_)
        ),
        // Requirements and test cases, and what satisfies or refines them.
        DiagramKind::Requirement => {
            kind.is_classifier()
                || matches!(
                    kind,
                    ElementKind::Requirement(_)
                        | ElementKind::TestCase(_)
                        | ElementKind::Package
                        | ElementKind::Instance(_)
                        | ElementKind::Comment(_)
                )
        }
        DiagramKind::DataFlow => {
            kind.is_data_flow_node() || matches!(kind, ElementKind::Comment(_))
        }
        DiagramKind::RequirementTable | DiagramKind::CrudMatrix | DiagramKind::TraceabilityMap => {
            false
        }
        DiagramKind::MindMap => matches!(kind, ElementKind::Comment(_)),
        DiagramKind::Timing => matches!(kind, ElementKind::Lifeline(_) | ElementKind::Comment(_)),
    }
}

/// Default node size for showing an existing element.
pub fn default_size_for(kind: &ElementKind) -> Size {
    let tool = match kind {
        ElementKind::Interface(_) => NodeTool::Interface,
        ElementKind::Enumeration(_) => NodeTool::Enumeration,
        ElementKind::DataType(_) => NodeTool::DataType,
        ElementKind::Package => NodeTool::Package,
        ElementKind::Comment(_) => NodeTool::Note,
        ElementKind::Actor(_) => NodeTool::Actor,
        ElementKind::UseCase(_) => NodeTool::UseCase,
        ElementKind::Lifeline(_) => NodeTool::Lifeline,
        ElementKind::SystemBoundary => NodeTool::SystemBoundary,
        ElementKind::CombinedFragment(_) => NodeTool::CombinedFragment,
        ElementKind::InteractionUse(_) => NodeTool::InteractionUse,
        ElementKind::StateInvariant(_) => NodeTool::StateInvariant,
        ElementKind::Termination(_) => NodeTool::Termination,
        ElementKind::ActivityNode(p) => NodeTool::for_activity_node(p.node),
        ElementKind::State(p) if p.submachine.is_some() => NodeTool::SubmachineState,
        ElementKind::State(_) => NodeTool::State,
        ElementKind::FinalState => NodeTool::FinalState,
        ElementKind::Pseudostate(p) => NodeTool::for_pseudostate(p.pseudostate),
        ElementKind::Component(_) => NodeTool::Component,
        ElementKind::Artifact(_) => NodeTool::Artifact,
        ElementKind::Node(_) => NodeTool::DeploymentNode,
        ElementKind::Instance(p) => NodeTool::for_instance(p.instance),
        ElementKind::Partition => NodeTool::Partition,
        ElementKind::Attribute(_) => NodeTool::Part,
        ElementKind::Port(_) => NodeTool::Port,
        ElementKind::ErEntity(p) if p.associative => NodeTool::ErAssociativeEntity,
        ElementKind::ErEntity(_) => NodeTool::ErEntity,
        ElementKind::ErAttribute(_) => NodeTool::ErAttribute,
        ElementKind::ErRelationship(_) => NodeTool::ErRelationship,
        ElementKind::ErIsA(_) => NodeTool::ErIsA,
        ElementKind::Requirement(_) => NodeTool::Requirement,
        ElementKind::TestCase(_) => NodeTool::TestCase,
        ElementKind::DfdProcess(_) => NodeTool::DfdProcess,
        ElementKind::ExternalEntity => NodeTool::ExternalEntity,
        ElementKind::DataStore => NodeTool::DataStore,
        ElementKind::DfdAnchor => NodeTool::DfdAnchor,
        _ => NodeTool::Class,
    };
    tool.default_size()
}

/// Shows an existing element on `diagram` at `origin`, together with edges for its binary
/// relationships to elements already on the diagram. Returns the new node.
///
/// ER diagrams in IE or IDEF1X list attributes in their boxes, so an attribute is refused; a
/// relationship drawn there as a line ([`crate::er::is_line`]) is shown as that line between its
/// entities (refused unless both are shown), and that line is returned instead.
pub fn show_element(tx: &mut Tx<'_>, diagram: Id, element: Id, origin: Point) -> Result<Id> {
    let model = tx.model();
    let diagram_kind =
        model.element(diagram)?.kind().as_diagram().ok_or(ModelError::NotADiagram(diagram))?;
    let kind = model.element(element)?.kind().clone();
    let cannot_show =
        || Err(ModelError::Refused(umlcraft_model::Refusal::CannotShow(kind.type_name())));
    if !can_show(diagram_kind, &kind) {
        return cannot_show();
    }
    // Lifelines and fragments belong to one interaction and show only on its diagrams.
    let interaction = model.element(diagram)?.owner();
    if matches!(
        diagram_kind,
        DiagramKind::Sequence | DiagramKind::Communication | DiagramKind::Timing
    ) && !matches!(kind, ElementKind::Comment(_))
        && !interaction.is_some_and(|i| model.is_ancestor(i, element))
    {
        return Err(ModelError::Refused(umlcraft_model::Refusal::OtherInteraction));
    }
    let view = model.view_of(diagram)?;
    // The first presentation of each element the diagram shows.
    let mut first: std::collections::HashMap<Id, Id> = std::collections::HashMap::new();
    for p in view.presentations() {
        if let Some(e) = p.element {
            first.entry(e).or_insert(p.id);
        }
    }
    // A data flow diagram may show an external entity or data store again, marked as a copy,
    // so that its flows need not cross the diagram.
    let copy = diagram_kind == DiagramKind::DataFlow
        && matches!(kind, ElementKind::ExternalEntity | ElementKind::DataStore);
    if first.contains_key(&element) && !copy {
        return Err(ModelError::Refused(umlcraft_model::Refusal::AlreadyShown));
    }
    let shown = |id: Id| first.get(&id).copied();
    // IE and IDEF1X list attributes in their boxes and draw binary relationships as one line.
    let listing =
        crate::er::is_er(model, diagram) && crate::er::notation(model, diagram).lists_attributes();
    if listing {
        match &kind {
            ElementKind::ErAttribute(_) => return cannot_show(),
            ElementKind::ErRelationship(_) if crate::er::is_line(model, element) => {
                let [parent, child] =
                    crate::er::parent_and_child(model, element).expect("a line has two ends");
                let (Some(a), Some(b)) = (shown(parent.entity), shown(child.entity)) else {
                    return cannot_show();
                };
                return tx.add_edge(diagram, Some(element), a, b, Vec::new());
            }
            _ => {}
        }
    }
    // Relationships connecting the element to something shown, as (relationship, source, target)
    // with `None` standing for the new node. Messages need a place in the sequence; they are
    // drawn, not shown.
    let mut edges: Vec<(Id, Option<Id>, Option<Id>)> = Vec::new();
    let drawn = |r: Id, edges: &[(Id, Option<Id>, Option<Id>)]| {
        shown(r).is_some() || edges.iter().any(|e| e.0 == r)
    };
    let end = |id: Id| -> Option<Option<Id>> {
        if id == element { Some(None) } else { shown(id).map(Some) }
    };
    for (r, _) in model.referrers(element) {
        let Some(e) = model.get(r).filter(|e| e.kind().is_relationship()) else { continue };
        let ends = e.kind().strong_references();
        let [a, b] = ends[..] else { continue };
        if drawn(r, &edges) {
            continue;
        }
        if let (Some(source), Some(target)) = (end(a), end(b)) {
            edges.push((r, source, target));
        }
    }
    // In IE and IDEF1X, an entity's relationships drawn as lines to what is shown.
    if listing && matches!(kind, ElementKind::ErEntity(_)) {
        for (participation, _) in model.referrers(element) {
            let Some(ElementKind::ErParticipation(p)) = model.get(participation).map(|e| e.kind())
            else {
                continue;
            };
            let r = p.relationship;
            if !crate::er::is_line(model, r) || drawn(r, &edges) {
                continue;
            }
            let Some([parent, child]) = crate::er::parent_and_child(model, r) else { continue };
            if let (Some(source), Some(target)) = (end(parent.entity), end(child.entity)) {
                edges.push((r, source, target));
            }
        }
    }
    // An ER attribute's line runs from its owner and shows the attribute.
    let er_attribute =
        |id: Id| model.get(id).is_some_and(|e| matches!(e.kind(), ElementKind::ErAttribute(_)));
    if er_attribute(element)
        && let Some(owner) = model.element(element)?.owner().and_then(shown)
    {
        edges.push((element, Some(owner), None));
    }
    for &child in model.children(element).iter().filter(|&&c| er_attribute(c)) {
        if let Some(node) = shown(child) {
            edges.push((child, None, Some(node)));
        }
    }
    let bounds = Rect::from_origin_size(origin, default_size_for(&kind));
    let node = add_node_for(tx, diagram, element, bounds)?;
    let mut loops = 0;
    for (relationship, source, target) in edges {
        let waypoints = if source == target {
            loops += 1;
            crate::scene::self_loop_at(bounds, loops - 1)
        } else {
            Vec::new()
        };
        tx.add_edge(
            diagram,
            Some(relationship),
            source.unwrap_or(node),
            target.unwrap_or(node),
            waypoints,
        )?;
    }
    // Lifelines, fragments, marks and notes take their place in the sequence's layout.
    if diagram_kind == DiagramKind::Sequence {
        sequence_edit::tidy(tx, diagram)?;
    }
    Ok(node)
}

/// Shows the classifiers `container` (a package or the model) holds directly that `diagram`
/// can show and does not show yet, side by side from `origin`, with their relationships to one
/// another and to what the diagram shows. Returns the new nodes, to be arranged.
pub fn show_contents(
    tx: &mut Tx<'_>,
    diagram: Id,
    container: Id,
    origin: Point,
) -> Result<Vec<Id>> {
    let model = tx.model();
    let kind =
        model.element(diagram)?.kind().as_diagram().ok_or(ModelError::NotADiagram(diagram))?;
    let view = model.view_of(diagram)?;
    let missing: Vec<Id> = model
        .children(container)
        .iter()
        .copied()
        .filter(|&c| {
            model.get(c).is_some_and(|e| e.kind().is_classifier() && can_show(kind, e.kind()))
                && view.presentations_of(c).next().is_none()
        })
        .collect();
    let mut nodes = Vec::new();
    let mut x = origin.x;
    for element in missing {
        let node = show_element(tx, diagram, element, Point::new(x, origin.y))?;
        x += tx
            .model()
            .view_of(diagram)?
            .get(node)
            .and_then(|p| p.bounds())
            .map_or(0.0, |b| b.width)
            + 40.0;
        nodes.push(node);
    }
    Ok(nodes)
}

/// A class drawn anew and named like one that exists, for instance one imported from source
/// code, stands for that one: while `element` is still empty (no members, nothing refers to it,
/// no documentation, shown once and only on `diagram`) and exactly one other class, interface,
/// enumeration or data type of its kind bears its name and is not shown on `diagram` yet,
/// `element` is deleted and the other one shown in its place, with its relationships to what
/// the diagram shows. Returns the node that now shows the existing classifier, if it did.
pub fn adopt_existing(tx: &mut Tx<'_>, diagram: Id, element: Id) -> Result<Option<Id>> {
    let model = tx.model();
    let Some(e) = model.get(element) else { return Ok(None) };
    let name = e.name().trim().to_owned();
    if name.is_empty()
        || !is_class_like(e.kind())
        || !model.children(element).is_empty()
        || !e.data().documentation.trim().is_empty()
        || !model.referrers(element).is_empty()
    {
        return Ok(None);
    }
    let shown: Vec<(Id, Id)> = model
        .views()
        .flat_map(|(d, v)| v.presentations_of(element).map(move |p| (d, p.id)))
        .collect();
    let [(on, presentation)] = shown[..] else { return Ok(None) };
    if on != diagram {
        return Ok(None);
    }
    let view = model.view_of(diagram)?;
    let kind = std::mem::discriminant(e.kind());
    let others: Vec<Id> = model
        .elements()
        .filter(|o| {
            o.id() != element
                && std::mem::discriminant(o.kind()) == kind
                && o.name().trim() == name
                && view.presentations_of(o.id()).next().is_none()
        })
        .map(|o| o.id())
        .take(2)
        .collect();
    let [other] = others[..] else { return Ok(None) };
    let Some(bounds) = view.get(presentation).and_then(|p| p.bounds()) else { return Ok(None) };
    tx.delete(element)?;
    show_element(tx, diagram, other, bounds.origin()).map(Some)
}

/// Whether nodes of this kind contain other nodes drawn inside them: the same kinds whose
/// contents move with them ([`scene::with_contents`](crate::scene::with_contents)).
pub fn is_container(kind: &ElementKind) -> bool {
    matches!(
        kind,
        ElementKind::SystemBoundary
            | ElementKind::Package
            | ElementKind::Partition
            | ElementKind::State(_)
            | ElementKind::Component(_)
            | ElementKind::Artifact(_)
            | ElementKind::Node(_)
    ) || matches!(kind, ElementKind::Instance(p) if p.instance == InstanceKind::Node)
}

/// Adds a node for `element`. System boundaries and partitions go to the back, so they never
/// hide what is drawn inside them. Lifelines line up with the heads of the others.
fn add_node_for(tx: &mut Tx<'_>, diagram: Id, element: Id, bounds: Rect) -> Result<Id> {
    let model = tx.model();
    let kind = model.element(element)?.kind();
    if matches!(kind, ElementKind::Lifeline(_))
        && !crate::communication::is_communication(model, diagram)
    {
        return sequence_edit::add_lifeline(tx, diagram, element, bounds.x, bounds.y);
    }
    // A communication diagram's lifeline is a box, which grows to hold its name.
    if matches!(kind, ElementKind::Lifeline(_)) {
        let (width, height) = crate::communication::NEW_BOX;
        let bounds = Rect::new(bounds.x, bounds.y, width, height);
        return tx.add_node(diagram, Some(element), bounds);
    }
    if matches!(kind, ElementKind::StateInvariant(_) | ElementKind::Termination(_)) {
        return sequence_edit::add_mark(tx, diagram, element, bounds.y);
    }
    if matches!(kind, ElementKind::DurationConstraint(_) | ElementKind::TimeConstraint(_)) {
        return sequence_edit::add_constraint(tx, diagram, element);
    }
    let fragment = matches!(kind, ElementKind::CombinedFragment(_));
    // On composite structure diagrams classes are drawn around their parts: behind them, and
    // keeping the size they are given.
    let structured =
        crate::composite::is_composite(model, diagram) && crate::composite::is_structured(kind);
    let mut presentation = if fragment {
        umlcraft_model::Presentation::fragment(element, bounds)
    } else {
        umlcraft_model::Presentation::node(Some(element), bounds)
    };
    // New class boxes and objects size themselves to their content, as in Astah.
    let object = matches!(kind, ElementKind::Instance(p) if p.instance == InstanceKind::Object);
    let requirement = matches!(
        kind,
        ElementKind::Requirement(_)
            | ElementKind::TestCase(_)
            | ElementKind::ExternalEntity
            | ElementKind::DataStore
    );
    presentation.style.auto_size =
        (crate::scene::is_boxed_classifier(kind) || object || requirement) && !structured;
    if is_container(kind) || fragment || structured {
        let id = presentation.id;
        // In front of the elements it belongs to, wherever it is put: a substate shown in a
        // composite state of the same size, before the layout makes room for it.
        let owners = model.view(diagram).and_then(|view| {
            view.presentations().iter().rposition(|p| {
                p.element.is_some_and(|e| e != element && model.is_ancestor(e, element))
            })
        });
        let index = behind_contents(model, diagram, bounds).max(owners.map_or(0, |i| i + 1));
        tx.apply(umlcraft_model::Op::InsertPresentation { diagram, index, presentation })?;
        Ok(id)
    } else {
        tx.add_presentation(diagram, presentation)
    }
}

/// Where a new container at `bounds` goes in the drawing order: behind what is drawn there
/// already, but in front of the containers drawn around it (a substate in front of its
/// composite state, a nested package in front of the outer one), each of which is larger and
/// holds its centre.
fn behind_contents(model: &Model, diagram: Id, bounds: Rect) -> usize {
    let Some(view) = model.view(diagram) else { return 0 };
    let centre = bounds.center();
    let area = bounds.width * bounds.height;
    view.presentations()
        .iter()
        .rposition(|p| p.bounds().is_some_and(|b| b.contains(centre) && b.width * b.height > area))
        .map_or(0, |i| i + 1)
}

/// Size of a new class or component on a composite structure diagram, with room for parts.
const STRUCTURED_SIZE: Size = Size { width: 320.0, height: 200.0 };

/// The closest element, starting at `start` and walking up the owners, that may own `kind`.
pub fn owner_for(model: &Model, start: Id, kind: &ElementKind) -> Option<Id> {
    let mut current = Some(start);
    while let Some(id) = current {
        let element = model.get(id)?;
        if element.kind().can_own(kind) {
            return Some(id);
        }
        current = element.owner();
    }
    None
}

/// `base` followed by the smallest number ≥ 1 not yet used by a sibling under `owner`.
pub fn unique_name(model: &Model, owner: Id, base: &str) -> String {
    first_free(model, owner, (1..).map(|n| format!("{base}{n}")))
}

/// `base`, or `base2`, `base3` … if a sibling under `owner` is called so.
pub(crate) fn numbered_name(model: &Model, owner: Id, base: &str) -> String {
    let numbered = (2..).map(|n| format!("{base}{n}"));
    first_free(model, owner, std::iter::once(base.to_owned()).chain(numbered))
}

/// The first of the endless `names` that no child of `owner` has.
fn first_free(model: &Model, owner: Id, mut names: impl Iterator<Item = String>) -> String {
    names.find(|name| model.children_named(owner, name).is_empty()).expect("names are unbounded")
}

/// Creates a new element for `tool` and shows it on `diagram` at `origin`.
/// Returns (element, presentation).
pub fn create_node(
    tx: &mut Tx<'_>,
    diagram: Id,
    tool: NodeTool,
    origin: Point,
    base_name: &str,
) -> Result<(Id, Id)> {
    if matches!(tool, NodeTool::CombinedFragment | NodeTool::InteractionUse) {
        return create_fragment(tx, diagram, tool, None, Vec::new(), Some(origin));
    }
    if tool.is_part() || tool.is_port() {
        return crate::composite::create_node(tx, diagram, tool, origin, base_name);
    }
    if matches!(tool, NodeTool::InputPin | NodeTool::OutputPin | NodeTool::ActivityParameter) {
        return crate::activity::create_node(tx, diagram, tool, origin, base_name);
    }
    if matches!(tool, NodeTool::EntryPoint | NodeTool::ExitPoint | NodeTool::StubState) {
        return crate::state_edit::create_node(tx, diagram, tool, origin, base_name);
    }
    if matches!(tool, NodeTool::StateInvariant | NodeTool::Termination) {
        let termination = tool == NodeTool::Termination;
        let model = tx.model();
        let interaction = model.element(diagram)?.owner().ok_or(ModelError::Root)?;
        let name =
            if termination { String::new() } else { unique_name(model, interaction, base_name) };
        return sequence_edit::create_on_lifeline(tx, diagram, termination, origin, &name);
    }
    let kind = tool.element_kind();
    let diagram_owner = tx.model().element(diagram)?.owner().ok_or(ModelError::Root)?;
    let mut bounds = Rect::from_origin_size(origin, tool.default_size());
    // A structured class has room for its parts.
    if crate::composite::is_composite(tx.model(), diagram) && crate::composite::is_structured(&kind)
    {
        bounds.width = bounds.width.max(STRUCTURED_SIZE.width);
        bounds.height = bounds.height.max(STRUCTURED_SIZE.height);
    }
    // By its center, as moved vertices are; never into a submachine state.
    let enclosing = if kind.is_vertex() {
        let model = tx.model();
        let submachine = |s: Id| crate::state_edit::is_submachine(model, s);
        crate::state_edit::vertex_owner_at(model, diagram, bounds.center(), &submachine)
    } else {
        None
    };
    let owner = match enclosing {
        Some(state) => state,
        None => owner_for(tx.model(), diagram_owner, &kind).ok_or_else(|| {
            ModelError::Invalid(format!("no owner for a new {}", kind.type_name()))
        })?,
    };
    let name =
        if tool.is_named() { unique_name(tx.model(), owner, base_name) } else { String::new() };
    let mut data = tool.element_data(name);
    if tool == NodeTool::SubmachineState
        && let ElementKind::State(p) = &mut data.kind
    {
        p.submachine = Some(crate::state_edit::submachine_for(tx, diagram)?);
    }
    let element = tx.create(owner, data)?;
    let node = add_node_for(tx, diagram, element, bounds)?;
    // Robustness classes are drawn as their icon, as Astah makes them.
    if tool.iconic() {
        tx.update_presentation(diagram, node, |p| p.style.iconic = true)?;
    }
    // A note on a sequence diagram: the frame grows around it.
    if is_sequence(tx.model(), diagram) {
        sequence_edit::tidy(tx, diagram)?;
    }
    Ok((element, node))
}

fn is_sequence(model: &Model, diagram: Id) -> bool {
    model.diagram_kind(diagram) == Some(DiagramKind::Sequence)
}

/// Connects two presentations of `diagram` with `tool`. Creates the relationship element in the
/// namespace of the source element and returns the new edge presentation.
pub fn connect(tx: &mut Tx<'_>, diagram: Id, tool: EdgeTool, source: Id, target: Id) -> Result<Id> {
    connect_as(tx, diagram, tool, source, target, true)
}

/// [`connect`], also where UML does not allow the line but the model can hold it: an
/// association between two actors or two use cases, as drawn for an exercise in finding
/// mistakes.
pub fn connect_anyway(
    tx: &mut Tx<'_>,
    diagram: Id,
    tool: EdgeTool,
    source: Id,
    target: Id,
) -> Result<Id> {
    connect_as(tx, diagram, tool, source, target, false)
}

fn connect_as(
    tx: &mut Tx<'_>,
    diagram: Id,
    tool: EdgeTool,
    source: Id,
    target: Id,
    uml: bool,
) -> Result<Id> {
    if let Some(sort) = tool.message_sort()
        && crate::communication::is_communication(tx.model(), diagram)
    {
        return crate::communication::connect_message(tx, diagram, sort, source, target);
    }
    if tool.message_sort().is_some() {
        return connect_message(tx, diagram, tool, source, target, None);
    }
    if matches!(tool, EdgeTool::Connector | EdgeTool::Binding) {
        let binding = tool == EdgeTool::Binding;
        return crate::composite::connect(tx, diagram, source, target, binding);
    }
    if tool == EdgeTool::ErLine {
        return crate::er::connect(tx, diagram, source, target);
    }
    if let Some(line) = crate::er::IeLine::of(tool) {
        return crate::er::relate(tx, diagram, line, source, target);
    }
    if tool == EdgeTool::Containment {
        return contain(tx, diagram, source, target);
    }
    if matches!(tool, EdgeTool::DurationConstraint | EdgeTool::TimeConstraint) {
        if (source == target) != (tool == EdgeTool::TimeConstraint) {
            return Err(ModelError::Refused(Refusal::NotOnMessage));
        }
        return sequence_edit::constrain(tx, diagram, source, target);
    }
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let (s, t) = (element_of(view, source)?, element_of(view, target)?);
    let (sk, tk) = (model.element(s)?.kind(), model.element(t)?.kind());
    // Only associations and transitions may loop back to the same node; they get a loop of
    // waypoints.
    let self_loop = source == target;
    let may_loop = matches!(
        tool,
        EdgeTool::Association | EdgeTool::AssociationClass | EdgeTool::Link | EdgeTool::Transition
    );
    let holds = tool == EdgeTool::Association && sk.is_classifier() && tk.is_classifier();
    let accepted = tool.accepts(sk, tk, s == t) || (!uml && holds);
    if (self_loop && !may_loop) || !accepted {
        let (tool, from, to) = (tool.key(), sk.type_name(), tk.type_name());
        return Err(ModelError::Refused(umlcraft_model::Refusal::CannotConnect { tool, from, to }));
    }

    match tool.element_kind(s, t) {
        Some(kind) => {
            let owner = relationship_owner(model, s, &kind)?;
            let waypoints = match view.get(source).and_then(|p| p.bounds()) {
                Some(bounds) if self_loop => {
                    let slot = crate::scene::loop_slot_on(view, source, bounds);
                    crate::scene::self_loop_at(bounds, slot)
                }
                _ => Vec::new(),
            };
            // A constraint between associations is mostly an exclusive or.
            let name = if tool == EdgeTool::Constraint { CONSTRAINT_NAME } else { "" };
            let mut data = ElementData::new(name, kind);
            let stereotype = match tool {
                EdgeTool::Requirement(r) => Some(r.stereotype()),
                EdgeTool::ContinuousFlow => Some(crate::sysml::CONTINUOUS),
                EdgeTool::DiscreteFlow => Some(crate::sysml::DISCRETE),
                _ => None,
            };
            data.stereotypes.extend(stereotype.map(String::from));
            let element = tx.create(owner, data)?;
            let edge = tx.add_edge(diagram, Some(element), source, target, waypoints)?;
            if tool == EdgeTool::AssociationClass {
                let owner = tx.model().element(element)?.owner().unwrap_or(owner);
                let name = unique_name(tx.model(), owner, ASSOCIATION_CLASS_NAME);
                make_association_class(tx, diagram, edge, &name)?;
            }
            Ok(edge)
        }
        None => {
            // Note anchor: the comment annotates the other element.
            let (note, other) = if matches!(sk, ElementKind::Comment(_)) { (s, t) } else { (t, s) };
            tx.update(note, |data| {
                if let ElementKind::Comment(p) = &mut data.kind
                    && !p.annotated.contains(&other)
                {
                    p.annotated.push(other);
                }
            })?;
            tx.add_edge(diagram, None, source, target, Vec::new())
        }
    }
}

/// Draws a containment line from the requirement (or test case) at `source` to the one at
/// `target`, which becomes its child. Lines showing the target's old containment, on any
/// diagram, go: they no longer say what the model does.
fn contain(tx: &mut Tx<'_>, diagram: Id, source: Id, target: Id) -> Result<Id> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let (s, t) = (element_of(view, source)?, element_of(view, target)?);
    let (sk, tk) = (model.element(s)?.kind(), model.element(t)?.kind());
    if !EdgeTool::Containment.accepts(sk, tk, s == t) || model.is_ancestor(t, s) {
        let (tool, from, to) = (EdgeTool::Containment.key(), sk.type_name(), tk.type_name());
        return Err(ModelError::Refused(Refusal::CannotConnect { tool, from, to }));
    }
    if model.element(t)?.owner() != Some(s) {
        let old: Vec<(Id, Id)> = model
            .shown_on(t)
            .into_iter()
            .filter(|&(d, p)| model.view(d).and_then(|v| v.get(p)).is_some_and(|p| p.is_edge()))
            .collect();
        for (d, p) in old {
            tx.remove_presentation(d, p)?;
        }
        let index = tx.model().children(s).len();
        tx.move_element(t, s, index)?;
    }
    tx.add_edge(diagram, Some(t), source, target, Vec::new())
}

/// The constraint a new constraint between associations states.
const CONSTRAINT_NAME: &str = "xor";

/// The name a new association class gets before a number, as in Astah ("AssociationClass0").
const ASSOCIATION_CLASS_NAME: &str = "AssociationClass";

/// Turns the association that the edge `edge` of `diagram` shows into an association class
/// (Astah's "Convert to association class"): a new class named `name` beside the association,
/// shown below the middle of the line, which the drawing joins to it with a dashed line.
/// Returns the class and its node.
pub fn make_association_class(
    tx: &mut Tx<'_>,
    diagram: Id,
    edge: Id,
    name: &str,
) -> Result<(Id, Id)> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let presentation = view.get(edge).ok_or(ModelError::NotFound(edge))?;
    let association = presentation.element.ok_or(ModelError::NotFound(edge))?;
    let ElementKind::Association(a) = model.element(association)?.kind() else {
        return Err(ModelError::Invalid(format!("{association} is no association")));
    };
    if a.class.is_some() {
        return Err(ModelError::Refused(umlcraft_model::Refusal::HasAssociationClass));
    }
    let Shape::Edge { source, target, waypoints, .. } = &presentation.shape else {
        return Err(ModelError::Invalid(format!("{edge} is no edge")));
    };
    let center = |id: &Id| view.get(*id).and_then(|p| p.bounds()).map(|b| b.center());
    let (Some(a), Some(b)) = (center(source), center(target)) else {
        return Err(ModelError::Invalid("the line's ends are not on the diagram".into()));
    };
    // The middle of the line through its waypoints, roughly where the dashed line will end.
    let mut points = vec![a];
    points.extend(waypoints.iter().copied());
    points.push(b);
    let middle = points[points.len() / 2 - usize::from(points.len() % 2 == 0)];
    let next = points[points.len() / 2];
    let middle = Point::new((middle.x + next.x) / 2.0, (middle.y + next.y) / 2.0);
    let owner = model.element(association)?.owner().ok_or(ModelError::Root)?;
    let owner = owner_for(model, owner, &ElementKind::class()).ok_or(ModelError::Root)?;
    let class = tx.create(owner, ElementData::new(name, ElementKind::class()))?;
    tx.update(association, |data| {
        if let ElementKind::Association(a) = &mut data.kind {
            a.class = Some(class);
        }
    })?;
    let size = NodeTool::Class.default_size();
    let origin = Point::new(middle.x - size.width / 2.0, middle.y + 50.0);
    let node = add_node_for(tx, diagram, class, Rect::from_origin_size(origin, size))?;
    Ok((class, node))
}

/// The relationships "Change kind" turns into each other.
const RELATIONSHIP_TOOLS: [EdgeTool; 4] =
    [EdgeTool::Association, EdgeTool::Generalization, EdgeTool::Realization, EdgeTool::Dependency];

/// Which of [`RELATIONSHIP_TOOLS`] makes an element of `kind`.
fn relationship_tool(kind: &ElementKind) -> Option<EdgeTool> {
    match kind {
        ElementKind::Association(_) => Some(EdgeTool::Association),
        ElementKind::Generalization(_) => Some(EdgeTool::Generalization),
        ElementKind::Realization(_) => Some(EdgeTool::Realization),
        ElementKind::Dependency(_) => Some(EdgeTool::Dependency),
        _ => None,
    }
}

/// Turns the relationship the edge `edge` of `diagram` shows into one made by `tool`, between
/// the same elements: the line's source becomes the first end, the specific element or the
/// client. The new element keeps what the old one says besides its kind and takes its place on
/// every diagram, where the line keeps its route and labels; the old one is deleted. Returns
/// the new element.
pub fn change_relationship(tx: &mut Tx<'_>, diagram: Id, edge: Id, tool: EdgeTool) -> Result<Id> {
    let model = tx.model();
    let (old, s, t) = relationship_ends(model, diagram, edge)?;
    let element = model.element(old)?;
    if relationship_tool(element.kind()) == Some(tool) {
        return Ok(old);
    }
    let kind = tool.element_kind(s, t).filter(|_| may_become(model, s, t, tool));
    let Some(kind) = kind else {
        return Err(cannot_connect(tool, model.element(s)?.kind(), model.element(t)?.kind()));
    };
    let owner = relationship_owner(model, s, &kind)?;
    // Name, documentation, stereotypes and tagged values stay; «bind» belongs to a dependency.
    let mut data = ElementData { kind, ..element.data().clone() };
    if tool != EdgeTool::Dependency {
        data.stereotypes.retain(|s| s != "bind");
    }
    let shown = model.shown_on(old);
    let new = tx.create(owner, data)?;
    for (diagram, presentation) in shown {
        tx.update_presentation(diagram, presentation, |p| p.element = Some(new))?;
    }
    // What refers to the old element without depending on it (a note annotating it, whose
    // anchor stays drawn) refers to the new one, where it may.
    let model = tx.model();
    let new_kind = model.element(new)?.kind().clone();
    let mut roles: indexmap::IndexMap<Id, Vec<umlcraft_model::RefRole>> = indexmap::IndexMap::new();
    for (referrer, role) in model.referrers(old) {
        if referrer != old && referrer != new && !model.is_ancestor(old, referrer) {
            roles.entry(referrer).or_default().push(role);
        }
    }
    let map = std::collections::HashMap::from([(old, new)]);
    for (referrer, roles) in roles {
        if roles.iter().all(|r| !r.is_strong() && r.accepts(&new_kind)) {
            tx.update(referrer, |data| data.kind.remap(&map))?;
        }
    }
    tx.delete(old)?;
    Ok(new)
}

/// What the edge `edge` of `diagram` is for "Change kind": the relationship it shows, and for
/// each of [`RELATIONSHIP_TOOLS`] whether it may become one of those. `None` for other edges.
pub fn relationship_kinds(
    model: &Model,
    diagram: Id,
    edge: Id,
) -> Option<(EdgeTool, Vec<(EdgeTool, bool)>)> {
    let (element, s, t) = relationship_ends(model, diagram, edge).ok()?;
    // The relations of requirements are what they are; Change kind does not apply.
    if RequirementRelation::of(&model.get(element)?.data().stereotypes).is_some() {
        return None;
    }
    let current = relationship_tool(model.get(element)?.kind())?;
    let kinds = RELATIONSHIP_TOOLS.iter().map(|&tool| (tool, may_become(model, s, t, tool)));
    Some((current, kinds.collect()))
}

/// The element an edge shows, with the elements at its source and its target.
fn relationship_ends(model: &Model, diagram: Id, edge: Id) -> Result<(Id, Id, Id)> {
    let view = model.view_of(diagram)?;
    let presentation = view.get(edge).ok_or(ModelError::NotFound(edge))?;
    let element = presentation.element.ok_or(ModelError::NotFound(edge))?;
    let Shape::Edge { source, target, .. } = &presentation.shape else {
        return Err(ModelError::Invalid(format!("{edge} is no edge")));
    };
    Ok((element, element_of(view, *source)?, element_of(view, *target)?))
}

/// The element the presentation `presentation` of `view` shows.
pub(crate) fn element_of(view: &View, presentation: Id) -> Result<Id> {
    view.get(presentation).and_then(|p| p.element).ok_or(ModelError::NotFound(presentation))
}

/// The owner of a new relationship of `kind` from `source`: the closest one up from the
/// source's owner (or the root) that may own it.
fn relationship_owner(model: &Model, source: Id, kind: &ElementKind) -> Result<Id> {
    let start = model.element(source)?.owner().unwrap_or(model.root());
    owner_for(model, start, kind)
        .ok_or_else(|| ModelError::Invalid(format!("no owner for {}", kind.type_name())))
}

/// The error for a line `tool` cannot draw from an element of kind `from` to one of `to`.
fn cannot_connect(tool: EdgeTool, from: &ElementKind, to: &ElementKind) -> ModelError {
    ModelError::Invalid(format!(
        "{} cannot connect {} to {}",
        tool.key(),
        from.type_name(),
        to.type_name()
    ))
}

/// Whether a relationship from `source` to `target` may be one that `tool` makes; only
/// associations loop.
fn may_become(model: &Model, source: Id, target: Id, tool: EdgeTool) -> bool {
    let (Some(s), Some(t)) = (model.get(source), model.get(target)) else { return false };
    let loops = source == target && tool != EdgeTool::Association;
    RELATIONSHIP_TOOLS.contains(&tool)
        && !loops
        && tool.accepts(s.kind(), t.kind(), source == target)
}

/// Owner, index and height for something new in the sequence diagram's interaction: `slot`,
/// or else after everything and below it.
fn slot_or_end(model: &Model, diagram: Id, slot: Option<Slot>) -> Result<(Id, usize, f32)> {
    match slot {
        Some(slot) => Ok((slot.owner, slot.index, slot.y)),
        None => {
            let interaction = model.element(diagram)?.owner().ok_or(ModelError::Root)?;
            let y = sequence_edit::next_y(model, diagram);
            Ok((interaction, model.children(interaction).len(), y))
        }
    }
}

/// Draws a message from one lifeline of a sequence diagram to another (or the same) at the
/// height of `slot`, or below everything. An activation bar stands for its lifeline. Returns
/// the new message presentation.
pub fn connect_message(
    tx: &mut Tx<'_>,
    diagram: Id,
    tool: EdgeTool,
    source: Id,
    target: Id,
    slot: Option<Slot>,
) -> Result<Id> {
    connect_message_toward(tx, diagram, tool, source, target, slot, None)
}

/// [`connect_message`], where one end may also be the diagram's frame: a message from the
/// frame comes in as a found message, one to it goes out as a lost message, with its open end
/// on the frame's border, on the side of `toward` (where the line was dropped), else on the
/// side nearer to the lifeline.
pub fn connect_message_toward(
    tx: &mut Tx<'_>,
    diagram: Id,
    tool: EdgeTool,
    source: Id,
    target: Id,
    slot: Option<Slot>,
    toward: Option<f32>,
) -> Result<Id> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let (source, target) = (lifeline_of(model, view, source), lifeline_of(model, view, target));
    let is_frame = |p: Id| view.get(p).is_some_and(|pr| pr.element == Some(diagram));
    match (is_frame(source), is_frame(target)) {
        (false, true) => {
            return gate_message(tx, diagram, tool, source, MessageGate::Lost, slot, toward);
        }
        (true, false) => {
            return gate_message(tx, diagram, tool, target, MessageGate::Found, slot, toward);
        }
        _ => {}
    }
    let (s, t) = (element_of(view, source)?, element_of(view, target)?);
    let (sk, tk) = (model.element(s)?.kind(), model.element(t)?.kind());
    let kind = tool
        .element_kind(s, t)
        .filter(|_| tool.accepts(sk, tk, s == t))
        .ok_or_else(|| cannot_connect(tool, sk, tk))?;
    let (owner, index, y) = slot_or_end(model, diagram, slot)?;
    // Added below everything: sent from the call the sender is busy with, if any.
    let sends = !matches!(tool, EdgeTool::Reply | EdgeTool::FoundMessage);
    if slot.is_none() && sends {
        sequence_edit::continue_open_bar(tx, diagram, source, y)?;
    }
    let message = tx.create_at(owner, index, ElementData::new("", kind))?;
    sequence_edit::add_message(tx, diagram, message, source, target, y)
}

/// A found or lost message (`gate`) of `tool`'s sort on the lifeline presentation `lane`,
/// with its open end on the frame's border, on the side of `toward` if given.
fn gate_message(
    tx: &mut Tx<'_>,
    diagram: Id,
    tool: EdgeTool,
    lane: Id,
    gate: MessageGate,
    slot: Option<Slot>,
    toward: Option<f32>,
) -> Result<Id> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let lifeline = element_of(view, lane)?;
    let (lk, fk) = (model.element(lifeline)?.kind(), model.element(diagram)?.kind());
    let (from, to) = if gate == MessageGate::Lost { (lk, fk) } else { (fk, lk) };
    let sort = tool
        .message_sort()
        .filter(|_| matches!(tool, EdgeTool::Message | EdgeTool::AsyncMessage | EdgeTool::Reply))
        .filter(|_| tool.accepts(from, to, false))
        .ok_or_else(|| cannot_connect(tool, from, to))?;
    let mut kind = ElementKind::message(sort, lifeline, lifeline);
    if let ElementKind::Message(p) = &mut kind {
        p.gate = gate;
    }
    let (owner, index, y) = slot_or_end(model, diagram, slot)?;
    if slot.is_none() && gate == MessageGate::Lost && sort != MessageSort::Reply {
        sequence_edit::continue_open_bar(tx, diagram, lane, y)?;
    }
    let message = tx.create_at(owner, index, ElementData::new("", kind))?;
    let presentation = sequence_edit::add_message(tx, diagram, message, lane, lane, y)?;
    // On the frame's border, as it is now that the message is in.
    let view = tx.model().view_of(diagram)?;
    let frame = view.presentations().iter().find(|p| p.element == Some(diagram));
    let center = match view.get(lane).map(|p| &p.shape) {
        Some(Shape::Lifeline { head, .. }) => head.center().x,
        _ => return Ok(presentation),
    };
    if let Some(frame) = frame.and_then(|f| f.bounds()) {
        let left = toward.map_or(center - frame.x < frame.right() - center, |x| x < center);
        let x = if left { frame.x } else { frame.right() };
        sequence_edit::set_gate(tx, diagram, presentation, x)?;
    }
    Ok(presentation)
}

/// The lifeline an activation bar `presentation` lies on, else `presentation` itself.
pub fn lifeline_of(model: &Model, view: &View, presentation: Id) -> Id {
    let Some(p) = view.get(presentation) else { return presentation };
    if let Shape::Activation { lifeline, .. } = p.shape {
        return lifeline;
    }
    // So do a state invariant and a termination drawn on it.
    match p.element.and_then(|e| model.get(e)).map(|e| e.kind()) {
        Some(
            ElementKind::StateInvariant(StateInvariantProps { lifeline })
            | ElementKind::Termination(TerminationProps { lifeline }),
        ) => sequence_edit::lane_of(view, *lifeline).unwrap_or(presentation),
        _ => presentation,
    }
}

/// Puts a new combined fragment with one empty operand, or an interaction use (`tool`), at the
/// height of `slot`, else at `origin`, else below everything, covering the lifelines `covered`.
/// Returns (element, node).
pub fn create_fragment(
    tx: &mut Tx<'_>,
    diagram: Id,
    tool: NodeTool,
    slot: Option<Slot>,
    covered: Vec<Id>,
    origin: Option<Point>,
) -> Result<(Id, Id)> {
    let (owner, index, below) = slot_or_end(tx.model(), diagram, slot)?;
    let y = match (slot, origin) {
        (None, Some(origin)) => origin.y,
        _ => below,
    };
    let kind = if tool == NodeTool::InteractionUse {
        ElementKind::InteractionUse(InteractionUseProps {
            covered: covered.clone(),
            ..Default::default()
        })
    } else {
        ElementKind::CombinedFragment(CombinedFragmentProps {
            operator: InteractionOperator::Opt,
            covered: covered.clone(),
        })
    };
    let fragment = tx.create_at(owner, index, ElementData::new("", kind))?;
    if tool != NodeTool::InteractionUse {
        let operand = ElementKind::InteractionOperand(InteractionOperandProps::default());
        tx.create(fragment, ElementData::new("", operand))?;
    }
    let node = sequence_edit::add_fragment(tx, diagram, fragment, &covered, y)?;
    Ok((fragment, node))
}

/// Adds an empty operand at the end of `fragment`, with room for it in its frames.
pub fn add_operand(tx: &mut Tx<'_>, fragment: Id) -> Result<Id> {
    let operand = ElementKind::InteractionOperand(InteractionOperandProps::default());
    let id = tx.create(fragment, ElementData::new("", operand))?;
    sequence_edit::add_operand_space(tx, fragment)?;
    Ok(id)
}

/// Gives `fragment` a second operand guarded `else` when it has become an `alt` with a single
/// operand, since an alternative comes with its other case. Returns the new operand.
pub fn add_else(tx: &mut Tx<'_>, fragment: Id) -> Result<Option<Id>> {
    let model = tx.model();
    let alt = matches!(
        model.element(fragment)?.kind(),
        ElementKind::CombinedFragment(p) if p.operator == InteractionOperator::Alt
    );
    if !alt || operands(model, fragment).len() != 1 {
        return Ok(None);
    }
    let operand = add_operand(tx, fragment)?;
    tx.update(operand, |d| {
        if let ElementKind::InteractionOperand(p) = &mut d.kind {
            p.guard = "else".into();
        }
    })?;
    Ok(Some(operand))
}

/// The operands of `fragment`, in order.
pub(crate) fn operands(model: &Model, fragment: Id) -> Vec<Id> {
    model
        .children(fragment)
        .iter()
        .copied()
        .filter(|&c| {
            matches!(model.get(c).map(|e| e.kind()), Some(ElementKind::InteractionOperand(_)))
        })
        .collect()
}

/// Makes `class` bind the template and arguments of `binding` (`Pair<int,Holder>`), or nothing
/// with `None`. The class keeps one «bind» dependency on its template, drawn on `diagram` where
/// that shows both; dependencies on a former template go.
pub fn set_binding(
    tx: &mut Tx<'_>,
    diagram: Option<Id>,
    class: Id,
    binding: Option<TypeRef>,
) -> Result<()> {
    let template = match &binding {
        None => None,
        Some(TypeRef::Expr(e)) => match e.base {
            TypeRef::Element(t) if tx.model().get(t).is_some_and(|t| t.kind().is_classifier()) => {
                Some(t)
            }
            _ => None,
        },
        Some(_) => None,
    };
    if binding.is_some() && template.is_none() {
        return Err(ModelError::Refused(umlcraft_model::Refusal::BindingWithoutTemplate));
    }
    tx.update(class, |data| {
        if let ElementKind::Class(p) = &mut data.kind {
            p.binding = binding;
        }
    })?;
    let binds: Vec<(Id, Id)> = tx
        .model()
        .elements()
        .filter_map(|e| match e.kind() {
            ElementKind::Dependency(d)
                if d.client == class && e.data().stereotypes.iter().any(|s| s == "bind") =>
            {
                Some((e.id(), d.supplier))
            }
            _ => None,
        })
        .collect();
    let stale: Vec<Id> =
        binds.iter().filter(|&&(_, s)| Some(s) != template).map(|&(id, _)| id).collect();
    if !stale.is_empty() {
        tx.delete_many(&stale)?;
    }
    let Some(template) = template else { return Ok(()) };
    let dependency = match binds.iter().find(|&&(_, s)| s == template) {
        Some(&(id, _)) => id,
        None => {
            let kind = ElementKind::Dependency(DirectedProps { client: class, supplier: template });
            let start = tx.model().element(class)?.owner().unwrap_or(tx.model().root());
            let owner = owner_for(tx.model(), start, &kind).unwrap_or(tx.model().root());
            let mut data = ElementData::new("", kind);
            data.stereotypes = vec!["bind".into()];
            tx.create(owner, data)?
        }
    };
    let Some(diagram) = diagram else { return Ok(()) };
    let Some(view) = tx.model().view(diagram) else { return Ok(()) };
    let node_of =
        |e: Id| view.presentations().iter().find(|p| p.element == Some(e) && !p.is_edge());
    let drawn = view.presentations().iter().any(|p| p.element == Some(dependency));
    if let (Some(from), Some(to), false) = (node_of(class), node_of(template), drawn) {
        let (from, to) = (from.id, to.id);
        tx.add_edge(diagram, Some(dependency), from, to, Vec::new())?;
    }
    Ok(())
}

/// Puts the messages and fragments `items` into a new combined fragment, together with
/// everything between them. They must all be in the same interaction or operand.
/// Returns (fragment, node).
pub fn wrap_in_fragment(tx: &mut Tx<'_>, diagram: Id, items: &[Id]) -> Result<(Id, Id)> {
    wrap_in_guarded_fragment(tx, diagram, items, false)
}

/// Room between the guard below a fragment's tab and the label of a message right below it.
const GUARD_ROOM: f32 = 10.0;

/// [`wrap_in_fragment`]; with `guard`, a message at the top keeps its label below the guard
/// that will stand below the tab.
pub fn wrap_in_guarded_fragment(
    tx: &mut Tx<'_>,
    diagram: Id,
    items: &[Id],
    guard: bool,
) -> Result<(Id, Id)> {
    let model = tx.model();
    let invalid = |msg: &str| ModelError::Invalid(msg.to_owned());
    let mut owners = items.iter().map(|&i| model.element(i).map(|e| e.owner()));
    let owner = owners.next().ok_or_else(|| invalid("nothing to put into a fragment"))??;
    if owners.any(|o| o.ok().flatten() != owner) {
        return Err(invalid("only messages at the same level can go into one fragment"));
    }
    let owner = owner.ok_or(ModelError::Root)?;
    let children = model.children(owner);
    let positions: Vec<usize> =
        items.iter().filter_map(|i| children.iter().position(|c| c == i)).collect();
    let (Some(&first), Some(&last)) = (positions.iter().min(), positions.iter().max()) else {
        return Err(invalid("nothing to put into a fragment"));
    };
    // Of the items of the sequence: not lifelines, notes and the like.
    let in_sequence = |c: &&Id| {
        model.get(**c).is_some_and(|e| {
            matches!(
                e.kind(),
                ElementKind::Message(_)
                    | ElementKind::CombinedFragment(_)
                    | ElementKind::InteractionUse(_)
            )
        })
    };
    let moved: Vec<Id> = children[first..=last].iter().filter(in_sequence).copied().collect();
    if moved.is_empty() {
        return Err(invalid("only messages and fragments can go into a fragment"));
    }
    // The frame goes around what the items span on the diagram; the order then puts them into
    // its operand.
    let (top, bottom, lifelines) = sequence_edit::extent(tx.model(), diagram, &moved);
    // A message at the top keeps its label below the tab.
    let topmost = tx.model().view(diagram).and_then(|view| {
        view.presentations()
            .iter()
            .find_map(|p| match p.shape {
                Shape::Message { y, .. } if moved.iter().any(|&m| p.element == Some(m)) => Some(y),
                _ => None,
            })
            .filter(|&y| (y - top).abs() < 0.5)
    });
    let room = if guard { GUARD_ROOM } else { 0.0 };
    let label = if topmost.is_some() { sequence::LABEL_ABOVE + room } else { 0.0 };
    // ...as far as the item before it leaves room: a frame reaching into that would take it in.
    let view = model.view_of(diagram)?;
    let bottom_of = |item: Id| {
        view.presentations_of(item).find_map(|p| match p.shape {
            Shape::Message { .. } => sequence_edit::message_bottom(model, diagram, item),
            Shape::Fragment { bounds, .. } | Shape::Node { bounds, .. } => Some(bounds.bottom()),
            _ => None,
        })
    };
    // The top of an item, and how much room it needs above it: a message's label.
    let top_of = |item: Id| {
        view.presentations_of(item).find_map(|p| match p.shape {
            Shape::Message { y, .. } => Some((y, sequence::LABEL_ABOVE)),
            Shape::Fragment { bounds, .. } | Shape::Node { bounds, .. } => Some((bounds.y, 0.0)),
            _ => None,
        })
    };
    // In an operand, the first item keeps below the fragment's tab or the operand's line, as
    // a frame wrapped around another one does.
    let operand_top = || {
        let fragment = model.get(owner)?.owner()?;
        let k = operands(model, fragment).iter().position(|&o| o == owner)?;
        view.presentations_of(fragment).find_map(|p| match &p.shape {
            Shape::Fragment { bounds, .. } if k == 0 => Some(bounds.y + sequence::TAB_HEIGHT),
            Shape::Fragment { bounds, separators, .. } => {
                separators.get(k - 1).map(|s| bounds.y + s)
            }
            _ => None,
        })
    };
    // With nothing before the items, the frame keeps below the heads of the lifelines it
    // covers instead of reaching over them.
    let floor = children[..first]
        .iter()
        .rev()
        .filter(in_sequence)
        .find_map(|&c| bottom_of(c))
        .or_else(operand_top)
        .or_else(|| sequence_edit::heads_bottom(model, diagram, &lifelines, top));
    let ceiling = children[last + 1..].iter().filter(in_sequence).find_map(|&c| top_of(c));
    // Where the item before leaves no room for the frame's tab, the items and what follows
    // them go down; so does what follows where the frame would reach into it.
    let (mut top, mut bottom) = (top, bottom);
    let wanted = top - sequence::TAB_HEIGHT - 10.0 - label;
    let mut shift = 0.0;
    if let Some(floor) = floor.filter(|&f| f + 10.0 > wanted) {
        shift = floor + 10.0 - wanted;
        sequence_edit::make_room(tx, diagram, top - 0.5, shift)?;
        (top, bottom) = (top + shift, bottom + shift);
    }
    if let Some((next, room)) = ceiling {
        let (next, least) = (next + shift, bottom + 30.0 + room);
        if next < least {
            sequence_edit::make_room(tx, diagram, next - 0.5, least - next)?;
        }
    }
    // A bar that starts among the items and runs on below them ends with them, so that the
    // frame does not grow over what follows.
    sequence_edit::split_bars_below(tx, diagram, &lifelines, top, bottom)?;
    let y = top - sequence::TAB_HEIGHT - 10.0 - label;
    let slot = Slot { y, owner, index: first };
    let (fragment, node) =
        create_fragment(tx, diagram, NodeTool::CombinedFragment, Some(slot), lifelines, None)?;
    tx.update_presentation(diagram, node, |p| {
        if let umlcraft_model::Shape::Fragment { bounds, .. } = &mut p.shape {
            bounds.height = bounds.height.max(bottom + 20.0 - bounds.y);
        }
    })?;
    sequence_edit::tidy(tx, diagram)?;
    Ok((fragment, node))
}

/// Moves a message or fragment to the height of `slot`, e.g. while dragging it up or down.
pub fn move_to_slot(tx: &mut Tx<'_>, item: Id, slot: Slot) -> Result<()> {
    let diagrams: Vec<Id> = tx
        .model()
        .views()
        .filter(|(_, view)| view.presentations_of(item).next().is_some())
        .map(|(diagram, _)| diagram)
        .collect();
    for diagram in diagrams {
        sequence_edit::move_item(tx, diagram, item, slot.y)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use umlcraft_model::Shape;
    use umlcraft_model::sample::order_system;

    #[test]
    fn a_package_shows_its_classes_with_their_relationships_arranged() {
        let (mut doc, ids) = order_system();
        let d = doc
            .edit("diagram", |tx| {
                tx.create(
                    ids.domain,
                    ElementData::new("all", ElementKind::diagram(DiagramKind::Class)),
                )
            })
            .unwrap();
        let measure = crate::scene::ApproxMeasure;
        let nodes = doc
            .edit("show", |tx| {
                let nodes = show_contents(tx, d, ids.domain, Point::new(40.0, 40.0))?;
                let down = crate::layout::Direction::Down;
                crate::layout::arrange(tx, d, Some(&nodes), down, &measure)?;
                Ok(nodes)
            })
            .unwrap();
        let model = doc.model();
        let view = model.view(d).unwrap();
        let shown: Vec<Id> = nodes.iter().filter_map(|&n| view.get(n)?.element).collect();
        for class in [ids.customer, ids.order, ids.premium] {
            assert!(shown.contains(&class));
        }
        // The association and the generalization among them come along.
        for relationship in [ids.order_customer, ids.premium_generalization] {
            assert!(view.presentations_of(relationship).next().is_some());
        }
        // Arranged: no two boxes overlap.
        let rects: Vec<Rect> = nodes.iter().filter_map(|&n| view.get(n)?.bounds()).collect();
        for (i, a) in rects.iter().enumerate() {
            assert!(rects[i + 1..].iter().all(|b| !a.intersects(b)), "{rects:?}");
        }
        model.check().unwrap();
        // Shown again, nothing is missing.
        let again = doc
            .edit("show", |tx| show_contents(tx, d, ids.domain, Point::new(40.0, 400.0)))
            .unwrap();
        assert!(again.is_empty());
    }

    #[test]
    fn a_new_class_named_like_an_existing_one_shows_that_one() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let invoice = doc
            .edit("import", |tx| {
                let invoice =
                    tx.create(ids.domain, ElementData::new("Invoice", ElementKind::class()))?;
                tx.create(invoice, ElementData::new("total", ElementKind::attribute(None)))?;
                Ok(invoice)
            })
            .unwrap();
        let at = Point::new(500.0, 400.0);
        let (fresh, _) =
            doc.edit("draw", |tx| create_node(tx, d, NodeTool::Class, at, "Class")).unwrap();
        let node = doc
            .edit("name", |tx| {
                tx.update(fresh, |e| e.name = "Invoice".into())?;
                adopt_existing(tx, d, fresh)
            })
            .unwrap()
            .expect("shows the existing class");
        let model = doc.model();
        assert!(model.get(fresh).is_none());
        let p = model.view(d).unwrap().get(node).unwrap();
        assert_eq!(p.element, Some(invoice));
        assert_eq!(p.bounds().unwrap().origin(), at);
        model.check().unwrap();

        // A class with members of its own, or a name nothing else bears, stays.
        let (kept, _) =
            doc.edit("draw", |tx| create_node(tx, d, NodeTool::Class, at, "Class")).unwrap();
        let adopted = doc
            .edit("name", |tx| {
                tx.create(kept, ElementData::new("id", ElementKind::attribute(None)))?;
                tx.update(kept, |e| e.name = "Customer".into())?;
                adopt_existing(tx, d, kept)
            })
            .unwrap();
        assert_eq!(adopted, None);
        let adopted = doc
            .edit("name", |tx| {
                tx.update(kept, |e| e.name = "Nothing like it".into())?;
                adopt_existing(tx, d, kept)
            })
            .unwrap();
        assert_eq!(adopted, None);
        assert!(doc.model().get(kept).is_some());
    }

    #[test]
    fn an_alt_gets_its_else_once() {
        let (mut doc, ids) = order_system();
        let d = ids.sequence_diagram;
        let operands = |model: &Model, f: Id| -> Vec<String> {
            model
                .children(f)
                .iter()
                .filter_map(|&c| match model.get(c)?.kind() {
                    ElementKind::InteractionOperand(p) => Some(p.guard.clone()),
                    _ => None,
                })
                .collect()
        };
        let (fragment, _) = doc
            .edit("fragment", |tx| {
                create_fragment(tx, d, NodeTool::CombinedFragment, None, Vec::new(), None)
            })
            .unwrap();
        // An opt stays as it is.
        doc.edit("else", |tx| add_else(tx, fragment)).unwrap();
        assert_eq!(operands(doc.model(), fragment), [""]);
        doc.edit("alt", |tx| {
            tx.update(fragment, |data| {
                if let ElementKind::CombinedFragment(p) = &mut data.kind {
                    p.operator = InteractionOperator::Alt;
                }
            })?;
            add_else(tx, fragment)
        })
        .unwrap();
        assert_eq!(operands(doc.model(), fragment), ["", "else"]);
        // Two operands are enough.
        doc.edit("else", |tx| add_else(tx, fragment)).unwrap();
        assert_eq!(operands(doc.model(), fragment), ["", "else"]);
    }

    #[test]
    fn bindings_keep_one_bind_line() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let at = |x| Point::new(x, 400.0);
        let (class, templates) = doc
            .edit("classes", |tx| {
                let mut templates = Vec::new();
                for x in [100.0, 300.0] {
                    let (t, _) = create_node(tx, d, NodeTool::Class, at(x), "Template")?;
                    tx.create(
                        t,
                        ElementData::new("T", ElementKind::TemplateParameter(Default::default())),
                    )?;
                    templates.push(t);
                }
                let (class, _) = create_node(tx, d, NodeTool::Class, at(500.0), "Bound")?;
                Ok((class, templates))
            })
            .unwrap();
        let bind_of = |model: &Model| -> Vec<Id> {
            model
                .elements()
                .filter_map(|e| match e.kind() {
                    ElementKind::Dependency(p) if p.client == class => Some(p.supplier),
                    _ => None,
                })
                .collect()
        };
        let edges = |model: &Model| {
            model.view(d).unwrap().presentations().iter().filter(|p| p.is_edge()).count()
        };
        let before = edges(doc.model());
        let binding = |t| {
            Some(TypeRef::Expr(Box::new(umlcraft_model::TypeExpr {
                base: TypeRef::Element(t),
                arguments: vec![TypeRef::Text("int".into())],
                prefix: String::new(),
                modifier: String::new(),
            })))
        };
        for &t in &templates {
            doc.edit("bind", |tx| set_binding(tx, Some(d), class, binding(t))).unwrap();
            assert_eq!(bind_of(doc.model()), [t]);
            assert_eq!(edges(doc.model()), before + 1);
        }
        doc.edit("unbind", |tx| set_binding(tx, Some(d), class, None)).unwrap();
        assert!(bind_of(doc.model()).is_empty());
        assert_eq!(edges(doc.model()), before);
        // A binding names a template.
        let text = Some(TypeRef::Text("int".into()));
        assert!(doc.edit("bind", |tx| set_binding(tx, Some(d), class, text)).is_err());
    }

    #[test]
    fn palettes_match_diagram_kinds() {
        let class = palette(DiagramKind::Class);
        assert_eq!(class[0], Tool::Select);
        assert!(class.contains(&Tool::Node(NodeTool::Interface)));
        assert!(class.contains(&Tool::Node(NodeTool::DataType)));
        assert!(!class.contains(&Tool::Node(NodeTool::Actor)));
        // An actor has no tool there, but one of the model may be shown, as in Astah.
        assert!(can_show(DiagramKind::Class, &ElementKind::Actor(Default::default())));
        let use_case = palette(DiagramKind::UseCase);
        assert!(use_case.contains(&Tool::Edge(EdgeTool::Include)));
        assert!(palette(DiagramKind::Sequence).contains(&Tool::Node(NodeTool::Lifeline)));
    }

    #[test]
    fn an_object_diagram_offers_objects_and_links_first() {
        let (ElementKind::Diagram(class), ElementKind::Diagram(object)) =
            (ElementKind::diagram(DiagramKind::Class), ElementKind::object_diagram())
        else {
            unreachable!()
        };
        assert_eq!(diagram_palette(&class), palette(DiagramKind::Class));
        let objects = diagram_palette(&object);
        assert_eq!(
            objects[..3],
            [Tool::Select, Tool::Node(NodeTool::Object), Tool::Edge(EdgeTool::Link)]
        );
        assert_eq!(objects[3], Tool::Node(NodeTool::Class));
        assert_eq!(objects.len(), palette(DiagramKind::Class).len());
    }

    #[test]
    fn handles_offer_the_lines_allowed_between_two_elements() {
        let props = |kind| match ElementKind::diagram(kind) {
            ElementKind::Diagram(p) => p,
            _ => unreachable!(),
        };
        let (class, interface) = (ElementKind::class(), ElementKind::interface());
        let classes = props(DiagramKind::Class);
        use EdgeTool as E;
        assert_eq!(
            connections(&classes, &class, &class, false),
            [E::Association, E::AssociationClass, E::Generalization, E::Dependency]
        );
        assert_eq!(
            connections(&classes, &class, &interface, false),
            [E::Association, E::AssociationClass, E::Realization, E::Dependency]
        );
        assert_eq!(
            connections(&classes, &class, &class, true),
            [E::Association, E::AssociationClass]
        );
        let (actor, use_case) = (ElementKind::actor(), ElementKind::use_case());
        let use_cases = props(DiagramKind::UseCase);
        assert_eq!(
            connections(&use_cases, &actor, &use_case, false),
            [E::Association, E::Dependency]
        );
        assert_eq!(
            connections(&use_cases, &use_case, &use_case, false),
            [E::Generalization, E::Include, E::Extend, E::Dependency]
        );
        assert_eq!(
            connections(&use_cases, &actor, &actor, false),
            [E::Generalization, E::Dependency]
        );
        let lifeline = ElementKind::Lifeline(Default::default());
        let sequence = props(DiagramKind::Sequence);
        assert_eq!(
            connections(&sequence, &lifeline, &lifeline, false),
            [E::Message, E::AsyncMessage, E::Reply, E::CreateMessage, E::DestroyMessage]
        );
        assert_eq!(
            connections(&sequence, &lifeline, &lifeline, true),
            [E::Message, E::AsyncMessage, E::Reply]
        );
    }

    #[test]
    fn connection_rules() {
        let class = ElementKind::class();
        let interface = ElementKind::interface();
        let actor = ElementKind::actor();
        let use_case = ElementKind::use_case();
        let note = ElementKind::Comment(CommentProps::default());
        assert!(EdgeTool::Association.accepts(&class, &class, true));
        assert!(EdgeTool::Association.accepts(&actor, &use_case, false));
        assert!(EdgeTool::Generalization.accepts(&class, &class, false));
        assert!(!EdgeTool::Generalization.accepts(&class, &class, true));
        assert!(!EdgeTool::Generalization.accepts(&class, &interface, false));
        assert!(EdgeTool::Realization.accepts(&class, &interface, false));
        assert!(!EdgeTool::Realization.accepts(&interface, &class, false));
        assert!(EdgeTool::Include.accepts(&use_case, &use_case, false));
        assert!(!EdgeTool::Include.accepts(&actor, &use_case, false));
        assert!(EdgeTool::NoteAnchor.accepts(&note, &class, false));
        assert!(EdgeTool::NoteAnchor.accepts(&class, &note, false));
        assert!(!EdgeTool::NoteAnchor.accepts(&note, &note, false));
    }

    #[test]
    fn links_connect_objects() {
        let object = ElementKind::Instance(InstanceProps {
            instance: InstanceKind::Object,
            classifier: None,
        });
        assert!(palette(DiagramKind::Class).contains(&Tool::Edge(EdgeTool::Link)));
        assert!(EdgeTool::Link.accepts(&object, &object, false));
        assert!(EdgeTool::Link.accepts(&object, &object, true));
        assert!(!EdgeTool::Link.accepts(&object, &ElementKind::class(), false));

        let (mut doc, ids) = order_system();
        let d = ids.object_diagram;
        let link = doc
            .edit("link", |tx| {
                let (_, a) = create_node(tx, d, NodeTool::Object, Point::new(100.0, 300.0), "")?;
                let (_, b) = create_node(tx, d, NodeTool::Object, Point::new(400.0, 300.0), "")?;
                connect(tx, d, EdgeTool::Link, a, b)
            })
            .unwrap();
        let model = doc.model();
        let element = model.view(d).unwrap().get(link).unwrap().element.unwrap();
        assert_eq!(model.get(element).unwrap().owner(), Some(ids.domain));
        assert!(matches!(model.get(element).unwrap().kind(), ElementKind::Link(_)));
        model.check().unwrap();
    }

    #[test]
    fn create_and_connect_on_the_class_diagram() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (a, b, edge) = doc
            .edit("create", |tx| {
                let (a, na) =
                    create_node(tx, d, NodeTool::Class, Point::new(600.0, 80.0), "Class")?;
                let (b, nb) =
                    create_node(tx, d, NodeTool::Interface, Point::new(600.0, 300.0), "Interface")?;
                let edge = connect(tx, d, EdgeTool::Realization, na, nb)?;
                Ok((a, b, edge))
            })
            .unwrap();
        let model = doc.model();
        model.check().unwrap();
        // New elements land in the diagram's package with generated names.
        assert_eq!(model.get(a).unwrap().owner(), Some(ids.domain));
        assert_eq!(model.get(a).unwrap().name(), "Class1");
        assert_eq!(model.get(b).unwrap().name(), "Interface1");
        let realization = model.view(d).unwrap().get(edge).unwrap().element.unwrap();
        assert_eq!(model.get(realization).unwrap().owner(), Some(ids.domain));

        // Wrong direction is refused and leaves nothing behind.
        let before = doc.model().clone();
        let (na, nb) = (doc.model().shown_on(a)[0].1, doc.model().shown_on(b)[0].1);
        assert!(doc.edit("bad", |tx| connect(tx, d, EdgeTool::Realization, nb, na)).is_err());
        assert_eq!(*doc.model(), before);
    }

    #[test]
    fn a_relationship_changes_its_kind_in_place() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let (a, b, na, ni, edge) = doc
            .edit("create", |tx| {
                let (a, na) = create_node(tx, d, NodeTool::Class, Point::new(600.0, 80.0), "A")?;
                let (b, nb) = create_node(tx, d, NodeTool::Class, Point::new(600.0, 300.0), "B")?;
                let (_, ni) =
                    create_node(tx, d, NodeTool::Interface, Point::new(900.0, 300.0), "I")?;
                let edge = connect(tx, d, EdgeTool::Association, na, nb)?;
                Ok((a, b, na, ni, edge))
            })
            .unwrap();
        let association = doc.model().view(d).unwrap().get(edge).unwrap().element.unwrap();
        doc.edit("name", |tx| {
            tx.update(association, |data| {
                data.name = "uses".into();
                data.stereotypes = vec!["weak".into()];
            })
        })
        .unwrap();
        // A note annotates the line.
        let note = doc
            .edit("note", |tx| {
                let (note, nn) =
                    create_node(tx, d, NodeTool::Note, Point::new(900.0, 80.0), "about it")?;
                connect(tx, d, EdgeTool::NoteAnchor, nn, edge)?;
                Ok(note)
            })
            .unwrap();
        let annotated = |model: &Model| match model.get(note).unwrap().kind() {
            ElementKind::Comment(p) => p.annotated.clone(),
            _ => panic!("a note"),
        };
        assert_eq!(annotated(doc.model()), [association]);

        // The line's source becomes the specific end; the same line now shows the new element.
        let general = doc
            .edit("change", |tx| change_relationship(tx, d, edge, EdgeTool::Generalization))
            .unwrap();
        let model = doc.model();
        model.check().unwrap();
        assert_eq!(annotated(model), [general], "the note annotates what the line shows");
        assert!(model.get(association).is_none());
        assert_eq!(model.view(d).unwrap().get(edge).unwrap().element, Some(general));
        assert_eq!(model.get(general).unwrap().name(), "uses");
        assert_eq!(model.get(general).unwrap().data().stereotypes, ["weak"]);
        assert_eq!(model.generals_of(a), [b]);

        let dependency =
            doc.edit("again", |tx| change_relationship(tx, d, edge, EdgeTool::Dependency)).unwrap();
        assert!(matches!(
            doc.model().get(dependency).unwrap().kind(),
            ElementKind::Dependency(DirectedProps { client, supplier }) if (*client, *supplier) == (a, b)
        ));
        // A class does not realize a class: not offered, and refused, nothing changes.
        let (current, kinds) = relationship_kinds(doc.model(), d, edge).unwrap();
        assert_eq!(current, EdgeTool::Dependency);
        let offered: Vec<EdgeTool> = kinds.iter().filter(|k| k.1).map(|k| k.0).collect();
        assert_eq!(
            offered,
            [EdgeTool::Association, EdgeTool::Generalization, EdgeTool::Dependency]
        );
        let before = doc.model().clone();
        let refused = doc.edit("bad", |tx| change_relationship(tx, d, edge, EdgeTool::Realization));
        assert!(refused.is_err());
        assert_eq!(*doc.model(), before);
        // To an interface it does.
        let line = doc.edit("line", |tx| connect(tx, d, EdgeTool::Dependency, na, ni)).unwrap();
        doc.edit("realize", |tx| change_relationship(tx, d, line, EdgeTool::Realization)).unwrap();
        doc.model().check().unwrap();
    }

    #[test]
    fn lifelines_go_into_the_interaction_and_notes_annotate() {
        let (mut doc, ids) = order_system();
        let d = ids.sequence_diagram;
        let interaction = doc.model().get(d).unwrap().owner().unwrap();
        let (lifeline, note) = doc
            .edit("create", |tx| {
                let (l, nl) =
                    create_node(tx, d, NodeTool::Lifeline, Point::new(460.0, 40.0), "lifeline")?;
                let (n, nn) = create_node(tx, d, NodeTool::Note, Point::new(460.0, 400.0), "")?;
                connect(tx, d, EdgeTool::NoteAnchor, nn, nl)?;
                Ok((l, n))
            })
            .unwrap();
        let model = doc.model();
        assert_eq!(model.get(lifeline).unwrap().owner(), Some(interaction));
        let ElementKind::Comment(p) = model.get(note).unwrap().kind() else { panic!() };
        assert_eq!(p.annotated, vec![lifeline]);
    }

    #[test]
    fn showing_an_element_brings_its_relationships() {
        let (mut doc, ids) = order_system();
        let other = doc
            .edit("diagram", |tx| {
                tx.create(
                    ids.domain,
                    ElementData::new("Other", ElementKind::diagram(DiagramKind::Class)),
                )
            })
            .unwrap();
        doc.edit("show", |tx| {
            show_element(tx, other, ids.customer, Point::new(0.0, 0.0))?;
            show_element(tx, other, ids.order, Point::new(300.0, 0.0))?;
            show_element(tx, other, ids.premium, Point::new(0.0, 200.0))
        })
        .unwrap();
        let view = doc.model().view(other).unwrap();
        assert_eq!(view.presentations().iter().filter(|p| p.is_edge()).count(), 2);
        // Twice is refused, and so is the wrong diagram kind.
        assert!(
            doc.edit("again", |tx| show_element(tx, other, ids.order, Point::default())).is_err()
        );
        assert!(
            doc.edit("wrong", |tx| show_element(
                tx,
                ids.use_case_diagram,
                ids.order,
                Point::default()
            ))
            .is_err()
        );
    }

    /// A lifeline shows only on the diagrams of its own interaction, timing diagrams included.
    #[test]
    fn lifelines_show_only_on_diagrams_of_their_interaction() {
        let (mut doc, ids) = order_system();
        let model = doc.model();
        let timing = model
            .elements()
            .find(|e| e.kind().as_diagram() == Some(DiagramKind::Timing))
            .unwrap()
            .id();
        let life = model.get(timing).unwrap().owner().unwrap();
        let lifeline = model
            .children(life)
            .iter()
            .copied()
            .find(|&c| matches!(model.get(c).unwrap().kind(), ElementKind::Lifeline(_)))
            .unwrap();
        let place_order = model.get(ids.sequence_diagram).unwrap().owner().unwrap();
        for kind in [DiagramKind::Sequence, DiagramKind::Communication, DiagramKind::Timing] {
            let diagram = |doc: &mut umlcraft_model::Document, owner: Id| {
                doc.edit("diagram", |tx| {
                    tx.create(owner, ElementData::new("d", ElementKind::diagram(kind)))
                })
                .unwrap()
            };
            let foreign = diagram(&mut doc, place_order);
            let shown =
                doc.edit("show", |tx| show_element(tx, foreign, lifeline, Point::default()));
            assert!(
                matches!(
                    shown,
                    Err(ModelError::Refused(umlcraft_model::Refusal::OtherInteraction))
                ),
                "{kind:?}: {shown:?}"
            );
            let own = diagram(&mut doc, life);
            doc.edit("show", |tx| show_element(tx, own, lifeline, Point::default()))
                .unwrap_or_else(|e| panic!("{kind:?}: {e:?}"));
        }
    }

    #[test]
    fn self_associations_loop() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let node = doc.model().shown_on(ids.customer)[0].1;
        let edge =
            doc.edit("loop", |tx| connect(tx, d, EdgeTool::Association, node, node)).unwrap();
        let p = doc.model().view(d).unwrap().get(edge).unwrap().clone();
        let umlcraft_model::Shape::Edge { waypoints, .. } = p.shape else { panic!() };
        assert_eq!(waypoints.len(), 3);
        assert!(
            doc.edit("bad", |tx| connect(tx, d, EdgeTool::Generalization, node, node)).is_err()
        );
    }

    #[test]
    fn flows_connect_activity_nodes_in_their_direction() {
        let node = ElementKind::activity_node;
        let (initial, action, last) = (
            node(ActivityNodeKind::Initial),
            node(ActivityNodeKind::Action),
            node(ActivityNodeKind::ActivityFinal),
        );
        assert!(EdgeTool::Flow.accepts(&initial, &action, false));
        assert!(EdgeTool::Flow.accepts(&action, &last, false));
        assert!(!EdgeTool::Flow.accepts(&action, &initial, false));
        assert!(!EdgeTool::Flow.accepts(&last, &action, false));
        assert!(!EdgeTool::Flow.accepts(&action, &action, true));
        assert!(!EdgeTool::Flow.accepts(&action, &ElementKind::class(), false));
    }

    #[test]
    fn activity_nodes_go_into_the_activity() {
        let (mut doc, ids) = order_system();
        let d = ids.activity_diagram;
        let activity = doc.model().get(d).unwrap().owner().unwrap();
        let (action, fork, flow) = doc
            .edit("create", |tx| {
                let (a, na) =
                    create_node(tx, d, NodeTool::Action, Point::new(600.0, 80.0), "Action")?;
                let (f, nf) = create_node(tx, d, NodeTool::Fork, Point::new(600.0, 200.0), "Fork")?;
                let flow = connect(tx, d, EdgeTool::Flow, na, nf)?;
                Ok((a, f, flow))
            })
            .unwrap();
        let model = doc.model();
        model.check().unwrap();
        assert_eq!(model.get(action).unwrap().owner(), Some(activity));
        assert_eq!(model.get(action).unwrap().name(), "Action1");
        // Control nodes stay unnamed.
        assert_eq!(model.get(fork).unwrap().name(), "");
        let flow = model.view(d).unwrap().get(flow).unwrap().element.unwrap();
        assert_eq!(model.get(flow).unwrap().owner(), Some(activity));
        // Partitions go behind everything.
        let (_, lane) = doc
            .edit("lane", |tx| {
                create_node(tx, d, NodeTool::Partition, Point::new(560.0, 40.0), "Partition")
            })
            .unwrap();
        assert_eq!(doc.model().view(d).unwrap().presentations()[0].id, lane);
    }

    #[test]
    fn requirements_contain_requirements_and_relate_by_their_rules() {
        let (mut doc, ids) = order_system();
        let d = ids.requirement_diagram;
        let at = |x: f32, y: f32| Point::new(x, y);
        let (whole, part, test, contained, verify) = doc
            .edit("create", |tx| {
                let (w, nw) =
                    create_node(tx, d, NodeTool::Requirement, at(600.0, 80.0), "Requirement")?;
                let (p, np) =
                    create_node(tx, d, NodeTool::Requirement, at(600.0, 300.0), "Requirement")?;
                let (t, nt) = create_node(tx, d, NodeTool::TestCase, at(800.0, 80.0), "TestCase")?;
                let contained = connect(tx, d, EdgeTool::Containment, nw, np)?;
                let verify =
                    connect(tx, d, EdgeTool::Requirement(RequirementRelation::Verify), nt, np)?;
                Ok((w, p, t, contained, verify))
            })
            .unwrap();
        let model = doc.model();
        model.check().unwrap();
        assert_eq!(model.get(whole).unwrap().name(), "Requirement1");
        // The contained requirement is the other one's child, and the line shows it.
        assert_eq!(model.get(part).unwrap().owner(), Some(whole));
        let view = model.view(d).unwrap();
        assert_eq!(view.get(contained).unwrap().element, Some(part));
        let verify = model.get(view.get(verify).unwrap().element.unwrap()).unwrap();
        assert_eq!(verify.data().stereotypes, ["verify"]);
        assert!(matches!(
            verify.kind(),
            ElementKind::Dependency(p) if p.client == test && p.supplier == part
        ));
        let scene =
            crate::scene::build(model, d, &Default::default(), &crate::scene::ApproxMeasure);
        let line = scene.edges.iter().find(|e| e.id == contained).unwrap();
        assert_eq!(line.source_marker, crate::scene::EndMarker::Containment);
        // A requirement cannot verify, nor contain what contains it; a test case can satisfy
        // nothing.
        let node = |m: &Model, id: Id| m.view(d).unwrap().presentations_of(id).next().unwrap().id;
        let m = doc.model();
        let (nw, np, nt, order) =
            (node(m, whole), node(m, part), node(m, test), node(m, ids.order));
        for (tool, s, t) in [
            (EdgeTool::Requirement(RequirementRelation::Verify), nw, np),
            (EdgeTool::Requirement(RequirementRelation::Satisfy), nt, np),
            (EdgeTool::Containment, np, nw),
            (EdgeTool::Containment, nt, nw),
        ] {
            assert!(doc.edit("refused", |tx| connect(tx, d, tool, s, t)).is_err(), "{tool:?}");
        }
        // The order may satisfy a requirement.
        doc.edit("satisfy", |tx| {
            connect(tx, d, EdgeTool::Requirement(RequirementRelation::Satisfy), order, nw)
        })
        .unwrap();
    }

    #[test]
    fn transitions_and_substates() {
        let state = ElementKind::State(StateProps::default());
        let initial = ElementKind::pseudostate(PseudostateKind::Initial);
        let t = EdgeTool::Transition;
        assert!(t.accepts(&initial, &state, false));
        assert!(t.accepts(&state, &ElementKind::FinalState, false));
        assert!(t.accepts(&state, &state, true), "self-transition");
        assert!(!t.accepts(&state, &initial, false));
        assert!(!t.accepts(&ElementKind::FinalState, &state, false));
        assert!(!t.accepts(&initial, &initial, true));

        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let machine = doc.model().get(d).unwrap().owner().unwrap();
        let (outside, inside, loop_edge) = doc
            .edit("create", |tx| {
                let (a, na) = create_node(tx, d, NodeTool::State, Point::new(100.0, 400.0), "S")?;
                // (170, 140) lies in "Empty", which lies in "Open".
                let (b, _) = create_node(tx, d, NodeTool::Choice, Point::new(170.0, 140.0), "")?;
                let edge = connect(tx, d, EdgeTool::Transition, na, na)?;
                Ok((a, b, edge))
            })
            .unwrap();
        let model = doc.model();
        model.check().unwrap();
        assert_eq!(model.get(outside).unwrap().owner(), Some(machine));
        assert_eq!(model.get(model.get(inside).unwrap().owner().unwrap()).unwrap().name(), "Empty");
        let Shape::Edge { waypoints, .. } = &model.view(d).unwrap().get(loop_edge).unwrap().shape
        else {
            panic!()
        };
        assert_eq!(waypoints.len(), 3, "a self-transition loops");
    }

    #[test]
    fn a_new_substate_is_drawn_in_front_of_its_composite_state() {
        let (mut doc, ids) = order_system();
        let d = ids.state_diagram;
        let (outer, inner, around) = doc
            .edit("create", |tx| {
                let (_, outer) =
                    create_node(tx, d, NodeTool::State, Point::new(600.0, 600.0), "Outer")?;
                tx.set_bounds(d, outer, Rect::new(600.0, 600.0, 400.0, 300.0))?;
                let (_, inner) =
                    create_node(tx, d, NodeTool::State, Point::new(650.0, 680.0), "Inner")?;
                // A state drawn where nothing is goes to the back, as before.
                let (_, around) =
                    create_node(tx, d, NodeTool::State, Point::new(1200.0, 600.0), "Alone")?;
                Ok((outer, inner, around))
            })
            .unwrap();
        let view = doc.model().view(d).unwrap();
        let at = |id| view.presentations().iter().position(|p| p.id == id).unwrap();
        assert!(at(outer) < at(inner), "the substate is drawn after its composite state");
        assert_eq!(at(around), 0);
    }

    #[test]
    fn unique_names_fill_gaps() {
        let (doc, ids) = order_system();
        assert_eq!(unique_name(doc.model(), ids.domain, "Class"), "Class1");
        assert_eq!(unique_name(doc.model(), ids.domain, "Customer"), "Customer1");
    }
}
