use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rust_i18n::t;
use umlcraft_model::{
    Aggregation, Cardinality, DiagramKind, Document, EdgeLabels, ElementData, ElementKind, Id,
    LineShape, Model, ModelError, Multiplicity, Navigability, Point, Presentation, Rect, Shape,
    SharedStyle, StructogramProps, Style, TemplateParameterProps, Tx, TypeRef, Visibility,
};
use umlcraft_notation::autoroute;
use umlcraft_notation::clipboard::{self, Clip};
use umlcraft_notation::crud;
use umlcraft_notation::edit;
use umlcraft_notation::er::CardinalityReading;
use umlcraft_notation::layout;
use umlcraft_notation::member;
use umlcraft_notation::mindmap;
use umlcraft_notation::object;
use umlcraft_notation::palette::{self, EdgeTool, NodeTool, Tool};
use umlcraft_notation::route::Route;
use umlcraft_notation::scene::{self, Alignment, ApproxMeasure, TextMeasure};
use umlcraft_notation::sequence::Slot;
use umlcraft_notation::sequence_edit;
use umlcraft_notation::state_edit;
use umlcraft_notation::tidy;

/// The open project and what the user is looking at. Shared by all panels as a GPUI entity.
pub struct Workspace {
    pub doc: Document,
    pub path: Option<PathBuf>,
    /// Where a project never saved is suggested to go, e.g. next to the `.nsd` file it holds.
    pub draft: Option<PathBuf>,
    /// Diagrams and structograms open as tabs, in tab order.
    pub open_diagrams: Vec<Id>,
    pub active_diagram: Option<Id>,
    /// Element shown in the properties panel and highlighted in the model tree.
    pub selected_element: Option<Id>,
    /// Selected presentations of the active diagram; the first one is the alignment reference.
    pub selection: Vec<Id>,
    pub tool: Tool,
    /// Last problem to show the user (as a toast), e.g. a refused connection.
    pub message: Option<String>,
    /// Measures texts for boxes sized to their content.
    pub measure: Box<dyn TextMeasure>,
    /// The language of the keywords of new structograms.
    pub keywords: umlcraft_nsd::Keywords,
    /// The document's revision before and after the last edit that changed only a
    /// structogram's content: what shows the model's structure (the tree) need not be rebuilt
    /// for it.
    pub content_edit: Option<(u64, u64)>,
}

impl Workspace {
    pub fn new(doc: Document, path: Option<PathBuf>) -> Self {
        let first_diagram = first_diagram(doc.model());
        Self {
            doc,
            path,
            draft: None,
            open_diagrams: first_diagram.into_iter().collect(),
            active_diagram: first_diagram,
            selected_element: None,
            selection: Vec::new(),
            tool: Tool::Select,
            message: None,
            measure: Box::new(ApproxMeasure),
            keywords: umlcraft_nsd::Keywords::english(),
            content_edit: None,
        }
    }

    /// Writes new structograms with the keywords of `keywords`.
    pub fn with_keywords(mut self, keywords: umlcraft_nsd::Keywords) -> Self {
        self.keywords = keywords;
        self
    }

    /// Measures texts with `measure` instead of an estimate.
    pub fn with_measure(mut self, measure: impl TextMeasure + 'static) -> Self {
        self.measure = Box::new(measure);
        self
    }

    pub fn file_name(&self) -> Option<String> {
        self.path.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned())
    }

    /// The project's name: its model's.
    pub fn project_name(&self) -> String {
        let model = self.doc.model();
        model.element(model.root()).map(|e| e.name().to_owned()).unwrap_or_default()
    }

    /// The one node or line selected on the active diagram.
    pub fn selected_presentation(&self) -> Option<&Presentation> {
        match (self.active_diagram, self.selection.as_slice()) {
            (Some(d), [p]) => self.doc.model().view(d)?.get(*p),
            _ => None,
        }
    }

    /// The element of [`Workspace::selected_presentation`], if its kind passes `pick`.
    pub fn selected_element_if(&self, pick: impl Fn(&ElementKind) -> bool) -> Option<Id> {
        let element = self.selected_presentation()?.element?;
        self.doc.model().get(element).is_some_and(|e| pick(e.kind())).then_some(element)
    }

    /// Opens `diagram` (a diagram or a structogram) as a tab (if needed) and activates it.
    pub fn open_diagram(&mut self, diagram: Id) {
        if !is_shown(self.doc.model(), diagram) {
            return;
        }
        if !self.open_diagrams.contains(&diagram) {
            self.open_diagrams.push(diagram);
        }
        if self.active_diagram != Some(diagram) {
            self.active_diagram = Some(diagram);
            // What was selected on the diagram before is not shown here: the properties panel
            // lets go of it too. Callers that select something select it afterwards.
            self.selection.clear();
            self.selected_element = None;
            self.tool = Tool::Select;
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected_element = None;
        self.selection.clear();
    }

    /// What the properties panel shows: the selected element, or with nothing selected the
    /// active diagram, so that its settings stay at hand after a click on an empty spot or on
    /// the diagram in the model tree.
    pub fn shown_element(&self) -> Option<Id> {
        let model = self.doc.model();
        match self.selected_element.filter(|&id| model.contains(id)) {
            None if self.selection.is_empty() => self.active_diagram.filter(|&d| {
                matches!(model.get(d).map(|e| e.kind()), Some(ElementKind::Diagram(_)))
            }),
            selected => selected,
        }
    }

    fn element_of(&self, presentation: Id) -> Option<Id> {
        shown_element(self.doc.model(), self.active_diagram?, presentation)
    }

    /// Whether the active diagram is computed from the model (a requirement table), so that its
    /// nodes are elements rather than presentations and cannot be moved.
    pub fn active_is_derived(&self) -> bool {
        self.active_diagram
            .and_then(|d| self.doc.model().diagram_kind(d))
            .is_some_and(DiagramKind::is_derived)
    }

    /// Replaces the selection with the given presentations of the active diagram.
    pub fn select(&mut self, presentations: Vec<Id>) {
        self.selected_element = presentations.first().and_then(|&p| self.element_of(p));
        self.selection = presentations;
    }

    /// Adds or removes one presentation (Ctrl/Shift click).
    pub fn toggle(&mut self, presentation: Id) {
        if let Some(ix) = self.selection.iter().position(|&p| p == presentation) {
            self.selection.remove(ix);
        } else {
            self.selection.push(presentation);
        }
        self.selected_element = self.selection.first().and_then(|&p| self.element_of(p));
    }

    /// Selects an element (e.g. from the tree) and its presentation on the active diagram.
    pub fn select_element(&mut self, element: Id) {
        self.selected_element = Some(element);
        if self.active_is_derived() {
            // The rows of a table are the elements themselves.
            self.selection = vec![element];
            return;
        }
        self.selection = self
            .active_diagram
            .and_then(|d| self.doc.model().view(d))
            .and_then(|v| v.presentations_of(element).next())
            .map(|p| vec![p.id])
            .unwrap_or_default();
    }

    pub fn select_all(&mut self) {
        let all = self
            .active_diagram
            .and_then(|d| self.doc.model().view(d))
            .map(|v| v.presentations().iter().filter(|p| !p.is_edge()).map(|p| p.id).collect())
            .unwrap_or_default();
        self.select(all);
    }

    /// Selected node presentations with their bounds, in selection order.
    pub fn selected_nodes(&self) -> Vec<(Id, Rect)> {
        let Some(view) = self.active_diagram.and_then(|d| self.doc.model().view(d)) else {
            return Vec::new();
        };
        self.selection
            .iter()
            .filter_map(|&p| view.get(p).and_then(|pr| pr.bounds()).map(|b| (p, b)))
            .collect()
    }

    /// Drops tabs and selections that no longer exist, e.g. after undo.
    pub fn validate(&mut self) {
        let model = self.doc.model();
        self.open_diagrams.retain(|&d| is_shown(model, d));
        if self.active_diagram.is_none_or(|d| !is_shown(model, d)) {
            self.active_diagram = self.open_diagrams.first().copied();
        }
        if self.selected_element.is_some_and(|e| !model.contains(e)) {
            self.selected_element = None;
        }
        let view = self.active_diagram.and_then(|d| model.view(d));
        // On a table the selection holds elements, which are its rows.
        let derived = self
            .active_diagram
            .and_then(|d| model.diagram_kind(d))
            .is_some_and(DiagramKind::is_derived);
        self.selection.retain(|&p| {
            view.is_some_and(|v| v.get(p).is_some()) || (derived && model.contains(p))
        });
    }

    /// One undo step, with boxes fitted to their content and kept lines routed again
    /// afterwards ([`edit::apply`]).
    fn edit<R>(
        &mut self,
        label: String,
        f: impl FnOnce(&mut Tx<'_>) -> Result<R, ModelError>,
    ) -> Result<R, ModelError> {
        edit::apply(&mut self.doc, label, &*self.measure, f)
    }

    /// [`Workspace::edit`] under the translated `label`, an error shown as the message.
    pub(crate) fn change<R>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Tx<'_>) -> Result<R, ModelError>,
    ) -> Option<R> {
        let result = self.edit(t!(label).to_string(), f);
        self.report(result)
    }

    /// [`Workspace::change`] on the active diagram, which `f` gets; nothing without one.
    pub(crate) fn change_active<R>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Tx<'_>, Id) -> Result<R, ModelError>,
    ) -> Option<R> {
        let diagram = self.active_diagram?;
        self.change(label, |tx| f(tx, diagram))
    }

    pub(crate) fn report<T>(&mut self, result: Result<T, ModelError>) -> Option<T> {
        match result {
            Ok(value) => {
                self.message = None;
                Some(value)
            }
            Err(err) => {
                self.message = Some(crate::errors::model_error(Some(self.doc.model()), &err));
                None
            }
        }
    }

    /// Creates an element with `tool` at `origin` on the active diagram and selects it.
    pub fn create_node(&mut self, tool: NodeTool, origin: Point) -> Option<Id> {
        let diagram = self.active_diagram?;
        // A system boundary is named for the system it bounds, not for itself.
        let key = match tool {
            NodeTool::SystemBoundary => "new_name.systemBoundary".to_string(),
            _ => format!("kind.{}", tool.key()),
        };
        let base = name_base(&key, keeps_words(tool));
        // A timing diagram's lifeline is a lane below the others, wherever it is clicked.
        if tool == NodeTool::Lifeline && self.active_timing().is_some() {
            return self.add_timing_lifeline(&base);
        }
        let (element, node) = self
            .change("edit.create", |tx| palette::create_node(tx, diagram, tool, origin, &base))?;
        self.selection = vec![node];
        self.selected_element = Some(element);
        Some(element)
    }

    /// Gives what node `owner` of the active ER diagram shows a new attribute and selects it.
    /// Returns its node.
    pub fn add_er_attribute(&mut self, owner: Id) -> Option<Id> {
        let diagram = self.active_diagram?;
        let base = name_base(&format!("kind.{}", NodeTool::ErAttribute.key()), false);
        let (element, node) = self.change("edit.create", |tx| {
            umlcraft_notation::er::add_attribute(tx, diagram, owner, &base)
        })?;
        self.selection = vec![node];
        self.selected_element = Some(element);
        Some(node)
    }

    /// The box Astah gives a free text: as wide as its widest line plus 20, 8 higher than its
    /// lines.
    fn free_text_bounds(&self, origin: Point, text: &str) -> Rect {
        let lines: Vec<&str> = text.split('\n').collect();
        let width = lines
            .iter()
            .map(|l| self.measure.width(l, scene::FONT_SIZE, false))
            .fold(0.0, f32::max);
        let height = 8.0 + lines.len() as f32 * scene::line_height(scene::FONT_SIZE);
        Rect::new(origin.x, origin.y, width + 20.0, height)
    }

    /// Adds a free text at `origin` to the active diagram and selects it.
    pub fn create_free_text(&mut self, origin: Point) -> Option<Id> {
        let diagram = self.active_diagram?;
        let text = t!("kind.text").to_string();
        let bounds = self.free_text_bounds(origin, &text);
        let id = self.change("edit.create", |tx| {
            tx.add_presentation(diagram, Presentation::text(bounds, text))
        })?;
        self.select(vec![id]);
        Some(id)
    }

    /// The selected topic of the active mind map, if one topic alone is selected.
    pub fn selected_topic(&self) -> Option<Id> {
        let diagram = self.active_diagram?;
        let view = self.doc.model().view(diagram)?;
        match self.selection[..] {
            [p] => view.get(p).filter(|p| matches!(p.shape, Shape::Topic { .. })).map(|p| p.id),
            _ => None,
        }
    }

    /// Adds a topic below `parent` on the active mind map and selects it.
    pub fn add_subtopic(&mut self, parent: Id) -> Option<Id> {
        let diagram = self.active_diagram?;
        let text = t!("new_name.topic").to_string();
        let id = self.change("edit.create", |tx| {
            mindmap::add_topic(tx, diagram, parent, &text, None, None)
        })?;
        self.select(vec![id]);
        Some(id)
    }

    /// Adds a topic after `topic` among its siblings and selects it.
    pub fn add_sibling_topic(&mut self, topic: Id) -> Option<Id> {
        let diagram = self.active_diagram?;
        let text = t!("new_name.topic").to_string();
        let id =
            self.change("edit.create", |tx| mindmap::add_sibling(tx, diagram, topic, &text))?;
        self.select(vec![id]);
        Some(id)
    }

    /// Adds a floating topic at `origin` on the active mind map and selects it.
    pub fn add_floating_topic(&mut self, origin: Point) -> Option<Id> {
        let diagram = self.active_diagram?;
        let text = t!("new_name.floating_topic").to_string();
        let id =
            self.change("edit.create", |tx| mindmap::add_floating(tx, diagram, &text, origin))?;
        self.select(vec![id]);
        Some(id)
    }

    /// Draws a link from topic `source` to topic `target` and selects it.
    pub fn link_topics(&mut self, source: Id, target: Id) {
        if let Some(id) = self
            .change_active("edit.create", |tx, diagram| mindmap::link(tx, diagram, source, target))
        {
            self.select(vec![id]);
        }
    }

    /// Changes whether `topic` is folded, has a cloud and (as a main topic) stands on the
    /// left.
    pub fn update_topic(&mut self, topic: Id, f: impl FnOnce(&mut bool, &mut bool, &mut bool)) {
        self.change_active("edit.properties", |tx, diagram| {
            tx.update_presentation(diagram, topic, |p| {
                if let Shape::Topic { folded, boundary, left, .. } = &mut p.shape {
                    f(folded, boundary, left);
                }
            })
        });
    }

    /// Adds a free line from `from` to `to` to the active diagram and selects it.
    pub fn create_free_line(&mut self, from: Point, to: Point) {
        if let Some(id) = self.change_active("edit.create", |tx, diagram| {
            tx.add_presentation(diagram, Presentation::line(from, to))
        }) {
            self.select(vec![id]);
        }
    }

    /// Moves end `end` (0 start, 1 end) of the free line `presentation` to `to`.
    pub fn set_free_line_end(&mut self, presentation: Id, end: usize, to: Point) {
        let Some(diagram) = self.active_diagram else { return };
        let view = self.doc.model().view(diagram);
        let Some(&Shape::Line { from, to: target, .. }) =
            view.and_then(|v| v.get(presentation)).map(|p| &p.shape)
        else {
            return;
        };
        // A click on a grip without dragging changes nothing.
        if [from, target][end.min(1)] == to {
            return;
        }
        self.change("edit.move", |tx| {
            tx.update_presentation(diagram, presentation, |p| {
                if let Shape::Line { from, to: target, .. } = &mut p.shape {
                    *if end == 0 { from } else { target } = to;
                }
            })
        });
    }

    /// Changes the text of the free text `presentation`; its box fits the new text.
    pub fn set_free_text(&mut self, presentation: Id, text: &str) {
        let Some(diagram) = self.active_diagram else { return };
        let view = self.doc.model().view(diagram);
        // A topic takes its size and place from the mind map's layout.
        if let Some(Shape::Topic { .. }) = view.and_then(|v| v.get(presentation)).map(|p| &p.shape)
        {
            self.change("edit.text", |tx| {
                tx.update_presentation(diagram, presentation, |p| {
                    if let Shape::Topic { text: t, .. } = &mut p.shape {
                        *t = text.to_owned();
                    }
                })
            });
            return;
        }
        let Some(Shape::Text { bounds, .. }) =
            view.and_then(|v| v.get(presentation)).map(|p| &p.shape)
        else {
            return;
        };
        let bounds = self.free_text_bounds(bounds.origin(), text);
        self.change("edit.text", |tx| {
            tx.update_presentation(diagram, presentation, |p| {
                p.shape = Shape::Text { bounds, text: text.to_owned() };
            })
        });
    }

    /// Changes how the free line `presentation` is drawn.
    pub fn update_free_line(
        &mut self,
        presentation: Id,
        f: impl FnOnce(&mut bool, &mut bool, &mut bool),
    ) {
        self.change_active("edit.properties", |tx, diagram| {
            tx.update_presentation(diagram, presentation, |p| {
                if let Shape::Line { dashed, start_arrow, end_arrow, .. } = &mut p.shape {
                    f(dashed, start_arrow, end_arrow);
                }
            })
        });
    }

    /// Draws a line with `tool` and selects it. Lines but note anchors are routed around the
    /// nodes and kept routed, except on use case diagrams (see [`autoroute::route_new_lines`]).
    pub fn connect(&mut self, tool: EdgeTool, source: Id, target: Id) {
        let base = name_base("tool.associationClass", false);
        if let Some(edge) = self.change_active("edit.connect", |tx, diagram| {
            let edge = palette::connect(tx, diagram, tool, source, target)?;
            if tool != EdgeTool::NoteAnchor {
                autoroute::route_new_lines(tx, diagram, &[edge])?;
            }
            // A new association class is named like other new classes.
            let model = tx.model();
            let element = model.view(diagram).and_then(|v| v.get(edge)).and_then(|p| p.element);
            if let Some(ElementKind::Association(a)) =
                element.and_then(|e| model.get(e)).map(|e| e.kind())
                && let Some(class) = a.class.filter(|_| tool == EdgeTool::AssociationClass)
                && let Some(owner) = model.get(class).and_then(|c| c.owner())
            {
                let name = palette::unique_name(model, owner, &base);
                tx.rename(class, name)?;
            }
            Ok(edge)
        }) {
            self.select(vec![edge]);
        }
    }

    /// Draws a message on the active sequence diagram at `slot` and selects it.
    pub fn connect_message(
        &mut self,
        tool: EdgeTool,
        source: Id,
        target: Id,
        slot: Option<Slot>,
        toward: Option<f32>,
    ) {
        if let Some(edge) = self.change_active("edit.connect", |tx, diagram| {
            palette::connect_message_toward(tx, diagram, tool, source, target, slot, toward)
        }) {
            self.select(vec![edge]);
        }
    }

    /// Adds a combined fragment or interaction use (`tool`) to the active sequence diagram and
    /// selects it.
    pub fn create_fragment(
        &mut self,
        tool: NodeTool,
        slot: Option<Slot>,
        covered: Vec<Id>,
        origin: Point,
    ) {
        if let Some((fragment, node)) = self.change_active("edit.create", |tx, diagram| {
            palette::create_fragment(tx, diagram, tool, slot, covered, Some(origin))
        }) {
            self.selection = vec![node];
            self.selected_element = Some(fragment);
        }
    }

    /// Puts the selected messages and fragments into a new combined fragment.
    pub fn wrap_selection_in_fragment(&mut self) {
        let Some(diagram) = self.active_diagram else { return };
        let Some(view) = self.doc.model().view(diagram) else { return };
        let items: Vec<Id> = self.selection.iter().filter_map(|&p| view.get(p)?.element).collect();
        if let Some((fragment, node)) = self
            .change("edit.wrap_in_fragment", |tx| palette::wrap_in_fragment(tx, diagram, &items))
        {
            self.selection = vec![node];
            self.selected_element = Some(fragment);
        }
    }

    /// Moves a message or fragment to another place in its interaction.
    pub fn move_to_slot(&mut self, item: Id, slot: Slot) {
        self.change("edit.move_element", |tx| palette::move_to_slot(tx, item, slot));
    }

    /// Shows or hides the message numbers of the open sequence diagram, or with `flat`
    /// switches between numbers 1, 2, 3 and 2.1.
    pub fn toggle_numbering(&mut self, flat: bool) {
        let Some(diagram) = self.active_diagram else { return };
        self.update_element(diagram, |d| {
            if let ElementKind::Diagram(p) = &mut d.kind {
                if flat {
                    p.flat_message_numbers = !p.flat_message_numbers;
                } else {
                    p.hide_message_numbers = !p.hide_message_numbers;
                }
            }
        });
    }

    /// Draws the ER diagram `diagram` in `notation`, keeping where its entities are, as one
    /// undo step.
    pub fn set_er_notation(&mut self, diagram: Id, notation: umlcraft_model::ErNotation) {
        if umlcraft_notation::er::notation(self.doc.model(), diagram) == notation {
            return;
        }
        let label = t!("edit.notation").to_string();
        let measure = &*self.measure;
        let result = edit::apply(&mut self.doc, label, measure, |tx| {
            umlcraft_notation::er::set_notation(tx, diagram, notation, measure)
        });
        self.selection.clear();
        self.report(result);
    }

    /// Draws the data flow diagram `diagram` in `notation`, as one undo step.
    pub fn set_dfd_notation(&mut self, diagram: Id, notation: umlcraft_model::DfdNotation) {
        if umlcraft_notation::dfd::notation(self.doc.model(), diagram) != notation {
            self.change("edit.notation", |tx| {
                umlcraft_notation::dfd::set_notation(tx, diagram, notation)
            });
        }
    }

    /// Makes the ER relationship `relationship` identifying or not, with its foreign key
    /// columns in or out of the child's key, as one undo step.
    pub fn set_er_identifying(&mut self, relationship: Id, identifying: bool) {
        self.change("edit.properties", |tx| {
            umlcraft_notation::er::set_identifying(tx, relationship, identifying)
        });
    }

    /// Makes an entity associative or a plain one; refused with a message while entities take
    /// part in it.
    pub fn set_er_associative(&mut self, entity: Id, associative: bool) {
        self.change("edit.properties", |tx| {
            umlcraft_notation::er::set_associative(tx, entity, associative)
        });
    }

    /// Adds an operand to a combined fragment and selects it.
    pub fn add_operand(&mut self, fragment: Id) {
        if let Some(operand) = self.change("edit.create", |tx| palette::add_operand(tx, fragment)) {
            self.selected_element = Some(operand);
        }
    }

    /// Divides a state into one more region (the first time into two, laid out side by side
    /// if `vertical`) and selects the new region.
    pub fn add_region(&mut self, state: Id, vertical: bool) {
        let diagram = self.active_diagram;
        if let Some(region) =
            self.change("edit.create", |tx| state_edit::add_region(tx, state, vertical, diagram))
        {
            self.selected_element = Some(region);
        }
    }

    /// Adds an internal transition to a state and selects it.
    pub fn add_internal_transition(&mut self, state: Id) {
        let trigger = t!("prop.new_trigger").to_string();
        if let Some(transition) = self
            .change("edit.create", |tx| state_edit::add_internal_transition(tx, state, &trigger))
        {
            self.selected_element = Some(transition);
        }
    }

    /// Moves line `index` between the regions of a state on the active diagram to `offset`
    /// from the state's edge.
    pub fn move_region_line(&mut self, presentation: Id, index: usize, offset: f32) {
        self.change_active("edit.move", |tx, diagram| {
            state_edit::move_region_line(tx, diagram, presentation, index, offset)
        });
    }

    /// Moves the given nodes of the active diagram by (`dx`, `dy`) as one undo step.
    pub fn move_nodes(&mut self, presentations: &[Id], dx: f32, dy: f32) {
        if self.active_timing().is_some() {
            self.move_timing(presentations, dx, dy);
            return;
        }
        let Some(diagram) = self.active_diagram else { return };
        let model = self.doc.model();
        let Some(view) = model.view(diagram) else { return };
        let kind_of = |p: &umlcraft_model::Presentation| p.element.and_then(|e| model.get(e));
        // New bounds per node. On sequence diagrams lifelines only move sideways; what moves
        // into or out of a fragment changes its place in the interaction.
        let nodes: Vec<(Id, Rect)> = presentations
            .iter()
            .filter_map(|&p| view.get(p))
            .filter_map(|p| {
                let bounds = p.bounds()?;
                match kind_of(p).map(|e| e.kind()) {
                    Some(ElementKind::Lifeline(_)) => Some((p.id, bounds.translate(dx, 0.0))),
                    _ => Some((p.id, bounds.translate(dx, dy))),
                }
            })
            .collect();
        let lines: Vec<Id> = presentations
            .iter()
            .filter_map(|&p| view.get(p))
            .filter(|p| matches!(p.shape, Shape::Line { .. }))
            .map(|p| p.id)
            .collect();
        if (nodes.is_empty() && lines.is_empty()) || (dx == 0.0 && dy == 0.0) {
            return;
        }
        self.change("edit.move", |tx| {
            lines.iter().try_for_each(|&l| tx.move_line(diagram, l, dx, dy))?;
            // Lines between moved nodes keep their shape; a state dropped into another one (or
            // out of it) becomes its substate.
            edit::set_node_bounds(tx, diagram, &nodes)
        });
    }

    /// Moves each group of nodes sideways by its own distance, in one step: swimlanes put into
    /// a new order, each with what lies in it. Lines between two nodes of one group keep their
    /// shape.
    pub fn move_groups(&mut self, groups: &[(Vec<Id>, f32)]) {
        let Some(diagram) = self.active_diagram else { return };
        let Some(view) = self.doc.model().view(diagram) else { return };
        let nodes: Vec<(Id, Rect)> = groups
            .iter()
            .filter(|(_, dx)| *dx != 0.0)
            .flat_map(|(members, dx)| {
                members
                    .iter()
                    .filter_map(move |&p| Some((p, view.get(p)?.bounds()?.translate(*dx, 0.0))))
            })
            .collect();
        if nodes.is_empty() {
            return;
        }
        self.change("edit.move", |tx| edit::set_node_bounds(tx, diagram, &nodes));
    }

    /// Changes the display options of one presentation on the active diagram.
    pub fn update_style(&mut self, presentation: Id, f: impl FnOnce(&mut Style)) {
        self.change_active("edit.properties", |tx, diagram| {
            tx.update_presentation(diagram, presentation, |p| f(&mut p.style))
        });
    }

    /// Merges parsed source files into the model and files the structograms `built` from their
    /// methods, as one undo step (Tools › Import). Returns the import's report and each
    /// structogram made or replaced with the report of its method.
    pub fn import_source(
        &mut self,
        found: &crate::nsd::source::Found,
        built: Vec<crate::nsd::source::Built>,
    ) -> Result<(umlcraft_reverse::Report, Vec<(Id, umlcraft_nsd_code::Report)>), ModelError> {
        let label = t!("edit.import_source").to_string();
        let result = self.edit(label, |tx| {
            let (mut report, placed) =
                umlcraft_reverse::apply_placed(tx, found.language, &found.parsed)?;
            for (skip, count) in crate::nsd::source::skipped(&built) {
                *report.skipped.entry(skip).or_default() += count;
            }
            let made = crate::nsd::source::file_structograms(tx, found, &placed, built)?;
            Ok((report, made))
        });
        if result.is_ok() {
            self.message = None;
        }
        result
    }

    /// Imports the tables of an SQL dump as a new package with an ER diagram at the top of the
    /// model, as one undo step, and opens the diagram.
    pub fn import_sql(
        &mut self,
        schema: &umlcraft_erm_sql::Schema,
        options: &umlcraft_erm_sql::Options,
    ) -> Result<umlcraft_erm_sql::Import, ModelError> {
        let label = t!("edit.import_sql").to_string();
        let root = self.doc.model().root();
        let measure = &*self.measure;
        let result = edit::apply(&mut self.doc, label, measure, |tx| {
            umlcraft_erm_sql::import(tx, root, schema, options, measure)
        });
        if let Ok(import) = &result {
            self.message = None;
            self.open_diagram(import.diagram);
        }
        result
    }

    /// Applies an SQL import made on a copy of the project (`sql::plan_import`) as one undo
    /// step and opens its diagram; the project must be as it was when copied. The copy ran the
    /// passes of `edit::apply` already.
    pub fn apply_sql_import(
        &mut self,
        import: umlcraft_erm_sql::Import,
        ops: Vec<umlcraft_model::Op>,
    ) -> Result<umlcraft_erm_sql::Import, ModelError> {
        let label = t!("edit.import_sql").to_string();
        self.doc.edit(label, |tx| ops.into_iter().try_for_each(|op| tx.apply(op)))?;
        self.message = None;
        self.open_diagram(import.diagram);
        Ok(import)
    }

    /// Reports a problem to the user (as a toast).
    pub fn complain(&mut self, message: impl Into<String>) {
        self.message = Some(message.into());
    }

    /// Gives an edge a route drawn by hand; the router leaves it alone from then on.
    pub fn set_route(&mut self, edge: Id, route: Route) {
        let anchors = (route.source_anchor, route.target_anchor);
        self.change_active("edit.waypoints", |tx, diagram| {
            let old = match tx.model().view(diagram).and_then(|v| v.get(edge)).map(|p| &p.shape) {
                Some(Shape::Edge { waypoints, .. }) => waypoints.clone(),
                _ => Vec::new(),
            };
            tx.set_route(diagram, edge, route.waypoints, anchors)?;
            tx.update_presentation(diagram, edge, |p| p.style.auto_route = false)?;
            // A shared generalization or realization takes its whole group along.
            umlcraft_notation::shared::move_common_line(tx, diagram, edge, &old)
        });
    }

    /// Gives the generalizations to the general element of `edge` Astah's shared style (the
    /// realizations of its supplier, for a realization), or separate lines again.
    pub fn set_shared_style(&mut self, edge: Id, style: SharedStyle) {
        self.change_active("edit.shared_style", |tx, diagram| {
            umlcraft_notation::shared::set_style(tx, diagram, edge, style)
        });
    }

    /// Turns the association shown by `edge` into an association class and selects the class.
    pub fn make_association_class(&mut self, edge: Id) {
        let base = name_base("tool.associationClass", false);
        if let Some((class, node)) = self.change_active("edit.association_class", |tx, diagram| {
            let model = tx.model();
            let element = model.view(diagram).and_then(|v| v.get(edge)).and_then(|p| p.element);
            let owner = element.and_then(|e| model.get(e)).and_then(|e| e.owner());
            let name =
                owner.map_or_else(|| base.clone(), |o| palette::unique_name(model, o, &base));
            palette::make_association_class(tx, diagram, edge, &name)
        }) {
            self.select(vec![node]);
            self.selected_element = Some(class);
        }
    }

    /// Lets the given edges aim at the centers of their nodes again, without the router.
    pub fn reset_line_ends(&mut self, edges: &[Id]) {
        self.change_active("edit.line_ends", |tx, diagram| {
            edges.iter().try_for_each(|&edge| {
                tx.update_presentation(diagram, edge, |p| {
                    if let Shape::Edge { source_anchor, target_anchor, .. } = &mut p.shape {
                        (*source_anchor, *target_anchor) = (None, None);
                    }
                    p.style.auto_route = false;
                })
            })
        });
    }

    /// Routes the selected lines of the active diagram around the nodes, or without a selected
    /// line all of them, and keeps them routed. Note anchors, which have no element, stay
    /// straight.
    pub fn route_lines(&mut self) {
        let Some(diagram) = self.active_diagram else { return };
        let Some(view) = self.doc.model().view(diagram) else { return };
        let lines =
            |p: &&Presentation| matches!(p.shape, Shape::Edge { .. }) && p.element.is_some();
        let mut edges: Vec<Id> = self
            .selection
            .iter()
            .filter_map(|&id| view.get(id))
            .filter(lines)
            .map(|p| p.id)
            .collect();
        if edges.is_empty() {
            edges = view.presentations().iter().filter(lines).map(|p| p.id).collect();
        }
        if edges.is_empty() {
            return;
        }
        self.change("edit.route_lines", |tx| autoroute::route_lines(tx, diagram, &edges));
    }

    /// Arranges the active diagram, or with a selection only that, and routes its lines.
    /// Nodes in the way of the arranged selection move aside. A single selected node that holds
    /// nothing has nothing to arrange (it is selected after every drag), so the whole diagram
    /// is arranged then.
    pub fn arrange(&mut self, direction: Option<layout::Direction>) {
        let Some(diagram) = self.active_diagram else { return };
        let kind = self.doc.model().diagram_kind(diagram);
        let Some(direction) = direction.or_else(|| kind.map(layout::default_direction)) else {
            return;
        };
        let selected: Vec<Id> = self.selected_nodes().into_iter().map(|(id, _)| id).collect();
        let several = selected.len() > 1 || {
            let drawn = scene::build_geometry(self.doc.model(), diagram, &*self.measure);
            scene::with_contents(self.doc.model(), &drawn, &selected).len() > 1
        };
        let scope = several.then_some(&selected[..]);
        let label = t!("edit.arrange").to_string();
        let measure = &*self.measure;
        // Through `edit::apply` like every other edit (and the MCP tool), so boxes are refitted
        // and lines, ports and lifelines follow what moved.
        let result = edit::apply(&mut self.doc, label, measure, |tx| {
            layout::arrange(tx, diagram, scope, direction, measure).map(|_| ())
        });
        self.report(result);
    }

    /// Tidies the active diagram, or with a selection only that: puts the nodes on the grid,
    /// lines up what is almost lined up, evens out gaps and removes overlaps, keeping what lies
    /// left of, above or next to what.
    pub fn tidy(&mut self) {
        let Some(diagram) = self.active_diagram else { return };
        if !self.doc.model().diagram_kind(diagram).is_some_and(tidy::can_tidy) {
            return;
        }
        let selected: Vec<Id> = self.selected_nodes().into_iter().map(|(id, _)| id).collect();
        let scope = (!selected.is_empty()).then_some(&selected[..]);
        let label = t!("edit.tidy").to_string();
        let measure = &*self.measure;
        let result = edit::apply(&mut self.doc, label, measure, |tx| {
            tidy::tidy(tx, diagram, scope, measure).map(|_| ())
        });
        self.report(result);
    }

    /// Puts the labels of the given edges and messages back where the layout puts them.
    pub fn reset_labels(&mut self, edges: &[Id]) {
        self.change_active("edit.labels", |tx, diagram| {
            edges.iter().try_for_each(|&edge| {
                tx.update_presentation(diagram, edge, |p| {
                    p.style.constraint_offsets.clear();
                    match &mut p.shape {
                        Shape::Edge { labels, .. } | Shape::Message { labels, .. } => {
                            *labels = EdgeLabels::default();
                        }
                        _ => {}
                    }
                })
            })
        });
    }

    /// Changes end `end` of an association, or the end of an ER participation.
    pub fn set_association_end(&mut self, association: Id, end: usize, change: EndChange) {
        // An ER participation's cardinality as the active diagram reads it.
        if let EndChange::Cardinality(c) = change
            && matches!(
                self.doc.model().get(association).map(|e| e.kind()),
                Some(ElementKind::ErParticipation(_))
            )
        {
            self.set_cardinality(association, c, self.cardinality_reading());
            return;
        }
        self.update_element(association, |data| match &mut data.kind {
            ElementKind::Association(p) => {
                if let Some(end) = p.ends.get_mut(end) {
                    match change {
                        EndChange::Navigability(n) => end.navigability = n,
                        EndChange::Aggregation(a) => end.aggregation = a,
                        EndChange::Multiplicity(m) => end.multiplicity = m,
                        EndChange::Cardinality(_) | EndChange::Total(_) => {}
                    }
                }
            }
            ElementKind::ErParticipation(p) => {
                if let EndChange::Total(t) = change {
                    p.total = t;
                }
            }
            _ => {}
        });
    }

    /// How the active diagram writes ER cardinalities.
    pub fn cardinality_reading(&self) -> CardinalityReading {
        self.active_diagram.map_or(CardinalityReading::LookAcross, |d| {
            umlcraft_notation::er::cardinality_reading(self.doc.model(), d)
        })
    }

    /// The cardinality ER participation `participation` shows, as the active diagram reads it.
    pub fn shown_cardinality(&self, participation: Id) -> Option<Cardinality> {
        let reading = self.cardinality_reading();
        umlcraft_notation::er::shown_cardinality(self.doc.model(), participation, reading)
    }

    /// Sets the cardinality ER participation `participation` shows when read as `reading`: the
    /// reading the value was typed in, which may no longer be the active diagram's by the time
    /// it is written back (read at the entity, it is the other participation's).
    pub fn set_cardinality(
        &mut self,
        participation: Id,
        c: Option<Cardinality>,
        reading: CardinalityReading,
    ) {
        let model = self.doc.model();
        if umlcraft_notation::er::shown_cardinality(model, participation, reading) == c {
            return;
        }
        self.change("edit.properties", |tx| {
            umlcraft_notation::er::set_shown_cardinality(tx, participation, c, reading)
        });
    }

    /// Reads `text` typed for what ER participation `participation` shows when read as
    /// `reading`; an error says what it takes.
    pub fn read_cardinality(
        &self,
        participation: Id,
        text: &str,
        reading: CardinalityReading,
    ) -> Result<Option<Cardinality>, String> {
        let shown =
            umlcraft_notation::er::shown_cardinality(self.doc.model(), participation, reading);
        reading.parse(text, shown).map_err(|err| crate::errors::cardinality_error(&err, reading))
    }

    /// Lets a lifeline of the active diagram end at `bottom`.
    pub fn set_lifeline_end(&mut self, presentation: Id, bottom: f32) {
        self.change_active("edit.resize", |tx, diagram| {
            umlcraft_notation::sequence_edit::set_lifeline_end(tx, diagram, presentation, bottom)
        });
    }

    /// Puts the open end of the found or lost message `message` of the active diagram at `x`.
    pub fn set_gate(&mut self, message: Id, x: f32) {
        self.change_active("edit.resize", |tx, diagram| {
            umlcraft_notation::sequence_edit::set_gate(tx, diagram, message, x)
        });
    }

    /// Turns the relationship the edge `edge` of the active diagram shows into one `tool`
    /// makes, as one undo step.
    pub fn change_relationship(&mut self, edge: Id, tool: EdgeTool) {
        if let Some(new) = self.change_active("edit.change_kind", |tx, diagram| {
            palette::change_relationship(tx, diagram, edge, tool)
        }) {
            // The panel shows the new element, which the line now stands for.
            self.selected_element = Some(new);
        }
    }

    /// [`Self::set_end_text_read`] with ER cardinalities read as the active diagram reads them.
    #[cfg(test)]
    pub fn set_end_text(&mut self, association: Id, end: usize, multiplicity: bool, text: &str) {
        let reading = self.cardinality_reading();
        self.set_end_text_read(association, end, multiplicity, text, reading);
    }

    /// Sets the role name or the multiplicity of an association end from text typed in place;
    /// an ER cardinality read as `reading`, the way the diagram wrote it when the editing
    /// began.
    pub fn set_end_text_read(
        &mut self,
        association: Id,
        end: usize,
        multiplicity: bool,
        text: &str,
        reading: CardinalityReading,
    ) {
        let text = text.trim();
        // An ER participation has one end with labels: its cardinality and its role.
        let participation = self
            .doc
            .model()
            .get(association)
            .is_some_and(|e| matches!(e.kind(), ElementKind::ErParticipation(_)));
        if participation {
            let parsed = match multiplicity {
                true => self.read_cardinality(association, text, reading),
                false => Ok(None),
            };
            match parsed {
                Ok(c) if multiplicity => self.set_cardinality(association, c, reading),
                Ok(_) => self.update_element(association, |data| {
                    if let ElementKind::ErParticipation(p) = &mut data.kind {
                        p.role = text.to_owned();
                    }
                }),
                Err(message) => self.complain(message),
            }
            return;
        }
        if multiplicity {
            let parsed =
                if text.is_empty() { Ok(None) } else { text.parse::<Multiplicity>().map(Some) };
            match parsed {
                Ok(m) => self.set_association_end(association, end, EndChange::Multiplicity(m)),
                Err(err) => self.complain(crate::errors::multiplicity_error(&err)),
            }
            return;
        }
        // As the label shows it: `- buyer {ordered}`; without a sign the visibility stays.
        let (visibility, role, constraints) = member::parse_role(text);
        self.update_element(association, |data| {
            if let ElementKind::Association(p) = &mut data.kind
                && let Some(end) = p.ends.get_mut(end)
            {
                end.role = role;
                end.constraints = constraints;
                end.visibility = visibility.unwrap_or(end.visibility);
            }
        });
    }

    /// Gives an attribute its type or an operation its return type.
    pub fn set_member_type(&mut self, member: Id, type_ref: TypeRef) {
        self.update_element(member, |data| match &mut data.kind {
            ElementKind::Attribute(p) => p.type_ref = Some(type_ref),
            ElementKind::Operation(p) => p.return_type = Some(type_ref),
            _ => {}
        });
    }

    /// Gives edges of the active diagram a line style, each with its route for that style, as
    /// one undo step.
    pub fn set_line_shape(&mut self, shape: LineShape, edges: Vec<(Id, Route)>) {
        let Some(diagram) = self.active_diagram else { return };
        if edges.is_empty() {
            return;
        }
        self.change("edit.line_style", |tx| {
            edges.into_iter().try_for_each(|(edge, route)| {
                let anchors = (route.source_anchor, route.target_anchor);
                tx.set_route(diagram, edge, route.waypoints, anchors)?;
                tx.update_presentation(diagram, edge, |p| {
                    p.style.line_shape = shape;
                    p.style.auto_route = false;
                })
            })
        });
    }

    /// Applies text typed in place: member declarations are parsed, note texts, guards and names
    /// set. A message takes `name(arguments)`, a reply its return value.
    pub fn apply_text(&mut self, element: Id, text: &str) {
        let Some(kind) = self.doc.model().get(element).map(|e| e.kind().clone()) else { return };
        let diagram = self.active_diagram;
        let adopted = self.change("edit.properties", |tx| {
            apply_text_to(tx, element, kind, text)?;
            // A class drawn anew and named like an existing one shows that one.
            diagram.map_or(Ok(None), |d| palette::adopt_existing(tx, d, element))
        });
        if let Some(Some(node)) = adopted {
            self.select(vec![node]);
        }
    }

    /// Renames `element`; a class drawn anew and named like an existing one shows that one
    /// instead, as when its name is typed on the diagram.
    pub fn rename(&mut self, element: Id, name: &str) {
        let diagram = self.active_diagram;
        let adopted = self.change("edit.properties", |tx| {
            tx.update(element, |d| d.name = name.to_owned())?;
            diagram.map_or(Ok(None), |d| palette::adopt_existing(tx, d, element))
        });
        if let Some(Some(node)) = adopted {
            self.select(vec![node]);
        }
    }

    /// Sets the return value of a message, which a call shares with the reply answering it.
    pub fn set_return_value(&mut self, message: Id, value: &str) {
        if sequence_edit::return_value(self.doc.model(), message) == value.trim() {
            return;
        }
        self.change("edit.properties", |tx| sequence_edit::set_return_value(tx, message, value));
    }

    /// Sets what `function` does with `data`, typed into a CRUD matrix's cell (`CR`).
    pub fn set_crud(&mut self, function: Id, data: Id, text: &str) {
        self.change("edit.properties", |tx| {
            crud::set_access(tx, function, data, umlcraft_model::Crud::parse(text))
        });
    }

    pub fn set_requirement_field(&mut self, element: Id, text: bool, value: &str) {
        self.change("edit.properties", |tx| {
            tx.update(element, |d| match &mut d.kind {
                ElementKind::Requirement(p) if text => p.text = value.to_owned(),
                ElementKind::Requirement(p) => p.identifier = value.trim().to_owned(),
                _ => {}
            })
        });
    }

    /// Sets the value `instance` gives `attribute`, typed in place as `name = value`.
    pub fn set_slot(&mut self, instance: Id, attribute: Id, text: &str) {
        self.change("edit.set_slots", |tx| object::set_slot(tx, instance, attribute, text));
    }

    /// Sets the values of an object's slots by attribute name, as one undo step. Names that are
    /// no slot of the object are left out.
    pub fn set_slots(&mut self, instance: Id, values: &[(String, String)]) {
        let model = self.doc.model();
        let changes: Vec<(Id, &str)> = object::slots(model, instance)
            .into_iter()
            .filter_map(|(attribute, old)| {
                let name = model.get(attribute)?.name();
                let (_, value) = values.iter().find(|(n, _)| n == name)?;
                (*value != old).then_some((attribute, value.as_str()))
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        self.change("edit.set_slots", |tx| {
            changes.iter().try_for_each(|&(attribute, value)| {
                object::set_slot(tx, instance, attribute, value)
            })
        });
    }

    /// Puts the SVG picture in the file `path` on the active diagram with its top left corner
    /// at `at`, and selects it. Returns whether it did; what went wrong goes to the message.
    pub fn add_picture(&mut self, path: &Path, at: Point) -> bool {
        let Some(diagram) = self.active_diagram else { return false };
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let svg = std::fs::metadata(path)
            .ok()
            .filter(|m| m.len() <= crate::images::MAX_BYTES)
            .and_then(|_| std::fs::read_to_string(path).ok());
        let Some((svg, (width, height))) =
            svg.and_then(|svg| crate::images::start_size(&svg).map(|size| (svg, size)))
        else {
            self.message = Some(t!("status.picture_unreadable", file = file).to_string());
            return false;
        };
        let bounds = Rect::new(at.x, at.y, width, height);
        let added = self.change("edit.picture", |tx| {
            tx.add_presentation(diagram, Presentation::image(bounds, svg))
        });
        if let Some(p) = added {
            self.select(vec![p]);
        }
        added.is_some()
    }

    /// Shows the classifiers `container` holds that the active diagram does not show yet below
    /// what it shows, arranges them and selects them.
    pub fn show_contents(&mut self, container: Id) {
        let Some(diagram) = self.active_diagram else { return };
        let Some(kind) = self.doc.model().diagram_kind(diagram) else { return };
        let drawn = scene::build_geometry(self.doc.model(), diagram, &*self.measure);
        let origin = drawn
            .bounds()
            .map_or(Point::new(40.0, 40.0), |b| Point::new(b.x.max(40.0), b.bottom() + 60.0));
        let label = t!("edit.show_contents").to_string();
        let measure = &*self.measure;
        let result = edit::apply(&mut self.doc, label, measure, |tx| {
            let nodes = palette::show_contents(tx, diagram, container, origin)?;
            if !nodes.is_empty() {
                let direction = layout::default_direction(kind);
                layout::arrange(tx, diagram, Some(&nodes), direction, measure)?;
            }
            Ok(nodes)
        });
        match self.report(result) {
            Some(nodes) if nodes.is_empty() => {
                self.message = Some(t!("status.nothing_to_show").to_string());
            }
            Some(nodes) => self.select(nodes),
            None => {}
        }
    }

    /// Shows an existing element on the active diagram at `at` and selects it.
    pub fn show_element(&mut self, element: Id, at: Point) {
        let Some(diagram) = self.active_diagram else { return };
        // A traceability map starts at an element dropped on it.
        if self.doc.model().diagram_kind(diagram) == Some(DiagramKind::TraceabilityMap) {
            let fits = self
                .doc
                .model()
                .get(element)
                .is_some_and(|e| umlcraft_notation::trace::can_start_at(e.kind()));
            if fits
                && self
                    .change("edit.show", |tx| {
                        umlcraft_notation::trace::set_props(tx, diagram, |p| p.root = Some(element))
                    })
                    .is_some()
            {
                self.select(vec![element]);
            }
            return;
        }
        // A timing diagram shows a lifeline in a lane below the others.
        let note = |e: &umlcraft_model::Element| matches!(e.kind(), ElementKind::Comment(_));
        if self.active_timing().is_some() && !self.doc.model().get(element).is_some_and(note) {
            self.show_lane(element);
            return;
        }
        // A CRUD matrix takes a diagram or element dropped on it onto its axes.
        if let Some(props) = crud::props(self.doc.model(), diagram) {
            let mut props = props.clone();
            if crud::add_to_axes(self.doc.model(), &mut props, element)
                && self
                    .change("edit.show", |tx| crud::set_props(tx, diagram, |p| *p = props))
                    .is_some()
            {
                self.select(vec![element]);
            }
            return;
        }
        if let Some(node) = self.change("edit.show", |tx| {
            // Lines to what the diagram shows already come along, and are routed.
            let edges = |tx: &Tx<'_>| -> HashSet<Id> {
                tx.model().view(diagram).map_or_else(HashSet::new, |v| {
                    v.presentations()
                        .iter()
                        .filter(|p| matches!(p.shape, Shape::Edge { .. }) && p.element.is_some())
                        .map(|p| p.id)
                        .collect()
                })
            };
            let before = edges(tx);
            let node = palette::show_element(tx, diagram, element, at)?;
            let mut new: Vec<Id> = edges(tx).difference(&before).copied().collect();
            new.sort();
            autoroute::route_new_lines(tx, diagram, &new)?;
            Ok(node)
        }) {
            self.select(vec![node]);
        }
    }

    /// Moves an element into another owner (model tree drag and drop).
    pub fn move_into(&mut self, element: Id, owner: Id) {
        let model = self.doc.model();
        if element == owner || model.get(element).and_then(|e| e.owner()) == Some(owner) {
            return;
        }
        let index = model.children(owner).len();
        // A message or fragment moved into another operand has to match the drawing again.
        self.change("edit.move_element", |tx| {
            tx.move_element(element, owner, index)?;
            umlcraft_notation::sequence_edit::tidy_all(tx)
        });
    }

    /// Copies the selection of the active diagram.
    pub fn copy_selection(&self) -> Option<(Id, Clip)> {
        let diagram = self.active_diagram?;
        clipboard::copy(self.doc.model(), diagram, &self.selection).map(|clip| (diagram, clip))
    }

    /// Pastes `clip` into the active diagram and selects the result.
    pub fn paste(&mut self, clip: &Clip, offset: Point, as_reference: bool) {
        if let Some(created) = self.change_active("edit.paste", |tx, diagram| {
            clipboard::paste(tx, diagram, clip, offset, as_reference)
        }) {
            self.select(created);
        }
    }

    /// Puts a message's label where the user dragged it.
    pub fn place_message_label(&mut self, presentation: Id, top_left: Point) {
        self.change_active("edit.move", |tx, diagram| {
            umlcraft_notation::sequence_edit::place_label(tx, diagram, presentation, top_left)
        });
    }

    /// Moves the label of a duration or time constraint by `by`, where the user dragged it.
    pub fn move_constraint_label(&mut self, presentation: Id, by: Point) {
        // A time constraint of a timing diagram moves the end of its line.
        if self.active_timing().is_some() {
            self.move_timing(&[presentation], by.x, by.y);
            return;
        }
        self.change_active("edit.move", |tx, diagram| {
            umlcraft_notation::sequence_edit::move_constraint_label(tx, diagram, presentation, by)
        });
    }

    /// Moves the constraint labels of a line by `by`, all together, as the user dragged one.
    pub fn shift_line_constraints(&mut self, presentation: Id, by: Point) {
        self.change_active("edit.move", |tx, diagram| {
            umlcraft_notation::edit::shift_line_constraints(tx, diagram, presentation, by)
        });
    }

    /// Puts an edge's «include» or «extend» where the user dragged it, `offset` from the middle
    /// of the line.
    pub fn place_keyword_label(&mut self, presentation: Id, offset: Point) {
        self.change_active("edit.move", |tx, diagram| {
            tx.update_presentation(diagram, presentation, |p| {
                if let Shape::Edge { labels, .. } = &mut p.shape {
                    labels.keyword = Some(offset);
                }
            })
        });
    }

    pub fn set_bounds(&mut self, presentation: Id, bounds: Rect) {
        self.change_active("edit.resize", |tx, diagram| {
            // A box sized by hand keeps that size, as in Astah.
            tx.update_presentation(diagram, presentation, |p| p.style.auto_size = false)?;
            // A fragment grown over messages takes them in; a state resized may now lie in
            // another state, and its substates outside it.
            edit::set_node_bounds(tx, diagram, &[(presentation, bounds)])
        });
    }

    pub fn align_selection(&mut self, alignment: Alignment) {
        let Some(diagram) = self.active_diagram else { return };
        let nodes = self.selected_nodes();
        if nodes.len() < 2 {
            return;
        }
        // Aligned as drawn: a box may be drawn larger than stored, e.g. around a long name.
        let drawn =
            scene::build(self.doc.model(), diagram, &scene::Preview::default(), &*self.measure);
        let rects: Vec<Rect> =
            nodes.iter().map(|&(p, r)| drawn.node(p).map_or(r, |n| n.rect)).collect();
        let aligned = scene::align(&rects, alignment);
        let model = self.doc.model();
        let Some(view) = model.view(diagram) else { return };
        // As when they are dragged: lifelines only move sideways, and containers take what is
        // drawn inside them along.
        let lifeline = |p: Id| {
            let element = view.get(p).and_then(|pr| pr.element).and_then(|e| model.get(e));
            matches!(element.map(|e| e.kind()), Some(ElementKind::Lifeline(_)))
        };
        let selected: HashSet<Id> = nodes.iter().map(|&(p, _)| p).collect();
        let mut moves: Vec<(Id, Rect)> = Vec::new();
        for (&(p, stored), (d, a)) in nodes.iter().zip(rects.iter().zip(aligned)) {
            let (dx, dy) = (a.x - d.x, if lifeline(p) { 0.0 } else { a.y - d.y });
            for q in scene::with_contents(model, &drawn, &[p]) {
                let inner = q != p && !selected.contains(&q);
                if q == p || (inner && !moves.iter().any(|&(m, _)| m == q)) {
                    let bounds =
                        if q == p { Some(stored) } else { view.get(q).and_then(|pr| pr.bounds()) };
                    if let Some(b) = bounds {
                        moves.push((q, b.translate(dx, dy)));
                    }
                }
            }
        }
        self.change("edit.align", |tx| edit::set_node_bounds(tx, diagram, &moves));
    }

    /// Moves the selected presentations in front of or behind the others.
    pub fn reorder_selection(&mut self, order: umlcraft_notation::zorder::ZOrder) {
        let Some(diagram) = self.active_diagram else { return };
        let selection = self.selection.clone();
        if selection.is_empty() {
            return;
        }
        let label = t!("edit.order").to_string();
        let measure = &*self.measure;
        let result = edit::apply(&mut self.doc, label, measure, |tx| {
            umlcraft_notation::zorder::reorder(tx, diagram, &selection, order, measure)
        });
        self.report(result);
    }

    /// Deletes the elements behind the selection from the model; purely graphical items
    /// (note anchors) are removed from the diagram.
    pub fn delete_selection(&mut self) {
        let Some(diagram) = self.active_diagram else { return };
        // The rows and columns of a CRUD matrix go off its axes; the model keeps them.
        if self.doc.model().diagram_kind(diagram) == Some(DiagramKind::CrudMatrix) {
            self.remove_selection_from_diagram();
            return;
        }
        let Some(view) = self.doc.model().view(diagram) else { return };
        let mut elements = Vec::new();
        let mut graphics = Vec::new();
        let model = self.doc.model();
        let derived = model.diagram_kind(diagram).is_some_and(DiagramKind::is_derived);
        // A mind map keeps its central topic.
        let central = mindmap::Tree::of(view).central();
        for &p in &self.selection {
            match view.get(p).map(|pr| pr.element) {
                Some(None) if Some(p) == central => {}
                Some(Some(e)) => elements.push(e),
                Some(None) => graphics.push(p),
                // A row of a table is the element it lists; its header is the table.
                None if derived && p != diagram && model.contains(p) => elements.push(p),
                None => {}
            }
        }
        // An activation bar takes its messages along, and the bars its calls started.
        let bars: Vec<Id> = graphics
            .iter()
            .copied()
            .filter(|&p| matches!(view.get(p).map(|pr| &pr.shape), Some(Shape::Activation { .. })))
            .collect();
        if !bars.is_empty()
            && let Ok((all_bars, messages)) =
                umlcraft_notation::sequence_edit::with_bar_messages(model, diagram, &bars)
        {
            for bar in all_bars {
                if !graphics.contains(&bar) {
                    graphics.push(bar);
                }
            }
            for m in messages {
                match view.get(m).and_then(|pr| pr.element) {
                    Some(e) if !elements.contains(&e) => elements.push(e),
                    Some(_) => {}
                    None => graphics.push(m),
                }
            }
        }
        if elements.is_empty() && graphics.is_empty() {
            return;
        }
        if self
            .change("edit.delete", |tx| {
                for p in graphics {
                    if tx.model().view(diagram).and_then(|v| v.get(p)).is_some() {
                        tx.remove_presentation(diagram, p)?;
                    }
                }
                for e in elements {
                    // An earlier delete may have cascaded to this one already.
                    if tx.model().contains(e) {
                        tx.delete(e)?;
                    }
                }
                // Bars of deleted messages go too.
                umlcraft_notation::sequence_edit::tidy_all(tx)
            })
            .is_some()
        {
            self.clear_selection();
        }
    }

    /// Removes the selected presentations from the diagram only; the elements stay.
    pub fn remove_selection_from_diagram(&mut self) {
        let Some(diagram) = self.active_diagram else { return };
        let selection = self.selection.clone();
        if self.doc.model().diagram_kind(diagram) == Some(DiagramKind::CrudMatrix) {
            if self
                .change("edit.remove_from_diagram", |tx| {
                    crud::set_props(tx, diagram, |p| {
                        for id in selection {
                            crud::remove_from_axes(p, id);
                        }
                    })
                })
                .is_some()
            {
                self.clear_selection();
            }
            return;
        }
        // A mind map keeps its central topic.
        let central = mindmap::tree(self.doc.model(), diagram).and_then(|t| t.central());
        if self
            .change("edit.remove_from_diagram", |tx| {
                for p in selection.into_iter().filter(|&p| Some(p) != central) {
                    if tx.model().view(diagram).and_then(|v| v.get(p)).is_some() {
                        tx.remove_presentation(diagram, p)?;
                    }
                }
                umlcraft_notation::sequence_edit::tidy_all(tx)
            })
            .is_some()
        {
            self.clear_selection();
        }
    }
}

/// A change to one end of an association, as the canvas's context menu offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndChange {
    Navigability(Navigability),
    Aggregation(Aggregation),
    Multiplicity(Option<Multiplicity>),
    /// ER participations, which have only the one end at the entity.
    Cardinality(Option<Cardinality>),
    Total(bool),
}

/// What the model tree's "New" menu can add to an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewItem {
    Element(NodeTool),
    Attribute,
    Operation,
    Literal,
    ExtensionPoint,
    TemplateParameter,
    Diagram(DiagramKind),
    /// A diagram SysML takes from UML, drawn as SysML's.
    SysmlDiagram(DiagramKind),
    /// A class diagram whose palette starts with Object and Link.
    ObjectDiagram,
    /// A class diagram named for the packages it is to show, as SysML has one.
    PackageDiagram,
    Structogram,
}

/// The kinds of diagrams by family, SysML's nine with those it takes from UML, each the key of its name (`menu.new_<key>`) and its kinds.
pub const DIAGRAM_BLOCKS: [(&str, &[NewItem]); 4] = [
    (
        "uml",
        &[
            NewItem::Diagram(DiagramKind::Class),
            NewItem::ObjectDiagram,
            NewItem::Diagram(DiagramKind::Component),
            NewItem::Diagram(DiagramKind::CompositeStructure),
            NewItem::Diagram(DiagramKind::Deployment),
            NewItem::Diagram(DiagramKind::UseCase),
            NewItem::Diagram(DiagramKind::Activity),
            NewItem::Diagram(DiagramKind::StateMachine),
            NewItem::Diagram(DiagramKind::Sequence),
            NewItem::Diagram(DiagramKind::Communication),
            NewItem::Diagram(DiagramKind::Timing),
        ],
    ),
    (
        "sysml",
        &[
            NewItem::Diagram(DiagramKind::BlockDefinition),
            NewItem::Diagram(DiagramKind::InternalBlock),
            NewItem::Diagram(DiagramKind::Parametric),
            NewItem::Diagram(DiagramKind::Requirement),
            NewItem::PackageDiagram,
            NewItem::SysmlDiagram(DiagramKind::UseCase),
            NewItem::SysmlDiagram(DiagramKind::Activity),
            NewItem::SysmlDiagram(DiagramKind::Sequence),
            NewItem::SysmlDiagram(DiagramKind::StateMachine),
        ],
    ),
    (
        "data",
        &[
            NewItem::Diagram(DiagramKind::EntityRelationship),
            NewItem::Diagram(DiagramKind::DataFlow),
            NewItem::Diagram(DiagramKind::CrudMatrix),
            NewItem::Diagram(DiagramKind::Flowchart),
            NewItem::Structogram,
        ],
    ),
    (
        "other",
        &[
            NewItem::Diagram(DiagramKind::RequirementTable),
            NewItem::Diagram(DiagramKind::TraceabilityMap),
            NewItem::Diagram(DiagramKind::MindMap),
        ],
    ),
];

impl NewItem {
    /// Whether the menu should offer this item for an element of `kind`.
    pub fn applies_to(self, kind: &ElementKind) -> bool {
        match self {
            // Packages may hold ER attributes not joined yet, but they are made at what they
            // describe.
            Self::Element(NodeTool::ErAttribute) => {
                umlcraft_notation::er::is_er_kind(kind)
                    && kind.can_own(&NodeTool::ErAttribute.element_kind())
            }
            Self::Element(tool) => kind.can_own(&tool.element_kind()),
            Self::Attribute => kind.can_own(&ElementKind::attribute(None)),
            Self::Operation => kind.can_own(&ElementKind::operation(None)),
            Self::Literal => kind.can_own(&ElementKind::EnumerationLiteral),
            Self::ExtensionPoint => kind.can_own(&ElementKind::ExtensionPoint),
            Self::TemplateParameter => {
                kind.can_own(&ElementKind::TemplateParameter(TemplateParameterProps::default()))
            }
            Self::Diagram(d) | Self::SysmlDiagram(d) => match edit::behavior_of(d) {
                Some(behavior) => kind.can_own(&behavior),
                None => kind.can_own(&ElementKind::diagram(d)),
            },
            Self::ObjectDiagram | Self::PackageDiagram | Self::Structogram => {
                kind.can_own(&ElementKind::diagram(DiagramKind::Class))
            }
        }
    }

    /// Translation key of the item's name.
    pub fn key(self) -> String {
        match self {
            Self::Element(tool) => format!("kind.{}", tool.key()),
            Self::Attribute => "kind.attribute".into(),
            Self::Operation => "kind.operation".into(),
            Self::Literal => "kind.enumerationLiteral".into(),
            Self::ExtensionPoint => "kind.extensionPoint".into(),
            Self::TemplateParameter => "kind.templateParameter".into(),
            Self::Diagram(DiagramKind::Class) => "diagram.class".into(),
            Self::Diagram(DiagramKind::UseCase) => "diagram.useCase".into(),
            Self::Diagram(DiagramKind::Sequence) => "diagram.sequence".into(),
            Self::Diagram(DiagramKind::Activity) => "diagram.activity".into(),
            Self::Diagram(DiagramKind::StateMachine) => "diagram.stateMachine".into(),
            Self::Diagram(DiagramKind::Component) => "diagram.component".into(),
            Self::Diagram(DiagramKind::Deployment) => "diagram.deployment".into(),
            Self::Diagram(DiagramKind::CompositeStructure) => "diagram.compositeStructure".into(),
            Self::Diagram(DiagramKind::EntityRelationship) => "diagram.entityRelationship".into(),
            Self::Diagram(DiagramKind::Requirement) => "diagram.requirement".into(),
            Self::Diagram(DiagramKind::Flowchart) => "diagram.flowchart".into(),
            Self::Diagram(DiagramKind::Communication) => "diagram.communication".into(),
            Self::Diagram(DiagramKind::DataFlow) => "diagram.dataFlow".into(),
            Self::Diagram(DiagramKind::RequirementTable) => "diagram.requirementTable".into(),
            Self::Diagram(DiagramKind::CrudMatrix) => "diagram.crudMatrix".into(),
            Self::Diagram(DiagramKind::MindMap) => "diagram.mindMap".into(),
            Self::Diagram(DiagramKind::TraceabilityMap) => "diagram.traceabilityMap".into(),
            Self::Diagram(DiagramKind::Timing) => "diagram.timing".into(),
            Self::Diagram(DiagramKind::BlockDefinition) => "diagram.blockDefinition".into(),
            Self::Diagram(DiagramKind::InternalBlock) => "diagram.internalBlock".into(),
            Self::Diagram(DiagramKind::Parametric) => "diagram.parametric".into(),
            Self::SysmlDiagram(kind) => Self::Diagram(kind).key(),
            Self::ObjectDiagram => "diagram.object".into(),
            Self::PackageDiagram => "diagram.package".into(),
            Self::Structogram => "kind.structogram".into(),
        }
    }
}

impl Workspace {
    /// Adds a member written as `text` (`- name : String`, `+ total() : int`, a literal's name)
    /// to `owner`'s `compartment`, right after `after` or else at the end, as one undo step,
    /// and selects it. Returns the new member; nothing is added for an empty text.
    pub fn add_member(
        &mut self,
        owner: Id,
        compartment: scene::Compartment,
        after: Option<Id>,
        text: &str,
    ) -> Option<Id> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let data = match compartment {
            scene::Compartment::Attributes => ElementData::new("", ElementKind::attribute(None))
                .with_visibility(Visibility::Private),
            scene::Compartment::Operations => ElementData::new("", ElementKind::operation(None)),
            scene::Compartment::Literals => ElementData::new(text, ElementKind::EnumerationLiteral),
            scene::Compartment::ErKeys | scene::Compartment::ErColumns => {
                let key = compartment == scene::Compartment::ErKeys;
                ElementData::new(
                    "",
                    ElementKind::ErAttribute(umlcraft_notation::er::parse_column(text, key).1),
                )
            }
            scene::Compartment::Slots
            | scene::Compartment::Equations
            | scene::Compartment::Ports => return None,
        };
        let literal = compartment == scene::Compartment::Literals;
        let column =
            matches!(compartment, scene::Compartment::ErKeys | scene::Compartment::ErColumns);
        let member = self.change("edit.create", |tx| {
            let index = after
                .and_then(|a| tx.model().children(owner).iter().position(|&c| c == a))
                .map(|i| i + 1);
            let member = match index {
                Some(index) => tx.create_at(owner, index, data)?,
                None => tx.create(owner, data)?,
            };
            if column {
                let name = umlcraft_notation::er::parse_column(text, false).0;
                tx.update(member, |data| data.name = name)?;
            } else if !literal {
                member::apply_member_text(tx, member, text)?;
            }
            Ok(member)
        })?;
        self.selected_element = Some(member);
        Some(member)
    }

    /// Moves an attribute, operation or enumeration literal one place up or down in its
    /// compartment; nothing at the end of it.
    pub fn move_member(&mut self, member: Id, down: bool) {
        let model = self.doc.model();
        let Some(beside) = member_beside(model, member, down) else { return };
        let Some(owner) = model.get(member).and_then(|e| e.owner()) else { return };
        // The neighbor's index is the member's new one in both directions: going down, the
        // neighbor moves up when the member leaves its place.
        let Some(index) = model.children(owner).iter().position(|&c| c == beside) else { return };
        self.change("edit.move_member", |tx| tx.move_element(member, owner, index));
    }

    /// Adds an extension point to the use case `extend` extends and lets `extend` use it, as one
    /// undo step, and selects it. Returns the extension point.
    pub fn add_extension_point_for(&mut self, extend: Id) -> Option<Id> {
        let ElementKind::Extend(p) = self.doc.model().get(extend)?.kind() else { return None };
        let use_case = p.extended;
        let base = name_base(&NewItem::ExtensionPoint.key(), true);
        let point = self.change("edit.create", |tx| {
            let name = palette::unique_name(tx.model(), use_case, &base);
            let point = tx.create(use_case, ElementData::new(name, ElementKind::ExtensionPoint))?;
            tx.update(extend, |data| {
                if let ElementKind::Extend(p) = &mut data.kind {
                    p.extension_points.push(point);
                }
            })?;
            Ok(point)
        })?;
        self.selected_element = Some(point);
        Some(point)
    }

    /// Adds a new element below `owner` (model only, no diagram) and selects it. Diagrams are
    /// opened right away.
    /// Creates `item` in `owner` as one undo step and selects it; returns the new element.
    pub fn add_item(&mut self, owner: Id, item: NewItem) -> Option<Id> {
        let keep_words = match item {
            NewItem::Diagram(_)
            | NewItem::SysmlDiagram(_)
            | NewItem::ObjectDiagram
            | NewItem::PackageDiagram
            | NewItem::ExtensionPoint => true,
            NewItem::Structogram => false,
            NewItem::Element(tool) => keeps_words(tool),
            _ => false,
        };
        let base = name_base(&item.key(), keep_words);
        let keywords = self.keywords;
        let id = self.change("edit.create", |tx| {
            let name = palette::unique_name(tx.model(), owner, &base);
            match item {
                NewItem::Element(tool) => {
                    let name = if tool.is_named() { name } else { String::new() };
                    tx.create(owner, tool.element_data(name))
                }
                NewItem::Attribute => tx.create(
                    owner,
                    ElementData::new(name, ElementKind::attribute(None))
                        .with_visibility(Visibility::Private),
                ),
                NewItem::ExtensionPoint => {
                    tx.create(owner, ElementData::new(name, ElementKind::ExtensionPoint))
                }
                NewItem::Literal => tx.create(
                    owner,
                    ElementData::new(name.to_uppercase(), ElementKind::EnumerationLiteral),
                ),
                NewItem::Operation => {
                    tx.create(owner, ElementData::new(name, ElementKind::operation(None)))
                }
                // Named like type parameters usually are: T, T2, …
                NewItem::TemplateParameter => {
                    let name = clipboard::free_name(tx.model(), owner, "T");
                    let kind = ElementKind::TemplateParameter(TemplateParameterProps::default());
                    tx.create(owner, ElementData::new(name, kind))
                }
                // Packages are made on purpose, never along with a diagram.
                NewItem::Diagram(kind) => edit::create_diagram(tx, owner, kind, &name),
                NewItem::SysmlDiagram(kind) => {
                    let diagram = edit::create_diagram(tx, owner, kind, &name)?;
                    umlcraft_notation::sysml::set_sysml(tx, diagram, true)?;
                    Ok(diagram)
                }
                NewItem::PackageDiagram => {
                    edit::create_diagram(tx, owner, DiagramKind::Class, &name)
                }
                NewItem::ObjectDiagram => edit::create_object_diagram(tx, owner, &name),
                NewItem::Structogram => {
                    let text = free_structogram_text(tx.model(), owner, &base);
                    let made = umlcraft_nsd::Provenance { author: "", date: "", origin: "" };
                    let program = umlcraft_nsd::RootKind::Program;
                    let mut structogram = umlcraft_nsd::Diagram::new(program, &[text], &made);
                    structogram.set_keywords(keywords);
                    let kind = ElementKind::Structogram(StructogramProps::new(&structogram));
                    tx.create(owner, ElementData::new("", kind))
                }
            }
        })?;
        if matches!(
            item,
            NewItem::Diagram(_)
                | NewItem::ObjectDiagram
                | NewItem::PackageDiagram
                | NewItem::Structogram
        ) {
            self.open_diagram(id);
        }
        self.select_element(id);
        Some(id)
    }

    /// Adds structograms (from `.nsd` files or code) to `owner` as one undo step and opens the
    /// last one. Returns their ids.
    pub fn add_structograms(
        &mut self,
        owner: Id,
        structograms: &[umlcraft_nsd::Diagram],
    ) -> Vec<Id> {
        let ids = self
            .change("edit.create", |tx| {
                structograms
                    .iter()
                    .map(|d| {
                        let kind = ElementKind::Structogram(StructogramProps::new(d));
                        tx.create(owner, ElementData::new("", kind))
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap_or_default();
        if let Some(&last) = ids.last() {
            self.open_diagram(last);
            self.select_element(last);
        }
        ids
    }

    /// Replaces the content of structogram `id` as one undo step.
    ///
    /// A structogram has no diagram view and its content shows in none, so this skips
    /// `edit::apply`'s passes over every view (refitting boxes, following lines, ports and
    /// lifelines). They would find nothing to do but cost a measure of the whole project, on
    /// every character typed into a structogram.
    pub fn edit_structogram(&mut self, id: Id, structogram: &umlcraft_nsd::Diagram) {
        let label = t!("edit.structogram").to_string();
        let before = self.doc.revision();
        // The tree names a structogram by its root's text, so a new one is no content edit.
        let renamed = match self.doc.model().get(id).map(|e| e.kind()) {
            Some(ElementKind::Structogram(p)) => p.structogram.text() != structogram.text(),
            _ => true,
        };
        let result = self.doc.edit(label, |tx| tx.set_structogram(id, structogram));
        if result.is_ok() && !renamed {
            self.content_edit = Some((before, self.doc.revision()));
        }
        self.report(result);
    }

    /// Changes an element's data as one undo step, e.g. from the properties panel.
    pub fn update_element(&mut self, id: Id, f: impl FnOnce(&mut ElementData)) {
        let covered = |model: &umlcraft_model::Model| match model.get(id).map(|e| e.kind()) {
            Some(ElementKind::CombinedFragment(p)) => Some(p.covered.clone()),
            Some(ElementKind::InteractionUse(p)) => Some(p.covered.clone()),
            _ => None,
        };
        let before = covered(self.doc.model());
        let is_alt = |model: &umlcraft_model::Model| {
            matches!(model.get(id).map(|e| e.kind()), Some(ElementKind::CombinedFragment(p))
                if p.operator == umlcraft_model::InteractionOperator::Alt)
        };
        let was_alt = is_alt(self.doc.model());
        let represents = |model: &umlcraft_model::Model| match model.get(id).map(|e| e.kind()) {
            Some(ElementKind::Lifeline(p)) => p.represents,
            _ => None,
        };
        let represented = represents(self.doc.model());
        self.change("edit.properties", |tx| {
            tx.update(id, f)?;
            // A lifeline that comes to stand for an actor becomes a stick figure.
            if represents(tx.model()) != represented {
                umlcraft_notation::sequence_edit::fit_head_to_type(tx, id)?;
            }
            // A fragment turned into an alt gets its else.
            if !was_alt && is_alt(tx.model()) {
                palette::add_else(tx, id)?;
            }
            // Frames span the lifelines they cover once the user changes them.
            if covered(tx.model()) != before {
                umlcraft_notation::sequence_edit::cover(tx, id)?;
            }
            // A message's sort decides how bars are fitted around it.
            let sequence =
                |d: &Id| tx.model().diagram_kind(*d) == Some(umlcraft_model::DiagramKind::Sequence);
            let diagrams: Vec<Id> =
                tx.model().shown_on(id).into_iter().map(|(d, _)| d).filter(sequence).collect();
            diagrams.into_iter().try_for_each(|d| umlcraft_notation::sequence_edit::tidy(tx, d))
        });
    }

    /// Makes a class bind a template (`Pair<int,Holder>`), or nothing, with its «bind» line on
    /// the open diagram.
    pub fn set_binding(&mut self, class: Id, binding: Option<TypeRef>) {
        let diagram = self.active_diagram;
        self.change("edit.properties", |tx| palette::set_binding(tx, diagram, class, binding));
    }

    /// Deletes one element from the model (with everything that depends on it).
    pub fn delete_element(&mut self, id: Id) {
        let kind = self.doc.model().get(id).map(|e| e.kind().clone());
        if self
            .change("edit.delete", |tx| {
                match kind {
                    // The neighbors of a region take its room.
                    Some(ElementKind::Region) => state_edit::delete_region(tx, id)?,
                    Some(ElementKind::InteractionOperand(_)) => {
                        umlcraft_notation::sequence_edit::delete_operand(tx, id)?
                    }
                    _ => tx.delete(id)?,
                }
                umlcraft_notation::sequence_edit::tidy_all(tx)
            })
            .is_some()
        {
            self.validate();
            if self.selected_element.is_none() {
                self.selection.clear();
            }
        }
    }
}

/// Attributes, operations and enumeration literals: the rows of a class's compartments.
fn is_member(kind: &ElementKind) -> bool {
    matches!(
        kind,
        ElementKind::Attribute(_) | ElementKind::Operation(_) | ElementKind::EnumerationLiteral
    )
}

/// The member next to `member`, above or below it in its compartment: among its owner's
/// attributes, operations or enumeration literals, whichever it is one of.
fn member_beside(model: &Model, member: Id, down: bool) -> Option<Id> {
    let e = model.get(member).filter(|e| is_member(e.kind()))?;
    let same = std::mem::discriminant(e.kind());
    let alike = |c: &&Id| model.get(**c).is_some_and(|c| std::mem::discriminant(c.kind()) == same);
    let siblings = model.children(e.owner()?);
    let at = siblings.iter().position(|&c| c == member)?;
    if down {
        siblings[at + 1..].iter().find(alike).copied()
    } else {
        siblings[..at].iter().rev().find(alike).copied()
    }
}

/// Whether `member` can move up and down in its compartment; `None` for anything but a member.
pub fn member_moves(model: &Model, member: Id) -> Option<[bool; 2]> {
    is_member(model.get(member)?.kind())
        .then(|| [false, true].map(|down| member_beside(model, member, down).is_some()))
}

/// Whether names generated for `tool` keep their words apart, as phrases do ("Use case 1").
fn keeps_words(tool: NodeTool) -> bool {
    matches!(
        tool,
        NodeTool::UseCase
            | NodeTool::SystemBoundary
            | NodeTool::Action
            | NodeTool::CallBehavior
            | NodeTool::ControlOperator
            | NodeTool::AllocatePartition
            | NodeTool::SendSignal
            | NodeTool::AcceptEvent
            | NodeTool::AcceptTimeEvent
            | NodeTool::ObjectNode
            | NodeTool::ActivityParameter
            | NodeTool::Partition
            | NodeTool::State
            | NodeTool::SubmachineState
    )
}

/// Base for generated names. Class-like names join the words ("Class1"); use cases and diagrams
/// keep them and get a space before the number ("Use case 1"), the way people write them.
pub fn name_base(key: &str, keep_words: bool) -> String {
    let text = t!(key).to_string();
    if keep_words { format!("{text} ") } else { text.replace(' ', "") }
}

fn first_diagram(model: &Model) -> Option<Id> {
    model.subtree(model.root()).into_iter().find(|&id| is_shown(model, id))
}

/// Whether `id` opens as a tab: a diagram, or a structogram.
pub fn is_shown(model: &Model, id: Id) -> bool {
    model.view(id).is_some() || is_structogram(model, id)
}

pub fn is_structogram(model: &Model, id: Id) -> bool {
    model.get(id).is_some_and(|e| matches!(e.kind(), ElementKind::Structogram(_)))
}

/// The element `presentation` shows on `diagram`. The nodes of a diagram computed from the
/// model (a requirement table) are the elements themselves, and its header the diagram.
pub fn shown_element(model: &Model, diagram: Id, presentation: Id) -> Option<Id> {
    let view = model.view(diagram)?;
    match view.get(presentation) {
        Some(p) => p.element,
        None => (model.diagram_kind(diagram).is_some_and(DiagramKind::is_derived)
            && model.contains(presentation))
        .then_some(presentation),
    }
}

/// A new structogram's text: the item's name and the first number no structogram of `owner`
/// has yet ("Structogram1"). Structograms have no names; their text names them.
fn free_structogram_text(model: &Model, owner: Id, base: &str) -> String {
    let taken: HashSet<String> = model
        .children(owner)
        .iter()
        .filter_map(|&c| model.get(c)?.kind().as_structogram())
        .map(|p| {
            p.structogram.text().join(
                "
",
            )
        })
        .collect();
    (1..)
        .map(|n| format!("{base}{n}"))
        .find(|t| !taken.contains(t))
        .expect("numbers do not run out")
}

/// Applies text typed in place to `element` of `kind` (see [`Workspace::apply_text`]).
fn apply_text_to(
    tx: &mut Tx<'_>,
    element: Id,
    kind: ElementKind,
    text: &str,
) -> Result<(), ModelError> {
    match kind {
        ElementKind::Comment(_) => tx.update(element, |d| {
            if let ElementKind::Comment(p) = &mut d.kind {
                p.body = text.to_owned();
            }
        }),
        ElementKind::InteractionOperand(_) => tx.update(element, |d| {
            if let ElementKind::InteractionOperand(p) = &mut d.kind {
                let guard = text.trim();
                let guard = guard.strip_prefix('[').unwrap_or(guard);
                p.guard = guard.strip_suffix(']').unwrap_or(guard).trim().to_owned();
            }
        }),
        ElementKind::InternalTransition(_) => tx.update(element, |d| {
            d.kind = ElementKind::InternalTransition(
                umlcraft_model::InternalTransitionProps::parse(text),
            );
        }),
        // A transition's label is its trigger, guard and effect; a name it had goes.
        ElementKind::Transition(_) => tx.update(element, |d| {
            if let ElementKind::Transition(p) = &mut d.kind {
                p.set_label(text);
            }
            d.name.clear();
        }),
        // A reply's text is its return value, a call's `name(arguments) : value`; the
        // value is shared by a call and its reply.
        ElementKind::Message(m) if m.sort == umlcraft_model::MessageSort::Reply => {
            sequence_edit::set_return_value(tx, element, text)
        }
        ElementKind::Message(_) => {
            let (call, value) = umlcraft_notation::sequence::split_return(text);
            tx.update(element, |d| {
                let ElementKind::Message(p) = &mut d.kind else { return };
                let (name, arguments) = umlcraft_notation::sequence::split_call(call);
                d.name = name.to_owned();
                if let Some(arguments) = arguments {
                    p.arguments = arguments.to_owned();
                }
            })?;
            sequence_edit::set_return_value(tx, element, value.unwrap_or_default())
        }
        _ => member::apply_member_text(tx, element, text),
    }
}

#[cfg(test)]
mod tests {
    use umlcraft_model::sample::order_system;

    use super::*;

    #[test]
    fn every_kind_of_diagram_is_in_the_new_menu() {
        let blocks: Vec<NewItem> =
            super::DIAGRAM_BLOCKS.iter().flat_map(|(_, kinds)| kinds.iter().copied()).collect();
        let mut all: Vec<NewItem> = DiagramKind::ALL.into_iter().map(NewItem::Diagram).collect();
        all.extend([NewItem::ObjectDiagram, NewItem::PackageDiagram, NewItem::Structogram]);
        for item in all {
            assert!(blocks.contains(&item), "{item:?}");
        }
    }

    #[test]
    fn members_move_up_and_down_among_their_own_kind() {
        let mut ws = Workspace::new(Document::new(Model::new("Test")), None);
        let root = ws.doc.model().root();
        let class = ws.add_item(root, NewItem::Element(NodeTool::DataType)).unwrap();
        // An operation between the attributes, as an import may leave it.
        let a = ws.add_item(class, NewItem::Attribute).unwrap();
        let op = ws.add_item(class, NewItem::Operation).unwrap();
        let b = ws.add_item(class, NewItem::Attribute).unwrap();
        let c = ws.add_item(class, NewItem::Attribute).unwrap();
        let attributes = |ws: &Workspace| -> Vec<Id> {
            ws.doc.model().children(class).iter().copied().filter(|&m| m != op).collect()
        };
        assert_eq!(member_moves(ws.doc.model(), a), Some([false, true]));
        assert_eq!(member_moves(ws.doc.model(), b), Some([true, true]));
        assert_eq!(member_moves(ws.doc.model(), c), Some([true, false]));
        assert_eq!(member_moves(ws.doc.model(), op), Some([false, false]));
        assert_eq!(member_moves(ws.doc.model(), class), None);

        // The new attribute goes to the top, one step at a time, past the operation, and stays
        // selected.
        ws.selected_element = Some(c);
        ws.move_member(c, false);
        assert_eq!(attributes(&ws), [a, c, b]);
        ws.move_member(c, false);
        assert_eq!(attributes(&ws), [c, a, b]);
        assert_eq!(ws.selected_element, Some(c));
        // At the end nothing happens, not even an undo step.
        ws.move_member(c, false);
        ws.move_member(op, true);
        ws.doc.undo();
        assert_eq!(attributes(&ws), [a, c, b]);
        ws.move_member(a, true);
        assert_eq!(attributes(&ws), [c, a, b]);
        ws.move_member(a, true);
        assert_eq!(attributes(&ws), [c, b, a]);
    }

    #[test]
    fn aligned_lifelines_only_move_sideways() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let d = ids.sequence_diagram;
        ws.open_diagram(d);
        let heads = |ws: &Workspace| -> Vec<(Id, Rect)> {
            let view = ws.doc.model().view(d).unwrap();
            view.presentations()
                .iter()
                .filter_map(|p| match p.shape {
                    Shape::Lifeline { head, .. } => Some((p.id, head)),
                    _ => None,
                })
                .collect()
        };
        let before = heads(&ws);
        let selection: Vec<Id> = before.iter().map(|&(p, _)| p).collect();
        ws.select(selection);
        ws.align_selection(Alignment::Bottom);
        ws.align_selection(Alignment::Left);
        let after = heads(&ws);
        assert!(before.iter().zip(&after).all(|((_, a), (_, b))| a.y == b.y), "{after:?}");
        assert!(after.windows(2).all(|w| w[0].1.x == w[1].1.x), "{after:?}");
        // Nothing left for tidying: the frame and the fragments follow.
        use umlcraft_notation::invariants::{check, new_violations};
        let (fresh, _) = order_system();
        let broken = new_violations(
            &check(fresh.model(), &ApproxMeasure),
            &check(ws.doc.model(), &ApproxMeasure),
        );
        assert!(broken.is_empty(), "{broken:?}");
    }

    #[test]
    fn a_state_moved_into_another_one_takes_no_old_bends_along() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let d = ids.state_diagram;
        ws.open_diagram(d);
        let named = |ws: &Workspace, name: &str| {
            let model = ws.doc.model();
            let e = model.elements().find(|e| e.name() == name).unwrap().id();
            let (_, p) = model.shown_on(e)[0];
            (e, p, model.view(d).unwrap().get(p).unwrap().bounds().unwrap())
        };
        let (shipped, shipped_node, from) = named(&ws, "Shipped");
        let (open, _, into) = named(&ws, "Open");
        // Every line at "Shipped" gets a bend, as drawn by hand.
        let edges: Vec<Id> = ws
            .doc
            .model()
            .view(d)
            .unwrap()
            .presentations()
            .iter()
            .filter(|p| {
                matches!(&p.shape, Shape::Edge { source, target, .. }
                if *source == shipped_node || *target == shipped_node)
            })
            .map(|p| p.id)
            .collect();
        assert!(!edges.is_empty());
        let bend = Point::new(from.x - 80.0, from.y - 80.0);
        ws.doc
            .edit("bend", |tx| edges.iter().try_for_each(|&e| tx.set_waypoints(d, e, vec![bend])))
            .unwrap();
        // Dropped into "Open", it becomes its substate and its lines lose the bend.
        let (cx, cy) = (into.x + into.width / 2.0, into.y + into.height - 30.0);
        let (dx, dy) = (cx - (from.x + from.width / 2.0), cy - (from.y + from.height / 2.0));
        ws.move_nodes(&[shipped_node], dx, dy);
        let model = ws.doc.model();
        let owner = model.get(shipped).unwrap().owner().unwrap();
        assert!(owner == open || model.is_ancestor(open, owner), "inside Open");
        for e in &edges {
            let p = model.view(d).unwrap().get(*e).unwrap();
            assert!(
                matches!(&p.shape, Shape::Edge { waypoints, .. } if waypoints.is_empty()),
                "{p:?}"
            );
        }
        // Moved without changing its owner, a state keeps its lines' bends.
        ws.doc.undo();
        ws.move_nodes(&[shipped_node], 10.0, 0.0);
        let model = ws.doc.model();
        assert!(edges.iter().all(|e| matches!(
            &model.view(d).unwrap().get(*e).unwrap().shape,
            Shape::Edge { waypoints, .. } if waypoints.len() == 1
        )));
    }

    #[test]
    fn align_lines_up_the_boxes_as_drawn() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let d = ids.class_diagram;
        ws.open_diagram(d);
        let node = |ws: &Workspace, element: Id| ws.doc.model().shown_on(element)[0].1;
        let (customer, order) = (node(&ws, ids.customer), node(&ws, ids.order));
        // A small stored box drawn wider around a long name.
        ws.select(vec![order]);
        ws.edit("tiny".into(), |tx| {
            tx.rename(ids.order, "AnOrderWithAVeryLongName")?;
            tx.update_presentation(d, order, |p| {
                p.style.auto_size = false;
                if let Shape::Node { bounds, .. } = &mut p.shape {
                    (bounds.width, bounds.height) = (40.0, 30.0);
                }
            })
        })
        .unwrap();
        let stored = ws.doc.model().view(d).unwrap().get(order).unwrap().bounds().unwrap();
        let drawn = scene::build(ws.doc.model(), d, &scene::Preview::default(), &*ws.measure);
        assert!(drawn.node(order).unwrap().rect.width > stored.width, "drawn wider than stored");
        ws.select(vec![customer, order]);
        ws.align_selection(Alignment::Right);
        let scene = scene::build(ws.doc.model(), d, &scene::Preview::default(), &*ws.measure);
        let right = |p: Id| scene.node(p).unwrap().rect.right();
        assert_eq!(right(order), right(customer));
    }

    #[test]
    fn boxes_sized_by_content_fit_when_edited() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let d = ids.class_diagram;
        ws.open_diagram(d);
        let bounds = |ws: &Workspace, id: Id| ws.doc.model().view(d).unwrap().get(id)?.bounds();
        let fitted = |ws: &Workspace, id: Id| {
            let p = ws.doc.model().view(d).unwrap().get(id).unwrap();
            scene::fitted_size(ws.doc.model(), p, &ApproxMeasure).unwrap()
        };

        // A new class takes its fitted size instead of the palette's.
        ws.create_node(NodeTool::Class, Point::new(500.0, 400.0));
        let class = ws.selection[0];
        let element = ws.selected_element.unwrap();
        assert_eq!(bounds(&ws, class).unwrap().size(), fitted(&ws, class));
        // It grows to the right with a longer name.
        ws.apply_text(element, "AVeryMuchLongerClassName");
        let grown = bounds(&ws, class).unwrap();
        assert_eq!((grown.x, grown.size()), (500.0, fitted(&ws, class)));

        // A box sized by content whose stored size is off (as Astah may store it) stays as it
        // is until its own content changes.
        let customer = ws.doc.model().view(d).unwrap().presentations_of(ids.customer).next();
        let customer = customer.unwrap().id;
        ws.doc
            .edit("auto", |tx| tx.update_presentation(d, customer, |p| p.style.auto_size = true))
            .unwrap();
        let stale = bounds(&ws, customer).unwrap();
        ws.apply_text(element, "Short");
        assert_eq!(bounds(&ws, customer), Some(stale));
        ws.apply_text(ids.customer, "Client");
        assert_eq!(bounds(&ws, customer).unwrap().size(), fitted(&ws, customer));

        // Resizing by hand ends the automatic size.
        let manual = Rect::new(500.0, 400.0, 300.0, 120.0);
        ws.set_bounds(class, manual);
        ws.apply_text(element, "X");
        assert_eq!(bounds(&ws, class), Some(manual));
    }

    #[test]
    fn free_texts_and_lines_are_created_edited_and_moved() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let d = ids.sequence_diagram;
        ws.open_diagram(d);
        let shape =
            |ws: &Workspace, id: Id| ws.doc.model().view(d).unwrap().get(id).unwrap().shape.clone();

        let text = ws.create_free_text(Point::new(40.0, 400.0)).unwrap();
        assert_eq!(ws.selection, vec![text]);
        ws.set_free_text(text, "first\nsecond line");
        let Shape::Text { bounds, text: written } = shape(&ws, text) else { panic!() };
        assert_eq!(written, "first\nsecond line");
        // As wide as the widest line plus 20, 8 higher than two lines.
        let widest = ApproxMeasure.width("second line", scene::FONT_SIZE, false);
        assert!((bounds.width - (widest + 20.0)).abs() < 1e-3, "{bounds:?}");
        assert!((bounds.height - (8.0 + 2.0 * scene::line_height(scene::FONT_SIZE))).abs() < 1e-3);

        ws.create_free_line(Point::new(10.0, 300.0), Point::new(150.0, 300.0));
        let line = ws.selection[0];
        ws.update_free_line(line, |dashed, start, _| (*dashed, *start) = (true, true));
        ws.move_nodes(&[text, line], 5.0, 10.0);
        let Shape::Line { from, to, dashed, start_arrow, end_arrow } = shape(&ws, line) else {
            panic!()
        };
        assert_eq!((from, to), (Point::new(15.0, 310.0), Point::new(155.0, 310.0)));
        assert_eq!((dashed, start_arrow, end_arrow), (true, true, false));
        assert_eq!(
            shape(&ws, text).clone(),
            Shape::Text {
                bounds: Rect::new(45.0, 410.0, bounds.width, bounds.height),
                text: "first\nsecond line".into(),
            }
        );
        // Undo takes back the move.
        ws.doc.undo();
        let Shape::Line { from, .. } = shape(&ws, line) else { panic!() };
        assert_eq!(from, Point::new(10.0, 300.0));
        // One end moves on its own; a grip clicked without dragging adds no undo step.
        ws.set_free_line_end(line, 1, Point::new(150.0, 360.0));
        let Shape::Line { from, to, .. } = shape(&ws, line) else { panic!() };
        assert_eq!((from, to), (Point::new(10.0, 300.0), Point::new(150.0, 360.0)));
        ws.set_free_line_end(line, 0, from);
        ws.doc.undo();
        let Shape::Line { to, .. } = shape(&ws, line) else { panic!() };
        assert_eq!(to, Point::new(150.0, 300.0));
    }

    #[test]
    fn context_menu_edits_of_edges() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let d = ids.class_diagram;
        ws.open_diagram(d);
        let edge = |ws: &Workspace| {
            let view = ws.doc.model().view(d).unwrap();
            view.presentations_of(ids.order_customer).next().unwrap().clone()
        };
        let id = edge(&ws).id;
        ws.doc
            .edit("place", |tx| {
                tx.update_presentation(d, id, |p| {
                    if let Shape::Edge { source_anchor, labels, .. } = &mut p.shape {
                        *source_anchor = Some(Point::new(0.2, 0.8));
                        labels.name = Some(Point::new(5.0, 5.0));
                    }
                })
            })
            .unwrap();

        ws.reset_line_ends(&[id]);
        ws.reset_labels(&[id]);
        let Shape::Edge { source_anchor, labels, .. } = edge(&ws).shape else { unreachable!() };
        assert_eq!((source_anchor, labels), (None, EdgeLabels::default()));

        ws.set_association_end(ids.order_customer, 1, EndChange::Aggregation(Aggregation::Shared));
        ws.set_association_end(ids.order_customer, 1, EndChange::Multiplicity(None));
        let association = ws.doc.model().get(ids.order_customer).unwrap();
        let ElementKind::Association(p) = association.kind() else { unreachable!() };
        assert_eq!((p.ends[1].aggregation, p.ends[1].multiplicity), (Aggregation::Shared, None));
        // Two undo steps for the end, one each for labels and line ends.
        assert!(ws.doc.undo() && ws.doc.undo() && ws.doc.undo() && ws.doc.undo());
        let Shape::Edge { source_anchor, .. } = edge(&ws).shape else { unreachable!() };
        assert_eq!(source_anchor, Some(Point::new(0.2, 0.8)));
    }

    #[test]
    fn a_new_diagram_makes_no_package() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let root = ws.doc.model().root();
        let packages = |ws: &Workspace| {
            let model = ws.doc.model();
            model.elements().filter(|e| matches!(e.kind(), ElementKind::Package)).count()
        };
        let before = packages(&ws);
        // At the root it goes right into the model, in a package into that package.
        let diagram = ws.add_item(root, NewItem::Diagram(DiagramKind::Class)).unwrap();
        assert_eq!(ws.doc.model().get(diagram).unwrap().owner(), Some(root));
        let inside = ws.add_item(ids.domain, NewItem::Diagram(DiagramKind::Class)).unwrap();
        assert_eq!(ws.doc.model().get(inside).unwrap().owner(), Some(ids.domain));
        // An object diagram is a class diagram that says so.
        let objects = ws.add_item(root, NewItem::ObjectDiagram).unwrap();
        let model = ws.doc.model();
        let diagram = model.get(objects).unwrap();
        assert!(matches!(diagram.kind(), ElementKind::Diagram(p) if p.objects));
        assert_eq!(diagram.kind().as_diagram(), Some(DiagramKind::Class));
        assert_eq!(diagram.owner(), Some(root));
        assert_eq!(ws.active_diagram, Some(objects));
        // One of SysML's says so and starts with its frame.
        let act = ws.add_item(root, NewItem::SysmlDiagram(DiagramKind::Activity)).unwrap();
        let model = ws.doc.model();
        assert!(matches!(model.get(act).unwrap().kind(), ElementKind::Diagram(p) if p.sysml));
        assert_eq!(model.view(act).unwrap().presentations()[0].element, Some(act));
        // So is a package diagram, but for its name.
        let shown = ws.add_item(root, NewItem::PackageDiagram).unwrap();
        assert_eq!(ws.doc.model().diagram_kind(shown), Some(DiagramKind::Class));
        assert_eq!(ws.active_diagram, Some(shown));
        assert_eq!(packages(&ws), before);
    }

    #[test]
    fn new_structograms_take_the_keywords_of_the_setting() {
        let (doc, ids) = order_system();
        let mut ws =
            Workspace::new(doc, None).with_keywords(umlcraft_nsd::Keywords::by_code("de").unwrap());
        let id = ws.add_item(ids.domain, NewItem::Structogram).unwrap();
        let ElementKind::Structogram(p) = ws.doc.model().get(id).unwrap().kind() else {
            panic!("not a structogram")
        };
        assert_eq!(
            umlcraft_nsd::Keywords::of(&p.structogram),
            umlcraft_nsd::Keywords::by_code("de").unwrap()
        );
        assert_eq!(p.structogram.header("preReturn"), Some("gib"));
    }

    #[test]
    fn with_nothing_selected_the_panel_shows_the_diagram() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        ws.open_diagram(ids.class_diagram);
        assert_eq!(ws.shown_element(), Some(ids.class_diagram));
        ws.select_element(ids.customer);
        assert_eq!(ws.shown_element(), Some(ids.customer));
        ws.clear_selection();
        assert_eq!(ws.shown_element(), Some(ids.class_diagram));
    }

    #[test]
    fn chen_ratios_typed_on_the_diagram_keep_the_minimum() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let mut chen = ElementKind::diagram(DiagramKind::EntityRelationship);
        if let ElementKind::Diagram(p) = &mut chen {
            p.ratios = true;
        }
        let (diagram, part) = ws
            .doc
            .edit("er", |tx| {
                let d = tx.create(ids.domain, ElementData::new("ER", chen))?;
                let node = |tx: &mut Tx<'_>, kind| {
                    let e = tx.create(ids.domain, ElementData::new("x", kind))?;
                    tx.add_node(d, Some(e), Rect::new(0.0, 0.0, 80.0, 40.0))
                };
                let entity = node(tx, ElementKind::ErEntity(Default::default()))?;
                let relationship = node(tx, ElementKind::ErRelationship(Default::default()))?;
                let edge = umlcraft_notation::er::connect(tx, d, entity, relationship)?;
                Ok((d, tx.model().view(d).and_then(|v| v.get(edge)?.element).unwrap()))
            })
            .unwrap();
        ws.open_diagram(diagram);
        let shown = |ws: &Workspace| ws.shown_cardinality(part).map(|c| c.to_string());
        ws.set_end_text(part, 0, true, "[1,1]");
        ws.set_end_text(part, 0, true, "n");
        assert_eq!(shown(&ws), Some("[1,n]".into()));
        // Any letter is a ratio of many.
        ws.set_end_text(part, 0, true, "Q");
        assert_eq!(shown(&ws), Some("[1,q]".into()));
        // Text that is no ratio is refused with a message.
        ws.set_end_text(part, 0, true, "xy");
        assert!(ws.message.is_some());
        assert_eq!(shown(&ws), Some("[1,q]".into()));
        ws.set_end_text(part, 0, true, "");
        assert_eq!(shown(&ws), None);
    }

    #[test]
    fn a_cardinality_typed_goes_where_it_was_read_even_if_the_reading_changed() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let chen = ElementKind::diagram(DiagramKind::EntityRelationship);
        let (diagram, parts) = ws
            .doc
            .edit("er", |tx| {
                let d = tx.create(ids.domain, ElementData::new("ER", chen))?;
                let node = |tx: &mut Tx<'_>, kind| {
                    let e = tx.create(ids.domain, ElementData::new("x", kind))?;
                    tx.add_node(d, Some(e), Rect::new(0.0, 0.0, 80.0, 40.0))
                };
                let a = node(tx, ElementKind::ErEntity(Default::default()))?;
                let b = node(tx, ElementKind::ErEntity(Default::default()))?;
                let relationship = node(tx, ElementKind::ErRelationship(Default::default()))?;
                let mut parts = Vec::new();
                for entity in [a, b] {
                    let edge = umlcraft_notation::er::connect(tx, d, entity, relationship)?;
                    parts.push(tx.model().view(d).and_then(|v| v.get(edge)?.element).unwrap());
                }
                Ok((d, parts))
            })
            .unwrap();
        ws.open_diagram(diagram);
        let stored = |ws: &Workspace, part: Id| match ws.doc.model().get(part).map(|e| e.kind()) {
            Some(ElementKind::ErParticipation(p)) => p.cardinality.map(|c| c.to_string()),
            _ => None,
        };
        ws.set_end_text(parts[0], 0, true, "[0,n]");
        ws.set_end_text(parts[1], 0, true, "[0,m]");
        // `1` typed while the diagram showed ratios; before Enter it turned to reading at the
        // entity, where the first participation shows the second's cardinality.
        ws.update_element(diagram, |data| {
            if let ElementKind::Diagram(p) = &mut data.kind {
                p.look_here = true;
            }
        });
        let ratios = CardinalityReading::Ratios;
        ws.set_end_text_read(parts[0], 0, true, "1", ratios);
        assert_eq!(stored(&ws, parts[0]), Some("[0,1]".into()));
        assert_eq!(stored(&ws, parts[1]), Some("[0,m]".into()));
    }

    #[test]
    fn members_ends_and_extension_points_typed_on_the_diagram() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        ws.open_diagram(ids.class_diagram);
        let text = |ws: &Workspace, id: Id| member::member_text(ws.doc.model(), id);
        let attributes = scene::Compartment::Attributes;
        let first = ws.add_member(ids.customer, attributes, None, " email : String ").unwrap();
        assert_eq!(text(&ws, first), "- email : String");
        // Right after the one it follows, which here is the first.
        let second = ws.add_member(ids.customer, attributes, Some(first), "+ age : int").unwrap();
        let children = ws.doc.model().children(ids.customer);
        let at = |id| children.iter().position(|&c| c == id).unwrap();
        assert_eq!(at(second), at(first) + 1);
        assert_eq!(ws.selected_element, Some(second));
        // An empty row adds nothing.
        assert_eq!(ws.add_member(ids.customer, attributes, None, "  "), None);
        let operations = scene::Compartment::Operations;
        let total = ws.add_member(ids.customer, operations, None, "+ total() : int").unwrap();
        assert_eq!(text(&ws, total), "+ total() : int");

        ws.set_member_type(second, TypeRef::Element(ids.order));
        assert_eq!(text(&ws, second), "+ age : Order");

        ws.set_end_text(ids.order_customer, 0, false, "# orders {ordered}");
        let role = |ws: &Workspace| match ws.doc.model().get(ids.order_customer).unwrap().kind() {
            ElementKind::Association(p) => member::role_text(&p.ends[0]),
            _ => unreachable!(),
        };
        assert_eq!(role(&ws), "# orders {ordered}");
        ws.set_end_text(ids.order_customer, 0, false, " orders ");
        assert_eq!(role(&ws), "# orders");
        ws.set_end_text(ids.order_customer, 0, true, "0..*");
        let end = |ws: &Workspace| match ws.doc.model().get(ids.order_customer).unwrap().kind() {
            ElementKind::Association(p) => p.ends[0].clone(),
            _ => unreachable!(),
        };
        assert_eq!(
            (end(&ws).role.as_str(), end(&ws).multiplicity),
            ("orders", "0..*".parse().ok())
        );
        // Text that is no multiplicity is refused with a message.
        ws.set_end_text(ids.order_customer, 0, true, "many");
        assert!(ws.message.is_some());
        assert_eq!(end(&ws).multiplicity, "0..*".parse().ok());

        let (extend, use_case) = ws
            .doc
            .edit("extend", |tx| {
                let a = tx.create(ids.domain, ElementData::new("A", ElementKind::use_case()))?;
                let b = tx.create(ids.domain, ElementData::new("B", ElementKind::use_case()))?;
                let kind = palette::EdgeTool::Extend.element_kind(a, b).unwrap();
                Ok((tx.create(ids.domain, ElementData::new("", kind))?, b))
            })
            .unwrap();
        let point = ws.add_extension_point_for(extend).unwrap();
        let model = ws.doc.model();
        assert_eq!(model.get(point).unwrap().owner(), Some(use_case));
        let ElementKind::Extend(p) = model.get(extend).unwrap().kind() else { unreachable!() };
        assert_eq!(p.extension_points, [point]);
        assert!(ws.doc.undo());
        assert!(ws.doc.model().get(point).is_none());
    }

    #[test]
    fn every_class_diagram_tool_names_its_element_in_words() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        ws.open_diagram(ids.class_diagram);
        for (i, tool) in palette::palette(DiagramKind::Class).into_iter().enumerate() {
            let Tool::Node(tool) = tool else { continue };
            let at = Point::new(2000.0 + 300.0 * i as f32, 2000.0);
            let element = ws.create_node(tool, at).unwrap();
            let name = ws.doc.model().get(element).unwrap().name().to_owned();
            // A missing text would give "en.kind.boundary1".
            assert!(!name.contains('.'), "{tool:?}: {name}");
        }
    }

    #[test]
    fn typing_into_a_structogram_does_not_measure_the_diagrams() {
        let (doc, ids) = order_system();
        let mut ws = Workspace::new(doc, None);
        let d = ids.class_diagram;
        ws.open_diagram(d);
        // A large class diagram, which every keystroke used to measure (twice).
        ws.edit("classes".into(), |tx| {
            (0..400).try_for_each(|i| {
                let at = Point::new(2000.0 + 200.0 * (i % 20) as f32, 150.0 * (i / 20) as f32);
                palette::create_node(tx, d, NodeTool::Class, at, "Class").map(|_| ())
            })
        })
        .unwrap();
        let id = ws.add_item(ids.domain, NewItem::Structogram).unwrap();
        let ElementKind::Structogram(p) = ws.doc.model().get(id).unwrap().kind() else {
            panic!("not a structogram")
        };
        let mut content = p.structogram.clone();
        let view = format!("{:?}", ws.doc.model().view(d).unwrap().presentations());
        let start = std::time::Instant::now();
        for i in 0..200 {
            content.set_comment(&[format!("x = {i}")]);
            let before = ws.doc.revision();
            ws.edit_structogram(id, &content);
            assert_eq!(ws.content_edit, Some((before, ws.doc.revision())));
        }
        // Through `edit::apply` this took about 14 s in a debug build, without it 6 ms.
        let elapsed = start.elapsed();
        assert!(elapsed < std::time::Duration::from_secs(2), "{elapsed:?}");
        // The root's text names the structogram in the tree: that is no content edit.
        content.set_text(&["sort(list)".to_owned()]);
        let before = ws.doc.revision();
        ws.edit_structogram(id, &content);
        assert_ne!(ws.content_edit, Some((before, ws.doc.revision())));
        assert_eq!(format!("{:?}", ws.doc.model().view(d).unwrap().presentations()), view);
        assert!(ws.doc.undo());
    }

    #[test]
    fn arrange_from_the_ui_matches_arrange_over_mcp() {
        let (doc, ids) = order_system();
        let diagrams = [
            ids.class_diagram,
            ids.use_case_diagram,
            ids.activity_diagram,
            ids.state_diagram,
            ids.component_diagram,
            ids.deployment_diagram,
            ids.object_diagram,
        ];
        for d in diagrams {
            let kind = doc.model().get(d).unwrap().kind().as_diagram().unwrap();
            let direction = layout::default_direction(kind);
            let nodes: Vec<Id> = doc
                .model()
                .view(d)
                .unwrap()
                .presentations()
                .iter()
                .filter(|p| matches!(p.shape, Shape::Node { .. }))
                .map(|p| p.id)
                .collect();
            // The whole diagram, and a selection of two boxes that others move aside for.
            for scope in [None, Some(nodes[..2].to_vec())] {
                let mut ws = Workspace::new(doc.clone(), None);
                ws.open_diagram(d);
                ws.selection = scope.clone().unwrap_or_default();
                ws.arrange(None);
                assert!(ws.message.is_none(), "{kind:?}: {:?}", ws.message);
                // What the MCP tool `arrange_diagram` does.
                let mut other = doc.clone();
                edit::apply(&mut other, "arrange", &ApproxMeasure, |tx| {
                    layout::arrange(tx, d, scope.as_deref(), direction, &ApproxMeasure)
                })
                .unwrap();
                let shown =
                    |doc: &Document| format!("{:?}", doc.model().view(d).unwrap().presentations());
                assert_eq!(shown(&ws.doc), shown(&other), "{kind:?} {scope:?}");
            }
        }
    }

    /// A class dragged onto another stays selected; Arrange then lays out the whole diagram,
    /// as with nothing selected.
    #[test]
    fn arranging_with_one_box_selected_arranges_the_whole_diagram() {
        let (doc, ids) = order_system();
        let d = ids.class_diagram;
        let boxes = |doc: &Document| -> Vec<(Id, Rect)> {
            let view = doc.model().view(d).unwrap();
            view.presentations().iter().filter_map(|p| Some((p.id, p.bounds()?))).collect()
        };
        let before = boxes(&doc);
        let ((dragged, r), (_, onto)) = (before[0], before[1]);
        let mut ws = Workspace::new(doc, None);
        ws.open_diagram(d);
        let to = Rect::new(onto.x + 40.0, onto.y + 30.0, r.width, r.height);
        ws.change("edit.move", |tx| edit::set_node_bounds(tx, d, &[(dragged, to)]));
        let mut whole = Workspace::new(ws.doc.clone(), None);
        whole.open_diagram(d);
        whole.arrange(None);
        ws.selection = vec![dragged];
        ws.arrange(None);
        assert!(ws.message.is_none(), "{:?}", ws.message);
        let after = boxes(&ws.doc);
        assert_eq!(after, boxes(&whole.doc));
        for (i, a) in after.iter().enumerate() {
            assert!(after[i + 1..].iter().all(|b| !a.1.intersects(&b.1)), "{a:?}");
        }
    }

    /// The SQL import laid out on a copy in the background gives the project what importing
    /// into it directly gives, as one undo step.
    #[test]
    fn an_sql_import_made_on_a_copy_is_the_import_made_here() {
        let sql = b"CREATE TABLE customer (id int PRIMARY KEY, name varchar(40));\n\
                    CREATE TABLE orders (id int PRIMARY KEY, customer_id int REFERENCES customer (id));";
        let schema = umlcraft_erm_sql::read(sql, Some(umlcraft_erm_sql::Dialect::MySql)).unwrap();
        let options = umlcraft_erm_sql::Options::default();
        let (doc, _) = order_system();
        let mut here = Workspace::new(doc.clone(), None);
        let direct = here.import_sql(&schema, &options).unwrap();
        let mut ws = Workspace::new(doc, None);
        let before = ws.doc.model().clone();
        let (import, ops) =
            crate::sql::plan_import(ws.doc.model().clone(), &schema, &options, &*ws.measure)
                .unwrap();
        let applied = ws.apply_sql_import(import, ops).unwrap();
        // The ids differ between the two imports; the rest does not.
        let shape = |ws: &Workspace, diagram: Id| {
            let view = ws.doc.model().view(diagram).unwrap();
            view.presentations().iter().map(|p| p.bounds()).collect::<Vec<_>>()
        };
        assert_eq!(shape(&ws, applied.diagram), shape(&here, direct.diagram));
        assert_eq!(ws.doc.model().len(), here.doc.model().len());
        assert_eq!(ws.active_diagram, Some(applied.diagram));
        ws.doc.model().check().unwrap();
        assert!(ws.doc.undo());
        assert_eq!(*ws.doc.model(), before);
    }
}
