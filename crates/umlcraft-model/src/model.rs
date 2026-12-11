use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::discriminant;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::diagram::{DiagramKind, Presentation, Shape, View};
use crate::element::{ElementData, ElementKind, RefRole};
use crate::error::{ModelError, Result};
use crate::id::Id;
use crate::op::Op;

/// An element together with its place in the ownership tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    id: Id,
    owner: Option<Id>,
    children: Vec<Id>,
    data: ElementData,
}

impl Element {
    pub fn id(&self) -> Id {
        self.id
    }

    /// `None` only for the model root.
    pub fn owner(&self) -> Option<Id> {
        self.owner
    }

    /// Owned elements in their user-visible order.
    pub fn children(&self) -> &[Id] {
        &self.children
    }

    pub fn data(&self) -> &ElementData {
        &self.data
    }

    pub fn name(&self) -> &str {
        &self.data.name
    }

    pub fn kind(&self) -> &ElementKind {
        &self.data.kind
    }
}

/// Flat, serializable snapshot of a model, see [`Model::to_records`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementRecord {
    pub id: Id,
    #[serde(flatten)]
    pub data: ElementData,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelRecords {
    pub root: Id,
    /// Sorted by id.
    pub elements: Vec<ElementRecord>,
    /// Presentations of every diagram, in z-order.
    pub views: BTreeMap<Id, Vec<Presentation>>,
}

/// A UML model: an ownership tree of elements plus one view per diagram element.
///
/// The model only changes through [`Model::apply`], which validates every operation and keeps
/// the invariants checked by [`Model::check`].
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    root: Id,
    elements: IndexMap<Id, Element>,
    views: IndexMap<Id, View>,
    /// specific → the generalizations leading from it, so that checking a new generalization
    /// for a cycle does not scan the model.
    generalizations: HashMap<Id, IndexSet<Id>>,
    /// owner → name → the children of that name, so that finding a child by name does not scan
    /// all children (large flat packages of an imported code base).
    names: HashMap<Id, HashMap<String, IndexSet<Id>>>,
}

impl Model {
    pub fn new(name: impl Into<String>) -> Self {
        Self::with_root(Id::generate(), name)
    }

    pub fn with_root(root: Id, name: impl Into<String>) -> Self {
        let mut elements = IndexMap::new();
        elements.insert(
            root,
            Element {
                id: root,
                owner: None,
                children: Vec::new(),
                data: ElementData::new(name, ElementKind::Model),
            },
        );
        Self {
            root,
            elements,
            views: IndexMap::new(),
            generalizations: HashMap::new(),
            names: HashMap::new(),
        }
    }

    /// The children of `owner` named `name`, in the owner's order.
    pub fn children_named(&self, owner: Id, name: &str) -> Vec<Id> {
        let Some(set) = self.names.get(&owner).and_then(|n| n.get(name)) else {
            return Vec::new();
        };
        if set.len() > 1 {
            return self.children(owner).iter().copied().filter(|c| set.contains(c)).collect();
        }
        set.iter().copied().collect()
    }

    fn index_name(&mut self, owner: Id, name: &str, id: Id, add: bool) {
        if add {
            self.names.entry(owner).or_default().entry(name.to_owned()).or_default().insert(id);
        } else if let Some(names) = self.names.get_mut(&owner) {
            if let Some(set) = names.get_mut(name) {
                set.shift_remove(&id);
                if set.is_empty() {
                    names.remove(name);
                }
            }
            if names.is_empty() {
                self.names.remove(&owner);
            }
        }
    }

    /// The name index built from scratch.
    fn name_index(&self) -> HashMap<Id, HashMap<String, IndexSet<Id>>> {
        let mut index: HashMap<Id, HashMap<String, IndexSet<Id>>> = HashMap::new();
        for e in self.elements.values() {
            if let Some(owner) = e.owner {
                index
                    .entry(owner)
                    .or_default()
                    .entry(e.data.name.clone())
                    .or_default()
                    .insert(e.id);
            }
        }
        index
    }

    /// Adds `id` to the generalization index, or takes it out, if `kind` is a generalization.
    fn index_generalization(&mut self, id: Id, kind: &ElementKind, add: bool) {
        let Some(g) = kind.as_generalization() else { return };
        if add {
            self.generalizations.entry(g.specific).or_default().insert(id);
        } else if let Some(set) = self.generalizations.get_mut(&g.specific) {
            set.shift_remove(&id);
            if set.is_empty() {
                self.generalizations.remove(&g.specific);
            }
        }
    }

    pub fn root(&self) -> Id {
        self.root
    }

    pub fn get(&self, id: Id) -> Option<&Element> {
        self.elements.get(&id)
    }

    /// The kind of diagram `id` is, `None` if it is no diagram.
    pub fn diagram_kind(&self, id: Id) -> Option<DiagramKind> {
        self.get(id)?.kind().as_diagram()
    }

    pub fn element(&self, id: Id) -> Result<&Element> {
        self.get(id).ok_or(ModelError::NotFound(id))
    }

    pub fn contains(&self, id: Id) -> bool {
        self.elements.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.elements.len()
    }

    /// Never: the root always exists. (Kept beside [`Model::len`].)
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The generals of `specific`, through its generalizations in the order they were created
    /// (ids are time-ordered), so the order does not change with undo.
    pub fn generals_of(&self, specific: Id) -> Vec<Id> {
        let mut generalizations: Vec<Id> =
            self.generalizations.get(&specific).into_iter().flatten().copied().collect();
        generalizations.sort();
        generalizations
            .into_iter()
            .filter_map(|g| self.get(g)?.data.kind.as_generalization().map(|g| g.general))
            .collect()
    }

    /// All elements, in no particular order.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.elements.values()
    }

    pub fn children(&self, id: Id) -> &[Id] {
        self.get(id).map_or(&[], |e| e.children())
    }

    /// `id` and everything it owns, in pre-order.
    pub fn subtree(&self, id: Id) -> Vec<Id> {
        let mut result = Vec::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(e) = self.get(current) {
                result.push(current);
                stack.extend(e.children.iter().rev());
            }
        }
        result
    }

    /// Whether `ancestor` owns `id` directly or indirectly.
    pub fn is_ancestor(&self, ancestor: Id, id: Id) -> bool {
        let mut current = self.get(id).and_then(|e| e.owner);
        while let Some(owner) = current {
            if owner == ancestor {
                return true;
            }
            current = self.get(owner).and_then(|e| e.owner);
        }
        false
    }

    /// Owner chain from the direct owner up to the root.
    pub fn ancestors(&self, id: Id) -> Vec<Id> {
        let mut result = Vec::new();
        let mut current = self.get(id).and_then(|e| e.owner);
        while let Some(owner) = current {
            result.push(owner);
            current = self.get(owner).and_then(|e| e.owner);
        }
        result
    }

    /// Diagram elements and their views.
    pub fn views(&self) -> impl Iterator<Item = (Id, &View)> {
        self.views.iter().map(|(&id, view)| (id, view))
    }

    pub fn view(&self, diagram: Id) -> Option<&View> {
        self.views.get(&diagram)
    }

    /// Elements referring to `target`, with the role of the reference.
    pub fn referrers(&self, target: Id) -> Vec<(Id, RefRole)> {
        let mut found = Vec::new();
        for e in self.elements.values() {
            e.data.kind.visit_references(&mut |to, role| {
                if to == target {
                    found.push((e.id, role));
                }
            });
        }
        found
    }

    /// The association whose association class `class` is, if any.
    pub fn association_of_class(&self, class: Id) -> Option<Id> {
        self.referrers(class)
            .into_iter()
            .find(|&(_, role)| role == RefRole::AssociationClass)
            .map(|(id, _)| id)
    }

    /// `(diagram, presentation)` pairs showing `element`.
    pub fn shown_on(&self, element: Id) -> Vec<(Id, Id)> {
        self.views
            .iter()
            .flat_map(|(&diagram, view)| {
                view.presentations_of(element).map(move |p| (diagram, p.id))
            })
            .collect()
    }

    /// Applies an operation recorded as the inverse of one that was applied, when undoing or
    /// redoing. Such an operation is valid by construction: a removal undoes an insertion, so
    /// what referred to the element or showed it has been taken back before. That spares the
    /// look through the whole model per removal, which made undoing a large import quadratic.
    pub(crate) fn apply_recorded(&mut self, op: Op) -> Result<Op> {
        match op {
            Op::RemoveElement { id } => self.remove_unreferenced(id),
            // Taken back from a removal of these presentations, which were valid in place.
            Op::InsertPresentations { diagram, entries } => {
                self.insert_presentations(diagram, entries, false)
            }
            op => self.apply(op),
        }
    }

    /// Applies a primitive operation and returns its inverse.
    pub fn apply(&mut self, op: Op) -> Result<Op> {
        match op {
            Op::InsertElement { id, owner, index, data } => {
                self.insert_element(id, owner, index, data)
            }
            Op::RemoveElement { id } => self.remove_element(id),
            Op::UpdateElement { id, data } => self.update_element(id, data),
            Op::MoveElement { id, owner, index } => self.move_element(id, owner, index),
            Op::InsertPresentation { diagram, index, presentation } => {
                self.insert_presentation(diagram, index, presentation)
            }
            Op::RemovePresentation { diagram, id } => self.remove_presentation(diagram, id),
            Op::RemovePresentations { diagram, ids } => self.remove_presentations(diagram, ids),
            Op::InsertPresentations { diagram, entries } => {
                self.insert_presentations(diagram, entries, true)
            }
            Op::UpdatePresentation { diagram, presentation } => {
                self.update_presentation(diagram, presentation)
            }
            Op::ReorderPresentation { diagram, id, index } => {
                self.reorder_presentation(diagram, id, index)
            }
        }
    }

    fn insert_element(&mut self, id: Id, owner: Id, index: usize, data: ElementData) -> Result<Op> {
        if matches!(data.kind, ElementKind::Model) {
            return Err(ModelError::Root);
        }
        if self.elements.contains_key(&id) {
            return Err(ModelError::DuplicateId(id));
        }
        let owner_element = self.element(owner)?;
        if !owner_element.data.kind.can_own(&data.kind) {
            return Err(ModelError::InvalidOwner {
                owner,
                owner_type: owner_element.data.kind.type_name(),
                child: id,
                child_type: data.kind.type_name(),
            });
        }
        if index > owner_element.children.len() {
            return Err(ModelError::IndexOutOfRange { index });
        }
        self.check_references(id, &data.kind)?;

        if data.kind.as_diagram().is_some() {
            self.views.insert(id, View::default());
        }
        self.index_generalization(id, &data.kind, true);
        self.index_name(owner, &data.name, id, true);
        self.elements.insert(id, Element { id, owner: Some(owner), children: Vec::new(), data });
        self.elements[&owner].children.insert(index, id);
        Ok(Op::RemoveElement { id })
    }

    fn remove_element(&mut self, id: Id) -> Result<Op> {
        if id == self.root {
            return Err(ModelError::Root);
        }
        let element = self.element(id)?;
        if !element.children.is_empty() {
            return Err(ModelError::HasChildren(id));
        }
        if let Some(&(referrer, _)) = self.referrers(id).first() {
            return Err(ModelError::StillReferenced { target: id, referrer });
        }
        if let Some(&(diagram, _)) = self.shown_on(id).first() {
            return Err(ModelError::StillShown { target: id, diagram });
        }
        self.remove_unreferenced(id)
    }

    /// Removes a leaf element that nothing refers to and no diagram shows, without looking
    /// through the whole model for that: the caller has made sure of it, as
    /// [`Tx::delete_many`](crate::Tx::delete_many) does for all it deletes at once.
    pub(crate) fn remove_unreferenced(&mut self, id: Id) -> Result<Op> {
        if id == self.root {
            return Err(ModelError::Root);
        }
        if !self.element(id)?.children.is_empty() {
            return Err(ModelError::HasChildren(id));
        }
        if self.views.get(&id).is_some_and(|v| !v.presentations().is_empty()) {
            return Err(ModelError::DiagramNotEmpty(id));
        }

        let element = self.elements.swap_remove(&id).expect("checked above");
        self.index_generalization(id, &element.data.kind, false);
        self.views.swap_remove(&id);
        let owner = element.owner.expect("non-root elements have an owner");
        self.index_name(owner, &element.data.name, id, false);
        let siblings = &mut self.elements[&owner].children;
        // Searched from the end: undoing an import removes the children created last first.
        let index = siblings.iter().rposition(|&c| c == id).expect("owner lists its children");
        siblings.remove(index);
        Ok(Op::InsertElement { id, owner, index, data: element.data })
    }

    fn update_element(&mut self, id: Id, data: ElementData) -> Result<Op> {
        let element = self.element(id)?;
        let old_kind = &element.data.kind;
        if discriminant(old_kind) != discriminant(&data.kind)
            || old_kind.as_diagram() != data.kind.as_diagram()
        {
            return Err(ModelError::KindChanged(id));
        }
        self.check_references(id, &data.kind)?;
        if *old_kind != data.kind {
            self.check_neighbours(id, old_kind, &data.kind)?;
        }
        let specific = data.kind.as_generalization().map(|g| g.specific);
        let new_name = (self.elements[&id].data.name != data.name).then(|| data.name.clone());
        let old = std::mem::replace(&mut self.elements[&id].data, data);
        if let (Some(name), Some(owner)) = (new_name, self.elements[&id].owner) {
            self.index_name(owner, &old.name, id, false);
            self.index_name(owner, &name, id, true);
        }
        self.index_generalization(id, &old.kind, false);
        if let Some(specific) = specific {
            self.generalizations.entry(specific).or_default().insert(id);
        }
        Ok(Op::UpdateElement { id, data: old })
    }

    /// Whether element `id` may become `new` (of the metaclass of `old`) where it is: what may
    /// own an element and what it may own also depend on some properties (an activity node's
    /// kind, a pseudostate's kind), and so does what may refer to it (an entity's being
    /// associative, see [`RefRole::accepts_alike`]).
    fn check_neighbours(&self, id: Id, old: &ElementKind, new: &ElementKind) -> Result<()> {
        let element = &self.elements[&id];
        if let Some(owner) = element.owner.map(|o| &self.elements[&o])
            && !owner.data.kind.can_own(new)
        {
            return Err(ModelError::InvalidOwner {
                owner: owner.id,
                owner_type: owner.data.kind.type_name(),
                child: id,
                child_type: new.type_name(),
            });
        }
        for &child in &element.children {
            let child_kind = &self.elements[&child].data.kind;
            if !new.can_own(child_kind) {
                return Err(ModelError::InvalidOwner {
                    owner: id,
                    owner_type: new.type_name(),
                    child,
                    child_type: child_kind.type_name(),
                });
            }
        }
        // Looking through the model for referrers only when a role could tell the two apart.
        if !RefRole::accepts_alike(old, new)
            && let Some((referrer, _)) =
                self.referrers(id).into_iter().find(|&(_, role)| !role.accepts(new))
        {
            return Err(ModelError::InvalidReference { from: referrer, to: id });
        }
        Ok(())
    }

    fn move_element(&mut self, id: Id, owner: Id, index: usize) -> Result<Op> {
        if id == self.root {
            return Err(ModelError::Root);
        }
        let element = self.element(id)?;
        let new_owner = self.element(owner)?;
        if owner == id || self.is_ancestor(id, owner) {
            return Err(ModelError::OwnershipCycle(id));
        }
        if !new_owner.data.kind.can_own(&element.data.kind) {
            return Err(ModelError::InvalidOwner {
                owner,
                owner_type: new_owner.data.kind.type_name(),
                child: id,
                child_type: element.data.kind.type_name(),
            });
        }
        let old_owner = element.owner.expect("non-root elements have an owner");
        let len_after_removal = new_owner.children.len() - usize::from(old_owner == owner);
        if index > len_after_removal {
            return Err(ModelError::IndexOutOfRange { index });
        }

        let siblings = &mut self.elements[&old_owner].children;
        let old_index = siblings.iter().rposition(|&c| c == id).expect("owner lists its children");
        siblings.remove(old_index);
        self.elements[&owner].children.insert(index, id);
        self.elements[&id].owner = Some(owner);
        if old_owner != owner {
            let name = self.elements[&id].data.name.clone();
            self.index_name(old_owner, &name, id, false);
            self.index_name(owner, &name, id, true);
        }
        Ok(Op::MoveElement { id, owner: old_owner, index: old_index })
    }

    /// The view of `diagram`: `NotFound` if there is no such element, `NotADiagram` if it is
    /// one of another kind.
    pub fn view_of(&self, diagram: Id) -> Result<&View> {
        match self.views.get(&diagram) {
            Some(view) => Ok(view),
            None if self.contains(diagram) => Err(ModelError::NotADiagram(diagram)),
            None => Err(ModelError::NotFound(diagram)),
        }
    }

    fn check_presentation(&self, view: &View, presentation: &Presentation) -> Result<()> {
        self.check_presentation_alone(view, presentation)?;
        // Edges may end on edges (note anchors on lines), and topics branch off topics, but
        // not around in a circle: they could not be removed one after the other.
        let mut stack: Vec<Id> = View::holders(presentation).into_iter().flatten().collect();
        let mut seen = HashSet::new();
        while let Some(holder) = stack.pop() {
            if holder == presentation.id {
                return Err(hold_cycle(presentation));
            }
            if seen.insert(holder)
                && let Some(p) = view.get(holder)
            {
                stack.extend(View::holders(p).into_iter().flatten());
            }
        }
        Ok(())
    }

    /// What [`Self::check_presentation`] checks but cycles of presentations hanging on each
    /// other.
    fn check_presentation_alone(&self, view: &View, presentation: &Presentation) -> Result<()> {
        if !presentation.is_finite() {
            return Err(ModelError::NotFinite(presentation.id));
        }
        let invalid = |to| ModelError::InvalidReference { from: presentation.id, to };
        if let Some(element) = presentation.element
            && !self.get(element).is_some_and(|e| !matches!(e.data.kind, ElementKind::Model))
        {
            return Err(invalid(element));
        }
        // What a presentation hangs on is another presentation of the same view, of the shape
        // it needs: messages and activations are on lifelines, an arrow runs along a link,
        // a topic branches off a topic, timing messages and time constraints are on lanes.
        // Edges may end on any presentation.
        let fits: fn(&Shape) -> bool = match presentation.shape {
            Shape::Activation { .. } | Shape::Message { .. } => {
                |s| matches!(s, Shape::Lifeline { .. })
            }
            Shape::Arrow { .. } => |s| matches!(s, Shape::Edge { .. }),
            Shape::Topic { .. } => |s| matches!(s, Shape::Topic { .. }),
            Shape::TimingMessage { .. } | Shape::TimingMark { .. } => {
                |s| matches!(s, Shape::Node { .. })
            }
            _ => |_| true,
        };
        for holder in View::holders(presentation).into_iter().flatten() {
            if holder == presentation.id || !view.get(holder).is_some_and(|h| fits(&h.shape)) {
                return Err(invalid(holder));
            }
        }
        Ok(())
    }

    fn insert_presentation(
        &mut self,
        diagram: Id,
        index: usize,
        presentation: Presentation,
    ) -> Result<Op> {
        let view = self.view_of(diagram)?;
        if view.get(presentation.id).is_some() {
            return Err(ModelError::DuplicateId(presentation.id));
        }
        if index > view.presentations().len() {
            return Err(ModelError::IndexOutOfRange { index });
        }
        self.check_presentation(view, &presentation)?;
        let id = presentation.id;
        self.views[&diagram].insert(index, presentation);
        Ok(Op::RemovePresentation { diagram, id })
    }

    fn remove_presentation(&mut self, diagram: Id, id: Id) -> Result<Op> {
        let view = self.view_of(diagram)?;
        let index = view.index_of(id).ok_or(ModelError::NotFound(id))?;
        if view.has_attached(id) {
            return Err(ModelError::EdgesAttached(id));
        }
        let presentation = self.views[&diagram].remove(index);
        Ok(Op::InsertPresentation { diagram, index, presentation })
    }

    fn remove_presentations(&mut self, diagram: Id, ids: Vec<Id>) -> Result<Op> {
        let view = self.view_of(diagram)?;
        let gone: HashSet<Id> = ids.iter().copied().collect();
        if let Some(&missing) = ids.iter().find(|&&id| view.get(id).is_none()) {
            return Err(ModelError::NotFound(missing));
        }
        // Nothing that stays may hang on what goes.
        for p in view.presentations().iter().filter(|p| !gone.contains(&p.id)) {
            if let Some(&held) = View::holders(p).iter().flatten().find(|h| gone.contains(h)) {
                return Err(ModelError::EdgesAttached(held));
            }
        }
        let entries = self.views[&diagram].remove_many(&gone);
        Ok(Op::InsertPresentations { diagram, entries })
    }

    /// Puts presentations back (see [`Op::InsertPresentations`]); `check` validates them as
    /// [`Self::insert_presentation`] does, which undo, putting back what was valid, skips.
    fn insert_presentations(
        &mut self,
        diagram: Id,
        entries: Vec<(usize, Presentation)>,
        check: bool,
    ) -> Result<Op> {
        let view = self.view_of(diagram)?;
        let total = view.presentations().len() + entries.len();
        let mut ids = HashSet::new();
        let mut last = None;
        for (index, p) in &entries {
            if *index >= total || last.is_some_and(|l| l >= *index) {
                return Err(ModelError::IndexOutOfRange { index: *index });
            }
            if view.get(p.id).is_some() || !ids.insert(p.id) {
                return Err(ModelError::DuplicateId(p.id));
            }
            last = Some(*index);
        }
        let ids: Vec<Id> = entries.iter().map(|(_, p)| p.id).collect();
        self.views[&diagram].insert_many(entries);
        if check {
            let view = &self.views[&diagram];
            let invalid = ids.iter().find_map(|&id| {
                let p = view.get(id).expect("just inserted");
                self.check_presentation(view, p).err()
            });
            if let Some(err) = invalid {
                self.views[&diagram].remove_many(&ids.iter().copied().collect());
                return Err(err);
            }
        }
        Ok(Op::RemovePresentations { diagram, ids })
    }

    fn update_presentation(&mut self, diagram: Id, presentation: Presentation) -> Result<Op> {
        let view = self.view_of(diagram)?;
        let index = view.index_of(presentation.id).ok_or(ModelError::NotFound(presentation.id))?;
        if discriminant(&view.presentations()[index].shape) != discriminant(&presentation.shape) {
            return Err(ModelError::ShapeChanged(presentation.id));
        }
        self.check_presentation(view, &presentation)?;
        let old = self.views[&diagram].replace(index, presentation);
        Ok(Op::UpdatePresentation { diagram, presentation: old })
    }

    fn reorder_presentation(&mut self, diagram: Id, id: Id, index: usize) -> Result<Op> {
        let view = self.view_of(diagram)?;
        let old_index = view.index_of(id).ok_or(ModelError::NotFound(id))?;
        if index >= view.presentations().len() {
            return Err(ModelError::IndexOutOfRange { index });
        }
        self.views[&diagram].reorder(old_index, index);
        Ok(Op::ReorderPresentation { diagram, id, index: old_index })
    }

    /// References must point to existing elements of a suitable metaclass, and generalizations
    /// must not form cycles.
    fn check_references(&self, id: Id, kind: &ElementKind) -> Result<()> {
        self.check_targets(id, kind)?;
        self.check_strong_cycle(id, kind)?;
        if let Some(g) = kind.as_generalization() {
            // Adding specific → general closes a cycle if general already reaches specific.
            let mut stack = vec![g.general];
            let mut seen = HashSet::new();
            while let Some(current) = stack.pop() {
                if current == g.specific {
                    return Err(ModelError::GeneralizationCycle(id));
                }
                if seen.insert(current) {
                    let generals = self.generalizations.get(&current).into_iter().flatten();
                    stack.extend(
                        generals
                            .filter(|&&other| other != id)
                            .filter_map(|&other| self.get(other))
                            .filter_map(|e| e.data.kind.as_generalization())
                            .map(|g| g.general),
                    );
                }
            }
        }
        Ok(())
    }

    /// Types of `kind` stay within their depth, and its references point to existing elements
    /// of a suitable metaclass.
    fn check_targets(&self, id: Id, kind: &ElementKind) -> Result<()> {
        check_type_depth(id, kind)?;
        for (target, role) in kind.references() {
            if !self.get(target).is_some_and(|t| role.accepts(&t.data.kind)) {
                return Err(ModelError::InvalidReference { from: id, to: target });
            }
        }
        Ok(())
    }

    /// Strong references (a relationship's ends) must not lead back to `id`, as a dependency
    /// naming itself or two naming each other: deleting one would need the other gone first.
    fn check_strong_cycle(&self, id: Id, kind: &ElementKind) -> Result<()> {
        let mut stack = kind.strong_references();
        let mut seen = HashSet::new();
        while let Some(current) = stack.pop() {
            if current == id {
                return Err(ModelError::ReferenceCycle(id));
            }
            if seen.insert(current)
                && let Some(e) = self.get(current)
            {
                stack.extend(e.data.kind.strong_references());
            }
        }
        Ok(())
    }

    /// specific → generalizations, as [`Model::generalizations`] keeps it.
    fn generalization_parents_index(&self) -> HashMap<Id, IndexSet<Id>> {
        let mut index: HashMap<Id, IndexSet<Id>> = HashMap::new();
        for e in self.elements.values() {
            if let Some(g) = e.data.kind.as_generalization() {
                index.entry(g.specific).or_default().insert(e.id);
            }
        }
        index
    }

    /// Verifies all structural invariants. Used after loading and in tests.
    pub fn check(&self) -> Result<()> {
        let invalid = |msg: String| Err(ModelError::Invalid(msg));
        let root = self.element(self.root)?;
        if root.owner.is_some() || !matches!(root.data.kind, ElementKind::Model) {
            return invalid("root must be an unowned model element".into());
        }
        for e in self.elements.values() {
            if e.id != self.root && matches!(e.data.kind, ElementKind::Model) {
                return invalid(format!("{} is a second model root", e.id));
            }
            for &child in &e.children {
                let Some(c) = self.get(child) else {
                    return invalid(format!("{} owns missing element {child}", e.id));
                };
                if c.owner != Some(e.id) {
                    return invalid(format!(
                        "{child} is listed by {} but owned by {:?}",
                        e.id, c.owner
                    ));
                }
                if !e.data.kind.can_own(&c.data.kind) {
                    return invalid(format!(
                        "{} ({}) cannot own {child} ({})",
                        e.id,
                        e.data.kind.type_name(),
                        c.data.kind.type_name()
                    ));
                }
            }
        }
        // Every listed child names its lister as owner (above), so an element listed at all is
        // listed by its owner.
        let listed: HashSet<Id> =
            self.elements.values().flat_map(|e| e.children.iter().copied()).collect();
        for e in self.elements.values() {
            if let Some(owner) = e.owner
                && !listed.contains(&e.id)
            {
                return invalid(format!("{} is not listed by its owner {owner}", e.id));
            }
        }
        if self.subtree(self.root).len() != self.elements.len() {
            return invalid("some elements are not reachable from the root".into());
        }
        for e in self.elements.values() {
            self.check_targets(e.id, &e.data.kind)?;
        }
        // What `check_strong_cycle` refuses for one element, for all at once.
        let strong =
            |id: Id| self.get(id).map(|e| e.data.kind.strong_references()).unwrap_or_default();
        if let Some(id) = find_cycle(self.elements.keys().copied(), strong) {
            return Err(ModelError::ReferenceCycle(id));
        }
        if self.generalizations != self.generalization_parents_index() {
            return invalid("the generalization index is out of date".into());
        }
        if self.names != self.name_index() {
            return invalid("the name index is out of date".into());
        }
        // The index is up to date (above), so generals come from it.
        let generals = |id: Id| self.generals_of(id);
        if let Some(id) = find_cycle(self.generalizations.keys().copied(), generals) {
            return invalid(format!("generalization cycle through {id}"));
        }

        let diagrams: HashSet<Id> = self
            .elements
            .values()
            .filter(|e| e.data.kind.as_diagram().is_some())
            .map(|e| e.id)
            .collect();
        if let Some(d) = diagrams.iter().find(|&&d| !self.views.contains_key(&d)) {
            return invalid(format!("diagram {d} has no view"));
        }
        if let Some(v) = self.views.keys().find(|v| !diagrams.contains(v)) {
            return invalid(format!("view {v} belongs to no diagram"));
        }
        for view in self.views.values() {
            let mut ids = HashSet::new();
            for p in view.presentations() {
                if !ids.insert(p.id) {
                    return Err(ModelError::DuplicateId(p.id));
                }
                self.check_presentation_alone(view, p)?;
            }
            let holders = |id: Id| -> Vec<Id> {
                view.get(id)
                    .map_or(Vec::new(), |p| View::holders(p).into_iter().flatten().collect())
            };
            if let Some(id) = find_cycle(view.presentations().iter().map(|p| p.id), holders) {
                return Err(hold_cycle(view.get(id).expect("checked above")));
            }
        }
        Ok(())
    }

    pub fn to_records(&self) -> ModelRecords {
        let mut elements: Vec<ElementRecord> = self
            .elements
            .values()
            .map(|e| ElementRecord { id: e.id, data: e.data.clone(), children: e.children.clone() })
            .collect();
        elements.sort_by_key(|r| r.id);
        let views =
            self.views.iter().map(|(&id, view)| (id, view.presentations().to_vec())).collect();
        ModelRecords { root: self.root, elements, views }
    }

    pub fn from_records(records: ModelRecords) -> Result<Self> {
        let mut elements: IndexMap<Id, Element> = IndexMap::with_capacity(records.elements.len());
        for record in records.elements {
            let element = Element {
                id: record.id,
                owner: None,
                children: record.children,
                data: record.data,
            };
            if elements.insert(record.id, element).is_some() {
                return Err(ModelError::DuplicateId(record.id));
            }
        }
        let ownership: Vec<(Id, Id)> =
            elements.values().flat_map(|e| e.children.iter().map(move |&c| (e.id, c))).collect();
        for (owner, child) in ownership {
            let child_element = elements.get_mut(&child).ok_or(ModelError::NotFound(child))?;
            if child_element.owner.replace(owner).is_some() {
                return Err(ModelError::Invalid(format!("{child} is owned more than once")));
            }
        }
        let mut views: IndexMap<Id, View> = records
            .views
            .into_iter()
            .map(|(id, presentations)| (id, View::new(presentations)))
            .collect();
        // A diagram with nothing on it may lack its entry, as after a merge in Git.
        for e in elements.values() {
            if e.data.kind.as_diagram().is_some() && !views.contains_key(&e.id) {
                views.insert(e.id, View::default());
            }
        }
        let mut model = Self {
            root: records.root,
            elements,
            views,
            generalizations: HashMap::new(),
            names: HashMap::new(),
        };
        model.generalizations = model.generalization_parents_index();
        model.names = model.name_index();
        model.check()?;
        Ok(model)
    }
}

/// A node on a cycle of the graph whose edges `next` gives, looked for from each of `nodes`.
/// Each node is visited once, without recursion, so that long chains in a damaged file cost
/// linear time and no stack.
/// The error for `presentation` hanging on itself through others: an edge ending on itself
/// through edges, a topic branching off itself through topics.
fn hold_cycle(presentation: &Presentation) -> ModelError {
    match presentation.shape {
        Shape::Topic { .. } => ModelError::Invalid(format!(
            "topic {} would branch off itself through other topics",
            presentation.id
        )),
        _ => ModelError::EdgeCycle(presentation.id),
    }
}

fn find_cycle(nodes: impl IntoIterator<Item = Id>, next: impl Fn(Id) -> Vec<Id>) -> Option<Id> {
    // false: on the path being followed; true: done, on no cycle.
    let mut state: HashMap<Id, bool> = HashMap::new();
    for start in nodes {
        if state.contains_key(&start) {
            continue;
        }
        state.insert(start, false);
        let mut path = vec![(start, next(start))];
        while let Some((node, pending)) = path.last_mut() {
            let node = *node;
            match pending.pop() {
                Some(n) => match state.get(&n) {
                    Some(false) => return Some(n),
                    Some(true) => {}
                    None => {
                        state.insert(n, false);
                        path.push((n, next(n)));
                    }
                },
                None => {
                    state.insert(node, true);
                    path.pop();
                }
            }
        }
    }
    None
}

/// Types of `kind` must stay within [`crate::MAX_TYPE_DEPTH`] levels, so the project file can be
/// read back.
fn check_type_depth(id: Id, kind: &ElementKind) -> Result<()> {
    let mut deep = false;
    kind.visit_type_refs(&mut |t| deep |= t.depth() > crate::MAX_TYPE_DEPTH);
    if deep {
        return Err(ModelError::TypeTooDeep(id));
    }
    // Structograms nest no deeper than a `.nsd` file may, so that what is saved as one can be
    // opened again, and laying them out stays within the stack.
    if let ElementKind::Structogram(p) = kind
        && p.structogram.depth() > umlcraft_nsd::read::MAX_DEPTH
    {
        return Err(ModelError::StructogramTooDeep(id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagram::Style;
    use crate::document::Document;
    use crate::geometry::{Point, Rect};

    fn presentation(shape: Shape) -> Presentation {
        Presentation { id: Id::generate(), element: None, shape, style: Style::default() }
    }

    fn topic(parent: Option<Id>) -> Presentation {
        presentation(Shape::Topic {
            bounds: Rect::new(0.0, 0.0, 40.0, 20.0),
            text: "t".into(),
            parent,
            floating: false,
            left: false,
            folded: false,
            boundary: false,
        })
    }

    fn node() -> Presentation {
        Presentation::node(None, Rect::new(0.0, 0.0, 40.0, 20.0))
    }

    fn arrow(link: Id) -> Presentation {
        presentation(Shape::Arrow { link, ratio: 0.5, backward: false, labels: Default::default() })
    }

    fn timing_message(source: Id, target: Id) -> Presentation {
        presentation(Shape::TimingMessage {
            source,
            target,
            send: 1.0,
            receive: 2.0,
            labels: Default::default(),
        })
    }

    fn timing_mark(lane: Id) -> Presentation {
        presentation(Shape::TimingMark { lane, at: 1.0, offset: Point::new(10.0, -10.0) })
    }

    /// A model with one empty diagram.
    fn empty() -> (Model, Id) {
        let mut doc = Document::new(Model::new("m"));
        let root = doc.model().root();
        let d = doc
            .edit("d", |tx| {
                tx.create(root, ElementData::new("d", ElementKind::diagram(DiagramKind::MindMap)))
            })
            .unwrap();
        (doc.model().clone(), d)
    }

    /// Loads a model whose one diagram holds `presentations`, as from a file: past the checks
    /// that adding them one by one makes.
    fn load(presentations: Vec<Presentation>) -> Result<Model> {
        let (model, d) = empty();
        let mut records = model.to_records();
        records.views.insert(d, presentations);
        Model::from_records(records)
    }

    #[test]
    fn references_inside_shapes_must_name_the_right_presentation() {
        let (a, b) = (node(), node());
        let central = topic(None);
        let main = topic(Some(central.id));
        let edge = Presentation::edge(None, a.id, b.id, Vec::new());
        let good = vec![
            a.clone(),
            b.clone(),
            central.clone(),
            main.clone(),
            edge.clone(),
            arrow(edge.id),
            timing_message(a.id, b.id),
            timing_message(a.id, a.id),
            timing_mark(b.id),
        ];
        load(good.clone()).unwrap();

        let missing = Id::generate();
        let lone_topic = topic(Some(missing));
        let wrong = [
            // A topic whose parent is missing, a node, or itself.
            lone_topic,
            topic(Some(a.id)),
            {
                let mut t = topic(None);
                t.shape = topic(Some(t.id)).shape;
                t
            },
            // An arrow along no line, or along a node.
            arrow(missing),
            arrow(a.id),
            // Timing messages and marks on what is no lane.
            timing_message(a.id, missing),
            timing_message(central.id, b.id),
            timing_mark(missing),
            timing_mark(edge.id),
        ];
        for bad in wrong {
            let shape = format!("{:?}", bad.shape);
            let mut all = good.clone();
            all.push(bad);
            assert!(load(all).is_err(), "loaded {shape}");
        }
    }

    #[test]
    fn topics_branching_off_each_other_are_refused() {
        let (mut first, mut second) = (topic(None), topic(None));
        first.shape = topic(Some(second.id)).shape;
        second.shape = topic(Some(first.id)).shape;
        let central = topic(None);
        let below = topic(Some(first.id));
        assert!(load(vec![central, first, second, below]).is_err());

        // An arrow on a line that ends on the arrow.
        let a = node();
        let mut edge = Presentation::edge(None, a.id, a.id, Vec::new());
        let on_edge = arrow(edge.id);
        edge.shape = Presentation::edge(None, a.id, on_edge.id, Vec::new()).shape;
        assert!(load(vec![a, edge, on_edge]).is_err());
    }

    #[test]
    fn edits_cannot_make_a_topic_branch_off_itself_or_below_itself() {
        let (mut model, d) = empty();
        let central = topic(None);
        let main = topic(Some(central.id));
        let sub = topic(Some(main.id));
        for (index, p) in [central.clone(), main.clone(), sub.clone()].into_iter().enumerate() {
            model.apply(Op::InsertPresentation { diagram: d, index, presentation: p }).unwrap();
        }
        let before = model.clone();
        let mut itself = topic(None);
        itself.shape = topic(Some(itself.id)).shape;
        let inserted =
            model.apply(Op::InsertPresentation { diagram: d, index: 3, presentation: itself });
        assert!(inserted.is_err());
        let mut moved = main.clone();
        moved.shape = topic(Some(sub.id)).shape;
        let updated = model.apply(Op::UpdatePresentation { diagram: d, presentation: moved });
        assert!(updated.is_err());
        let orphan = model.apply(Op::InsertPresentation {
            diagram: d,
            index: 3,
            presentation: topic(Some(Id::generate())),
        });
        assert!(orphan.is_err());
        assert_eq!(model, before);
        model.check().unwrap();
    }
}
