//! Maps StarUML's object tree onto an UmlCraft model.
//!
//! StarUML follows the UML 2 metamodel with its own view classes (`UMLClassView`, …). What
//! UmlCraft can represent is imported: models, packages and subsystems, classifiers with their
//! attributes, operations, literals, ports and extension points, objects with their slots, the
//! relationships between them (associations, generalizations, realizations, dependencies,
//! includes, extends, links), constraints and tagged values; class, package, object, use case,
//! component and deployment diagrams with their boxes, lines and notes. Everything else is
//! counted in [`Imported::skipped`].
//!
//! Field names and their meaning follow StarUML's metamodel as its files show it: a field that
//! keeps its default is left out of the file, `visibility` is public then, `navigable`
//! unspecified and `aggregation` none.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value};
use umlcraft_model::{
    Aggregation, AssociationEnd, AssociationProps, AttributeProps, ClassifierProps, Color,
    CommentProps, DiagramKind, DirectedProps, ElementData, ElementKind, ExtendProps,
    GeneralizationProps, Id, IncludeProps, InstanceKind, InstanceProps, LineShape, LinkEnd,
    LinkProps, Model, Multiplicity, Navigability, Op, OperationProps, ParameterDirection,
    ParameterProps, Point, PortProps, Presentation, Qualifier, Rect, Shape, SlotProps, Style,
    TaggedValue, TypeRef, Visibility,
};
use umlcraft_notation::{member, palette, scene};

type Obj = Map<String, Value>;

/// The result of an import.
#[derive(Debug)]
pub struct Imported {
    pub model: Model,
    /// StarUML metaclasses (`_type`) of model elements and diagrams that were not imported,
    /// with how often they occurred. Views of skipped elements are left out silently.
    pub skipped: BTreeMap<String, usize>,
    /// StarUML metaclasses of elements UmlCraft knows but could not place in the model (no
    /// fitting owner, or the model refused them), with how often.
    pub failed: BTreeMap<String, usize>,
    /// Views on diagrams that were left out although their element was imported: the model
    /// refused them, the diagram cannot show the element, or the boxes a line joins are
    /// missing.
    pub lost_presentations: usize,
}

/// Leftmost and topmost position of imported diagram content.
const MARGIN: f32 = 20.0;
/// StarUML's default font size; other sizes are carried over.
const DEFAULT_FONT_SIZE: f32 = 13.0;

fn type_of(o: &Obj) -> &str {
    o.get("_type").and_then(Value::as_str).unwrap_or("")
}

fn id_of(o: &Obj) -> Option<&str> {
    o.get("_id").and_then(Value::as_str)
}

fn text(o: &Obj, field: &str) -> String {
    o.get(field).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn flag(o: &Obj, field: &str) -> bool {
    o.get(field).and_then(Value::as_bool) == Some(true)
}

/// Whether `field` is set to false; left out, a flag keeps its default.
fn off(o: &Obj, field: &str) -> bool {
    o.get(field).and_then(Value::as_bool) == Some(false)
}

fn num(o: &Obj, field: &str) -> Option<f32> {
    o.get(field).and_then(Value::as_f64).map(|n| n as f32).filter(|n| n.is_finite())
}

/// The id a reference field (`{"$ref": "<id>"}`) names.
fn reference<'a>(o: &'a Obj, field: &str) -> Option<&'a str> {
    o.get(field)?.get("$ref")?.as_str()
}

fn list<'a>(o: &'a Obj, field: &str) -> impl Iterator<Item = &'a Obj> {
    o.get(field).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object)
}

fn visibility(o: &Obj) -> Visibility {
    match o.get("visibility").and_then(Value::as_str) {
        Some("protected") => Visibility::Protected,
        Some("private") => Visibility::Private,
        Some("package") => Visibility::Package,
        _ => Visibility::Public,
    }
}

fn multiplicity(o: &Obj) -> Option<Multiplicity> {
    o.get("multiplicity").and_then(Value::as_str).and_then(|m| m.parse().ok())
}

/// A color other than `default`; StarUML 8's color variables (`$blue9`) are left out.
fn color(o: &Obj, field: &str, default: &str) -> Option<Color> {
    let c = o.get(field).and_then(Value::as_str)?;
    if c.eq_ignore_ascii_case(default) {
        return None;
    }
    c.to_ascii_lowercase().parse().ok()
}

/// `x:y;x:y;…`
fn points(o: &Obj) -> Vec<Point> {
    text(o, "points")
        .split(';')
        .filter_map(|p| {
            let (x, y) = p.split_once(':')?;
            let (x, y) = (x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?);
            (x.is_finite() && y.is_finite()).then(|| Point::new(x, y))
        })
        .collect()
}

/// Indexes every object with an `_id`, at any depth.
fn index<'a>(value: &'a Value, objects: &mut HashMap<&'a str, &'a Obj>) {
    match value {
        Value::Object(o) => {
            if let Some(id) = id_of(o) {
                objects.insert(id, o);
            }
            for v in o.values() {
                index(v, objects);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| index(v, objects)),
        _ => {}
    }
}

fn is_relationship(t: &str) -> bool {
    matches!(
        t,
        "UMLAssociation"
            | "UMLCommunicationPath"
            | "UMLGeneralization"
            | "UMLDependency"
            | "UMLAbstraction"
            | "UMLRealization"
            | "UMLInterfaceRealization"
            | "UMLComponentRealization"
            | "UMLDeployment"
            | "UMLManifestation"
            | "UMLInclude"
            | "UMLExtend"
            | "UMLLink"
            | "UMLAssociationClassLink"
    )
}

fn diagram_kind(t: &str) -> Option<ElementKind> {
    Some(match t {
        "UMLClassDiagram" | "UMLPackageDiagram" => ElementKind::diagram(DiagramKind::Class),
        "UMLObjectDiagram" => ElementKind::object_diagram(),
        "UMLUseCaseDiagram" => ElementKind::diagram(DiagramKind::UseCase),
        "UMLComponentDiagram" => ElementKind::diagram(DiagramKind::Component),
        "UMLDeploymentDiagram" => ElementKind::diagram(DiagramKind::Deployment),
        _ => return None,
    })
}

struct Importer<'a> {
    objects: HashMap<&'a str, &'a Obj>,
    model: Model,
    ids: HashMap<&'a str, Id>,
    skipped: BTreeMap<String, usize>,
    failed: BTreeMap<String, usize>,
    lost_presentations: usize,
    /// The one `UMLModel` of the project, whose content goes straight into the root.
    flattened: Option<&'a str>,
    /// Classifiers whose features wait until every classifier exists.
    features: Vec<(Id, &'a Obj)>,
    /// Objects, whose classifiers and slots wait for the features.
    instances: Vec<(Id, &'a Obj)>,
    relationships: Vec<(Id, &'a Obj)>,
    diagrams: Vec<(Id, &'a Obj)>,
}

pub fn import(project: &Value) -> Option<Imported> {
    let root = project.as_object().filter(|o| type_of(o) == "Project")?;
    let mut objects = HashMap::new();
    index(project, &mut objects);
    let name = Some(text(root, "name")).filter(|n| !n.trim().is_empty());
    let model = Model::new(name.unwrap_or_else(|| "Untitled".into()));
    let models: Vec<&Obj> =
        list(root, "ownedElements").filter(|o| type_of(o) == "UMLModel").collect();
    let mut im = Importer {
        objects,
        ids: HashMap::new(),
        model,
        skipped: BTreeMap::new(),
        failed: BTreeMap::new(),
        lost_presentations: 0,
        flattened: match models[..] {
            [only] => id_of(only),
            _ => None,
        },
        features: Vec::new(),
        instances: Vec::new(),
        relationships: Vec::new(),
        diagrams: Vec::new(),
    };
    let root_id = im.model.root();
    if let Some(id) = id_of(root) {
        im.ids.insert(id, root_id);
    }
    im.walk(root, root_id);
    for (owner, classifier) in std::mem::take(&mut im.features) {
        im.features(owner, classifier);
    }
    for (id, instance) in std::mem::take(&mut im.instances) {
        im.instance(id, instance);
    }
    let relationships = std::mem::take(&mut im.relationships);
    // Association classes join an association created before.
    let (links, relationships): (Vec<_>, Vec<_>) =
        relationships.into_iter().partition(|(_, o)| type_of(o) == "UMLAssociationClassLink");
    for (owner, relationship) in relationships {
        im.relationship(owner, relationship);
    }
    for (_, link) in links {
        im.association_class(link);
    }
    for (owner, diagram) in std::mem::take(&mut im.diagrams) {
        im.diagram(owner, diagram);
    }
    Some(Imported {
        model: im.model,
        skipped: im.skipped,
        failed: im.failed,
        lost_presentations: im.lost_presentations,
    })
}

impl<'a> Importer<'a> {
    /// Counts `o` as skipped, and the diagrams inside it, so that missing diagrams are named.
    fn skip(&mut self, o: &Obj) {
        *self.skipped.entry(type_of(o).to_owned()).or_default() += 1;
        fn diagrams(o: &Obj, skipped: &mut BTreeMap<String, usize>) {
            for child in list(o, "ownedElements") {
                if type_of(child).ends_with("Diagram") {
                    *skipped.entry(type_of(child).to_owned()).or_default() += 1;
                }
                diagrams(child, skipped);
            }
        }
        diagrams(o, &mut self.skipped);
    }

    fn name_of(&self, id: &str) -> String {
        self.objects.get(id).map(|o| text(o, "name")).unwrap_or_default()
    }

    /// Name, visibility, stereotype, tags, documentation and constraints of an element.
    fn data(&self, o: &Obj, kind: ElementKind) -> ElementData {
        let mut data = ElementData::new(text(o, "name"), kind);
        data.visibility = visibility(o);
        let stereotype = match o.get("stereotype") {
            Some(Value::String(s)) => s.clone(),
            Some(r @ Value::Object(_)) => {
                r.get("$ref").and_then(Value::as_str).map(|id| self.name_of(id)).unwrap_or_default()
            }
            _ => String::new(),
        };
        if !stereotype.trim().is_empty() {
            data.stereotypes.push(stereotype.trim().to_owned());
        }
        data.tagged_values = list(o, "tags")
            .filter(|t| !text(t, "name").is_empty())
            .map(|t| {
                let value = match t.get("kind").and_then(Value::as_str) {
                    Some("boolean") => flag(t, "checked").to_string(),
                    Some("number") => t.get("number").map(Value::to_string).unwrap_or_default(),
                    Some("reference") => {
                        reference(t, "reference").map(|id| self.name_of(id)).unwrap_or_default()
                    }
                    _ => text(t, "value"),
                };
                TaggedValue { key: text(t, "name"), value }
            })
            .collect();
        data.documentation = text(o, "documentation");
        data.constraints = list(o, "ownedElements")
            .filter(|c| type_of(c) == "UMLConstraint")
            .map(|c| {
                let specification = text(c, "specification");
                if specification.trim().is_empty() { text(c, "name") } else { specification }
            })
            .filter(|c| !c.trim().is_empty())
            .collect();
        data
    }

    /// Inserts an element under `owner`, or under the nearest ancestor that may own it.
    fn create(&mut self, owner: Id, data: ElementData, o: Option<&'a Obj>) -> Option<Id> {
        let source = o.and_then(id_of);
        // Each object becomes at most one element.
        if source.is_some_and(|s| self.ids.contains_key(s)) {
            return None;
        }
        let can_own =
            |owner: Id| self.model.get(owner).is_some_and(|e| e.kind().can_own(&data.kind));
        let owner = if can_own(owner) {
            Some(owner)
        } else {
            self.model.ancestors(owner).into_iter().find(|&o| can_own(o))
        };
        let id = Id::generate();
        let key = match o {
            Some(o) => type_of(o).to_owned(),
            None => data.kind.type_name().to_owned(),
        };
        let inserted = owner.map(|owner| {
            let index = self.model.children(owner).len();
            self.model.apply(Op::InsertElement { id, owner, index, data })
        });
        match inserted {
            Some(Ok(_)) => {
                if let Some(source) = source {
                    self.ids.insert(source, id);
                }
                Some(id)
            }
            _ => {
                *self.failed.entry(key).or_default() += 1;
                None
            }
        }
    }

    fn update_kind(&mut self, id: Id, change: impl FnOnce(&mut ElementKind) -> bool) {
        let Some(e) = self.model.get(id) else { return };
        let mut data = e.data().clone();
        if change(&mut data.kind) {
            let _ = self.model.apply(Op::UpdateElement { id, data });
        }
    }

    fn mapped(&self, o: &Obj, field: &str) -> Option<Id> {
        reference(o, field).and_then(|r| self.ids.get(r).copied())
    }

    /// Creates the elements `o` owns. Features, relationships and diagrams wait until every
    /// classifier exists, so their references can be resolved.
    fn walk(&mut self, o: &'a Obj, id: Id) {
        for child in list(o, "ownedElements") {
            self.element(child, id);
        }
    }

    fn element(&mut self, c: &'a Obj, owner: Id) {
        let t = type_of(c);
        if t == "UMLModel" && id_of(c).is_some() && id_of(c) == self.flattened {
            if let Some(id) = id_of(c) {
                self.ids.insert(id, owner);
            }
            self.walk(c, owner);
            return;
        }
        let classifier = |c: &Obj| ClassifierProps {
            is_abstract: flag(c, "isAbstract"),
            is_leaf: flag(c, "isLeaf") || flag(c, "isFinalSpecialization"),
            is_active: flag(c, "isActive"),
            ..Default::default()
        };
        let (kind, stereotype) = match t {
            "UMLModel" | "UMLPackage" => (ElementKind::Package, None),
            "UMLSubsystem" => (ElementKind::Package, Some("subsystem")),
            "UMLClass" => (ElementKind::Class(classifier(c)), None),
            "UMLSignal" => (ElementKind::Class(classifier(c)), Some("signal")),
            "UMLInterface" => (ElementKind::Interface(classifier(c)), None),
            "UMLEnumeration" => (ElementKind::Enumeration(classifier(c)), None),
            "UMLDataType" | "UMLPrimitiveType" => (ElementKind::DataType(classifier(c)), None),
            "UMLActor" => (ElementKind::Actor(classifier(c)), None),
            "UMLUseCase" => (ElementKind::UseCase(classifier(c)), None),
            "UMLComponent" => (ElementKind::Component(classifier(c)), None),
            "UMLNode" => (ElementKind::Node(classifier(c)), None),
            "UMLArtifact" => (ElementKind::Artifact(classifier(c)), None),
            "UMLObject" | "UMLComponentInstance" | "UMLNodeInstance" | "UMLArtifactInstance" => {
                let instance = match t {
                    "UMLComponentInstance" => InstanceKind::Component,
                    "UMLNodeInstance" => InstanceKind::Node,
                    _ => InstanceKind::Object,
                };
                let kind = ElementKind::Instance(InstanceProps { instance, classifier: None });
                (kind, None)
            }
            "UMLUseCaseSubject" => (ElementKind::SystemBoundary, None),
            // Constraints belong to the element that owns them (see `data`).
            "UMLConstraint" => return,
            _ if is_relationship(t) => {
                self.relationships.push((owner, c));
                return;
            }
            _ if diagram_kind(t).is_some() => {
                self.diagrams.push((owner, c));
                return;
            }
            _ => {
                self.skip(c);
                return;
            }
        };
        let mut data = self.data(c, kind);
        if let Some(s) = stereotype.filter(|s| !data.stereotypes.iter().any(|d| d == s)) {
            data.stereotypes.insert(0, s.to_owned());
        }
        let is_instance = matches!(data.kind, ElementKind::Instance(_));
        let Some(id) = self.create(owner, data, Some(c)) else { return };
        if is_instance {
            self.instances.push((id, c));
        } else if self.model.get(id).is_some_and(|e| e.kind().is_classifier()) {
            self.features.push((id, c));
            // Extends name their extension points, so these come now.
            for point in list(c, "extensionPoints") {
                let data = self.data(point, ElementKind::ExtensionPoint);
                self.create(id, data, Some(point));
            }
        }
        self.walk(c, id);
    }

    /// The type of an attribute, parameter or qualifier: a reference to a classifier, or text
    /// linked to the classifier it names as seen from `scope`.
    fn type_ref(&self, o: &Obj, scope: Id) -> Option<TypeRef> {
        match o.get("type")? {
            Value::String(s) if !s.trim().is_empty() => {
                Some(member::parse_type(&self.model, scope, s))
            }
            r @ Value::Object(_) => {
                let target = r.get("$ref")?.as_str()?;
                match self.ids.get(target) {
                    Some(&id) if self.model.get(id).is_some_and(|e| e.kind().is_classifier()) => {
                        Some(TypeRef::Element(id))
                    }
                    _ => Some(TypeRef::Text(self.name_of(target))).filter(|t| match t {
                        TypeRef::Text(name) => !name.is_empty(),
                        _ => true,
                    }),
                }
            }
            _ => None,
        }
    }

    fn features(&mut self, owner: Id, c: &'a Obj) {
        for a in list(c, "attributes") {
            let kind = if type_of(a) == "UMLPort" {
                ElementKind::Port(PortProps {
                    type_ref: self.type_ref(a, owner),
                    multiplicity: multiplicity(a),
                    is_behavior: flag(a, "isBehavior"),
                })
            } else {
                ElementKind::Attribute(AttributeProps {
                    type_ref: self.type_ref(a, owner),
                    multiplicity: multiplicity(a),
                    default_value: text(a, "defaultValue"),
                    is_static: flag(a, "isStatic"),
                    is_derived: flag(a, "isDerived"),
                    is_read_only: flag(a, "isReadOnly"),
                })
            };
            let data = self.data(a, kind);
            self.create(owner, data, Some(a));
        }
        for literal in list(c, "literals") {
            let data = self.data(literal, ElementKind::EnumerationLiteral);
            self.create(owner, data, Some(literal));
        }
        for op in list(c, "operations") {
            let is_return = |p: &Obj| text(p, "direction") == "return";
            let return_type =
                list(op, "parameters").find(|p| is_return(p)).and_then(|p| self.type_ref(p, owner));
            let kind = ElementKind::Operation(OperationProps {
                return_type,
                is_static: flag(op, "isStatic"),
                is_abstract: flag(op, "isAbstract"),
                is_leaf: flag(op, "isLeaf"),
                is_query: flag(op, "isQuery"),
            });
            let data = self.data(op, kind);
            let Some(operation) = self.create(owner, data, Some(op)) else { continue };
            for p in list(op, "parameters").filter(|p| !is_return(p)) {
                let direction = match text(p, "direction").as_str() {
                    "out" => ParameterDirection::Out,
                    "inout" => ParameterDirection::InOut,
                    _ => ParameterDirection::In,
                };
                let kind = ElementKind::Parameter(ParameterProps {
                    type_ref: self.type_ref(p, operation),
                    direction,
                    multiplicity: multiplicity(p),
                    default_value: text(p, "defaultValue"),
                });
                let data = self.data(p, kind);
                self.create(operation, data, Some(p));
            }
        }
        for reception in list(c, "receptions") {
            self.skip(reception);
        }
    }

    /// An object's classifier and slots.
    fn instance(&mut self, id: Id, o: &'a Obj) {
        let classifier = self
            .mapped(o, "classifier")
            .filter(|&c| self.model.get(c).is_some_and(|e| e.kind().is_classifier()));
        if classifier.is_some() {
            self.update_kind(id, |kind| match kind {
                ElementKind::Instance(props) => {
                    props.classifier = classifier;
                    true
                }
                _ => false,
            });
        }
        for slot in list(o, "slots") {
            let attribute = self.mapped(slot, "definingFeature");
            let mut name = text(slot, "name");
            if name.is_empty() {
                name =
                    reference(slot, "definingFeature").map(|f| self.name_of(f)).unwrap_or_default();
            }
            let kind = ElementKind::Slot(SlotProps { attribute, value: text(slot, "value") });
            let mut data = self.data(slot, kind);
            data.name = name;
            self.create(id, data, Some(slot));
        }
    }

    /// One end of an association or link: StarUML 6 and later write `navigable` as
    /// `navigable`, `notNavigable` or (left out) `unspecified`; older versions as a flag that
    /// is true unless switched off (and then left out), an arrow showing only where the other
    /// end is off.
    fn navigability(end: &Obj, other: &Obj) -> Navigability {
        let is_flag = |o: &Obj| o.get("navigable").is_some_and(Value::is_boolean);
        if is_flag(end) || is_flag(other) {
            return match (off(end, "navigable"), off(other, "navigable")) {
                (true, _) => Navigability::NonNavigable,
                (false, true) => Navigability::Navigable,
                (false, false) => Navigability::Unspecified,
            };
        }
        match end.get("navigable").and_then(Value::as_str) {
            Some("navigable") => Navigability::Navigable,
            Some("notNavigable") => Navigability::NonNavigable,
            _ => Navigability::Unspecified,
        }
    }

    fn aggregation(end: &Obj) -> Aggregation {
        match end.get("aggregation").and_then(Value::as_str) {
            Some("shared") => Aggregation::Shared,
            Some("composite") => Aggregation::Composite,
            _ => Aggregation::None,
        }
    }

    fn association_end(&self, end: &Obj, other: &Obj) -> Option<AssociationEnd> {
        let mut result = AssociationEnd::new(self.mapped(end, "reference")?);
        result.role = text(end, "name");
        result.multiplicity = multiplicity(end);
        result.visibility = visibility(end);
        result.navigability = Self::navigability(end, other);
        result.aggregation = Self::aggregation(end);
        result.is_read_only = flag(end, "isReadOnly");
        result.is_static = flag(end, "isStatic");
        result.default_value = text(end, "defaultValue");
        result.qualifiers = list(end, "qualifiers")
            .map(|q| Qualifier {
                name: text(q, "name"),
                type_ref: self.type_ref(q, result.participant),
            })
            .collect();
        Some(result)
    }

    fn relationship(&mut self, owner: Id, o: &'a Obj) {
        let t = type_of(o);
        let source = self.mapped(o, "source");
        let target = self.mapped(o, "target");
        let directed =
            source.zip(target).map(|(client, supplier)| DirectedProps { client, supplier });
        let ends = || {
            let (a, b) = (o.get("end1")?.as_object()?, o.get("end2")?.as_object()?);
            Some((a, b))
        };
        let (kind, stereotype) = match t {
            "UMLAssociation" | "UMLCommunicationPath" => {
                let ends = ends().and_then(|(a, b)| {
                    Some([self.association_end(a, b)?, self.association_end(b, a)?])
                });
                (
                    ends.map(|ends| {
                        ElementKind::Association(AssociationProps { ends, class: None })
                    }),
                    None,
                )
            }
            "UMLLink" => {
                let ends = ends().and_then(|(a, b)| {
                    let end = |end: &Obj, other: &Obj| {
                        let mut result = LinkEnd::new(self.mapped(end, "reference")?);
                        result.role = text(end, "name");
                        result.navigability = Self::navigability(end, other);
                        result.aggregation = Self::aggregation(end);
                        Some(result)
                    };
                    Some([end(a, b)?, end(b, a)?])
                });
                let association = self.mapped(o, "association");
                (ends.map(|ends| ElementKind::Link(LinkProps { ends, association })), None)
            }
            "UMLGeneralization" => {
                let kind = source.zip(target).map(|(specific, general)| {
                    ElementKind::Generalization(GeneralizationProps { specific, general })
                });
                (kind, None)
            }
            "UMLRealization" | "UMLInterfaceRealization" | "UMLComponentRealization" => {
                (directed.map(ElementKind::Realization), None)
            }
            "UMLDependency" => (directed.map(ElementKind::Dependency), None),
            "UMLAbstraction" => (directed.map(ElementKind::Dependency), Some("abstraction")),
            "UMLDeployment" => (directed.map(ElementKind::Dependency), Some("deploy")),
            "UMLManifestation" => (directed.map(ElementKind::Dependency), Some("manifest")),
            "UMLInclude" => {
                let kind = source.zip(target).map(|(including, addition)| {
                    ElementKind::Include(IncludeProps { including, addition })
                });
                (kind, None)
            }
            "UMLExtend" => {
                let kind = source.zip(target).map(|(extension, extended)| {
                    let extension_points = o
                        .get("extensionLocations")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|r| r.get("$ref")?.as_str())
                        .filter_map(|r| self.ids.get(r).copied())
                        .collect();
                    let condition = text(o, "condition");
                    ElementKind::Extend(ExtendProps {
                        extension,
                        extended,
                        extension_points,
                        condition,
                    })
                });
                (kind, None)
            }
            _ => (None, None),
        };
        let Some(kind) = kind else {
            self.skip(o);
            return;
        };
        let mut data = self.data(o, kind);
        let hide: &[&str] = match &data.kind {
            ElementKind::Include(_) => &["include"],
            ElementKind::Extend(_) => &["extend"],
            ElementKind::Realization(_) => &["realize", "realization"],
            _ => &[],
        };
        data.stereotypes.retain(|s| !hide.contains(&s.as_str()));
        if let Some(s) = stereotype.filter(|s| !data.stereotypes.iter().any(|d| d == s)) {
            data.stereotypes.insert(0, s.to_owned());
        }
        self.create(owner, data, Some(o));
    }

    /// An association class: the class names the association it belongs to.
    fn association_class(&mut self, link: &Obj) {
        let (Some(class), Some(association)) =
            (self.mapped(link, "classSide"), self.mapped(link, "associationSide"))
        else {
            return;
        };
        self.update_kind(association, |kind| match kind {
            ElementKind::Association(props) if props.class.is_none() => {
                props.class = Some(class);
                true
            }
            _ => false,
        });
    }

    fn diagram(&mut self, owner: Id, o: &'a Obj) {
        let Some(kind) = diagram_kind(type_of(o)) else { return };
        let data = self.data(o, kind);
        let Some(diagram) = self.create(owner, data, Some(o)) else { return };
        self.presentations(diagram, o);
    }

    fn element_kind(&self, id: Id) -> Option<&ElementKind> {
        self.model.get(id).map(|e| e.kind())
    }

    fn insert(
        &mut self,
        diagram: Id,
        presentation: Presentation,
        index: Option<usize>,
    ) -> Option<Id> {
        let index = match index {
            Some(index) => index,
            None => self.model.view(diagram)?.presentations().len(),
        };
        let id = presentation.id;
        if self.model.apply(Op::InsertPresentation { diagram, index, presentation }).is_err() {
            self.lost_presentations += 1;
            return None;
        }
        Some(id)
    }

    /// The comment a note shows, created next to the diagram.
    fn note(&mut self, diagram: Id, v: &'a Obj) -> Option<Id> {
        let owner = self.model.get(diagram)?.owner()?;
        let kind =
            ElementKind::Comment(CommentProps { body: text(v, "text"), annotated: Vec::new() });
        self.create(owner, ElementData::new("", kind), Some(v))
    }

    fn node_style(&self, v: &Obj, element: Id) -> Style {
        let mut style = Style {
            fill: color(v, "fillColor", "#ffffff"),
            stroke: color(v, "lineColor", "#000000"),
            font_color: color(v, "fontColor", "#000000"),
            font_size: font_size(v),
            hide_attributes: flag(v, "suppressAttributes"),
            hide_operations: flag(v, "suppressOperations"),
            hide_member_visibility: off(v, "showVisibility"),
            hide_parameters: off(v, "showOperationSignature"),
            ..Style::default()
        };
        let display = v.get("stereotypeDisplay").and_then(Value::as_str).unwrap_or("label");
        style.hide_stereotypes = display == "none";
        if matches!(display, "icon" | "icon-label") {
            let e = self.model.get(element);
            style.iconic = e.is_some_and(|e| {
                matches!(e.kind(), ElementKind::Interface(_)) || scene::robustness_icon(e).is_some()
            });
        }
        style
    }

    /// Recreates the diagram's boxes, then its lines.
    fn presentations(&mut self, diagram: Id, o: &'a Obj) {
        let Some(ElementKind::Diagram(props)) = self.element_kind(diagram).cloned() else { return };
        let kind = props.diagram;
        let views: Vec<&'a Obj> = list(o, "ownedViews").filter(|v| !off(v, "visible")).collect();
        let (edges, nodes): (Vec<&Obj>, Vec<&Obj>) =
            views.into_iter().partition(|v| v.contains_key("head") && v.contains_key("tail"));

        let mut placed: Vec<(&Obj, Option<Id>, Rect)> = Vec::new();
        for v in nodes {
            let Some(bounds) = rect(v) else { continue };
            let element = match type_of(v) {
                "UMLNoteView" | "NoteView" => self.note(diagram, v),
                "UMLTextView" | "TextView" => None,
                _ => {
                    // Views of nothing (shapes, images, frames) or of skipped elements.
                    let Some(element) = self.mapped(v, "model") else { continue };
                    let can_show =
                        self.element_kind(element).is_some_and(|k| palette::can_show(kind, k));
                    if !can_show {
                        self.lost_presentations += 1;
                        continue;
                    }
                    Some(element)
                }
            };
            placed.push((v, element, bounds));
        }
        let shift = margin_shift(placed.iter().map(|(_, _, b)| *b));

        let mut presentation_of: HashMap<&str, Id> = HashMap::new();
        let mut containers = 0;
        for (v, element, bounds) in placed {
            let bounds = bounds.translate(shift.x, shift.y);
            let presentation = match element {
                None => {
                    let mut text_box = Presentation::text(bounds, text(v, "text"));
                    text_box.style.font_size = font_size(v);
                    text_box
                }
                Some(element) => {
                    let element_kind = self.element_kind(element).cloned();
                    let size = element_kind.as_ref().map(palette::default_size_for);
                    let mut bounds = bounds;
                    if let Some(size) = size {
                        if bounds.width <= 0.0 {
                            bounds.width = size.width;
                        }
                        if bounds.height <= 0.0 {
                            bounds.height = size.height;
                        }
                    }
                    let mut presentation = Presentation::node(Some(element), bounds);
                    presentation.style = self.node_style(v, element);
                    presentation
                }
            };
            // Containers go behind the rest, as when they are drawn in UmlCraft.
            let container =
                element.and_then(|e| self.element_kind(e)).is_some_and(palette::is_container);
            if let Some(id) = self.insert(diagram, presentation, container.then_some(containers)) {
                if let Some(view) = id_of(v) {
                    presentation_of.insert(view, id);
                }
                if container {
                    containers += 1;
                }
            }
        }
        for v in edges {
            self.edge(diagram, v, &presentation_of, shift);
        }
    }

    fn edge(&mut self, diagram: Id, v: &'a Obj, presentation_of: &HashMap<&str, Id>, shift: Point) {
        let t = type_of(v);
        // The dashed line of an association class follows from the association.
        if matches!(t, "UMLAssociationClassLinkView" | "UMLContainmentView") {
            return;
        }
        let element = self.mapped(v, "model");
        let note_link = matches!(t, "UMLNoteLinkView" | "NoteLinkView");
        if element.is_none() && !note_link {
            return;
        }
        let presentation =
            |field| reference(v, field).and_then(|r| presentation_of.get(r).copied());
        let (Some(mut source), Some(mut target)) = (presentation("tail"), presentation("head"))
        else {
            self.lost_presentations += 1;
            return;
        };
        let mut route = points(v);
        let element_of = |p: Id| self.model.view(diagram)?.get(p)?.element;
        let is_comment = |p: Id| {
            element_of(p)
                .and_then(|e| self.element_kind(e))
                .is_some_and(|k| matches!(k, ElementKind::Comment(_)))
        };
        let mut swap = false;
        if note_link {
            // Anchors run from the note to what it annotates.
            if !is_comment(source) && is_comment(target) {
                swap = true;
            }
        } else if let Some((from, to)) =
            element.and_then(|e| self.element_kind(e)).and_then(edge_ends)
            && from != to
            && element_of(source) == Some(to)
            && element_of(target) == Some(from)
        {
            swap = true;
        }
        if swap {
            std::mem::swap(&mut source, &mut target);
            route.reverse();
        }
        if note_link
            && let (Some(comment), Some(annotated)) = (element_of(source), element_of(target))
        {
            self.annotate(comment, annotated);
        }
        let route: Vec<Point> = route.into_iter().map(|p| p.offset(shift.x, shift.y)).collect();
        // The first and last points lie on the borders of the boxes.
        let waypoints = match route.len() {
            0..=2 => Vec::new(),
            n => route[1..n - 1].to_vec(),
        };
        let mut presentation =
            Presentation::edge(element.filter(|_| !note_link), source, target, waypoints);
        let right_angle = matches!(v.get("lineStyle").and_then(Value::as_i64), Some(0 | 2));
        presentation.style.line_shape =
            if right_angle { LineShape::RightAngle } else { LineShape::Line };
        presentation.style.stroke = color(v, "lineColor", "#000000");
        presentation.style.font_color = color(v, "fontColor", "#000000");
        // A right-angled line keeps where it leaves and reaches its boxes, so that its first
        // and last segments stay horizontal or vertical.
        if right_angle && route.len() >= 2 {
            let bounds = |p: Id| self.model.view(diagram)?.get(p)?.bounds();
            let anchor = |rect: Option<Rect>, at: Point| {
                let rect = rect.filter(|r| r.width > 0.0 && r.height > 0.0)?;
                let x = ((at.x - rect.x) / rect.width).clamp(0.0, 1.0);
                let y = ((at.y - rect.y) / rect.height).clamp(0.0, 1.0);
                Some(Point::new(x, y))
            };
            let (first, last) = (route[0], route[route.len() - 1]);
            if let Shape::Edge { source_anchor, target_anchor, .. } = &mut presentation.shape {
                *source_anchor = anchor(bounds(source), first);
                *target_anchor = anchor(bounds(target), last);
            }
        }
        self.insert(diagram, presentation, None);
    }

    fn annotate(&mut self, comment: Id, annotated: Id) {
        self.update_kind(comment, |kind| {
            let ElementKind::Comment(props) = kind else { return false };
            if props.annotated.contains(&annotated) {
                return false;
            }
            props.annotated.push(annotated);
            true
        });
    }
}

fn rect(v: &Obj) -> Option<Rect> {
    let (x, y) = (num(v, "left")?, num(v, "top")?);
    Some(Rect::new(x, y, num(v, "width").unwrap_or(0.0), num(v, "height").unwrap_or(0.0)))
}

/// The size of `font` (`face;size;style`) when it is not StarUML's default.
fn font_size(v: &Obj) -> Option<f32> {
    let font = v.get("font").and_then(Value::as_str)?;
    let size = font.split(';').nth(1)?.trim().parse::<f32>().ok()?;
    (size.is_finite() && size > 0.0 && size != DEFAULT_FONT_SIZE).then_some(size)
}

/// How far to move a diagram's content so that it starts at [`MARGIN`] from the top and left;
/// content further in stays where it is.
fn margin_shift(rects: impl IntoIterator<Item = Rect>) -> Point {
    let (x, y) = rects.into_iter().fold((f32::MAX, f32::MAX), |(x, y), b| (x.min(b.x), y.min(b.y)));
    Point::new((MARGIN - x).max(0.0), (MARGIN - y).max(0.0))
}

/// The elements an edge of this relationship runs from and to, as UmlCraft draws it.
fn edge_ends(kind: &ElementKind) -> Option<(Id, Id)> {
    match kind {
        ElementKind::Association(p) => Some((p.ends[0].participant, p.ends[1].participant)),
        ElementKind::Link(p) => Some((p.ends[0].instance, p.ends[1].instance)),
        ElementKind::Generalization(p) => Some((p.specific, p.general)),
        ElementKind::Realization(p) | ElementKind::Dependency(p) => Some((p.client, p.supplier)),
        ElementKind::Include(p) => Some((p.including, p.addition)),
        ElementKind::Extend(p) => Some((p.extension, p.extended)),
        _ => None,
    }
}
