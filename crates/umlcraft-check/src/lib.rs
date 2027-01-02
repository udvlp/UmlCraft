//! Model checks: rules a UML model should keep but the model core does not enforce, because a
//! model under construction breaks them all the time (an element without a name yet, a class
//! that does not implement its interface yet). [`check`] reports them as [`Finding`]s, each
//! naming the element to look at.
//!
//! The texts of [`Finding::message`] are English, for AI clients and the command line; the app
//! tells each finding in the user's language from its [`Rule::code`] and [`Finding::parts`].

use std::collections::{HashMap, HashSet, VecDeque};

use umlcraft_model::{
    ActivityNodeKind, ElementKind, Id, Model, ParameterDirection, PseudostateKind, TypeRef,
};

#[cfg(test)]
mod tests;

/// How much a finding matters: errors break UML's rules, warnings are most likely mistakes,
/// hints are worth a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
    Hint,
}

impl Severity {
    pub const ALL: [Self; 3] = [Self::Error, Self::Warning, Self::Hint];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Hint => "hint",
        }
    }
}

/// What a finding says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    /// An element that needs a name has none.
    MissingName,
    /// Two elements of one owner with the same name, which the namespace cannot tell apart.
    /// The finding names the second, its related element the first.
    DuplicateName,
    /// Two operations of one classifier with the same name and parameter types.
    DuplicateOperation,
    /// An abstract operation in a class that is not abstract (related: the class).
    AbstractOperation,
    /// A concrete class lacks an operation of an interface it realizes or an abstract
    /// operation it inherits (related: that operation).
    UnimplementedOperation,
    /// A type written as text that names a classifier of the model (related: the classifier).
    TypeAsText,
    /// An attribute or parameter without a type.
    MissingType,
    /// An enumeration without literals.
    EmptyEnumeration,
    /// An activity or state machine without a start.
    NoInitialNode,
    /// An activity node or state that no flow or transition reaches from the start.
    Unreachable,
    /// A flow or transition out of a decision that has no guard (related: the decision).
    MissingGuard,
    /// An actor or use case that nothing refers to.
    Unconnected,
    /// A classifier that no diagram shows.
    NotOnDiagram,
    /// A class, interface, enumeration or data type whose name starts with a lowercase letter.
    LowercaseName,
}

impl Rule {
    pub const ALL: [Self; 14] = [
        Self::MissingName,
        Self::DuplicateName,
        Self::DuplicateOperation,
        Self::AbstractOperation,
        Self::UnimplementedOperation,
        Self::TypeAsText,
        Self::MissingType,
        Self::EmptyEnumeration,
        Self::NoInitialNode,
        Self::Unreachable,
        Self::MissingGuard,
        Self::Unconnected,
        Self::NotOnDiagram,
        Self::LowercaseName,
    ];

    pub fn severity(self) -> Severity {
        match self {
            Self::DuplicateName
            | Self::DuplicateOperation
            | Self::AbstractOperation
            | Self::UnimplementedOperation => Severity::Error,
            Self::MissingName
            | Self::TypeAsText
            | Self::NoInitialNode
            | Self::Unreachable
            | Self::MissingGuard => Severity::Warning,
            Self::MissingType
            | Self::EmptyEnumeration
            | Self::Unconnected
            | Self::NotOnDiagram
            | Self::LowercaseName => Severity::Hint,
        }
    }

    /// The rule's name for AI clients, the command line and the locales, e.g. `missing-name`.
    pub fn code(self) -> &'static str {
        match self {
            Self::MissingName => "missing-name",
            Self::DuplicateName => "duplicate-name",
            Self::DuplicateOperation => "duplicate-operation",
            Self::AbstractOperation => "abstract-operation",
            Self::UnimplementedOperation => "unimplemented-operation",
            Self::TypeAsText => "type-as-text",
            Self::MissingType => "missing-type",
            Self::EmptyEnumeration => "empty-enumeration",
            Self::NoInitialNode => "no-initial-node",
            Self::Unreachable => "unreachable",
            Self::MissingGuard => "missing-guard",
            Self::Unconnected => "unconnected",
            Self::NotOnDiagram => "not-on-diagram",
            Self::LowercaseName => "lowercase-name",
        }
    }
}

/// One thing [`check`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Finding {
    pub rule: Rule,
    /// The element to look at.
    pub element: Id,
    /// A second element the finding is about; which one, the rule says.
    pub related: Option<Id>,
}

/// The names a finding's text is made of, for texts in other languages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parts {
    /// The element's type name, e.g. `class` (see `ElementKind::type_name`).
    pub kind: &'static str,
    pub name: String,
    /// The related element's type name and name; empty without one.
    pub other_kind: &'static str,
    pub other: String,
    /// The name of the element's owner, or for a missing operation the related operation's.
    pub owner: String,
}

impl Finding {
    fn new(rule: Rule, element: Id) -> Self {
        Self { rule, element, related: None }
    }

    fn with(rule: Rule, element: Id, related: Id) -> Self {
        Self { rule, element, related: Some(related) }
    }

    pub fn severity(&self) -> Severity {
        self.rule.severity()
    }

    pub fn parts(&self, model: &Model) -> Parts {
        let kind = |id: Id| model.get(id).map_or("", |e| e.kind().type_name());
        let name = |id: Id| model.get(id).map_or_else(String::new, |e| e.name().to_owned());
        let owned_by = match (self.rule, self.related) {
            (Rule::UnimplementedOperation, Some(op)) => op,
            _ => self.element,
        };
        let owner = model.get(owned_by).and_then(|e| e.owner()).map(name).unwrap_or_default();
        Parts {
            kind: kind(self.element),
            name: name(self.element),
            other_kind: self.related.map_or("", kind),
            other: self.related.map(name).unwrap_or_default(),
            owner,
        }
    }

    /// The finding in English.
    pub fn message(&self, model: &Model) -> String {
        let Parts { kind, name, other_kind, other, owner } = self.parts(model);
        match self.rule {
            Rule::MissingName => format!("{kind} has no name"),
            Rule::DuplicateName => format!("{kind} `{name}` is not the only one in `{owner}`"),
            Rule::DuplicateOperation => {
                format!("operation `{name}` is declared twice with the same parameters")
            }
            Rule::AbstractOperation => {
                format!("operation `{name}` is abstract, but {other_kind} `{other}` is not")
            }
            Rule::UnimplementedOperation => {
                format!("{kind} `{name}` does not implement operation `{other}` of `{owner}`")
            }
            Rule::TypeAsText => format!(
                "the type `{other}` of {kind} `{name}` is text, not the {other_kind} of the model"
            ),
            Rule::MissingType => format!("{kind} `{name}` has no type"),
            Rule::EmptyEnumeration => format!("enumeration `{name}` has no literals"),
            Rule::NoInitialNode => format!("{kind} `{name}` has no initial node"),
            Rule::Unreachable => format!("{kind} `{name}` cannot be reached from the start"),
            Rule::MissingGuard => format!("a flow out of `{other}` has no guard"),
            Rule::Unconnected => format!("{kind} `{name}` has no relationships"),
            Rule::NotOnDiagram => format!("{kind} `{name}` is shown on no diagram"),
            Rule::LowercaseName => format!("{kind} `{name}` starts with a lowercase letter"),
        }
    }
}

/// Where an element sits: the names of its owners below the model, joined by `::`.
pub fn location(model: &Model, id: Id) -> String {
    let mut names: Vec<&str> = model
        .ancestors(id)
        .into_iter()
        .filter(|&a| a != model.root())
        .filter_map(|a| model.get(a).map(|e| e.name()))
        .collect();
    names.reverse();
    names.join("::")
}

/// Checks the whole model: errors first, then warnings, then hints, each in the order of the
/// model tree.
pub fn check(model: &Model) -> Vec<Finding> {
    let index = Index::new(model);
    let mut out = Vec::new();
    let tree = model.subtree(model.root());
    for &id in &tree {
        let Some(e) = model.get(id) else { continue };
        let kind = e.kind();
        if needs_name(kind) && e.name().trim().is_empty() {
            out.push(Finding::new(Rule::MissingName, id));
        }
        duplicates(model, id, &mut out);
        type_as_text(model, &index, id, &mut out);
        match kind {
            ElementKind::Attribute(p) if p.type_ref.is_none() => {
                out.push(Finding::new(Rule::MissingType, id));
            }
            ElementKind::Parameter(p)
                if p.type_ref.is_none() && p.direction != ParameterDirection::Return =>
            {
                out.push(Finding::new(Rule::MissingType, id));
            }
            ElementKind::Operation(p) if p.is_abstract => {
                if let Some(class) = e.owner().filter(|&o| is_concrete_class(model, o)) {
                    out.push(Finding::with(Rule::AbstractOperation, id, class));
                }
            }
            ElementKind::Enumeration(_) => {
                let literal = |&c: &Id| {
                    matches!(model.get(c).map(|c| c.kind()), Some(ElementKind::EnumerationLiteral))
                };
                if !e.children().iter().any(literal) {
                    out.push(Finding::new(Rule::EmptyEnumeration, id));
                }
            }
            ElementKind::Activity => activity(model, id, &mut out),
            ElementKind::StateMachine => state_machine(model, id, &mut out),
            ElementKind::Actor(_) | ElementKind::UseCase(_) if !index.referred.contains(&id) => {
                out.push(Finding::new(Rule::Unconnected, id));
            }
            _ => {}
        }
        if is_concrete_class(model, id) {
            unimplemented(model, &index, id, &mut out);
        }
        if kind.is_classifier() && index.has_diagrams && !index.shown.contains(&id) {
            out.push(Finding::new(Rule::NotOnDiagram, id));
        }
        if is_type(kind) && !is_bound(kind) && e.name().starts_with(char::is_lowercase) {
            out.push(Finding::new(Rule::LowercaseName, id));
        }
    }
    let position: HashMap<Id, usize> = tree.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    out.sort_by_key(|f| (f.severity(), position.get(&f.element).copied()));
    out
}

/// What the rules look up across the model, gathered once.
struct Index {
    /// Elements something other than a comment or constraint refers to.
    referred: HashSet<Id>,
    /// Elements shown on some diagram.
    shown: HashSet<Id>,
    has_diagrams: bool,
    /// The interfaces each element realizes.
    realized: HashMap<Id, Vec<Id>>,
    /// Classifiers a type written as text may name, by name.
    types: HashMap<String, Id>,
}

impl Index {
    fn new(model: &Model) -> Self {
        let mut referred = HashSet::new();
        let mut realized: HashMap<Id, Vec<Id>> = HashMap::new();
        let mut types = HashMap::new();
        for id in model.subtree(model.root()) {
            let Some(e) = model.get(id) else { continue };
            let kind = e.kind();
            if !matches!(kind, ElementKind::Comment(_) | ElementKind::Constraint(_)) {
                kind.visit_references(&mut |to, _| {
                    referred.insert(to);
                });
            }
            if let ElementKind::Realization(d) = kind
                && matches!(
                    model.get(d.supplier).map(|s| s.kind()),
                    Some(ElementKind::Interface(_))
                )
            {
                realized.entry(d.client).or_default().push(d.supplier);
            }
            if is_type(kind) && !e.name().is_empty() {
                // The first in the tree wins, as a reader looks it up.
                types.entry(e.name().to_owned()).or_insert(id);
            }
        }
        let mut shown = HashSet::new();
        let mut has_diagrams = false;
        for (_, view) in model.views() {
            has_diagrams = true;
            shown.extend(view.presentations().iter().filter_map(|p| p.element));
        }
        Self { referred, shown, has_diagrams, realized, types }
    }
}

/// Elements that need a name to be told apart in the model tree and on diagrams.
fn needs_name(kind: &ElementKind) -> bool {
    use ElementKind as K;
    match kind {
        K::Class(p) => p.binding.is_none(),
        K::Parameter(p) => p.direction != ParameterDirection::Return,
        K::ActivityNode(n) => n.node.is_action(),
        K::Package
        | K::Interface(_)
        | K::Enumeration(_)
        | K::DataType(_)
        | K::EnumerationLiteral
        | K::Attribute(_)
        | K::Operation(_)
        | K::TemplateParameter(_)
        | K::Actor(_)
        | K::UseCase(_)
        | K::Component(_)
        | K::Artifact(_)
        | K::Node(_)
        | K::State(_)
        | K::Requirement(_)
        | K::TestCase(_)
        | K::ErEntity(_)
        | K::ErAttribute(_)
        | K::DfdProcess(_)
        | K::ExternalEntity
        | K::DataStore
        | K::Diagram(_)
        | K::Structogram(_) => true,
        _ => false,
    }
}

/// Classes, interfaces, enumerations and data types: what attributes and parameters are typed
/// with.
fn is_type(kind: &ElementKind) -> bool {
    matches!(
        kind,
        ElementKind::Class(_)
            | ElementKind::Interface(_)
            | ElementKind::Enumeration(_)
            | ElementKind::DataType(_)
    )
}

fn is_bound(kind: &ElementKind) -> bool {
    matches!(kind, ElementKind::Class(p) if p.binding.is_some())
}

fn is_concrete_class(model: &Model, id: Id) -> bool {
    matches!(model.get(id).map(|e| e.kind()), Some(ElementKind::Class(p)) if !p.is_abstract)
}

/// Which children of one owner must have different names: types and packages, attributes,
/// literals, parameters, template parameters, states and ER attributes each among themselves.
fn name_family(kind: &ElementKind) -> Option<u8> {
    use ElementKind as K;
    match kind {
        K::Package | K::Requirement(_) | K::TestCase(_) | K::ErEntity(_) => Some(0),
        k if k.is_classifier() => Some(0),
        K::Attribute(_) | K::Port(_) => Some(1),
        K::EnumerationLiteral => Some(2),
        K::Parameter(p) if p.direction != ParameterDirection::Return => Some(3),
        K::TemplateParameter(_) => Some(4),
        K::State(_) | K::FinalState => Some(5),
        K::ErAttribute(_) => Some(6),
        _ => None,
    }
}

/// Children of `owner` named like an earlier sibling of their family, and operations declared
/// twice.
fn duplicates(model: &Model, owner: Id, out: &mut Vec<Finding>) {
    let mut names: HashMap<(u8, &str), Id> = HashMap::new();
    let mut operations: HashMap<(String, Vec<String>), Id> = HashMap::new();
    for &child in model.children(owner) {
        let Some(c) = model.get(child) else { continue };
        let name = c.name().trim();
        if name.is_empty() {
            continue;
        }
        if let Some(family) = name_family(c.kind()) {
            match names.get(&(family, name)) {
                Some(&first) => out.push(Finding::with(Rule::DuplicateName, child, first)),
                None => {
                    names.insert((family, name), child);
                }
            }
        }
        if matches!(c.kind(), ElementKind::Operation(_)) {
            let signature = (name.to_owned(), types_of(model, child));
            match operations.get(&signature) {
                Some(&first) => out.push(Finding::with(Rule::DuplicateOperation, child, first)),
                None => {
                    operations.insert(signature, child);
                }
            }
        }
    }
}

fn types_of(model: &Model, operation: Id) -> Vec<String> {
    parameters(model, operation)
        .iter()
        .map(|&p| match model.get(p).map(|p| p.kind()) {
            Some(ElementKind::Parameter(p)) => type_key(p.type_ref.as_ref()),
            _ => String::new(),
        })
        .collect()
}

/// The parameters of an operation other than its result.
fn parameters(model: &Model, operation: Id) -> Vec<Id> {
    model
        .children(operation)
        .iter()
        .copied()
        .filter(|&p| {
            matches!(model.get(p).map(|p| p.kind()),
                Some(ElementKind::Parameter(p)) if p.direction != ParameterDirection::Return)
        })
        .collect()
}

/// A type as text for comparing two of them: a type linked to the model and one written as its
/// name are the same.
fn type_key(type_ref: Option<&TypeRef>) -> String {
    format!("{type_ref:?}")
}

/// Types written as text that name a class, interface, enumeration or data type of the model.
fn type_as_text(model: &Model, index: &Index, id: Id, out: &mut Vec<Finding>) {
    let Some(e) = model.get(id) else { return };
    let mut found = Vec::new();
    e.kind().visit_type_refs(&mut |t| texts(t, &mut found));
    for text in found {
        if let Some(&classifier) = index.types.get(text.trim()) {
            out.push(Finding::with(Rule::TypeAsText, id, classifier));
        }
    }
}

fn texts(type_ref: &TypeRef, out: &mut Vec<String>) {
    match type_ref {
        TypeRef::Element(_) => {}
        TypeRef::Text(text) => out.push(text.clone()),
        TypeRef::Expr(e) => {
            texts(&e.base, out);
            e.arguments.iter().for_each(|a| texts(a, out));
        }
    }
}

/// Operations a concrete class must have but lacks: those of the interfaces it or its
/// superclasses realize, and abstract ones of its superclasses. An operation counts as
/// implemented by one of the same name and number of parameters that is not abstract.
fn unimplemented(model: &Model, index: &Index, class: Id, out: &mut Vec<Finding>) {
    let lineage = generals(model, class);
    let operations = |owner: Id| {
        model.children(owner).iter().copied().filter_map(|o| match model.get(o)?.kind() {
            ElementKind::Operation(p) if !p.is_static => Some((o, p.is_abstract)),
            _ => None,
        })
    };
    let signature = |op: Id| {
        let name = model.get(op).map_or("", |o| o.name().trim()).to_owned();
        (name, parameters(model, op).len())
    };
    let provided: HashSet<(String, usize)> = lineage
        .iter()
        .flat_map(|&c| operations(c))
        .filter(|&(_, is_abstract)| !is_abstract)
        .map(|(op, _)| signature(op))
        .collect();
    let mut required: Vec<Id> = lineage
        .iter()
        .skip(1)
        .flat_map(|&c| operations(c))
        .filter(|&(_, is_abstract)| is_abstract)
        .map(|(op, _)| op)
        .collect();
    let mut interfaces: Vec<Id> = Vec::new();
    for c in &lineage {
        for &i in index.realized.get(c).into_iter().flatten() {
            for i in generals(model, i) {
                if !interfaces.contains(&i) {
                    interfaces.push(i);
                }
            }
        }
    }
    required.extend(interfaces.iter().flat_map(|&i| operations(i).map(|(op, _)| op)));
    let mut seen = HashSet::new();
    for op in required {
        let signature = signature(op);
        if !signature.0.is_empty() && !provided.contains(&signature) && seen.insert(signature) {
            out.push(Finding::with(Rule::UnimplementedOperation, class, op));
        }
    }
}

/// `id` and its generals, nearest first.
fn generals(model: &Model, id: Id) -> Vec<Id> {
    let mut found = vec![id];
    let mut i = 0;
    while let Some(&current) = found.get(i) {
        for general in model.generals_of(current) {
            if !found.contains(&general) {
                found.push(general);
            }
        }
        i += 1;
    }
    found
}

/// An activity's start, the nodes its flows do not reach from there, and flows out of
/// decisions without a guard. A pin counts as its action; a flow into a connector goes on from
/// every connector of the same name.
fn activity(model: &Model, activity: Id, out: &mut Vec<Finding>) {
    let node = |id: Id| -> Option<ActivityNodeKind> {
        match model.get(id)?.kind() {
            ElementKind::ActivityNode(n) => Some(n.node),
            _ => None,
        }
    };
    let action_of = |id: Id| -> Id {
        match node(id) {
            Some(n) if n.is_pin() => model.get(id).and_then(|p| p.owner()).unwrap_or(id),
            _ => id,
        }
    };
    let mut nodes = Vec::new();
    let mut flows: HashMap<Id, Vec<(Id, Id, bool)>> = HashMap::new();
    for &child in model.children(activity) {
        match model.get(child).map(|c| c.kind()) {
            Some(ElementKind::ActivityNode(n)) => nodes.push((child, n.node)),
            Some(ElementKind::ActivityEdge(e)) => flows
                .entry(action_of(e.source))
                .or_default()
                // A probability says when as well as a guard.
                .push((
                    child,
                    action_of(e.target),
                    e.guard.trim().is_empty() && e.probability.trim().is_empty(),
                )),
            _ => {}
        }
    }
    for &(id, kind) in &nodes {
        let outgoing = flows.get(&id).map_or(&[][..], Vec::as_slice);
        if kind == ActivityNodeKind::Decision && outgoing.len() > 1 {
            for &(flow, _, unguarded) in outgoing {
                if unguarded {
                    out.push(Finding::with(Rule::MissingGuard, flow, id));
                }
            }
        }
    }
    let is_start = |kind: ActivityNodeKind| {
        matches!(
            kind,
            ActivityNodeKind::Initial
                | ActivityNodeKind::ActivityParameter
                | ActivityNodeKind::AcceptEvent
                | ActivityNodeKind::AcceptTimeEvent
        )
    };
    let starts: Vec<Id> = nodes.iter().filter(|(_, k)| is_start(*k)).map(|&(id, _)| id).collect();
    if starts.is_empty() {
        if nodes.iter().any(|(_, k)| k.is_action()) {
            out.push(Finding::new(Rule::NoInitialNode, activity));
        }
        return;
    }
    let mut connectors: HashMap<&str, Vec<Id>> = HashMap::new();
    for &(id, kind) in &nodes {
        if kind == ActivityNodeKind::Connector {
            let name = model.get(id).map_or("", |n| n.name().trim());
            connectors.entry(name).or_default().push(id);
        }
    }
    let mut reached: HashSet<Id> = HashSet::new();
    let mut queue: VecDeque<Id> = starts.into_iter().collect();
    while let Some(id) = queue.pop_front() {
        if !reached.insert(id) {
            continue;
        }
        if node(id) == Some(ActivityNodeKind::Connector) {
            let name = model.get(id).map_or("", |n| n.name().trim());
            queue.extend(connectors.get(name).into_iter().flatten());
        }
        for &(_, target, _) in flows.get(&id).into_iter().flatten() {
            queue.push_back(target);
        }
    }
    for &(id, _) in &nodes {
        if !reached.contains(&id) {
            out.push(Finding::new(Rule::Unreachable, id));
        }
    }
}

/// A state machine's initial pseudostate, the states its transitions do not reach from there,
/// and transitions out of a choice without a guard. Entering a state enters what it holds, and
/// being in a state means being in the states around it, whose transitions leave it too.
fn state_machine(model: &Model, machine: Id, out: &mut Vec<Finding>) {
    let kind = |id: Id| model.get(id).map(|e| e.kind());
    let mut transitions: HashMap<Id, Vec<(Id, Id, bool)>> = HashMap::new();
    for &child in model.children(machine) {
        if let Some(ElementKind::Transition(t)) = kind(child) {
            transitions.entry(t.source).or_default().push((
                child,
                t.target,
                t.guard.trim().is_empty(),
            ));
        }
    }
    let vertices: Vec<Id> = model
        .subtree(machine)
        .into_iter()
        .filter(|&v| kind(v).is_some_and(ElementKind::is_vertex))
        .collect();
    for &v in &vertices {
        let choice = matches!(kind(v), Some(ElementKind::Pseudostate(p))
            if p.pseudostate == PseudostateKind::Choice);
        let outgoing = transitions.get(&v).map_or(&[][..], Vec::as_slice);
        if choice && outgoing.len() > 1 {
            for &(transition, _, unguarded) in outgoing {
                if unguarded {
                    out.push(Finding::with(Rule::MissingGuard, transition, v));
                }
            }
        }
    }
    let initial: Vec<Id> = model
        .children(machine)
        .iter()
        .copied()
        .filter(|&c| {
            matches!(kind(c), Some(ElementKind::Pseudostate(p))
                if p.pseudostate == PseudostateKind::Initial)
        })
        .collect();
    if initial.is_empty() {
        let states = model
            .children(machine)
            .iter()
            .any(|&c| matches!(kind(c), Some(ElementKind::State(_) | ElementKind::FinalState)));
        if states {
            out.push(Finding::new(Rule::NoInitialNode, machine));
        }
        return;
    }
    // Reached: the machine can be in the state. Entered: and in everything it holds.
    let mut reached: HashSet<Id> = HashSet::new();
    let mut entered: HashSet<Id> = HashSet::new();
    let mut queue: VecDeque<Id> = VecDeque::new();
    let mut enter = |v: Id, reached: &mut HashSet<Id>, queue: &mut VecDeque<Id>| {
        if !entered.insert(v) {
            return;
        }
        for inner in model.subtree(v) {
            entered.insert(inner);
            if kind(inner).is_some_and(ElementKind::is_vertex) && reached.insert(inner) {
                queue.push_back(inner);
            }
        }
        for around in model.ancestors(v) {
            if around == machine {
                break;
            }
            if kind(around).is_some_and(ElementKind::is_vertex) && reached.insert(around) {
                queue.push_back(around);
            }
        }
    };
    for v in initial {
        enter(v, &mut reached, &mut queue);
    }
    while let Some(v) = queue.pop_front() {
        for &(_, target, _) in transitions.get(&v).into_iter().flatten() {
            enter(target, &mut reached, &mut queue);
        }
    }
    for v in vertices {
        if matches!(kind(v), Some(ElementKind::State(_) | ElementKind::FinalState))
            && !reached.contains(&v)
        {
            out.push(Finding::new(Rule::Unreachable, v));
        }
    }
}
