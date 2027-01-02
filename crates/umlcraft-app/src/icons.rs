//! The app's icons: `assets/icons/` embedded in the binary, and which icon stands for a tool, a
//! diagram kind or a model element. Rules for the files are in `assets/icons/README.md`.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};
use umlcraft_model::{DiagramKind, ElementKind, InstanceKind, MessageSort};
use umlcraft_notation::palette::{EdgeTool, NodeTool, Tool};

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../assets"]
#[include = "icons/**/*.svg"]
#[include = "logo.svg"]
struct Embedded;

/// UmlCraft's icons first, then the Lucide icons gpui-component draws itself (chevrons, checks).
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Embedded::get(path) {
            Some(file) => Ok(Some(file.data)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names: Vec<SharedString> =
            Embedded::iter().filter(|name| name.starts_with(path)).map(Into::into).collect();
        names.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(names)
    }
}

/// The icon of what the model tree's "New" menu adds; none for the members of a class.
pub fn new_item_icon(item: crate::workspace::NewItem) -> Option<SharedString> {
    use crate::workspace::NewItem;
    match item {
        NewItem::Element(tool) => Some(tool_icon(Tool::Node(tool))),
        NewItem::Diagram(kind) | NewItem::SysmlDiagram(kind) => Some(diagram_icon(kind)),
        NewItem::ObjectDiagram => Some(object_diagram_icon()),
        NewItem::PackageDiagram => Some(uml("package")),
        NewItem::Structogram => Some(structogram_icon()),
        _ => None,
    }
}

/// The app's logo, in its own colors.
pub const LOGO: &str = "logo.svg";

/// A Fluent icon by its name, e.g. `fluent("save")` for `ic_fluent_save_24_regular.svg`.
pub fn fluent(name: &str) -> SharedString {
    format!("icons/fluent/ic_fluent_{name}_24_regular.svg").into()
}

fn uml(name: &str) -> SharedString {
    format!("icons/uml/{name}.svg").into()
}

/// The icon of a source language for the import: a cup, a C with # or ++, Py.
pub fn language_icon(language: umlcraft_reverse::SourceLanguage) -> SharedString {
    use umlcraft_reverse::SourceLanguage;
    uml(match language {
        SourceLanguage::Java => "langJava",
        SourceLanguage::CSharp => "langCsharp",
        SourceLanguage::Cpp => "langCpp",
        SourceLanguage::Python => "langPython",
    })
}

pub fn tool_icon(tool: Tool) -> SharedString {
    match tool {
        Tool::Select => fluent("cursor"),
        Tool::Text => fluent("text_t"),
        Tool::Line => uml("freeLine"),
        Tool::Node(_) | Tool::Edge(_) | Tool::Topic | Tool::TopicLink => uml(tool.key()),
    }
}

/// A diagram kind shows the icon of the element it is mostly about; an ER diagram an entity
/// with an attribute and a relationship.
pub fn diagram_icon(kind: DiagramKind) -> SharedString {
    tool_icon(Tool::Node(match kind {
        DiagramKind::Class => NodeTool::Class,
        DiagramKind::UseCase => NodeTool::UseCase,
        DiagramKind::Sequence => NodeTool::Lifeline,
        DiagramKind::Activity => NodeTool::Action,
        DiagramKind::StateMachine => NodeTool::State,
        DiagramKind::Component => NodeTool::Component,
        DiagramKind::Deployment => NodeTool::DeploymentNode,
        DiagramKind::CompositeStructure => NodeTool::Part,
        DiagramKind::EntityRelationship => return uml("erDiagram"),
        DiagramKind::Requirement => NodeTool::Requirement,
        DiagramKind::Flowchart => return uml("flowchart"),
        DiagramKind::Communication => return uml("communication"),
        DiagramKind::DataFlow => return uml("dataFlowDiagram"),
        DiagramKind::RequirementTable => return uml("requirementTable"),
        DiagramKind::CrudMatrix => return uml("crudMatrix"),
        DiagramKind::MindMap => return uml("mindMap"),
        DiagramKind::TraceabilityMap => return uml("traceabilityMap"),
        DiagramKind::Timing => return uml("timingDiagram"),
        DiagramKind::BlockDefinition => NodeTool::Block,
        DiagramKind::InternalBlock => return uml("internalBlock"),
        DiagramKind::Parametric => NodeTool::ConstraintProperty,
    }))
}

/// An object diagram shows the icon of an object.
pub fn object_diagram_icon() -> SharedString {
    tool_icon(Tool::Node(NodeTool::Object))
}

/// Structograms, which have no tool of their own.
pub fn structogram_icon() -> SharedString {
    uml("structogram")
}

/// A kind of structogram element, as Structorizer draws it.
pub fn nsd_kind_icon(kind: umlcraft_nsd::ElementKind) -> SharedString {
    let tag = kind.tag();
    uml(&format!("nsd{}{}", tag[..1].to_uppercase(), &tag[1..]))
}

/// A command on structogram elements: `color`, `disabled`, `addBranch`, `removeBranch`.
/// One of UmlCraft's own icons that stands for no tool, e.g. `messageNumbers`.
pub fn own_icon(name: &str) -> SharedString {
    uml(name)
}

pub fn nsd_icon(name: &str) -> SharedString {
    uml(&format!("nsd{}{}", name[..1].to_uppercase(), &name[1..]))
}

/// [`kind_icon`] for an element: a flowchart's step shows its symbol.
pub fn element_icon(e: &umlcraft_model::Element) -> Option<SharedString> {
    match e.kind() {
        ElementKind::ActivityNode(p) if p.node == umlcraft_model::ActivityNodeKind::Action => {
            match umlcraft_model::FlowShape::of(&e.data().stereotypes) {
                Some(shape) => Some(tool_icon(Tool::Node(NodeTool::Flow(shape)))),
                None => kind_icon(e.kind()),
            }
        }
        kind => kind_icon(kind),
    }
}

/// The icon in front of a model element in the tree and the properties panel; members and other
/// elements without a notation of their own have none.
pub fn kind_icon(kind: &ElementKind) -> Option<SharedString> {
    use EdgeTool as E;
    use NodeTool as N;
    let tool = |t: Tool| Some(tool_icon(t));
    let node = |n: NodeTool| tool(Tool::Node(n));
    let edge = |e: EdgeTool| tool(Tool::Edge(e));
    match kind {
        ElementKind::Package => node(N::Package),
        ElementKind::Class(_) => node(N::Class),
        ElementKind::Interface(_) => node(N::Interface),
        ElementKind::Enumeration(_) => node(N::Enumeration),
        ElementKind::DataType(_) => node(N::DataType),
        ElementKind::Actor(_) => node(N::Actor),
        ElementKind::UseCase(_) => node(N::UseCase),
        ElementKind::Component(_) => node(N::Component),
        ElementKind::Artifact(_) => node(N::Artifact),
        ElementKind::Node(_) => node(N::DeploymentNode),
        ElementKind::Instance(p) => node(match p.instance {
            InstanceKind::Object => N::Object,
            InstanceKind::Component => N::ComponentInstance,
            InstanceKind::Node => N::NodeInstance,
        }),
        ElementKind::SystemBoundary => node(N::SystemBoundary),
        ElementKind::Lifeline(_) => node(N::Lifeline),
        ElementKind::Message(p) => edge(match p.sort {
            MessageSort::Synchronous => E::Message,
            MessageSort::Asynchronous => E::AsyncMessage,
            MessageSort::Reply => E::Reply,
            MessageSort::Create => E::CreateMessage,
            MessageSort::Destroy => E::DestroyMessage,
        }),
        ElementKind::CombinedFragment(_) => node(N::CombinedFragment),
        ElementKind::InteractionUse(_) => node(N::InteractionUse),
        ElementKind::StateInvariant(_) => node(N::StateInvariant),
        ElementKind::Termination(_) => node(N::Termination),
        ElementKind::DurationConstraint(_) => edge(E::DurationConstraint),
        ElementKind::TimeConstraint(_) => edge(E::TimeConstraint),
        ElementKind::ActivityNode(p) => node(NodeTool::for_activity_node(p.node)),
        ElementKind::ActivityEdge(_) => edge(E::Flow),
        ElementKind::Partition => node(N::Partition),
        ElementKind::State(p) if p.submachine.is_some() => node(N::SubmachineState),
        ElementKind::State(_) => node(N::State),
        ElementKind::FinalState => node(N::FinalState),
        ElementKind::Pseudostate(p) => node(NodeTool::for_pseudostate(p.pseudostate)),
        ElementKind::Transition(_) | ElementKind::InternalTransition(_) => edge(E::Transition),
        ElementKind::Association(_) => edge(E::Association),
        ElementKind::Link(_) => edge(E::Link),
        ElementKind::Connector(_) => edge(E::Connector),
        ElementKind::Port(_) => node(N::Port),
        ElementKind::Generalization(_) => edge(E::Generalization),
        ElementKind::Realization(_) => edge(E::Realization),
        ElementKind::Dependency(_) => edge(E::Dependency),
        ElementKind::Include(_) => edge(E::Include),
        ElementKind::Extend(_) => edge(E::Extend),
        ElementKind::Comment(_) => node(N::Note),
        ElementKind::Constraint(_) => edge(E::Constraint),
        ElementKind::Diagram(p) if p.objects => Some(object_diagram_icon()),
        ElementKind::Diagram(p) => Some(diagram_icon(p.diagram)),
        ElementKind::Structogram(_) => Some(structogram_icon()),
        ElementKind::ErEntity(p) if p.associative => node(N::ErAssociativeEntity),
        ElementKind::ErEntity(p) if p.weak => node(N::ErWeakEntity),
        ElementKind::ErEntity(_) => node(N::ErEntity),
        ElementKind::ErAttribute(p) => node(match p.key {
            Some(umlcraft_model::ErKey::Primary) => N::ErKeyAttribute,
            Some(umlcraft_model::ErKey::Partial) => N::ErPartialKeyAttribute,
            None if p.multivalued => N::ErMultivaluedAttribute,
            None if p.derived => N::ErDerivedAttribute,
            None => N::ErAttribute,
        }),
        ElementKind::ErRelationship(p) if p.identifying => node(N::ErIdentifyingRelationship),
        ElementKind::ErRelationship(_) => node(N::ErRelationship),
        ElementKind::ErIsA(_) => node(N::ErIsA),
        ElementKind::ErParticipation(_) | ElementKind::ErSubtyping(_) => edge(E::ErLine),
        ElementKind::ErDomain(p) if !p.values.is_empty() => node(N::Enumeration),
        ElementKind::ErDomain(_) => node(N::Class),
        ElementKind::Requirement(_) => node(N::Requirement),
        ElementKind::TestCase(_) => node(N::TestCase),
        ElementKind::DfdProcess(_) => node(N::DfdProcess),
        ElementKind::ExternalEntity => node(N::ExternalEntity),
        ElementKind::DataStore => node(N::DataStore),
        ElementKind::DfdAnchor => node(N::DfdAnchor),
        ElementKind::DataFlow(_) => edge(E::DataFlow),
        ElementKind::CrudAccess(_) => Some(uml("crudMatrix")),
        // Elements no tool draws, with icons of their own.
        ElementKind::Model => Some(uml("model")),
        ElementKind::EnumerationLiteral => Some(uml("enumerationLiteral")),
        ElementKind::Attribute(_) => Some(uml("attribute")),
        ElementKind::Operation(_) => Some(uml("operation")),
        ElementKind::Parameter(_) => Some(uml("parameter")),
        ElementKind::TemplateParameter(_) => Some(uml("templateParameter")),
        ElementKind::ExtensionPoint => Some(uml("extensionPoint")),
        ElementKind::Interaction => Some(uml("interaction")),
        ElementKind::InteractionOperand(_) => Some(uml("interactionOperand")),
        ElementKind::Activity => Some(uml("activity")),
        ElementKind::StateMachine => Some(uml("stateMachine")),
        ElementKind::Region => Some(uml("region")),
        ElementKind::Slot(_) => Some(uml("slot")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_and_diagram_kind_has_an_embedded_icon() {
        for kind in DiagramKind::ALL {
            let icon = diagram_icon(kind);
            assert!(Embedded::get(&icon).is_some(), "{icon}");
            for tool in umlcraft_notation::palette::palette(kind) {
                let icon = tool_icon(tool);
                assert!(Embedded::get(&icon).is_some(), "{tool:?}: {icon}");
            }
        }
        let mut sysml = umlcraft_model::DiagramProps::new(DiagramKind::Activity);
        sysml.sysml = true;
        for tool in umlcraft_notation::palette::diagram_palette(&sysml) {
            let icon = tool_icon(tool);
            assert!(Embedded::get(&icon).is_some(), "{tool:?}: {icon}");
        }
        assert!(Embedded::get(&structogram_icon()).is_some());
        // The model tree's own icons for elements no tool draws.
        let own = [
            "model",
            "enumerationLiteral",
            "attribute",
            "operation",
            "parameter",
            "templateParameter",
            "extensionPoint",
            "interaction",
            "interactionOperand",
            "activity",
            "stateMachine",
            "region",
            "slot",
        ];
        for name in own {
            assert!(Embedded::get(&uml(name)).is_some(), "{name}");
        }
        for kind in umlcraft_nsd::ElementKind::ALL {
            let icon = nsd_kind_icon(kind);
            assert!(Embedded::get(&icon).is_some(), "{icon}");
        }
        for name in ["color", "disabled", "addBranch", "removeBranch"] {
            assert!(Embedded::get(&nsd_icon(name)).is_some(), "{name}");
        }
        assert!(Embedded::get(LOGO).is_some());
    }

    #[test]
    fn other_icons_come_from_gpui_kit() {
        assert!(AppAssets.load("icons/chevron-down.svg").unwrap().is_some());
    }
}
