//! Model elements: the semantic part of a UML model, independent of any diagram.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::crud::{CrudAccessProps, CrudMatrixProps};
use crate::dfd::{DataFlowProps, DfdNotation, DfdProcessProps};
use crate::diagram::DiagramKind;
use crate::er::{
    ErAttributeProps, ErDisplay, ErDomainProps, ErEntityProps, ErIsAProps, ErNotation,
    ErParticipationProps, ErRelationshipProps, ErSubtypingProps,
};
use crate::id::Id;
use crate::serde_util::is_default;
use crate::table::RequirementTableProps;

/// Everything about an element except its place in the ownership tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementData {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub visibility: Visibility,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stereotypes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tagged_values: Vec<TaggedValue>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub documentation: String,
    /// Constraints on the element, without braces, e.g. `age >= 0` for `{age >= 0}`. Attributes
    /// and operations show them after their text, lines below their name; classes keep them
    /// without showing them, as Astah does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<String>,
    #[serde(flatten)]
    pub kind: ElementKind,
}

impl ElementData {
    pub fn new(name: impl Into<String>, kind: ElementKind) -> Self {
        Self {
            name: name.into(),
            visibility: Visibility::default(),
            stereotypes: Vec::new(),
            tagged_values: Vec::new(),
            documentation: String::new(),
            constraints: Vec::new(),
            kind,
        }
    }

    pub fn with_visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self
    }

    pub fn with_stereotype(mut self, stereotype: impl Into<String>) -> Self {
        self.stereotypes.push(stereotype.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaggedValue {
    pub key: String,
    pub value: String,
}

impl TaggedValue {
    /// A language profile's key in Astah's form (`jude.java.transient`) in UmlCraft's
    /// (`java.transient`); `None` for other keys.
    pub fn neutral_key(key: &str) -> Option<String> {
        const LANGUAGES: [(&str, &str); 3] =
            [("jude.java.", "java."), ("jude.c_sharp.", "csharp."), ("jude.c_plus.", "cpp.")];
        LANGUAGES
            .iter()
            .find_map(|(astah, ours)| key.strip_prefix(astah).map(|rest| format!("{ours}{rest}")))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Visibility {
    #[default]
    Public,
    Protected,
    Package,
    Private,
}

impl Visibility {
    /// UML notation symbol (`+`, `#`, `~`, `-`).
    pub fn symbol(self) -> char {
        match self {
            Self::Public => '+',
            Self::Protected => '#',
            Self::Package => '~',
            Self::Private => '-',
        }
    }

    pub fn from_symbol(symbol: char) -> Option<Self> {
        match symbol {
            '+' => Some(Self::Public),
            '#' => Some(Self::Protected),
            '~' => Some(Self::Package),
            '-' => Some(Self::Private),
            _ => None,
        }
    }
}

/// A multiplicity range such as `1`, `0..1` or `1..*`. `upper == None` means unlimited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Multiplicity {
    pub lower: u32,
    pub upper: Option<u32>,
    /// Written as a lone `*` rather than `0..*`. Astah keeps the two apart.
    pub star: bool,
}

impl Multiplicity {
    pub const ONE: Self = Self { lower: 1, upper: Some(1), star: false };
    pub const OPTIONAL: Self = Self { lower: 0, upper: Some(1), star: false };
    pub const MANY: Self = Self { lower: 0, upper: None, star: true };
    pub const ZERO_OR_MORE: Self = Self { lower: 0, upper: None, star: false };
    pub const ONE_OR_MORE: Self = Self { lower: 1, upper: None, star: false };

    /// From bounds; `0..*` is written out.
    pub const fn range(lower: u32, upper: Option<u32>) -> Self {
        Self { lower, upper, star: false }
    }
}

impl fmt::Display for Multiplicity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.lower, self.upper) {
            (0, None) if self.star => f.write_str("*"),
            (l, Some(u)) if l == u => write!(f, "{l}"),
            (l, Some(u)) => write!(f, "{l}..{u}"),
            (l, None) => write!(f, "{l}..*"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid multiplicity: {0:?}")]
pub struct ParseMultiplicityError(pub String);

impl FromStr for Multiplicity {
    type Err = ParseMultiplicityError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseMultiplicityError(s.to_owned());
        let parse_bound = |b: &str| -> Result<Option<u32>, ParseMultiplicityError> {
            match b.trim() {
                "*" => Ok(None),
                n => crate::parse_count(n).map(Some).ok_or_else(err),
            }
        };
        let result = match s.trim().split_once("..") {
            Some((lower, upper)) => {
                Self::range(parse_bound(lower)?.ok_or_else(err)?, parse_bound(upper)?)
            }
            None => match parse_bound(s)? {
                None => Self::MANY,
                Some(n) => Self::range(n, Some(n)),
            },
        };
        match result.upper {
            Some(upper) if upper < result.lower || upper == 0 => Err(err()),
            _ => Ok(result),
        }
    }
}

impl Serialize for Multiplicity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Multiplicity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Type of an attribute, parameter or operation result: a classifier or template parameter in
/// the model, free text (e.g. `int`, or a type that is not modeled), or a type built from
/// others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TypeRef {
    Element(Id),
    Text(String),
    Expr(Box<TypeExpr>),
}

/// A type built from others: `List<Foo>`, `Foo[]`, `? extends Number`, `const Foo*`. Each part
/// is a type reference of its own, so `List` and `Foo` stay linked to the model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeExpr {
    pub base: TypeRef,
    /// Template arguments, in order. Values such as C++'s `10` are text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<TypeRef>,
    /// Written before the base, e.g. `? extends ` or `const `.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    /// Written after the arguments, e.g. `[]`, `...`, `*` or `&`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub modifier: String,
}

impl TypeRef {
    /// Levels of nesting: 1 for an element or a text, one more for each expression around it.
    pub fn depth(&self) -> usize {
        match self {
            Self::Element(_) | Self::Text(_) => 1,
            Self::Expr(e) => {
                let arguments = e.arguments.iter().map(TypeRef::depth).max().unwrap_or(0);
                1 + e.base.depth().max(arguments)
            }
        }
    }

    /// The referenced elements: the base first, then the arguments in order.
    pub fn ids(&self) -> Vec<Id> {
        let mut ids = Vec::new();
        self.for_each_id(&mut |id| ids.push(id));
        ids
    }

    /// Calls `f` for every referenced element, in the order of [`TypeRef::ids`].
    pub fn for_each_id(&self, f: &mut dyn FnMut(Id)) {
        match self {
            Self::Element(id) => f(*id),
            Self::Text(_) => {}
            Self::Expr(e) => {
                e.base.for_each_id(f);
                e.arguments.iter().for_each(|a| a.for_each_id(f));
            }
        }
    }

    /// Calls `f` for every referenced element, in the order of [`TypeRef::ids`].
    pub fn for_each_id_mut(&mut self, f: &mut dyn FnMut(&mut Id)) {
        match self {
            Self::Element(id) => f(id),
            Self::Text(_) => {}
            Self::Expr(e) => {
                e.base.for_each_id_mut(f);
                e.arguments.iter_mut().for_each(|a| a.for_each_id_mut(f));
            }
        }
    }

    /// Replaces every reference to `target` with free text holding `target_name`. Returns
    /// whether anything changed.
    pub fn unlink(&mut self, target: Id, target_name: &str) -> bool {
        match self {
            Self::Element(id) if *id == target => {
                *self = Self::Text(target_name.to_owned());
                true
            }
            Self::Element(_) | Self::Text(_) => false,
            Self::Expr(e) => {
                let base = e.base.unlink(target, target_name);
                e.arguments
                    .iter_mut()
                    .fold(base, |changed, a| a.unlink(target, target_name) || changed)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassifierProps {
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_abstract: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_leaf: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_active: bool,
    /// A bound class: the template with the arguments for its parameters, in order, such as
    /// `Pair<int,Holder>`. A class without a name of its own is shown by it, as in Astah.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<TypeRef>,
}

impl ClassifierProps {
    /// The template a bound class binds.
    pub fn bound_template(&self) -> Option<Id> {
        match &self.binding {
            Some(TypeRef::Expr(e)) => match e.base {
                TypeRef::Element(id) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttributeProps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_ref: Option<TypeRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplicity: Option<Multiplicity>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_value: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_static: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_derived: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_read_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationProps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypeRef>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_static: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_abstract: bool,
    /// Cannot be overridden (`final` in Java, `sealed` in C#).
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_leaf: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_query: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParameterDirection {
    #[default]
    In,
    Out,
    InOut,
    Return,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParameterProps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_ref: Option<TypeRef>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub direction: ParameterDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplicity: Option<Multiplicity>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_value: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TemplateParameterKind {
    /// Stands for a type, such as Java's `T`.
    #[default]
    Type,
    /// Stands for a value, such as C++'s `int N`.
    Value,
}

/// A formal parameter of a template class, interface, data type or operation: `T extends
/// Number` in Java, `int N = 10` in C++. Its name is the element's name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateParameterProps {
    #[serde(default, skip_serializing_if = "is_default")]
    pub parameter: TemplateParameterKind,
    /// Value parameters: the type of the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_ref: Option<TypeRef>,
    /// Type parameters: the types an argument must conform to (`extends A & B`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<TypeRef>,
    /// Used when no argument is given: a type, or a value as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<TypeRef>,
    /// Takes any number of arguments (C++'s `typename... Ts`).
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_variadic: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifelineProps {
    /// Classifier this lifeline is an instance of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub represents: Option<Id>,
    /// Timing diagrams: the states it can be in and when it changes between them.
    #[serde(default, skip_serializing_if = "crate::timing::LifelineTiming::is_empty")]
    pub timing: crate::timing::LifelineTiming,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageSort {
    #[default]
    Synchronous,
    Asynchronous,
    Reply,
    Create,
    Destroy,
}

/// Where a message comes from or goes to when it does not connect two lifelines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageGate {
    #[default]
    None,
    /// The message comes from outside the interaction; `from` repeats `to`.
    Found,
    /// The message goes outside the interaction; `to` repeats `from`.
    Lost,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageProps {
    #[serde(default, skip_serializing_if = "is_default")]
    pub sort: MessageSort,
    /// Sending lifeline.
    pub from: Id,
    /// Receiving lifeline.
    pub to: Id,
    #[serde(default, skip_serializing_if = "is_default")]
    pub gate: MessageGate,
    /// Operation invoked by this message, if it is modeled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<Id>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arguments: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub return_value: String,
    /// Condition under which the message is sent, shown as `[guard]` before the name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guard: String,
    /// Communication diagrams: the message whose handling sends this one. Its sequence number
    /// continues the activator's (`2.1` after `2`); messages without one are numbered 1, 2, 3
    /// in the order of the interaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activator: Option<Id>,
}

impl MessageProps {
    /// A message of `sort` from lifeline `from` to `to`, with nothing else set.
    pub fn new(sort: MessageSort, from: Id, to: Id) -> Self {
        Self {
            sort,
            from,
            to,
            gate: MessageGate::None,
            operation: None,
            arguments: String::new(),
            return_value: String::new(),
            guard: String::new(),
            activator: None,
        }
    }
}

/// A condition that holds on a lifeline at one point of the interaction, drawn on the lifeline
/// as a rounded box. The condition is the element's name, as in Astah.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateInvariantProps {
    /// The lifeline it holds on.
    pub lifeline: Id,
}

/// The end of a lifeline without a destroy message, drawn as a cross where its line ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminationProps {
    /// The lifeline it ends.
    pub lifeline: Id,
}

/// How long it may take from one message to another (`{d..3*d}`), drawn as a line with an
/// arrow at both ends between their heights. The constraint is the element's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DurationConstraintProps {
    pub from: Id,
    pub to: Id,
}

/// A constraint between two associations (`{xor}`: an object takes part in one of them, never
/// in both), drawn as a dashed line from the middle of one association's line to the middle of
/// the other's, the constraint in braces beside it. The constraint is the element's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintProps {
    pub constrained: [Id; 2],
}

/// When a message may arrive (`{t..t+3}`), written beside its arrowhead. The constraint is the
/// element's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeConstraintProps {
    pub message: Id,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InteractionOperator {
    #[default]
    Alt,
    Opt,
    Loop,
    Par,
    Break,
    Critical,
    Neg,
    Assert,
    Strict,
    Seq,
    Ignore,
    Consider,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedFragmentProps {
    #[serde(default, skip_serializing_if = "is_default")]
    pub operator: InteractionOperator,
    /// Lifelines covered by the fragment.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covered: Vec<Id>,
}

/// A reference from one interaction to another, drawn as a "ref" frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionUseProps {
    /// The interaction this one refers to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refers_to: Option<Id>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arguments: String,
    /// Lifelines covered by the frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covered: Vec<Id>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionOperandProps {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guard: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Navigability {
    #[default]
    Unspecified,
    Navigable,
    NonNavigable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Aggregation {
    #[default]
    None,
    Shared,
    Composite,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssociationEnd {
    pub participant: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplicity: Option<Multiplicity>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub navigability: Navigability,
    #[serde(default, skip_serializing_if = "is_default")]
    pub aggregation: Aggregation,
    #[serde(default, skip_serializing_if = "is_default")]
    pub visibility: Visibility,
    /// Constraints on this end, without braces, e.g. `ordered` for `{ordered}`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_read_only: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_static: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_value: String,
    /// Qualifiers of this end, such as the key of a map.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub qualifiers: Vec<Qualifier>,
}

impl AssociationEnd {
    pub fn new(participant: Id) -> Self {
        Self {
            participant,
            role: String::new(),
            multiplicity: None,
            navigability: Navigability::default(),
            aggregation: Aggregation::default(),
            visibility: Visibility::default(),
            constraints: Vec::new(),
            is_read_only: false,
            is_static: false,
            default_value: String::new(),
            qualifiers: Vec::new(),
        }
    }
}

/// A qualifier of an association end, such as `key : K`: the participant at the other end is
/// looked up by it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Qualifier {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_ref: Option<TypeRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssociationProps {
    pub ends: [AssociationEnd; 2],
    /// The class of an association class: the class box drawn with a dashed line to the
    /// middle of the association's line. UML has one element for both; UmlCraft keeps the
    /// class's name, members and constraints on the class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<Id>,
}

impl AssociationProps {
    /// An association between `a` and `b` with plain ends.
    pub fn new(a: Id, b: Id) -> Self {
        Self { ends: [AssociationEnd::new(a), AssociationEnd::new(b)], class: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralizationProps {
    pub specific: Id,
    pub general: Id,
}

/// Realization, dependency: `client` depends on / realizes `supplier`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectedProps {
    pub client: Id,
    pub supplier: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IncludeProps {
    pub including: Id,
    pub addition: Id,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendProps {
    pub extension: Id,
    pub extended: Id,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extension_points: Vec<Id>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub condition: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentProps {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotated: Vec<Id>,
}

/// What an activity node does: an action, a control node or an object node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityNodeKind {
    #[default]
    Action,
    Initial,
    /// Ends the whole activity.
    ActivityFinal,
    /// Ends only the flow that reaches it.
    FlowFinal,
    Decision,
    Merge,
    Fork,
    Join,
    /// Objects passed along object flows.
    Object,
    /// An action that sends a signal, drawn as a pentagon pointing right.
    SendSignal,
    /// An action that waits for an event, drawn with a notch on its left.
    AcceptEvent,
    /// An action that waits for a point in time, drawn as an hourglass.
    AcceptTimeEvent,
    /// An action that calls another activity ([`ActivityNodeProps::behavior`]), drawn with a
    /// rake.
    CallBehavior,
    /// Continues a flow elsewhere: a small circle with a label, the flow going on from the
    /// connector of the same name.
    Connector,
    /// An object node on the border of an action, for what the action takes. Owned by the
    /// action.
    InputPin,
    /// An object node on the border of an action, for what the action gives. Owned by the
    /// action.
    OutputPin,
    /// An object node on the border of the activity's frame: an input or output of the whole
    /// activity.
    ActivityParameter,
}

/// The order in which an object node hands on the objects it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ObjectOrdering {
    Unordered,
    Ordered,
    /// Last in, first out.
    Lifo,
    /// First in, first out, UML's default.
    Fifo,
}

impl ObjectOrdering {
    pub const ALL: [Self; 4] = [Self::Unordered, Self::Ordered, Self::Lifo, Self::Fifo];

    /// The name as UML and Astah write it (`{ordering=FIFO}`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unordered => "unordered",
            Self::Ordered => "ordered",
            Self::Lifo => "LIFO",
            Self::Fifo => "FIFO",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.as_str().eq_ignore_ascii_case(text.trim()))
    }
}

/// What the action an object node feeds or comes from does to its objects (UML's
/// `ObjectFlowEffectKind`), as Astah offers it on object nodes and pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ObjectEffect {
    Create,
    Read,
    Update,
    Delete,
}

impl ObjectEffect {
    pub const ALL: [Self; 4] = [Self::Create, Self::Read, Self::Update, Self::Delete];

    /// The name as UML and Astah write it (`{create}`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Read => "read",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.as_str().eq_ignore_ascii_case(text.trim()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityNodeProps {
    #[serde(default, skip_serializing_if = "is_default")]
    pub node: ActivityNodeKind,
    /// Object nodes, pins and activity parameters: the type of the objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_ref: Option<TypeRef>,
    /// Object nodes: the state the objects are in (`filled` in `Order [filled]`); empty for
    /// none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub in_state: String,
    /// Object nodes: the order objects leave in; unset, none is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering: Option<ObjectOrdering>,
    /// Object nodes: how many objects the node holds at most, as written (`3`, `*`); empty
    /// for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub upper_bound: String,
    /// Object nodes: how many objects pass per time (SysML's `{rate=5/s}`), as written; empty
    /// for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rate: String,
    /// Object nodes: objects flow in and out while the action runs (`{stream}`).
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_stream: bool,
    /// Object nodes: the objects are control tokens (UML's `isControl`, `{control}`); on a
    /// pin it makes a control pin.
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_control: bool,
    /// Object nodes: what the action does to the objects (`{create}`); unset, none is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<ObjectEffect>,
    /// Pins and object nodes: the objects are exceptions, marked by a small triangle beside
    /// the node (an exception pin).
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_exception: bool,
    /// Call behavior actions: the activity called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior: Option<Id>,
}

impl ActivityNodeKind {
    /// Whether flows may leave a node of this kind.
    pub fn has_outgoing(self) -> bool {
        !matches!(self, Self::ActivityFinal | Self::FlowFinal | Self::InputPin)
    }

    /// Whether flows may enter a node of this kind.
    pub fn has_incoming(self) -> bool {
        !matches!(self, Self::Initial | Self::OutputPin)
    }

    /// Actions of every kind: what pins sit on.
    pub fn is_action(self) -> bool {
        matches!(
            self,
            Self::Action
                | Self::SendSignal
                | Self::AcceptEvent
                | Self::AcceptTimeEvent
                | Self::CallBehavior
        )
    }

    pub fn is_pin(self) -> bool {
        matches!(self, Self::InputPin | Self::OutputPin)
    }

    /// Nodes that hold objects: object nodes, pins and activity parameters, which have a
    /// type, a state and the object node properties.
    pub fn is_object(self) -> bool {
        matches!(self, Self::Object | Self::InputPin | Self::OutputPin | Self::ActivityParameter)
    }

    /// Whether nodes of this kind have a name of their own: actions, object nodes and
    /// connectors. Control nodes stay unnamed.
    pub fn is_named(self) -> bool {
        self.is_action() || self.is_object() || self == Self::Connector
    }
}

impl ActivityNodeProps {
    /// The object node properties as UML writes them below the node: `{create}`,
    /// `{ordering=FIFO}`, `{upperBound=3}`, `{control}`, `{stream}`, in Astah's order, which
    /// puts the effect last for activity parameters; then SysML's `{rate=5/s}`.
    pub fn property_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let effect = self.effect.map(|e| format!("{{{}}}", e.as_str()));
        let parameter = self.node == ActivityNodeKind::ActivityParameter;
        if !parameter {
            lines.extend(effect.clone());
        }
        if let Some(o) = self.ordering {
            lines.push(format!("{{ordering={}}}", o.as_str()));
        }
        if !self.upper_bound.is_empty() {
            lines.push(format!("{{upperBound={}}}", self.upper_bound));
        }
        if self.is_control {
            lines.push("{control}".to_owned());
        }
        if parameter {
            lines.extend(effect);
        }
        if self.is_stream {
            lines.push("{stream}".to_owned());
        }
        if !self.rate.is_empty() {
            lines.push(format!("{{rate={}}}", self.rate));
        }
        lines
    }
}

/// A control or object flow between two activity nodes. It is an object flow when one of its
/// ends is an object node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEdgeProps {
    pub source: Id,
    pub target: Id,
    /// Condition for taking the flow, without brackets.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guard: String,
    /// SysML: how much flows per time (`5/s`), as written; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rate: String,
    /// SysML: how likely the flow is taken out of a decision or an object node (`0.9`), as
    /// written; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub probability: String,
}

impl ActivityEdgeProps {
    /// A flow with nothing said about it.
    pub fn new(source: Id, target: Id) -> Self {
        Self {
            source,
            target,
            guard: String::new(),
            rate: String::new(),
            probability: String::new(),
        }
    }

    /// The guard, rate and probability as written at the flow: `[full] {rate=5/s}`; empty for
    /// none.
    pub fn label(&self) -> String {
        [
            ("[", &self.guard, "]"),
            ("{rate=", &self.rate, "}"),
            ("{probability=", &self.probability, "}"),
        ]
        .into_iter()
        .filter(|(_, text, _)| !text.trim().is_empty())
        .map(|(before, text, after)| format!("{before}{}{after}", text.trim()))
        .collect::<Vec<_>>()
        .join(" ")
    }
}

/// Internal activities of a state, as `entry / …`, `do / …` and `exit / …`, and the state
/// machine a submachine state stands for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateProps {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entry: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub do_activity: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exit: String,
    /// Submachine states: the state machine whose states this state stands for. Such a state
    /// has no substates of its own, only stub states and entry and exit points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submachine: Option<Id>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PseudostateKind {
    #[default]
    Initial,
    Choice,
    Junction,
    Fork,
    Join,
    ShallowHistory,
    DeepHistory,
    /// Where transitions enter a composite state, a submachine state or the state machine: a
    /// small circle on its border, owned by it.
    EntryPoint,
    /// Where transitions leave a composite state, a submachine state or the state machine: a
    /// crossed circle on its border, owned by it.
    ExitPoint,
    /// Astah's stub state: a named bar inside a submachine state, owned by it, standing for a
    /// state of the submachine that transitions lead to or come from.
    StubState,
}

impl PseudostateKind {
    /// Entry and exit points, which sit on the border of their state or of the frame.
    pub fn is_border_point(self) -> bool {
        matches!(self, Self::EntryPoint | Self::ExitPoint)
    }

    /// Whether pseudostates of this kind show their name: entry and exit points and stub
    /// states do, the other kinds stay unnamed.
    pub fn is_named(self) -> bool {
        matches!(self, Self::EntryPoint | Self::ExitPoint | Self::StubState)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PseudostateProps {
    #[serde(default, skip_serializing_if = "is_default")]
    pub pseudostate: PseudostateKind,
}

/// A transition between two vertices of a state machine, labeled `trigger [guard] / effect`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionProps {
    pub source: Id,
    pub target: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trigger: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guard: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effect: String,
}

impl TransitionProps {
    /// The label as UML writes it: `trigger [guard] / effect`, leaving out what is empty.
    pub fn label(&self) -> String {
        transition_label(&self.trigger, &self.guard, &self.effect)
    }

    /// Sets trigger, guard and effect from a label `trigger [guard] / effect`, as for
    /// internal transitions.
    pub fn set_label(&mut self, text: &str) {
        let InternalTransitionProps { trigger, guard, effect } =
            InternalTransitionProps::parse(text);
        (self.trigger, self.guard, self.effect) = (trigger, guard, effect);
    }
}

/// A transition that does not leave its state, such as `keypress [ready] / echo`. It is listed
/// in the state's compartment below entry, do and exit instead of being drawn as a line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InternalTransitionProps {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trigger: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guard: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effect: String,
}

impl InternalTransitionProps {
    /// `trigger [guard] / effect`, as for transitions.
    pub fn label(&self) -> String {
        transition_label(&self.trigger, &self.guard, &self.effect)
    }

    /// Reads `trigger [guard] / effect`; each part may be left out. The effect starts at the
    /// first `/` outside brackets and parentheses, and the guard is the last bracket group
    /// before it, so a guard `[a/b > 1]`, a trigger `after(1/2 s)` or `x[0]` stay whole.
    pub fn parse(text: &str) -> Self {
        let mut depth = 0usize;
        let mut guard_start = None;
        let mut slash = None;
        for (i, c) in text.char_indices() {
            match c {
                '[' if depth == 0 => {
                    guard_start = Some(i);
                    depth += 1;
                }
                '[' | '(' => depth += 1,
                ']' | ')' => depth = depth.saturating_sub(1),
                '/' if depth == 0 => {
                    slash = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let (head, effect) = match slash {
            Some(i) => (&text[..i], text[i + 1..].trim()),
            None => (text, ""),
        };
        let (trigger, guard) = match guard_start {
            Some(i) => {
                let rest = &head[i + 1..];
                (head[..i].trim(), rest.rsplit_once(']').map_or(rest, |(g, _)| g).trim())
            }
            None => (head.trim(), ""),
        };
        Self { trigger: trigger.to_owned(), guard: guard.to_owned(), effect: effect.to_owned() }
    }
}

fn transition_label(trigger: &str, guard: &str, effect: &str) -> String {
    let mut parts = Vec::new();
    if !trigger.trim().is_empty() {
        parts.push(trigger.trim().to_owned());
    }
    if !guard.trim().is_empty() {
        parts.push(format!("[{}]", guard.trim()));
    }
    if !effect.trim().is_empty() {
        parts.push(format!("/ {}", effect.trim()));
    }
    parts.join(" ")
}

/// What an instance specification shows: an object, a component instance or a node instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstanceKind {
    #[default]
    Object,
    Component,
    Node,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceProps {
    #[serde(default, skip_serializing_if = "is_default")]
    pub instance: InstanceKind,
    /// The classifier this is an instance of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classifier: Option<Id>,
}

/// The value an object gives one attribute of its classifier, such as `total = 42`. Owned by
/// the object and named like the attribute; deleting the attribute deletes its slots.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotProps {
    /// The attribute this slot gives a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribute: Option<Id>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
}

/// One end of a link: the object it connects and how the link reaches it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkEnd {
    pub instance: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub navigability: Navigability,
    #[serde(default, skip_serializing_if = "is_default")]
    pub aggregation: Aggregation,
}

impl LinkEnd {
    pub fn new(instance: Id) -> Self {
        Self {
            instance,
            role: String::new(),
            navigability: Navigability::default(),
            aggregation: Aggregation::default(),
        }
    }
}

/// A link between two objects: an instance of an association.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkProps {
    pub ends: [LinkEnd; 2],
    /// The association this link is an instance of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub association: Option<Id>,
}

/// A port of a class or component: where it interacts with its surroundings, drawn as a small
/// square on the border of the class or of a part typed by it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortProps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_ref: Option<TypeRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplicity: Option<Multiplicity>,
    /// Requests go to the behavior of the class itself rather than to one of its parts.
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_behavior: bool,
}

/// One end of a connector: a part (an attribute of the class that owns the connector), a port of
/// that class, or a port of a part's type, together with the part it is reached through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorEnd {
    /// The part or port connected.
    pub role: Id,
    /// When `role` is the port of a part's type: that part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_with_port: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplicity: Option<Multiplicity>,
}

impl ConnectorEnd {
    pub fn new(role: Id, part_with_port: Option<Id>) -> Self {
        Self { role, part_with_port, multiplicity: None }
    }
}

/// A connector between two parts or ports inside a structured class (composite structure
/// diagrams).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorProps {
    pub ends: [ConnectorEnd; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagramProps {
    pub diagram: DiagramKind,
    /// Sequence diagrams: leave out the numbers before message names ("2.1: ").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_message_numbers: bool,
    /// Sequence diagrams: leave out the return values after calls ("submit() : ok").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_return_values: bool,
    /// Sequence diagrams: number the messages 1, 2, 3 … from top to bottom instead of below
    /// the message that started the bar they leave ("2.1").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flat_message_numbers: bool,
    /// Sequence diagrams: keep the frame for the layout but do not draw it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_frame: bool,
    /// Class diagrams: an object diagram, whose palette starts with Object and Link.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub objects: bool,
    /// ER diagrams: Chen, IE or IDEF1X.
    #[serde(default, skip_serializing_if = "is_default")]
    pub notation: ErNotation,
    /// ER diagrams in Chen: cardinalities read at their entity, `(min,max)` of how often each
    /// of its instances takes part, instead of look-across (the default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub look_here: bool,
    /// ER diagrams in Chen: cardinalities as Chen's ratios, the maximum of the look-across
    /// cardinality alone (`1` for `[1,1]`, `n` for `[0,n]`), instead of `[min,max]` or
    /// `look_here`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ratios: bool,
    /// ER diagrams in IE or IDEF1X: what the entities list.
    #[serde(default, skip_serializing_if = "is_default")]
    pub er_display: ErDisplay,
    /// ER diagrams: show the physical names of entities and attributes (the database's).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub physical_names: bool,
    /// Data flow diagrams: DeMarco or Gane and Sarson.
    #[serde(default, skip_serializing_if = "is_default")]
    pub dfd_notation: DfdNotation,
    /// Requirement tables: the columns, order and which requirements to list.
    #[serde(default, skip_serializing_if = "is_default")]
    pub requirement_table: RequirementTableProps,
    /// CRUD matrices: the functions and data on the axes, and what the matrix shows of them.
    #[serde(default, skip_serializing_if = "is_default")]
    pub crud: CrudMatrixProps,
    /// Traceability maps: where the map starts and how far it goes.
    #[serde(default, skip_serializing_if = "is_default")]
    pub trace: crate::trace::TraceabilityProps,
    /// Timing diagrams: the time axis.
    #[serde(default, skip_serializing_if = "is_default")]
    pub timing: crate::timing::TimingProps,
    /// State machine diagrams: a state with no activities, internal transitions, regions or
    /// substates shows only its name, centered, as the UML specification draws a simple state,
    /// instead of its name above a line with nothing below (as Astah draws every state).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub simple_states: bool,
    /// Use case, sequence, state machine and activity diagrams: drawn as SysML's, with its
    /// header in the frame (`act [activity] Ride [Overview]`) and its tools in the palette.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sysml: bool,
}

impl DiagramProps {
    /// A diagram of `diagram` with every setting at its default.
    pub fn new(diagram: DiagramKind) -> Self {
        Self {
            diagram,
            hide_message_numbers: false,
            hide_return_values: false,
            flat_message_numbers: false,
            hide_frame: false,
            objects: false,
            notation: ErNotation::default(),
            look_here: false,
            ratios: false,
            er_display: ErDisplay::default(),
            physical_names: false,
            dfd_notation: DfdNotation::default(),
            requirement_table: RequirementTableProps::default(),
            crud: CrudMatrixProps::default(),
            trace: crate::trace::TraceabilityProps::default(),
            timing: crate::timing::TimingProps::default(),
            simple_states: false,
            sysml: false,
        }
    }
}

/// A SysML requirement: what is required, with an identifier of the user's own (`REQ-1`).
/// Requirements nest: a requirement owns the requirements it contains.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequirementProps {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identifier: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

/// A SysML test case, which verifies requirements, with an identifier of the user's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCaseProps {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identifier: String,
}

/// The relationships of SysML's requirement diagrams. Each is a dependency carrying its
/// stereotype, as in SysML and in Astah's files: client and supplier as below, the arrow
/// pointing at the supplier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequirementRelation {
    /// A requirement derived from another one (client: the derived one).
    DeriveReqt,
    /// A requirement that is a read-only copy of another one (client: the copy).
    Copy,
    /// A model element that satisfies a requirement.
    Satisfy,
    /// A test case that verifies a requirement.
    Verify,
    /// A model element that makes a requirement more precise.
    Refine,
    /// A requirement traced to another one.
    Trace,
}

impl RequirementRelation {
    pub const ALL: [Self; 6] =
        [Self::DeriveReqt, Self::Copy, Self::Satisfy, Self::Verify, Self::Refine, Self::Trace];

    /// The stereotype the dependency carries, as SysML and Astah spell it.
    pub fn stereotype(self) -> &'static str {
        match self {
            Self::DeriveReqt => "deriveReqt",
            Self::Copy => "copy",
            Self::Satisfy => "satisfy",
            Self::Verify => "verify",
            Self::Refine => "refine",
            Self::Trace => "trace",
        }
    }

    /// The relation a dependency with these stereotypes stands for.
    pub fn of(stereotypes: &[String]) -> Option<Self> {
        Self::ALL.into_iter().find(|r| stereotypes.iter().any(|s| s == r.stereotype()))
    }

    /// Whether the relation may run from an element of kind `client` to one of kind
    /// `supplier`: SysML's rules, which Astah's API enforces.
    pub fn accepts(self, client: &ElementKind, supplier: &ElementKind) -> bool {
        let requirement = |k: &ElementKind| matches!(k, ElementKind::Requirement(_));
        match self {
            Self::DeriveReqt | Self::Copy | Self::Trace => {
                requirement(client) && requirement(supplier)
            }
            Self::Verify => matches!(client, ElementKind::TestCase(_)) && requirement(supplier),
            Self::Satisfy | Self::Refine => {
                requirement(supplier)
                    && !matches!(client, ElementKind::TestCase(_))
                    && (client.is_classifier()
                        || matches!(
                            client,
                            ElementKind::Requirement(_)
                                | ElementKind::Package
                                | ElementKind::Instance(_)
                                | ElementKind::Port(_)
                                | ElementKind::Attribute(_)
                                | ElementKind::Operation(_)
                        ))
            }
        }
    }
}

/// The shapes of flowcharts. Each is an action carrying the shape's stereotype, drawn as the
/// shape when its presentation is iconic, as in Astah's files (its "Basic" flowchart palette).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlowShape {
    Process,
    PredefinedProcess,
    ManualOperation,
    Preparation,
    Server,
    Machine,
    Data,
    StoredData,
    InternalStorage,
    SequentialStorage,
    Disk,
    Database,
    Document,
    ManualInput,
    Card,
    Display,
    Decision,
    LoopStart,
    LoopEnd,
    OffPageConnector,
}

impl FlowShape {
    pub const ALL: [Self; 20] = [
        Self::Process,
        Self::PredefinedProcess,
        Self::ManualOperation,
        Self::Preparation,
        Self::Server,
        Self::Machine,
        Self::Data,
        Self::StoredData,
        Self::InternalStorage,
        Self::SequentialStorage,
        Self::Disk,
        Self::Database,
        Self::Document,
        Self::ManualInput,
        Self::Card,
        Self::Display,
        Self::Decision,
        Self::LoopStart,
        Self::LoopEnd,
        Self::OffPageConnector,
    ];

    /// The stereotype the action carries, as Astah spells it.
    pub fn stereotype(self) -> &'static str {
        match self {
            Self::Process => "flow_process",
            Self::PredefinedProcess => "predefined_process",
            Self::ManualOperation => "hand_work",
            Self::Preparation => "preparation",
            Self::Server => "server",
            Self::Machine => "machine",
            Self::Data => "data",
            Self::StoredData => "stored_data",
            Self::InternalStorage => "internal_storage",
            Self::SequentialStorage => "sequential_storage",
            Self::Disk => "disk",
            Self::Database => "database",
            Self::Document => "document",
            Self::ManualInput => "hand_inputting",
            Self::Card => "card",
            Self::Display => "display",
            Self::Decision => "judgement",
            Self::LoopStart => "roop_start",
            Self::LoopEnd => "roop_end",
            Self::OffPageConnector => "external_connector",
        }
    }

    /// The shape an action with these stereotypes is drawn as: its first stereotype's.
    pub fn of(stereotypes: &[String]) -> Option<Self> {
        let first = stereotypes.first()?;
        Self::ALL.into_iter().find(|s| s.stereotype() == first)
    }
}

/// Marks what a source import made and may change or delete on a new import: associations made
/// from fields, structograms made from method bodies until they are edited by hand.
pub const IMPORTED_TAG: &str = "umlcraft.imported";

/// A structogram in its normal form (`umlcraft_nsd::content`), optionally showing the method
/// of an operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructogramProps {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<Id>,
    pub structogram: umlcraft_nsd::Diagram,
}

impl StructogramProps {
    pub fn new(structogram: &umlcraft_nsd::Diagram) -> Self {
        Self { operation: None, structogram: umlcraft_nsd::content::normalize(structogram) }
    }
}

/// The metaclass of an element together with its metaclass-specific properties.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ElementKind {
    /// Root of the ownership tree; exactly one per model.
    Model,
    Package,
    Class(ClassifierProps),
    Interface(ClassifierProps),
    Enumeration(ClassifierProps),
    DataType(ClassifierProps),
    EnumerationLiteral,
    Attribute(AttributeProps),
    Operation(OperationProps),
    Parameter(ParameterProps),
    TemplateParameter(TemplateParameterProps),
    Actor(ClassifierProps),
    UseCase(ClassifierProps),
    Component(ClassifierProps),
    Artifact(ClassifierProps),
    /// A deployment target such as a server or a device.
    Node(ClassifierProps),
    /// An instance specification: an object, a component instance or a node instance.
    Instance(InstanceProps),
    /// The value of one attribute in an object.
    Slot(SlotProps),
    /// A port of a class or component (composite structure diagrams).
    Port(PortProps),
    /// Connects two parts or ports inside a structured class.
    Connector(ConnectorProps),
    ExtensionPoint,
    /// The system (subject) whose use cases are drawn inside its boundary.
    SystemBoundary,
    Interaction,
    Lifeline(LifelineProps),
    Message(MessageProps),
    CombinedFragment(CombinedFragmentProps),
    InteractionOperand(InteractionOperandProps),
    InteractionUse(InteractionUseProps),
    /// Sequence diagrams: a condition on a lifeline at a point in time.
    StateInvariant(StateInvariantProps),
    /// Sequence diagrams: a lifeline's end (×) without a destroy message.
    Termination(TerminationProps),
    /// Sequence diagrams: a constraint on the time between two messages.
    DurationConstraint(DurationConstraintProps),
    /// Sequence diagrams: a constraint on the time a message arrives.
    TimeConstraint(TimeConstraintProps),
    /// Owns the nodes, flows and partitions of activity diagrams.
    Activity,
    ActivityNode(ActivityNodeProps),
    ActivityEdge(ActivityEdgeProps),
    /// A swimlane. Which nodes lie in it follows from the diagram, as for system boundaries.
    Partition,
    /// Owns the states and transitions of a state machine diagram.
    StateMachine,
    /// A state; it is a composite state when it owns states of its own, and an orthogonal one
    /// when it owns regions.
    State(StateProps),
    /// One of the parts of an orthogonal state that are active at the same time; it owns the
    /// substates drawn in it.
    Region,
    FinalState,
    Pseudostate(PseudostateProps),
    Transition(TransitionProps),
    InternalTransition(InternalTransitionProps),
    Association(AssociationProps),
    /// A link between two objects, drawn on object (class) diagrams.
    Link(LinkProps),
    Generalization(GeneralizationProps),
    Realization(DirectedProps),
    Dependency(DirectedProps),
    Include(IncludeProps),
    Extend(ExtendProps),
    Comment(CommentProps),
    /// A constraint between two associations, such as `{xor}`.
    Constraint(ConstraintProps),
    Diagram(DiagramProps),
    /// A Nassi-Shneiderman diagram. It has no view: the structogram is its content.
    Structogram(StructogramProps),
    /// Entity-relationship diagrams (see [`crate::er`]).
    ErEntity(ErEntityProps),
    ErAttribute(ErAttributeProps),
    ErRelationship(ErRelationshipProps),
    ErIsA(ErIsAProps),
    ErParticipation(ErParticipationProps),
    ErSubtyping(ErSubtypingProps),
    ErDomain(ErDomainProps),
    /// SysML requirement diagrams: a requirement and a test case.
    Requirement(RequirementProps),
    TestCase(TestCaseProps),
    /// Data flow diagrams (see [`crate::dfd`]).
    DfdProcess(DfdProcessProps),
    ExternalEntity,
    DataStore,
    DfdAnchor,
    DataFlow(DataFlowProps),
    /// What a function does with data, as CRUD matrices show it (see [`crate::crud`]).
    CrudAccess(CrudAccessProps),
}

/// How an element refers to another element, and what the target must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefRole {
    AssociationEnd,
    Specific,
    General,
    Client,
    Supplier,
    Including,
    Addition,
    Extension,
    Extended,
    MessageEnd,
    Type,
    Represents,
    Operation,
    Covered,
    ExtensionPoint,
    Annotated,
    FlowEnd,
    TransitionEnd,
    Classifier,
    RefersTo,
    /// A slot's attribute.
    DefiningAttribute,
    /// The objects a link connects.
    LinkEnd,
    /// The association a link is an instance of.
    Instantiates,
    /// The parts and ports a connector connects.
    ConnectorEnd,
    /// The part through which a connector reaches the port of the part's type.
    PartWithPort,
    /// The activity a call behavior action calls.
    Calls,
    /// The state machine a submachine state stands for.
    Submachine,
    /// The lifeline a state invariant holds on or a termination ends.
    OnLifeline,
    /// The messages a duration or time constraint applies to.
    Constrained,
    /// The associations a constraint between associations (`{xor}`) relates.
    ConstrainedAssociation,
    /// The class of an association class.
    AssociationClass,
    /// The relationship (or associative entity) of an ER participation.
    ErRelationship,
    /// The entity of an ER participation.
    ErParticipant,
    /// The IS-A of an ER subtyping.
    ErIsA,
    /// The super- or subtype of an ER subtyping.
    ErSubtype,
    /// The relationship or subtyping an ER foreign key column belongs to.
    ErForeignKey,
    /// The attribute that tells the subtypes of an IS-A apart.
    ErDiscriminator,
    /// The message whose handling sends a message of a communication diagram.
    Activator,
    /// The ends of a data flow.
    DataFlowEnd,
    /// The data flow diagram that shows a process's inside.
    Detail,
    /// The function (use case, process, action) of a CRUD access.
    CrudFunction,
    /// The data (ER entity, class, data store) of a CRUD access.
    CrudData,
    /// The elements and diagrams on the axes of a CRUD matrix.
    CrudAxis,
    /// The element a traceability map starts at.
    TraceRoot,
}

impl RefRole {
    /// A strong reference cannot dangle: deleting the target deletes the referrer as well.
    /// A weak reference is unlinked instead (see [`ElementKind::unlink`]).
    pub fn is_strong(self) -> bool {
        matches!(
            self,
            Self::AssociationEnd
                | Self::Specific
                | Self::General
                | Self::Client
                | Self::Supplier
                | Self::Including
                | Self::Addition
                | Self::Extension
                | Self::Extended
                | Self::MessageEnd
                | Self::FlowEnd
                | Self::TransitionEnd
                | Self::LinkEnd
                | Self::DefiningAttribute
                | Self::ConnectorEnd
                | Self::OnLifeline
                | Self::Constrained
                | Self::ConstrainedAssociation
                | Self::ErRelationship
                | Self::ErParticipant
                | Self::ErIsA
                | Self::ErSubtype
                | Self::DataFlowEnd
                | Self::CrudFunction
                | Self::CrudData
        )
    }

    /// Whether an element of `target` kind may be referenced in this role.
    pub fn accepts(self, target: &ElementKind) -> bool {
        match self {
            Self::AssociationEnd
            | Self::Specific
            | Self::General
            | Self::Represents
            | Self::Classifier => target.is_classifier(),
            Self::Type => {
                target.is_classifier() || matches!(target, ElementKind::TemplateParameter(_))
            }
            Self::Including | Self::Addition | Self::Extension | Self::Extended => {
                matches!(target, ElementKind::UseCase(_))
            }
            Self::MessageEnd | Self::Covered | Self::OnLifeline => {
                matches!(target, ElementKind::Lifeline(_))
            }
            Self::Activator => matches!(target, ElementKind::Message(_)),
            // Timing diagrams constrain times on a lifeline.
            Self::Constrained => {
                matches!(target, ElementKind::Message(_) | ElementKind::Lifeline(_))
            }
            Self::ConstrainedAssociation => matches!(target, ElementKind::Association(_)),
            Self::Operation => matches!(target, ElementKind::Operation(_)),
            Self::ExtensionPoint => matches!(target, ElementKind::ExtensionPoint),
            Self::FlowEnd => matches!(target, ElementKind::ActivityNode(_)),
            Self::RefersTo => matches!(target, ElementKind::Interaction),
            Self::TransitionEnd => target.is_vertex(),
            Self::DefiningAttribute => matches!(target, ElementKind::Attribute(_)),
            // Objects, or the lifelines of a communication diagram.
            Self::LinkEnd => matches!(target, ElementKind::Instance(_) | ElementKind::Lifeline(_)),
            Self::Instantiates => matches!(target, ElementKind::Association(_)),
            Self::ConnectorEnd => {
                matches!(target, ElementKind::Attribute(_) | ElementKind::Port(_))
            }
            Self::PartWithPort => matches!(target, ElementKind::Attribute(_)),
            Self::Calls => matches!(target, ElementKind::Activity),
            Self::AssociationClass => matches!(target, ElementKind::Class(_)),
            Self::Submachine => matches!(target, ElementKind::StateMachine),
            Self::ErRelationship => matches!(
                target,
                ElementKind::ErRelationship(_)
                    | ElementKind::ErEntity(ErEntityProps { associative: true, .. })
            ),
            Self::ErParticipant | Self::ErSubtype => matches!(target, ElementKind::ErEntity(_)),
            Self::ErIsA => matches!(target, ElementKind::ErIsA(_)),
            Self::ErForeignKey => {
                matches!(target, ElementKind::ErRelationship(_) | ElementKind::ErSubtyping(_))
            }
            Self::ErDiscriminator => matches!(target, ElementKind::ErAttribute(_)),
            Self::DataFlowEnd => target.is_data_flow_node(),
            Self::Detail => matches!(target, ElementKind::Diagram(_)),
            Self::CrudFunction => target.is_crud_function(),
            Self::CrudData => target.is_crud_data(),
            Self::CrudAxis => !matches!(target, ElementKind::Model),
            Self::TraceRoot => !matches!(target, ElementKind::Diagram(_)),
            Self::Client | Self::Supplier | Self::Annotated => !matches!(
                target,
                ElementKind::Model | ElementKind::Diagram(_) | ElementKind::Structogram(_)
            ),
        }
    }

    /// The roles whose [`accepts`](Self::accepts) looks at a target's properties, not only at
    /// its metaclass. A role that starts to must be listed here.
    const READING_PROPERTIES: [RefRole; 1] = [Self::ErRelationship];

    /// Whether every role accepts `a` exactly if it accepts `b`, two kinds of the same
    /// metaclass: then an element may change from one to the other without checking what
    /// refers to it.
    pub fn accepts_alike(a: &ElementKind, b: &ElementKind) -> bool {
        Self::READING_PROPERTIES.iter().all(|role| role.accepts(a) == role.accepts(b))
    }
}

impl ElementKind {
    pub fn class() -> Self {
        Self::Class(ClassifierProps::default())
    }

    pub fn interface() -> Self {
        Self::Interface(ClassifierProps::default())
    }

    pub fn actor() -> Self {
        Self::Actor(ClassifierProps::default())
    }

    pub fn use_case() -> Self {
        Self::UseCase(ClassifierProps::default())
    }

    pub fn attribute(type_ref: Option<TypeRef>) -> Self {
        Self::Attribute(AttributeProps { type_ref, ..Default::default() })
    }

    pub fn operation(return_type: Option<TypeRef>) -> Self {
        Self::Operation(OperationProps { return_type, ..Default::default() })
    }

    pub fn association(a: Id, b: Id) -> Self {
        Self::Association(AssociationProps::new(a, b))
    }

    pub fn link(a: Id, b: Id) -> Self {
        Self::Link(LinkProps { ends: [LinkEnd::new(a), LinkEnd::new(b)], association: None })
    }

    pub fn port(type_ref: Option<TypeRef>) -> Self {
        Self::Port(PortProps { type_ref, ..Default::default() })
    }

    pub fn connector(a: ConnectorEnd, b: ConnectorEnd) -> Self {
        Self::Connector(ConnectorProps { ends: [a, b] })
    }

    pub fn generalization(specific: Id, general: Id) -> Self {
        Self::Generalization(GeneralizationProps { specific, general })
    }

    pub fn message(sort: MessageSort, from: Id, to: Id) -> Self {
        Self::Message(MessageProps::new(sort, from, to))
    }

    pub fn activity_node(node: ActivityNodeKind) -> Self {
        Self::ActivityNode(ActivityNodeProps { node, ..Default::default() })
    }

    pub fn flow(source: Id, target: Id) -> Self {
        Self::ActivityEdge(ActivityEdgeProps::new(source, target))
    }

    pub fn pseudostate(pseudostate: PseudostateKind) -> Self {
        Self::Pseudostate(PseudostateProps { pseudostate })
    }

    pub fn transition(source: Id, target: Id) -> Self {
        Self::Transition(TransitionProps {
            source,
            target,
            trigger: String::new(),
            guard: String::new(),
            effect: String::new(),
        })
    }

    pub fn diagram(diagram: DiagramKind) -> Self {
        Self::Diagram(DiagramProps::new(diagram))
    }

    /// An object diagram: a class diagram whose palette starts with Object and Link.
    pub fn object_diagram() -> Self {
        Self::Diagram(DiagramProps { objects: true, ..DiagramProps::new(DiagramKind::Class) })
    }

    /// Stable, lower camel case metaclass name, as used in files.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Package => "package",
            Self::Class(_) => "class",
            Self::Interface(_) => "interface",
            Self::Enumeration(_) => "enumeration",
            Self::DataType(_) => "dataType",
            Self::EnumerationLiteral => "enumerationLiteral",
            Self::Attribute(_) => "attribute",
            Self::Operation(_) => "operation",
            Self::Parameter(_) => "parameter",
            Self::TemplateParameter(_) => "templateParameter",
            Self::Actor(_) => "actor",
            Self::UseCase(_) => "useCase",
            Self::Component(_) => "component",
            Self::Artifact(_) => "artifact",
            Self::Node(_) => "node",
            Self::Instance(_) => "instance",
            Self::Slot(_) => "slot",
            Self::Port(_) => "port",
            Self::Connector(_) => "connector",
            Self::ExtensionPoint => "extensionPoint",
            Self::SystemBoundary => "systemBoundary",
            Self::Interaction => "interaction",
            Self::Lifeline(_) => "lifeline",
            Self::Message(_) => "message",
            Self::CombinedFragment(_) => "combinedFragment",
            Self::InteractionOperand(_) => "interactionOperand",
            Self::InteractionUse(_) => "interactionUse",
            Self::StateInvariant(_) => "stateInvariant",
            Self::Termination(_) => "termination",
            Self::DurationConstraint(_) => "durationConstraint",
            Self::TimeConstraint(_) => "timeConstraint",
            Self::Activity => "activity",
            Self::ActivityNode(_) => "activityNode",
            Self::ActivityEdge(_) => "activityEdge",
            Self::Partition => "partition",
            Self::StateMachine => "stateMachine",
            Self::State(_) => "state",
            Self::Region => "region",
            Self::FinalState => "finalState",
            Self::Pseudostate(_) => "pseudostate",
            Self::Transition(_) => "transition",
            Self::InternalTransition(_) => "internalTransition",
            Self::Association(_) => "association",
            Self::Link(_) => "link",
            Self::Generalization(_) => "generalization",
            Self::Realization(_) => "realization",
            Self::Dependency(_) => "dependency",
            Self::Include(_) => "include",
            Self::Extend(_) => "extend",
            Self::Comment(_) => "comment",
            Self::Constraint(_) => "constraint",
            Self::Diagram(_) => "diagram",
            Self::Structogram(_) => "structogram",
            Self::ErEntity(_) => "erEntity",
            Self::ErAttribute(_) => "erAttribute",
            Self::ErRelationship(_) => "erRelationship",
            Self::ErIsA(_) => "erIsA",
            Self::ErParticipation(_) => "erParticipation",
            Self::ErSubtyping(_) => "erSubtyping",
            Self::ErDomain(_) => "erDomain",
            Self::Requirement(_) => "requirement",
            Self::TestCase(_) => "testCase",
            Self::DfdProcess(_) => "dfdProcess",
            Self::ExternalEntity => "externalEntity",
            Self::DataStore => "dataStore",
            Self::DfdAnchor => "dfdAnchor",
            Self::DataFlow(_) => "dataFlow",
            Self::CrudAccess(_) => "crudAccess",
        }
    }

    /// What the rows of a CRUD matrix list: use cases, data flow processes and actions.
    pub fn is_crud_function(&self) -> bool {
        matches!(self, Self::UseCase(_) | Self::DfdProcess(_))
            || matches!(self, Self::ActivityNode(p) if p.node.is_action())
    }

    /// What the columns of a CRUD matrix list: ER entities, classes and data stores.
    pub fn is_crud_data(&self) -> bool {
        matches!(self, Self::ErEntity(_) | Self::Class(_) | Self::DataStore)
    }

    /// What data flows connect: processes, external entities, data stores and anchors.
    pub fn is_data_flow_node(&self) -> bool {
        matches!(
            self,
            Self::DfdProcess(_) | Self::ExternalEntity | Self::DataStore | Self::DfdAnchor
        )
    }

    pub fn is_classifier(&self) -> bool {
        matches!(
            self,
            Self::Class(_)
                | Self::Interface(_)
                | Self::Enumeration(_)
                | Self::DataType(_)
                | Self::Actor(_)
                | Self::UseCase(_)
                | Self::Component(_)
                | Self::Artifact(_)
                | Self::Node(_)
        )
    }

    /// Binary connections drawn as edges between the nodes they connect, including activity
    /// flows. Messages are not: sequence diagrams lay them out themselves.
    pub fn is_relationship(&self) -> bool {
        matches!(
            self,
            Self::Association(_)
                | Self::Link(_)
                | Self::Connector(_)
                | Self::Generalization(_)
                | Self::Realization(_)
                | Self::Dependency(_)
                | Self::Include(_)
                | Self::Extend(_)
                | Self::ActivityEdge(_)
                | Self::Transition(_)
                | Self::ErParticipation(_)
                | Self::ErSubtyping(_)
                | Self::DataFlow(_)
                | Self::CrudAccess(_)
        )
    }

    /// States, final states and pseudostates: what transitions connect.
    pub fn is_vertex(&self) -> bool {
        matches!(self, Self::State(_) | Self::FinalState | Self::Pseudostate(_))
    }

    fn is_namespace(&self) -> bool {
        matches!(self, Self::Model | Self::Package)
    }

    /// Ownership rules: may an element of this kind own an element of `child` kind?
    pub fn can_own(&self, child: &ElementKind) -> bool {
        use ElementKind as K;
        match child {
            K::Model => false,
            K::Package => self.is_namespace(),
            K::Class(_) | K::Interface(_) | K::Enumeration(_) | K::DataType(_) => {
                self.is_namespace()
                    || matches!(
                        self,
                        K::Class(_) | K::Interface(_) | K::Enumeration(_) | K::Component(_)
                    )
            }
            // Components nest, and nodes hold nested nodes such as execution environments.
            K::Component(_) | K::Artifact(_) | K::Node(_) => {
                self.is_namespace() || matches!(self, K::Component(_) | K::Node(_))
            }
            K::Instance(_) => self.is_namespace(),
            // Communication diagrams: links between the lifelines of an interaction.
            K::Link(_) => self.is_namespace() || matches!(self, K::Interaction),
            K::Slot(_) => matches!(self, K::Instance(_)),
            K::Port(_) | K::Connector(_) => matches!(self, K::Class(_) | K::Component(_)),
            K::Actor(_) | K::UseCase(_) | K::SystemBoundary => self.is_namespace(),
            K::Attribute(_) | K::Operation(_) => self.is_classifier(),
            K::EnumerationLiteral => matches!(self, K::Enumeration(_)),
            K::Parameter(_) => matches!(self, K::Operation(_)),
            K::TemplateParameter(_) => {
                matches!(self, K::Class(_) | K::Interface(_) | K::DataType(_) | K::Operation(_))
            }
            K::ExtensionPoint => matches!(self, K::UseCase(_)),
            K::Interaction => self.is_namespace() || matches!(self, K::Class(_) | K::UseCase(_)),
            K::Lifeline(_) => matches!(self, K::Interaction),
            K::Message(_)
            | K::CombinedFragment(_)
            | K::InteractionUse(_)
            | K::StateInvariant(_)
            | K::Termination(_) => matches!(self, K::Interaction | K::InteractionOperand(_)),
            K::DurationConstraint(_) | K::TimeConstraint(_) => matches!(self, K::Interaction),
            K::InteractionOperand(_) => matches!(self, K::CombinedFragment(_)),
            K::Activity => self.is_namespace() || matches!(self, K::Class(_) | K::UseCase(_)),
            // Pins belong to their action, other nodes to the activity.
            K::ActivityNode(n) if n.node.is_pin() => {
                matches!(self, K::ActivityNode(a) if a.node.is_action())
            }
            K::ActivityNode(_) | K::ActivityEdge(_) => matches!(self, K::Activity),
            K::Partition => matches!(self, K::Activity | K::Partition),
            K::StateMachine => self.is_namespace() || matches!(self, K::Class(_) | K::UseCase(_)),
            // Entry and exit points belong to the state (or state machine) on whose border they
            // sit, stub states to their submachine state; neither goes into a region.
            K::Pseudostate(p) if p.pseudostate.is_border_point() => {
                matches!(self, K::StateMachine | K::State(_))
            }
            K::Pseudostate(p) if p.pseudostate == PseudostateKind::StubState => {
                matches!(self, K::State(_))
            }
            K::State(_) | K::FinalState | K::Pseudostate(_) => {
                matches!(self, K::StateMachine | K::State(_) | K::Region)
            }
            K::Region | K::InternalTransition(_) => matches!(self, K::State(_)),
            K::Transition(_) => matches!(self, K::StateMachine),
            K::Association(_)
            | K::Generalization(_)
            | K::Realization(_)
            | K::Dependency(_)
            | K::Include(_)
            | K::Extend(_) => self.is_namespace() || self.is_classifier(),
            K::Constraint(_) => self.is_namespace(),
            K::Comment(_) => !matches!(self, K::Diagram(_) | K::Structogram(_) | K::Comment(_)),
            K::Diagram(_) | K::Structogram(_) => {
                self.is_namespace()
                    || self.is_classifier()
                    || matches!(self, K::Interaction | K::Activity | K::StateMachine)
            }
            K::ErEntity(_) | K::ErRelationship(_) | K::ErIsA(_) | K::ErDomain(_) => {
                self.is_namespace()
            }
            // An attribute not yet joined to anything waits in the package.
            K::ErAttribute(_) => {
                self.is_namespace()
                    || matches!(self, K::ErEntity(_) | K::ErRelationship(_) | K::ErAttribute(_))
            }
            K::ErParticipation(_) => matches!(self, K::ErRelationship(_) | K::ErEntity(_)),
            K::ErSubtyping(_) => matches!(self, K::ErIsA(_)),
            // A requirement contains requirements, a test case test cases (SysML's containment).
            K::Requirement(_) => self.is_namespace() || matches!(self, K::Requirement(_)),
            K::TestCase(_) => self.is_namespace() || matches!(self, K::TestCase(_)),
            K::DfdProcess(_)
            | K::ExternalEntity
            | K::DataStore
            | K::DfdAnchor
            | K::DataFlow(_)
            | K::CrudAccess(_) => self.is_namespace(),
        }
    }

    /// All references to other elements, with their role.
    pub fn references(&self) -> Vec<(Id, RefRole)> {
        let mut refs = Vec::new();
        self.visit_references(&mut |id, role| refs.push((id, role)));
        refs
    }

    /// The elements this one refers to strongly (a relationship's ends), in reference order.
    pub fn strong_references(&self) -> Vec<Id> {
        let mut refs = Vec::new();
        self.visit_references(&mut |id, role| {
            if role.is_strong() {
                refs.push(id);
            }
        });
        refs
    }

    /// Calls `f` for every type reference: of attributes, parameters, return types, template
    /// parameters, bindings, object nodes and qualifiers.
    pub fn visit_type_refs(&self, f: &mut dyn FnMut(&TypeRef)) {
        match self {
            Self::Class(p)
            | Self::Interface(p)
            | Self::Enumeration(p)
            | Self::DataType(p)
            | Self::Actor(p)
            | Self::UseCase(p)
            | Self::Component(p)
            | Self::Artifact(p)
            | Self::Node(p) => p.binding.iter().for_each(f),
            Self::Attribute(p) => p.type_ref.iter().for_each(f),
            Self::Port(p) => p.type_ref.iter().for_each(f),
            Self::Operation(p) => p.return_type.iter().for_each(f),
            Self::Parameter(p) => p.type_ref.iter().for_each(f),
            Self::TemplateParameter(p) => {
                p.type_ref.iter().chain(&p.bounds).chain(&p.default).for_each(f);
            }
            Self::ActivityNode(p) => p.type_ref.iter().for_each(f),
            Self::Association(p) => {
                let qualifiers = p.ends.iter().flat_map(|end| &end.qualifiers);
                qualifiers.filter_map(|q| q.type_ref.as_ref()).for_each(f);
            }
            // No type references.
            Self::Model
            | Self::Package
            | Self::EnumerationLiteral
            | Self::Instance(_)
            | Self::Slot(_)
            | Self::Connector(_)
            | Self::ExtensionPoint
            | Self::SystemBoundary
            | Self::Interaction
            | Self::Lifeline(_)
            | Self::Message(_)
            | Self::CombinedFragment(_)
            | Self::InteractionOperand(_)
            | Self::InteractionUse(_)
            | Self::StateInvariant(_)
            | Self::Termination(_)
            | Self::DurationConstraint(_)
            | Self::TimeConstraint(_)
            | Self::Activity
            | Self::ActivityEdge(_)
            | Self::Partition
            | Self::StateMachine
            | Self::State(_)
            | Self::Region
            | Self::FinalState
            | Self::Pseudostate(_)
            | Self::Transition(_)
            | Self::InternalTransition(_)
            | Self::Link(_)
            | Self::Generalization(_)
            | Self::Realization(_)
            | Self::Dependency(_)
            | Self::Include(_)
            | Self::Extend(_)
            | Self::Comment(_)
            | Self::Constraint(_)
            | Self::Diagram(_)
            | Self::Structogram(_)
            | Self::ErEntity(_)
            | Self::ErAttribute(_)
            | Self::ErRelationship(_)
            | Self::ErIsA(_)
            | Self::ErParticipation(_)
            | Self::ErSubtyping(_)
            | Self::ErDomain(_)
            | Self::Requirement(_)
            | Self::TestCase(_)
            | Self::DfdProcess(_)
            | Self::ExternalEntity
            | Self::DataStore
            | Self::DfdAnchor
            | Self::DataFlow(_)
            | Self::CrudAccess(_) => {}
        }
    }

    /// Calls `f` for every type reference, the same ones as [`ElementKind::visit_type_refs`],
    /// allowing them to be changed.
    pub fn for_each_type_ref_mut(&mut self, f: &mut dyn FnMut(&mut TypeRef)) {
        match self {
            Self::Class(p)
            | Self::Interface(p)
            | Self::Enumeration(p)
            | Self::DataType(p)
            | Self::Actor(p)
            | Self::UseCase(p)
            | Self::Component(p)
            | Self::Artifact(p)
            | Self::Node(p) => p.binding.iter_mut().for_each(f),
            Self::Attribute(p) => p.type_ref.iter_mut().for_each(f),
            Self::Port(p) => p.type_ref.iter_mut().for_each(f),
            Self::Operation(p) => p.return_type.iter_mut().for_each(f),
            Self::Parameter(p) => p.type_ref.iter_mut().for_each(f),
            Self::TemplateParameter(p) => {
                p.type_ref.iter_mut().chain(&mut p.bounds).chain(&mut p.default).for_each(f);
            }
            Self::ActivityNode(p) => p.type_ref.iter_mut().for_each(f),
            Self::Association(p) => {
                let qualifiers = p.ends.iter_mut().flat_map(|end| &mut end.qualifiers);
                qualifiers.filter_map(|q| q.type_ref.as_mut()).for_each(f);
            }
            // The kinds `visit_type_refs` lists as having none.
            _ => {}
        }
    }

    /// Calls `f` for every reference to another element, with its role, in the order of
    /// [`ElementKind::references`], without collecting them first.
    pub fn visit_references(&self, f: &mut dyn FnMut(Id, RefRole)) {
        let types = |t: &TypeRef, f: &mut dyn FnMut(Id, RefRole)| {
            t.for_each_id(&mut |id| f(id, RefRole::Type));
        };
        match self {
            Self::Class(p)
            | Self::Interface(p)
            | Self::Enumeration(p)
            | Self::DataType(p)
            | Self::Actor(p)
            | Self::UseCase(p)
            | Self::Component(p)
            | Self::Artifact(p)
            | Self::Node(p) => p.binding.iter().for_each(|t| types(t, f)),
            Self::Attribute(p) => p.type_ref.iter().for_each(|t| types(t, f)),
            Self::Port(p) => p.type_ref.iter().for_each(|t| types(t, f)),
            Self::Operation(p) => p.return_type.iter().for_each(|t| types(t, f)),
            Self::Parameter(p) => p.type_ref.iter().for_each(|t| types(t, f)),
            Self::TemplateParameter(p) => {
                p.type_ref.iter().chain(&p.bounds).chain(&p.default).for_each(|t| types(t, f));
            }
            Self::Lifeline(p) => p.represents.iter().for_each(|&id| f(id, RefRole::Represents)),
            Self::Instance(p) => p.classifier.iter().for_each(|&id| f(id, RefRole::Classifier)),
            Self::Slot(p) => p.attribute.iter().for_each(|&id| f(id, RefRole::DefiningAttribute)),
            Self::Link(p) => {
                p.ends.iter().for_each(|end| f(end.instance, RefRole::LinkEnd));
                p.association.iter().for_each(|&id| f(id, RefRole::Instantiates));
            }
            // The two roles first: what connects is the first two strong references.
            Self::Connector(p) => {
                p.ends.iter().for_each(|end| f(end.role, RefRole::ConnectorEnd));
                let parts = p.ends.iter().filter_map(|end| end.part_with_port);
                parts.for_each(|id| f(id, RefRole::PartWithPort));
            }
            Self::Message(p) => {
                f(p.from, RefRole::MessageEnd);
                f(p.to, RefRole::MessageEnd);
                p.operation.iter().for_each(|&id| f(id, RefRole::Operation));
                p.activator.iter().for_each(|&id| f(id, RefRole::Activator));
            }
            Self::CombinedFragment(p) => p.covered.iter().for_each(|&id| f(id, RefRole::Covered)),
            Self::InteractionUse(p) => {
                p.refers_to.iter().for_each(|&id| f(id, RefRole::RefersTo));
                p.covered.iter().for_each(|&id| f(id, RefRole::Covered));
            }
            Self::StateInvariant(StateInvariantProps { lifeline })
            | Self::Termination(TerminationProps { lifeline }) => f(*lifeline, RefRole::OnLifeline),
            Self::DurationConstraint(p) => {
                f(p.from, RefRole::Constrained);
                f(p.to, RefRole::Constrained);
            }
            Self::TimeConstraint(p) => f(p.message, RefRole::Constrained),
            Self::Constraint(p) => {
                p.constrained.iter().for_each(|&id| f(id, RefRole::ConstrainedAssociation));
            }
            Self::ActivityNode(p) => {
                p.type_ref.iter().for_each(|t| types(t, f));
                p.behavior.iter().for_each(|&id| f(id, RefRole::Calls));
            }
            Self::ActivityEdge(p) => {
                f(p.source, RefRole::FlowEnd);
                f(p.target, RefRole::FlowEnd);
            }
            Self::State(p) => p.submachine.iter().for_each(|&id| f(id, RefRole::Submachine)),
            Self::Transition(p) => {
                f(p.source, RefRole::TransitionEnd);
                f(p.target, RefRole::TransitionEnd);
            }
            Self::Association(p) => {
                p.ends.iter().for_each(|end| f(end.participant, RefRole::AssociationEnd));
                let qualifiers = p.ends.iter().flat_map(|end| &end.qualifiers);
                qualifiers.filter_map(|q| q.type_ref.as_ref()).for_each(|t| types(t, f));
                p.class.iter().for_each(|&id| f(id, RefRole::AssociationClass));
            }
            Self::Generalization(p) => {
                f(p.specific, RefRole::Specific);
                f(p.general, RefRole::General);
            }
            Self::Realization(p) | Self::Dependency(p) => {
                f(p.client, RefRole::Client);
                f(p.supplier, RefRole::Supplier);
            }
            Self::Include(p) => {
                f(p.including, RefRole::Including);
                f(p.addition, RefRole::Addition);
            }
            Self::Extend(p) => {
                f(p.extension, RefRole::Extension);
                f(p.extended, RefRole::Extended);
                p.extension_points.iter().for_each(|&id| f(id, RefRole::ExtensionPoint));
            }
            Self::Comment(p) => p.annotated.iter().for_each(|&id| f(id, RefRole::Annotated)),
            Self::Structogram(p) => p.operation.iter().for_each(|&id| f(id, RefRole::Operation)),
            Self::ErParticipation(p) => {
                f(p.relationship, RefRole::ErRelationship);
                f(p.entity, RefRole::ErParticipant);
            }
            Self::ErSubtyping(p) => {
                f(p.is_a, RefRole::ErIsA);
                f(p.entity, RefRole::ErSubtype);
            }
            Self::ErAttribute(p) => {
                p.foreign_key.iter().for_each(|&id| f(id, RefRole::ErForeignKey))
            }
            Self::ErIsA(p) => {
                p.discriminator.iter().for_each(|&id| f(id, RefRole::ErDiscriminator))
            }
            Self::DataFlow(p) => {
                f(p.source, RefRole::DataFlowEnd);
                f(p.target, RefRole::DataFlowEnd);
            }
            Self::DfdProcess(p) => p.detail.iter().for_each(|&id| f(id, RefRole::Detail)),
            Self::CrudAccess(p) => {
                f(p.function, RefRole::CrudFunction);
                f(p.data, RefRole::CrudData);
            }
            Self::Diagram(p) => {
                p.crud.references().for_each(|id| f(id, RefRole::CrudAxis));
                p.trace.root.iter().for_each(|&id| f(id, RefRole::TraceRoot));
            }
            // No references.
            Self::Model
            | Self::Package
            | Self::EnumerationLiteral
            | Self::ExtensionPoint
            | Self::SystemBoundary
            | Self::Interaction
            | Self::InteractionOperand(_)
            | Self::Activity
            | Self::Partition
            | Self::StateMachine
            | Self::Region
            | Self::FinalState
            | Self::Pseudostate(_)
            | Self::InternalTransition(_)
            | Self::ErEntity(_)
            | Self::ErRelationship(_)
            | Self::ErDomain(_)
            | Self::Requirement(_)
            | Self::TestCase(_)
            | Self::ExternalEntity
            | Self::DataStore
            | Self::DfdAnchor => {}
        }
    }

    /// Calls `f` for every reference, allowing it to be changed. Visits the same references,
    /// in the same order, as [`ElementKind::references`].
    pub fn for_each_reference_mut(&mut self, mut f: impl FnMut(&mut Id)) {
        let type_ref = |t: &mut Option<TypeRef>, f: &mut dyn FnMut(&mut Id)| {
            t.iter_mut().for_each(|t| t.for_each_id_mut(f));
        };
        match self {
            Self::Class(p)
            | Self::Interface(p)
            | Self::Enumeration(p)
            | Self::DataType(p)
            | Self::Actor(p)
            | Self::UseCase(p)
            | Self::Component(p)
            | Self::Artifact(p)
            | Self::Node(p) => type_ref(&mut p.binding, &mut f),
            Self::Attribute(p) => type_ref(&mut p.type_ref, &mut f),
            Self::Port(p) => type_ref(&mut p.type_ref, &mut f),
            Self::Operation(p) => type_ref(&mut p.return_type, &mut f),
            Self::Parameter(p) => type_ref(&mut p.type_ref, &mut f),
            Self::TemplateParameter(p) => {
                type_ref(&mut p.type_ref, &mut f);
                p.bounds.iter_mut().for_each(|t| t.for_each_id_mut(&mut f));
                type_ref(&mut p.default, &mut f);
            }
            Self::Lifeline(p) => p.represents.iter_mut().for_each(f),
            Self::Instance(p) => p.classifier.iter_mut().for_each(f),
            Self::Slot(p) => p.attribute.iter_mut().for_each(f),
            Self::Link(p) => {
                p.ends.iter_mut().for_each(|end| f(&mut end.instance));
                p.association.iter_mut().for_each(f);
            }
            Self::Connector(p) => {
                p.ends.iter_mut().for_each(|end| f(&mut end.role));
                p.ends.iter_mut().filter_map(|end| end.part_with_port.as_mut()).for_each(f);
            }
            Self::Message(p) => {
                f(&mut p.from);
                f(&mut p.to);
                p.operation.iter_mut().for_each(&mut f);
                p.activator.iter_mut().for_each(f);
            }
            Self::CombinedFragment(p) => p.covered.iter_mut().for_each(f),
            Self::InteractionUse(p) => {
                p.refers_to.iter_mut().for_each(&mut f);
                p.covered.iter_mut().for_each(f);
            }
            Self::StateInvariant(StateInvariantProps { lifeline })
            | Self::Termination(TerminationProps { lifeline }) => f(lifeline),
            Self::DurationConstraint(p) => {
                f(&mut p.from);
                f(&mut p.to);
            }
            Self::TimeConstraint(p) => f(&mut p.message),
            Self::Constraint(p) => p.constrained.iter_mut().for_each(f),
            Self::ActivityNode(p) => {
                type_ref(&mut p.type_ref, &mut f);
                p.behavior.iter_mut().for_each(f);
            }
            Self::ActivityEdge(p) => {
                f(&mut p.source);
                f(&mut p.target);
            }
            Self::State(p) => p.submachine.iter_mut().for_each(f),
            Self::Transition(p) => {
                f(&mut p.source);
                f(&mut p.target);
            }
            Self::Association(p) => {
                p.ends.iter_mut().for_each(|end| f(&mut end.participant));
                for q in p.ends.iter_mut().flat_map(|end| &mut end.qualifiers) {
                    type_ref(&mut q.type_ref, &mut f);
                }
                p.class.iter_mut().for_each(f);
            }
            Self::Generalization(p) => {
                f(&mut p.specific);
                f(&mut p.general);
            }
            Self::Realization(p) | Self::Dependency(p) => {
                f(&mut p.client);
                f(&mut p.supplier);
            }
            Self::Include(p) => {
                f(&mut p.including);
                f(&mut p.addition);
            }
            Self::Extend(p) => {
                f(&mut p.extension);
                f(&mut p.extended);
                p.extension_points.iter_mut().for_each(f);
            }
            Self::Comment(p) => p.annotated.iter_mut().for_each(f),
            Self::Structogram(p) => p.operation.iter_mut().for_each(f),
            Self::ErParticipation(p) => {
                f(&mut p.relationship);
                f(&mut p.entity);
            }
            Self::ErSubtyping(p) => {
                f(&mut p.is_a);
                f(&mut p.entity);
            }
            Self::ErAttribute(p) => p.foreign_key.iter_mut().for_each(f),
            Self::ErIsA(p) => p.discriminator.iter_mut().for_each(f),
            Self::DataFlow(p) => {
                f(&mut p.source);
                f(&mut p.target);
            }
            Self::DfdProcess(p) => p.detail.iter_mut().for_each(f),
            Self::CrudAccess(p) => {
                f(&mut p.function);
                f(&mut p.data);
            }
            Self::Diagram(p) => {
                p.crud.references_mut().for_each(&mut f);
                p.trace.root.iter_mut().for_each(f);
            }
            // No references.
            Self::Model
            | Self::Package
            | Self::EnumerationLiteral
            | Self::ExtensionPoint
            | Self::SystemBoundary
            | Self::Interaction
            | Self::InteractionOperand(_)
            | Self::Activity
            | Self::Partition
            | Self::StateMachine
            | Self::Region
            | Self::FinalState
            | Self::Pseudostate(_)
            | Self::InternalTransition(_)
            | Self::ErEntity(_)
            | Self::ErRelationship(_)
            | Self::ErDomain(_)
            | Self::Requirement(_)
            | Self::TestCase(_)
            | Self::ExternalEntity
            | Self::DataStore
            | Self::DfdAnchor => {}
        }
    }

    /// Replaces every referenced id that `map` knows with its new value.
    pub fn remap(&mut self, map: &std::collections::HashMap<Id, Id>) {
        self.for_each_reference_mut(|id| {
            if let Some(&new) = map.get(id) {
                *id = new;
            }
        });
    }

    /// Removes every weak reference to `target`. Type references become free text with the
    /// target's former name, so the attribute still reads the same. Returns whether anything
    /// changed. Strong references are left alone; their owner has to be deleted instead.
    pub fn unlink(&mut self, target: Id, target_name: &str) -> bool {
        let mut types = false;
        self.for_each_type_ref_mut(&mut |t| types |= t.unlink(target, target_name));
        let unlink_vec = |v: &mut Vec<Id>| {
            let len = v.len();
            v.retain(|&id| id != target);
            v.len() != len
        };
        let unlink_opt = |o: &mut Option<Id>| {
            if *o == Some(target) {
                *o = None;
                true
            } else {
                false
            }
        };
        let ids = match self {
            Self::Association(p) => unlink_opt(&mut p.class),
            Self::Lifeline(p) => unlink_opt(&mut p.represents),
            Self::Instance(p) => unlink_opt(&mut p.classifier),
            Self::Link(p) => unlink_opt(&mut p.association),
            Self::Connector(p) => {
                let [a, b] = &mut p.ends;
                let a = unlink_opt(&mut a.part_with_port);
                unlink_opt(&mut b.part_with_port) || a
            }
            Self::Message(p) => {
                let operation = unlink_opt(&mut p.operation);
                unlink_opt(&mut p.activator) || operation
            }
            Self::CombinedFragment(p) => unlink_vec(&mut p.covered),
            Self::InteractionUse(p) => {
                let refers = unlink_opt(&mut p.refers_to);
                unlink_vec(&mut p.covered) || refers
            }
            Self::ActivityNode(p) => unlink_opt(&mut p.behavior),
            Self::State(p) => unlink_opt(&mut p.submachine),
            Self::Extend(p) => unlink_vec(&mut p.extension_points),
            Self::Comment(p) => unlink_vec(&mut p.annotated),
            Self::Structogram(p) => unlink_opt(&mut p.operation),
            Self::ErAttribute(p) => unlink_opt(&mut p.foreign_key),
            Self::ErIsA(p) => unlink_opt(&mut p.discriminator),
            // No weak references but type references: strong ones are not unlinked, their
            // holder goes instead.
            Self::Class(_)
            | Self::Interface(_)
            | Self::Enumeration(_)
            | Self::DataType(_)
            | Self::Actor(_)
            | Self::UseCase(_)
            | Self::Component(_)
            | Self::Artifact(_)
            | Self::Node(_)
            | Self::Attribute(_)
            | Self::Port(_)
            | Self::Operation(_)
            | Self::Parameter(_)
            | Self::TemplateParameter(_)
            | Self::Model
            | Self::Package
            | Self::EnumerationLiteral
            | Self::Slot(_)
            | Self::ExtensionPoint
            | Self::SystemBoundary
            | Self::Interaction
            | Self::InteractionOperand(_)
            | Self::StateInvariant(_)
            | Self::Termination(_)
            | Self::DurationConstraint(_)
            | Self::TimeConstraint(_)
            | Self::Activity
            | Self::ActivityEdge(_)
            | Self::Partition
            | Self::StateMachine
            | Self::Region
            | Self::FinalState
            | Self::Pseudostate(_)
            | Self::Transition(_)
            | Self::InternalTransition(_)
            | Self::Generalization(_)
            | Self::Realization(_)
            | Self::Dependency(_)
            | Self::Include(_)
            | Self::Constraint(_)
            | Self::ErEntity(_)
            | Self::ErRelationship(_)
            | Self::ErParticipation(_)
            | Self::ErSubtyping(_)
            | Self::ErDomain(_)
            | Self::Requirement(_)
            | Self::TestCase(_)
            | Self::ExternalEntity
            | Self::DataStore
            | Self::DfdAnchor
            | Self::DataFlow(_)
            | Self::CrudAccess(_) => false,
            Self::DfdProcess(p) => unlink_opt(&mut p.detail),
            Self::Diagram(p) => p.crud.unlink(target) | p.trace.unlink(target),
        };
        ids || types
    }

    pub fn as_generalization(&self) -> Option<&GeneralizationProps> {
        match self {
            Self::Generalization(p) => Some(p),
            _ => None,
        }
    }

    pub fn as_diagram(&self) -> Option<DiagramKind> {
        match self {
            Self::Diagram(p) => Some(p.diagram),
            _ => None,
        }
    }

    pub fn as_structogram(&self) -> Option<&StructogramProps> {
        match self {
            Self::Structogram(p) => Some(p),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiplicity_roundtrip() {
        for (text, expected, canonical) in [
            ("1", Multiplicity::ONE, "1"),
            ("0..1", Multiplicity::OPTIONAL, "0..1"),
            ("*", Multiplicity::MANY, "*"),
            // As in Astah, "0..*" stays written out.
            ("0..*", Multiplicity::ZERO_OR_MORE, "0..*"),
            ("1..*", Multiplicity::ONE_OR_MORE, "1..*"),
            (" 2 .. 5 ", Multiplicity::range(2, Some(5)), "2..5"),
        ] {
            let parsed: Multiplicity = text.parse().unwrap();
            assert_eq!(parsed, expected, "{text}");
            assert_eq!(parsed.to_string(), canonical);
        }
        for bad in ["", "x", "3..1", "*..2", "0", "1..", "-1", "+1", "0..+2", "+1..*"] {
            assert!(bad.parse::<Multiplicity>().is_err(), "{bad:?} should not parse");
        }
    }

    /// `base<argument>[]`.
    fn list_of(base: Id, argument: Id) -> TypeRef {
        TypeRef::Expr(Box::new(TypeExpr {
            base: TypeRef::Element(base),
            arguments: vec![TypeRef::Element(argument)],
            prefix: String::new(),
            modifier: "[]".into(),
        }))
    }

    #[test]
    fn unlink_replaces_only_the_affected_part_of_an_expression() {
        let (list, foo) = (Id::from_u128(1), Id::from_u128(2));
        let mut kind = ElementKind::attribute(Some(list_of(list, foo)));
        assert_eq!(kind.references(), vec![(list, RefRole::Type), (foo, RefRole::Type)]);
        assert!(kind.unlink(foo, "Foo"));
        let ElementKind::Attribute(p) = &kind else { unreachable!() };
        let Some(TypeRef::Expr(e)) = &p.type_ref else { panic!("{kind:?}") };
        assert_eq!(e.base, TypeRef::Element(list));
        assert_eq!(e.arguments, vec![TypeRef::Text("Foo".into())]);
        assert_eq!(e.modifier, "[]");
        assert!(!kind.unlink(foo, "Foo"));

        let mut parameter = ElementKind::TemplateParameter(TemplateParameterProps {
            bounds: vec![TypeRef::Element(foo)],
            ..Default::default()
        });
        assert!(parameter.unlink(foo, "Foo"));
        assert!(parameter.references().is_empty());
    }

    #[test]
    fn unlink_turns_type_into_text() {
        let target = Id::from_u128(7);
        let mut kind = ElementKind::attribute(Some(TypeRef::Element(target)));
        assert!(kind.unlink(target, "Customer"));
        assert_eq!(kind, ElementKind::attribute(Some(TypeRef::Text("Customer".into()))));
        assert!(!kind.unlink(target, "Customer"));
    }

    /// One element of each kind that refers to others, every reference set: `a` and `b`
    /// in turn where there are two.
    fn kinds_with_references(a: Id, b: Id) -> Vec<ElementKind> {
        let classifier = ClassifierProps { binding: Some(list_of(a, b)), ..Default::default() };
        vec![
            ElementKind::Class(classifier.clone()),
            ElementKind::Interface(classifier.clone()),
            ElementKind::Enumeration(classifier.clone()),
            ElementKind::DataType(classifier.clone()),
            ElementKind::Actor(classifier.clone()),
            ElementKind::UseCase(classifier.clone()),
            ElementKind::Component(classifier.clone()),
            ElementKind::Artifact(classifier.clone()),
            ElementKind::Node(classifier),
            ElementKind::operation(Some(TypeRef::Element(a))),
            ElementKind::Parameter(ParameterProps {
                type_ref: Some(TypeRef::Element(a)),
                ..Default::default()
            }),
            ElementKind::Lifeline(LifelineProps { represents: Some(a), ..Default::default() }),
            ElementKind::Slot(SlotProps { attribute: Some(a), ..Default::default() }),
            ElementKind::Link(LinkProps {
                ends: [LinkEnd::new(a), LinkEnd::new(b)],
                association: Some(b),
            }),
            ElementKind::Message(MessageProps {
                operation: Some(b),
                ..MessageProps::new(MessageSort::Synchronous, a, b)
            }),
            ElementKind::CombinedFragment(CombinedFragmentProps {
                covered: vec![a, b],
                ..Default::default()
            }),
            ElementKind::InteractionUse(InteractionUseProps {
                refers_to: Some(a),
                covered: vec![b],
                ..Default::default()
            }),
            ElementKind::StateInvariant(StateInvariantProps { lifeline: a }),
            ElementKind::Termination(TerminationProps { lifeline: a }),
            ElementKind::DurationConstraint(DurationConstraintProps { from: a, to: b }),
            ElementKind::TimeConstraint(TimeConstraintProps { message: a }),
            ElementKind::Constraint(ConstraintProps { constrained: [a, b] }),
            ElementKind::State(StateProps { submachine: Some(a), ..Default::default() }),
            ElementKind::Realization(DirectedProps { client: a, supplier: b }),
            ElementKind::Dependency(DirectedProps { client: a, supplier: b }),
            ElementKind::Include(IncludeProps { including: a, addition: b }),
            ElementKind::Extend(ExtendProps {
                extension: a,
                extended: b,
                extension_points: vec![a],
                condition: String::new(),
            }),
            ElementKind::Structogram(StructogramProps {
                operation: Some(a),
                ..StructogramProps::new(&umlcraft_nsd::Diagram::new(
                    umlcraft_nsd::RootKind::Program,
                    &[],
                    &umlcraft_nsd::Provenance { author: "", date: "", origin: "" },
                ))
            }),
            ElementKind::ErAttribute(crate::ErAttributeProps {
                foreign_key: Some(a),
                ..Default::default()
            }),
            ElementKind::ErIsA(crate::ErIsAProps { discriminator: Some(a), ..Default::default() }),
            ElementKind::DataFlow(DataFlowProps { source: a, target: b, both_ways: false }),
            ElementKind::DfdProcess(DfdProcessProps { detail: Some(a), ..Default::default() }),
            ElementKind::CrudAccess(CrudAccessProps {
                function: a,
                data: b,
                access: crate::crud::Crud::parse("CR"),
            }),
            match ElementKind::diagram(DiagramKind::CrudMatrix) {
                ElementKind::Diagram(mut p) => {
                    p.crud.rows.push(crate::crud::CrudGroup { diagram: Some(a), members: vec![b] });
                    ElementKind::Diagram(p)
                }
                _ => unreachable!(),
            },
        ]
    }

    /// `unlink` removes every weak reference to its target, of every kind: what it misses
    /// would dangle after the target is deleted, as `delete_many` relies on it.
    #[test]
    fn unlink_removes_every_weak_reference() {
        let (a, b) = (Id::from_u128(1), Id::from_u128(2));
        let mut kinds = kinds_with_references(a, b);
        kinds.extend(kinds_with_references(b, a));
        for kind in kinds {
            for (target, role) in kind.references() {
                let mut unlinked = kind.clone();
                let changed = unlinked.unlink(target, "T");
                let still = unlinked.references().contains(&(target, role));
                if role.is_strong() {
                    assert!(still, "{role:?} of {kind:?} is strong");
                } else {
                    assert!(changed && !still, "{role:?} of {kind:?} is not unlinked");
                }
            }
        }
    }

    #[test]
    fn remap_visits_the_same_references() {
        let (a, b, c) = (Id::from_u128(1), Id::from_u128(2), Id::from_u128(3));
        let mut kinds = kinds_with_references(a, b);
        kinds.extend(vec![
            ElementKind::association(a, b),
            ElementKind::generalization(a, b),
            ElementKind::attribute(Some(TypeRef::Element(a))),
            ElementKind::message(MessageSort::Reply, a, b),
            ElementKind::Comment(CommentProps { body: String::new(), annotated: vec![a, b] }),
            ElementKind::flow(a, b),
            ElementKind::transition(a, b),
            ElementKind::Instance(InstanceProps {
                instance: InstanceKind::Node,
                classifier: Some(a),
            }),
            ElementKind::ActivityNode(ActivityNodeProps {
                node: ActivityNodeKind::Object,
                type_ref: Some(TypeRef::Element(a)),
                ..Default::default()
            }),
            ElementKind::ActivityNode(ActivityNodeProps {
                node: ActivityNodeKind::CallBehavior,
                behavior: Some(a),
                ..Default::default()
            }),
            ElementKind::attribute(Some(list_of(b, a))),
            ElementKind::port(Some(list_of(b, a))),
            ElementKind::connector(ConnectorEnd::new(a, Some(b)), ConnectorEnd::new(b, None)),
            ElementKind::ErParticipation(crate::ErParticipationProps::new(b, a)),
            ElementKind::ErSubtyping(crate::ErSubtypingProps {
                is_a: b,
                entity: a,
                supertype: true,
            }),
            ElementKind::TemplateParameter(TemplateParameterProps {
                bounds: vec![TypeRef::Element(b), list_of(a, a)],
                default: Some(TypeRef::Element(a)),
                ..Default::default()
            }),
            {
                let mut p = AssociationProps::new(b, a);
                p.ends[1].qualifiers =
                    vec![Qualifier { name: "key".into(), type_ref: Some(list_of(b, a)) }];
                ElementKind::Association(p)
            },
        ]);
        let map = std::collections::HashMap::from([(a, c)]);
        for kind in &mut kinds {
            let mut seen = Vec::new();
            kind.for_each_reference_mut(|id| seen.push(*id));
            let expected: Vec<Id> = kind.references().into_iter().map(|(id, _)| id).collect();
            assert_eq!(seen, expected, "{kind:?}");
            let (mut types, mut types_mut) = (Vec::new(), Vec::new());
            kind.visit_type_refs(&mut |t| types.push(t.clone()));
            kind.for_each_type_ref_mut(&mut |t| types_mut.push(t.clone()));
            assert_eq!(types, types_mut, "{kind:?}");
            kind.remap(&map);
            assert!(kind.references().iter().all(|(id, _)| *id != a), "{kind:?}");
            assert!(kind.references().iter().any(|(id, _)| *id == c), "{kind:?}");
        }
    }

    #[test]
    fn ownership_rules() {
        assert!(ElementKind::Package.can_own(&ElementKind::class()));
        assert!(ElementKind::class().can_own(&ElementKind::attribute(None)));
        assert!(!ElementKind::attribute(None).can_own(&ElementKind::class()));
        assert!(!ElementKind::Package.can_own(&ElementKind::Model));
        assert!(ElementKind::Interaction.can_own(&ElementKind::Lifeline(LifelineProps::default())));
        let action = ElementKind::activity_node(ActivityNodeKind::Action);
        assert!(ElementKind::Activity.can_own(&action));
        assert!(!ElementKind::Package.can_own(&action));
        assert!(ElementKind::Partition.can_own(&ElementKind::Partition));
        assert!(!ElementKind::Partition.can_own(&action));
        // Pins belong to actions of any kind, not to the activity or to object nodes.
        let pin = ElementKind::activity_node(ActivityNodeKind::InputPin);
        assert!(action.can_own(&pin) && !ElementKind::Activity.can_own(&pin));
        assert!(ElementKind::activity_node(ActivityNodeKind::SendSignal).can_own(&pin));
        assert!(!ElementKind::activity_node(ActivityNodeKind::Object).can_own(&pin));
        assert!(!action.can_own(&action));
        let parameter = ElementKind::activity_node(ActivityNodeKind::ActivityParameter);
        assert!(ElementKind::Activity.can_own(&parameter));
        let call = ElementKind::ActivityNode(ActivityNodeProps {
            node: ActivityNodeKind::CallBehavior,
            behavior: Some(Id::from_u128(7)),
            ..Default::default()
        });
        assert_eq!(call.references(), [(Id::from_u128(7), RefRole::Calls)]);
        assert!(RefRole::Calls.accepts(&ElementKind::Activity) && !RefRole::Calls.is_strong());
        assert!(ElementKind::Activity.can_own(&ElementKind::diagram(DiagramKind::Activity)));
        let state = ElementKind::State(StateProps::default());
        assert!(ElementKind::StateMachine.can_own(&state));
        assert!(state.can_own(&ElementKind::FinalState), "composite states");
        assert!(!state.can_own(&ElementKind::transition(Id::from_u128(1), Id::from_u128(2))));
        assert!(state.can_own(&ElementKind::Region), "orthogonal states");
        assert!(ElementKind::Region.can_own(&state));
        assert!(!ElementKind::StateMachine.can_own(&ElementKind::Region));
        let internal = ElementKind::InternalTransition(InternalTransitionProps::default());
        assert!(state.can_own(&internal) && !ElementKind::Region.can_own(&internal));
        // Entry and exit points belong to a state or the machine, stub states to a state;
        // neither goes into a region.
        let entry = ElementKind::pseudostate(PseudostateKind::EntryPoint);
        assert!(state.can_own(&entry) && ElementKind::StateMachine.can_own(&entry));
        assert!(!ElementKind::Region.can_own(&entry));
        let stub = ElementKind::pseudostate(PseudostateKind::StubState);
        assert!(state.can_own(&stub) && !ElementKind::StateMachine.can_own(&stub));
        assert!(!ElementKind::Region.can_own(&stub));
        assert!(
            PseudostateKind::ExitPoint.is_border_point() && PseudostateKind::StubState.is_named()
        );
        assert!(!PseudostateKind::Initial.is_named());
        // A submachine state refers to its state machine weakly.
        let submachine = ElementKind::State(StateProps {
            submachine: Some(Id::from_u128(9)),
            ..Default::default()
        });
        assert_eq!(submachine.references(), [(Id::from_u128(9), RefRole::Submachine)]);
        assert!(RefRole::Submachine.accepts(&ElementKind::StateMachine));
        assert!(!RefRole::Submachine.is_strong() && !RefRole::Submachine.accepts(&state));
        let mut unlinked = submachine.clone();
        assert!(unlinked.unlink(Id::from_u128(9), "M"));
        assert_eq!(unlinked, state);
        let node = ElementKind::Node(ClassifierProps::default());
        let component = ElementKind::Component(ClassifierProps::default());
        assert!(node.can_own(&node), "nested nodes");
        assert!(component.can_own(&ElementKind::class()));
        assert!(component.can_own(&ElementKind::operation(None)));
        assert!(!node.can_own(&ElementKind::Instance(InstanceProps::default())));
        assert!(
            component.is_classifier()
                && !ElementKind::Instance(InstanceProps::default()).is_classifier()
        );
        let port = ElementKind::port(None);
        let (a, b) = (Id::from_u128(1), Id::from_u128(2));
        let connector =
            ElementKind::connector(ConnectorEnd::new(a, None), ConnectorEnd::new(b, Some(a)));
        assert!(ElementKind::class().can_own(&port) && component.can_own(&port));
        assert!(ElementKind::class().can_own(&connector) && !ElementKind::Package.can_own(&port));
        assert!(!port.is_classifier() && connector.is_relationship());
        assert!(RefRole::ConnectorEnd.accepts(&port));
        assert!(RefRole::ConnectorEnd.accepts(&ElementKind::attribute(None)));
        assert!(!RefRole::PartWithPort.accepts(&port));
        let strong = connector.strong_references();
        assert_eq!(strong, [a, b], "the two roles, and only they, are strong");
        let mut unlinked = connector.clone();
        assert!(unlinked.unlink(a, "a") && unlinked.references().len() == 2);
        let enumeration = ElementKind::Enumeration(ClassifierProps::default());
        assert!(enumeration.can_own(&ElementKind::class()), "types nested in an enum");
        let parameter = ElementKind::TemplateParameter(TemplateParameterProps::default());
        assert!(ElementKind::class().can_own(&parameter));
        assert!(ElementKind::operation(None).can_own(&parameter), "generic methods");
        assert!(!ElementKind::Package.can_own(&parameter));
        assert!(!enumeration.can_own(&parameter));
        assert!(!parameter.is_classifier() && !parameter.can_own(&ElementKind::attribute(None)));
        assert!(RefRole::Type.accepts(&parameter), "attributes typed `T`");
        assert!(!RefRole::General.accepts(&parameter));
    }

    #[test]
    fn er_ownership_and_references() {
        use crate::er::*;
        let entity = ElementKind::ErEntity(ErEntityProps::default());
        let associative =
            ElementKind::ErEntity(ErEntityProps { associative: true, ..Default::default() });
        let relationship = ElementKind::ErRelationship(ErRelationshipProps::default());
        let attribute = ElementKind::ErAttribute(ErAttributeProps::default());
        let is_a = ElementKind::ErIsA(ErIsAProps::default());
        let (a, b) = (Id::from_u128(1), Id::from_u128(2));
        let participation = ElementKind::ErParticipation(ErParticipationProps::new(a, b));
        let subtyping =
            ElementKind::ErSubtyping(ErSubtypingProps { is_a: a, entity: b, supertype: false });
        for node in [&entity, &relationship, &is_a, &attribute] {
            assert!(ElementKind::Package.can_own(node), "{node:?}");
        }
        // Attributes belong to what they describe; composite ones own their parts.
        for owner in [&entity, &relationship, &attribute] {
            assert!(owner.can_own(&attribute), "{owner:?}");
        }
        assert!(!is_a.can_own(&attribute) && !ElementKind::class().can_own(&attribute));
        assert!(relationship.can_own(&participation) && associative.can_own(&participation));
        assert!(is_a.can_own(&subtyping) && !ElementKind::Package.can_own(&subtyping));
        assert!(participation.is_relationship() && subtyping.is_relationship());
        // Both ends are strong: deleting an entity deletes its lines.
        for kind in [&participation, &subtyping] {
            let refs = kind.references();
            assert_eq!(refs.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [a, b]);
            assert!(refs.iter().all(|(_, role)| role.is_strong()), "{kind:?}");
        }
        assert!(RefRole::ErRelationship.accepts(&relationship));
        assert!(RefRole::ErRelationship.accepts(&associative));
        assert!(!RefRole::ErRelationship.accepts(&entity));
        assert!(RefRole::ErParticipant.accepts(&entity) && !RefRole::ErParticipant.accepts(&is_a));
        assert!(RefRole::ErIsA.accepts(&is_a) && RefRole::ErSubtype.accepts(&associative));
        assert!(!entity.is_classifier() && !attribute.is_classifier());
        // A foreign key column refers to its relationship weakly: deleting the relationship
        // keeps the column; so does the IS-A's discriminator.
        let mut column = ElementKind::ErAttribute(ErAttributeProps {
            foreign_key: Some(a),
            ..Default::default()
        });
        assert_eq!(column.references(), [(a, RefRole::ErForeignKey)]);
        assert!(!RefRole::ErForeignKey.is_strong() && !column.is_relationship());
        assert!(RefRole::ErForeignKey.accepts(&relationship));
        assert!(RefRole::ErForeignKey.accepts(&subtyping));
        assert!(!RefRole::ErForeignKey.accepts(&entity));
        assert!(column.unlink(a, "r") && column.references().is_empty());
        let mut is_a =
            ElementKind::ErIsA(ErIsAProps { discriminator: Some(b), ..Default::default() });
        assert!(
            RefRole::ErDiscriminator.accepts(&attribute) && !RefRole::ErDiscriminator.is_strong()
        );
        assert!(is_a.unlink(b, "kind") && is_a.references().is_empty());
    }

    #[test]
    fn transition_labels() {
        let mut t = TransitionProps {
            source: Id::from_u128(1),
            target: Id::from_u128(2),
            trigger: "submit".into(),
            guard: "in stock".into(),
            effect: "ship".into(),
        };
        assert_eq!(t.label(), "submit [in stock] / ship");
        t.trigger.clear();
        t.effect.clear();
        assert_eq!(t.label(), "[in stock]");
    }

    #[test]
    fn internal_transition_text() {
        let parse = InternalTransitionProps::parse;
        let full = parse(" keypress [ ready ] / echo(key) ");
        assert_eq!(
            (&*full.trigger, &*full.guard, &*full.effect),
            ("keypress", "ready", "echo(key)")
        );
        assert_eq!(full.label(), "keypress [ready] / echo(key)");
        assert_eq!(parse(full.label().as_str()), full);
        assert_eq!(parse("tick").trigger, "tick");
        let effect_only = parse("/ beep");
        assert!(effect_only.trigger.is_empty() && effect_only.effect == "beep");
        assert_eq!(parse("[a[0] > 1]").guard, "a[0] > 1");
    }

    /// A `/` in the guard or in a trigger's arguments, or a `[` in the trigger, does not end
    /// the part it is in: parsing the label gives back what made it.
    #[test]
    fn transition_label_with_slashes_and_brackets_round_trips() {
        let cases = [
            ("", "a/b > 1", "act"),
            ("after(1/2 s)", "", "act"),
            ("after(1/2 s)", "", ""),
            ("ev(a[1])", "ok", "x / 2"),
            ("x[0]", "ready", ""),
            ("when(a/b)", "c/d", "e/f"),
        ];
        for (trigger, guard, effect) in cases {
            let props = InternalTransitionProps {
                trigger: trigger.to_owned(),
                guard: guard.to_owned(),
                effect: effect.to_owned(),
            };
            assert_eq!(InternalTransitionProps::parse(&props.label()), props, "{}", props.label());
        }
    }
}
