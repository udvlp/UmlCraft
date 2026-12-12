use std::collections::{HashMap, HashSet};

use indexmap::IndexSet;

use crate::diagram::{Presentation, Shape, View};
use crate::element::{DiagramProps, ElementData};
use crate::error::{ModelError, Result};
use crate::geometry::{Point, Rect};
use crate::id::Id;
use crate::model::Model;
use crate::op::Op;

/// A recorded edit: the inverse operations in the order they were produced.
#[derive(Clone, Debug)]
struct Transaction {
    seq: u64,
    label: String,
    inverse: Vec<Op>,
}

/// The history at one moment, to roll back to ([`Document::mark`]).
#[derive(Clone, Debug)]
pub struct Mark {
    depth: usize,
    redo: Vec<Transaction>,
}

/// A model with undo/redo history and dirty tracking.
#[derive(Clone, Debug)]
pub struct Document {
    model: Model,
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    next_seq: u64,
    saved_seq: Option<u64>,
    revision: u64,
}

impl Document {
    pub fn new(model: Model) -> Self {
        Self {
            model,
            undo: Vec::new(),
            redo: Vec::new(),
            next_seq: 1,
            saved_seq: None,
            revision: 0,
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    /// Increases with every change, including undo and redo. Views use it to refresh caches.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the model differs from the last saved (or initial) state.
    pub fn is_dirty(&self) -> bool {
        self.undo.last().map(|t| t.seq) != self.saved_seq
    }

    pub fn mark_saved(&mut self) {
        self.saved_seq = self.undo.last().map(|t| t.seq);
    }

    /// Marks the document as never saved, e.g. after an import: it stays dirty until saved,
    /// whatever is undone or redone.
    pub fn mark_unsaved(&mut self) {
        // Sequence numbers start at 1, so no history state ever matches 0.
        self.saved_seq = Some(0);
    }

    /// Forgets undo and redo history, e.g. after generating a start document.
    pub fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.saved_seq = None;
    }

    /// Runs `f` as one undoable step. If `f` fails, every change it made is rolled back.
    pub fn edit<R>(
        &mut self,
        label: impl Into<String>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<R>,
    ) -> Result<R> {
        let mut tx = Tx { model: &mut self.model, inverse: Vec::new() };
        // A panicking edit is taken back too before the panic goes on, so the model never
        // keeps changes that no undo step records.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut tx)));
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(panic) => {
                let inverse = std::mem::take(&mut tx.inverse);
                revert(&mut self.model, inverse);
                std::panic::resume_unwind(panic);
            }
        };
        match outcome {
            Ok(result) => {
                let inverse = tx.inverse;
                if !inverse.is_empty() {
                    self.undo.push(Transaction {
                        seq: self.next_seq,
                        label: label.into(),
                        inverse,
                    });
                    self.next_seq += 1;
                    self.redo.clear();
                    self.revision += 1;
                }
                Ok(result)
            }
            Err(err) => {
                let inverse = tx.inverse;
                revert(&mut self.model, inverse);
                Err(err)
            }
        }
    }

    /// How many steps can be undone; a mark for [`Document::squash_since`].
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Makes the steps done since the history was `depth` deep one step called `label`.
    pub fn squash_since(&mut self, depth: usize, label: impl Into<String>) {
        if self.undo.len() <= depth {
            return;
        }
        let steps = self.undo.split_off(depth);
        let seq = steps.last().map_or(self.next_seq, |t| t.seq);
        let inverse = steps.into_iter().flat_map(|t| t.inverse).collect();
        self.undo.push(Transaction { seq, label: label.into(), inverse });
    }

    /// Takes back the steps done since the history was `depth` deep and forgets them; they
    /// cannot be redone.
    fn roll_back_to(&mut self, depth: usize) {
        while self.undo.len() > depth {
            let t = self.undo.pop().expect("deeper than depth");
            revert(&mut self.model, t.inverse);
            self.revision += 1;
        }
    }

    /// The history as it is, for [`Document::roll_back`]: its depth and what could be redone,
    /// which the first edit after it forgets.
    pub fn mark(&self) -> Mark {
        Mark { depth: self.undo.len(), redo: self.redo.clone() }
    }

    /// Takes back the steps done since `mark` was taken and forgets them, and brings back what
    /// could be redone then: steps that changed nothing in the end leave the history as it
    /// was.
    pub fn roll_back(&mut self, mark: Mark) {
        self.roll_back_to(mark.depth);
        if self.undo.len() == mark.depth {
            self.redo = mark.redo;
        }
    }

    /// Takes the last step back and returns the operations that make it, in the order they
    /// apply; it cannot be redone here. For running an edit on a copy of the model (on another
    /// thread, while the original stays in use) and applying it to the original as one step
    /// with [`Tx::apply`], as long as that is unchanged since the copy.
    pub fn take_last_step(&mut self) -> Option<Vec<Op>> {
        let t = self.undo.pop()?;
        let mut ops = revert(&mut self.model, t.inverse);
        ops.reverse();
        self.revision += 1;
        Some(ops)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|t| t.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|t| t.label.as_str())
    }

    pub fn undo(&mut self) -> bool {
        let Some(t) = self.undo.pop() else {
            return false;
        };
        let inverse = revert(&mut self.model, t.inverse);
        self.redo.push(Transaction { inverse, ..t });
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(t) = self.redo.pop() else {
            return false;
        };
        let inverse = revert(&mut self.model, t.inverse);
        self.undo.push(Transaction { inverse, ..t });
        self.revision += 1;
        true
    }
}

/// Applies recorded inverse operations in reverse order and returns their inverses, again in
/// application order, so the result can be reverted the same way.
fn revert(model: &mut Model, inverse: Vec<Op>) -> Vec<Op> {
    inverse
        .into_iter()
        .rev()
        .map(|op| model.apply_recorded(op).expect("inverse operations always apply"))
        .collect()
}

/// Whether an element of `kind` refers to any element of `set`.
fn refers_into(kind: &crate::ElementKind, set: &IndexSet<Id>) -> bool {
    let mut hit = false;
    kind.visit_references(&mut |t, _| hit |= set.contains(&t));
    hit
}

/// What a try changed and took back ([`Tx::try_out_kept`]), to be made again ([`Tx::replay`]).
#[derive(Debug)]
pub struct Changes(Vec<Op>);

/// An open transaction. All edits go through here so they can be undone as one step.
pub struct Tx<'a> {
    model: &'a mut Model,
    inverse: Vec<Op>,
}

impl Tx<'_> {
    pub fn model(&self) -> &Model {
        self.model
    }

    pub fn apply(&mut self, op: Op) -> Result<()> {
        let inverse = self.model.apply(op)?;
        self.inverse.push(inverse);
        Ok(())
    }

    /// Runs `f` as a part of this transaction that is taken back on its own when it fails: the
    /// error is returned and the model is as it was before, while the rest of the transaction
    /// goes on.
    pub fn attempt<R>(&mut self, f: impl FnOnce(&mut Tx<'_>) -> Result<R>) -> Result<R> {
        let mark = self.inverse.len();
        let result = f(self);
        if result.is_err() {
            let tail = self.inverse.split_off(mark);
            revert(self.model, tail);
        }
        result
    }

    /// Runs `f` and takes back whatever it changed, returning what it returned: to try an edit
    /// out and look at the result before deciding.
    pub fn try_out<R>(&mut self, f: impl FnOnce(&mut Tx<'_>) -> R) -> R {
        self.try_out_kept(f).0
    }

    /// Runs `f` and takes back whatever it changed, like [`Tx::try_out`], but keeps the changes:
    /// [`Tx::replay`] makes them again, in this transaction or in one on a copy of the model
    /// in the same state (a try on another thread).
    pub fn try_out_kept<R>(&mut self, f: impl FnOnce(&mut Tx<'_>) -> R) -> (R, Changes) {
        let mark = self.inverse.len();
        let result = f(self);
        let tail = self.inverse.split_off(mark);
        (result, Changes(revert(self.model, tail)))
    }

    /// Makes `changes` again, which [`Tx::try_out_kept`] took back from a model in the state
    /// this one is in.
    pub fn replay(&mut self, changes: Changes) {
        let inverse = revert(self.model, changes.0);
        self.inverse.extend(inverse);
    }

    /// Creates an element as the last child of `owner`.
    pub fn create(&mut self, owner: Id, data: ElementData) -> Result<Id> {
        let index = self.model.element(owner)?.children().len();
        self.create_at(owner, index, data)
    }

    pub fn create_at(&mut self, owner: Id, index: usize, data: ElementData) -> Result<Id> {
        let id = Id::generate();
        self.apply(Op::InsertElement { id, owner, index, data })?;
        Ok(id)
    }

    /// Changes element data through a closure; does nothing if nothing changed.
    pub fn update(&mut self, id: Id, f: impl FnOnce(&mut ElementData)) -> Result<()> {
        let mut data = self.model.element(id)?.data().clone();
        f(&mut data);
        if data != *self.model.element(id)?.data() {
            self.apply(Op::UpdateElement { id, data })?;
        }
        Ok(())
    }

    /// Changes the settings of diagram `id` through a closure, like [`Tx::update`]; another
    /// element stays as it is.
    pub fn update_diagram(&mut self, id: Id, f: impl FnOnce(&mut DiagramProps)) -> Result<()> {
        self.update(id, |data| {
            if let crate::ElementKind::Diagram(p) = &mut data.kind {
                f(p);
            }
        })
    }

    /// Replaces the content of structogram `id` with `structogram` in its normal form. A
    /// structogram changed this way is someone's own: it loses [`crate::IMPORTED_TAG`], so that
    /// a new source import leaves it alone.
    pub fn set_structogram(&mut self, id: Id, structogram: &umlcraft_nsd::Diagram) -> Result<()> {
        let structogram = umlcraft_nsd::content::normalize(structogram);
        self.update(id, |data| {
            if let crate::ElementKind::Structogram(p) = &mut data.kind {
                p.structogram = structogram;
            }
            data.tagged_values.retain(|t| t.key != crate::IMPORTED_TAG);
        })
    }

    pub fn rename(&mut self, id: Id, name: impl Into<String>) -> Result<()> {
        let name = name.into();
        self.update(id, |data| data.name = name)
    }

    pub fn move_element(&mut self, id: Id, owner: Id, index: usize) -> Result<()> {
        self.apply(Op::MoveElement { id, owner, index })
    }

    /// Deletes an element from the model, together with
    /// - everything it owns,
    /// - every element that refers to it strongly (e.g. relationships, messages),
    /// - all their presentations on any diagram, and edges attached to those.
    ///
    /// Weak references from surviving elements are unlinked (see
    /// [`ElementKind::unlink`](crate::ElementKind::unlink)).
    pub fn delete(&mut self, id: Id) -> Result<()> {
        self.delete_many(&[id])
    }

    /// Deletes several elements as [`Tx::delete`] does, looking through the model once for all
    /// of them instead of once each. Ids inside the subtree of another are fine.
    pub fn delete_many(&mut self, ids: &[Id]) -> Result<()> {
        for &id in ids {
            if id == self.model.root() {
                return Err(ModelError::Root);
            }
            self.model.element(id)?;
        }
        if ids.is_empty() {
            return Ok(());
        }
        let doomed = self.deletion_closure(ids);

        let diagrams: Vec<Id> = self.model.views().map(|(d, _)| d).collect();
        for diagram in diagrams {
            let view = self.model.view(diagram).expect("listed above");
            let gone: IndexSet<Id> = view
                .presentations()
                .iter()
                .filter(|p| {
                    doomed.contains(&diagram) || p.element.is_some_and(|e| doomed.contains(&e))
                })
                .map(|p| p.id)
                .collect();
            if !gone.is_empty() {
                self.remove_presentations(diagram, gone)?;
            }
        }

        let survivors_to_unlink: Vec<Id> = self
            .model
            .elements()
            .filter(|e| !doomed.contains(&e.id()) && refers_into(e.kind(), &doomed))
            .map(|e| e.id())
            .collect();
        for survivor in survivors_to_unlink {
            self.unlink_all(survivor, &doomed)?;
        }
        // The removal below does not look for referrers again: nothing that stays may still
        // refer to what goes (`ElementKind::unlink` covers every weak reference).
        debug_assert!(
            self.model
                .elements()
                .all(|e| doomed.contains(&e.id()) || !refers_into(e.kind(), &doomed)),
            "a survivor still refers to a deleted element"
        );

        // Leaves first, and nothing another doomed element still refers to.
        let mut remaining = doomed;
        while !remaining.is_empty() {
            let referenced: HashSet<Id> = remaining
                .iter()
                .filter_map(|&other| self.model.get(other))
                .flat_map(|e| e.kind().references())
                .map(|(t, _)| t)
                .collect();
            let removable: Vec<Id> = remaining
                .iter()
                .copied()
                .filter(|&candidate| {
                    self.model.children(candidate).is_empty() && !referenced.contains(&candidate)
                })
                .collect();
            if removable.is_empty() {
                // Only weak reference cycles inside the deleted set can block; break them.
                let mut progressed = false;
                for other in remaining.clone() {
                    let before = self.inverse.len();
                    self.unlink_all(other, &remaining)?;
                    progressed |= self.inverse.len() != before;
                }
                if !progressed {
                    return Err(ModelError::Invalid(format!(
                        "cannot delete {}: reference cycle",
                        ids[0]
                    )));
                }
                continue;
            }
            // Nothing outside refers to the doomed elements any more, and nothing inside to
            // these; no diagram shows them.
            for &candidate in &removable {
                let inverse = self.model.remove_unreferenced(candidate)?;
                self.inverse.push(inverse);
            }
            let removed: HashSet<Id> = removable.into_iter().collect();
            remaining.retain(|id| !removed.contains(id));
        }
        Ok(())
    }

    /// The subtrees of `ids` plus, transitively, everything strongly referring into the set.
    fn deletion_closure(&self, ids: &[Id]) -> IndexSet<Id> {
        // target → the elements referring to it strongly, gathered in one pass.
        let mut strong: HashMap<Id, Vec<Id>> = HashMap::new();
        for e in self.model.elements() {
            e.kind().visit_references(&mut |t, role| {
                if role.is_strong() {
                    strong.entry(t).or_default().push(e.id());
                }
            });
        }
        let mut doomed: IndexSet<Id> = IndexSet::new();
        for &id in ids {
            if !doomed.contains(&id) {
                doomed.extend(self.model.subtree(id));
            }
        }
        let mut i = 0;
        while i < doomed.len() {
            for &referrer in strong.get(&doomed[i]).into_iter().flatten() {
                if !doomed.contains(&referrer) {
                    doomed.extend(self.model.subtree(referrer));
                }
            }
            i += 1;
        }
        doomed
    }

    /// Unlinks the weak references of `element` to any of `targets`.
    fn unlink_all(&mut self, element: Id, targets: &IndexSet<Id>) -> Result<()> {
        let mut hit = Vec::new();
        if let Some(e) = self.model.get(element) {
            e.kind().visit_references(&mut |t, _| {
                if targets.contains(&t) && !hit.contains(&t) {
                    hit.push(t);
                }
            });
        }
        if hit.is_empty() {
            return Ok(());
        }
        let names: Vec<(Id, String)> = hit
            .into_iter()
            .filter_map(|t| self.model.get(t).map(|e| (t, e.name().to_owned())))
            .collect();
        self.update(element, |data| {
            for (target, name) in &names {
                data.kind.unlink(*target, name);
            }
        })
    }

    fn view_of(&self, diagram: Id) -> Result<&crate::View> {
        self.model.view_of(diagram)
    }

    /// Adds a node presentation on top of `diagram`.
    pub fn add_node(&mut self, diagram: Id, element: Option<Id>, bounds: Rect) -> Result<Id> {
        self.add_presentation(diagram, Presentation::node(element, bounds))
    }

    /// Adds an edge between two presentations of `diagram`.
    pub fn add_edge(
        &mut self,
        diagram: Id,
        element: Option<Id>,
        source: Id,
        target: Id,
        waypoints: Vec<Point>,
    ) -> Result<Id> {
        self.add_presentation(diagram, Presentation::edge(element, source, target, waypoints))
    }

    pub fn add_presentation(&mut self, diagram: Id, presentation: Presentation) -> Result<Id> {
        let index = self.view_of(diagram)?.presentations().len();
        let id = presentation.id;
        self.apply(Op::InsertPresentation { diagram, index, presentation })?;
        Ok(id)
    }

    pub fn update_presentation(
        &mut self,
        diagram: Id,
        id: Id,
        f: impl FnOnce(&mut Presentation),
    ) -> Result<()> {
        let view = self.view_of(diagram)?;
        let old = view.get(id).ok_or(ModelError::NotFound(id))?;
        let mut presentation = old.clone();
        f(&mut presentation);
        // The closure changes the presentation, not which one it is.
        presentation.id = id;
        if presentation != *old {
            self.apply(Op::UpdatePresentation { diagram, presentation })?;
        }
        Ok(())
    }

    /// Moves or resizes a node or free text; for a lifeline, its head. The lines between a
    /// node's regions are measured from its left (or top) edge: where that edge moves while the
    /// node changes size, resized or grown that way, they stay where they are on the diagram.
    pub fn set_bounds(&mut self, diagram: Id, id: Id, bounds: Rect) -> Result<()> {
        self.update_presentation(diagram, id, |p| match &mut p.shape {
            Shape::Node { bounds: b, regions, .. } => {
                if let Some(regions) = regions {
                    let (shift, resized) = if regions.vertical {
                        (b.x - bounds.x, b.width != bounds.width)
                    } else {
                        (b.y - bounds.y, b.height != bounds.height)
                    };
                    if resized && shift != 0.0 {
                        regions.separators.iter_mut().for_each(|s| *s += shift);
                    }
                }
                *b = bounds;
            }
            Shape::Lifeline { head: b, .. }
            | Shape::Fragment { bounds: b, .. }
            | Shape::Text { bounds: b, .. }
            | Shape::Image { bounds: b, .. }
            | Shape::Topic { bounds: b, .. } => *b = bounds,
            _ => {}
        })
    }

    /// Moves a free line by (`dx`, `dy`).
    pub fn move_line(&mut self, diagram: Id, id: Id, dx: f32, dy: f32) -> Result<()> {
        self.update_presentation(diagram, id, |p| {
            if let Shape::Line { from, to, .. } = &mut p.shape {
                (*from, *to) = (from.offset(dx, dy), to.offset(dx, dy));
            }
        })
    }

    pub fn set_waypoints(&mut self, diagram: Id, id: Id, points: Vec<Point>) -> Result<()> {
        self.update_presentation(diagram, id, |p| {
            if let Shape::Edge { waypoints, .. } = &mut p.shape {
                *waypoints = points;
            }
        })
    }

    /// Sets an edge's waypoints and where it aims inside its end nodes.
    pub fn set_route(
        &mut self,
        diagram: Id,
        id: Id,
        points: Vec<Point>,
        anchors: (Option<Point>, Option<Point>),
    ) -> Result<()> {
        self.update_presentation(diagram, id, |p| {
            if let Shape::Edge { waypoints, source_anchor, target_anchor, .. } = &mut p.shape {
                *waypoints = points;
                (*source_anchor, *target_anchor) = anchors;
            }
        })
    }

    pub fn bring_to_front(&mut self, diagram: Id, id: Id) -> Result<()> {
        let view = self.view_of(diagram)?;
        let last = view.presentations().len().saturating_sub(1);
        if view.presentations().last().is_some_and(|p| p.id == id) {
            return Ok(());
        }
        self.apply(Op::ReorderPresentation { diagram, id, index: last })
    }

    /// Removes a presentation from its diagram ("delete from diagram"), together with all edges
    /// attached to it. The model elements stay.
    pub fn remove_presentation(&mut self, diagram: Id, id: Id) -> Result<()> {
        self.remove_presentations(diagram, IndexSet::from([id]))
    }

    /// Removes the given presentations and, transitively, all edges attached to them.
    pub fn remove_presentations(&mut self, diagram: Id, ids: IndexSet<Id>) -> Result<()> {
        let view = self.view_of(diagram)?;
        let mut hanging: HashMap<Id, Vec<Id>> = HashMap::new();
        for p in view.presentations() {
            for &on in View::holders(p).iter().flatten() {
                hanging.entry(on).or_default().push(p.id);
            }
        }
        // Whatever hangs on a removed presentation goes with it.
        let mut gone = ids;
        let mut i = 0;
        while i < gone.len() {
            let extra = hanging.get(&gone[i]).cloned().unwrap_or_default();
            gone.extend(extra);
            i += 1;
        }
        // All in one step, so the list is compacted once however many go and wherever they
        // stand (one at a time, each removal shifted and reindexed what came after it).
        if gone.is_empty() {
            return Ok(());
        }
        self.apply(Op::RemovePresentations { diagram, ids: gone.into_iter().collect() })
    }
}
