//! Timing diagrams in the app: what the canvas, the properties panel and the context menu
//! change on them. The diagram's layout and editing rules are `umlcraft_notation::timing`.

use rust_i18n::t;
use umlcraft_model::{
    DiagramKind, ElementKind, Id, ModelError, Rect, Refusal, Shape, Tick, timing::UNIT_WIDTH,
};
use umlcraft_notation::edit;
use umlcraft_notation::palette::{self, EdgeTool};
use umlcraft_notation::timing;

use crate::workspace::Workspace;

/// What a new duration and a new time constraint say, selected for typing over at once.
pub const NEW_DURATION: &str = "d";
pub const NEW_TIME: &str = "t";

/// Times picked on the canvas go to a tenth of a tick.
pub fn snap_time(t: f32) -> f32 {
    (t * 10.0).round() / 10.0
}

/// A time as the properties panel writes it: `2`, `2.5`.
pub fn time_text(t: f32) -> String {
    let t = (t * 1000.0).round() / 1000.0;
    format!("{t}")
}

/// A time typed into the properties panel; a decimal comma is read as a point.
pub fn parse_time(text: &str) -> Option<f32> {
    text.trim().replace(',', ".").parse::<f32>().ok().filter(|t| t.is_finite() && *t >= 0.0)
}

/// The tick labels typed into the properties panel: separated by commas if there is one (so
/// that a label may hold spaces, or be empty), else by spaces.
pub fn parse_ticks(text: &str) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    if text.contains(',') {
        text.split(',').map(|l| l.trim().to_owned()).collect()
    } else {
        text.split_whitespace().map(str::to_owned).collect()
    }
}

/// The tick labels as the properties panel shows them, for [`parse_ticks`] to read back.
pub fn ticks_text(ticks: &[Tick]) -> String {
    ticks.iter().map(|t| t.label.as_str()).collect::<Vec<_>>().join(", ")
}

/// Whether the ticks are labeled 0, 1, 2, … as a new axis is: inserting or removing one then
/// numbers them again.
fn numbered(ticks: &[Tick]) -> bool {
    ticks.iter().enumerate().all(|(i, t)| t.label == i.to_string())
}

impl Workspace {
    /// The active diagram, if it is a timing diagram.
    pub fn active_timing(&self) -> Option<Id> {
        self.active_diagram
            .filter(|&d| self.doc.model().diagram_kind(d) == Some(DiagramKind::Timing))
    }

    /// Adds a lifeline named `base` with a number to the interaction of the active timing
    /// diagram, in a lane below the others, and selects the lane. Returns the lifeline.
    pub fn add_timing_lifeline(&mut self, base: &str) -> Option<Id> {
        let diagram = self.active_timing()?;
        let (lifeline, lane) = self.change("edit.create", |tx| {
            let owner =
                timing::interaction(tx.model(), diagram).ok_or(ModelError::NotFound(diagram))?;
            let name = palette::unique_name(tx.model(), owner, base);
            timing::add_lifeline(tx, diagram, &name, None)
        })?;
        self.selection = vec![lane];
        self.selected_element = Some(lifeline);
        Some(lifeline)
    }

    /// Shows the lifeline `element` (of the diagram's interaction) in a lane of the active
    /// timing diagram and selects it; anything else is refused with a message.
    pub fn show_lane(&mut self, element: Id) {
        let Some(diagram) = self.active_timing() else { return };
        let lane = self.change("edit.show", |tx| {
            let model = tx.model();
            let kind = model.element(element)?.kind();
            if !matches!(kind, ElementKind::Lifeline(_)) {
                return Err(ModelError::Refused(Refusal::CannotShow(kind.type_name())));
            }
            let interaction = timing::interaction(model, diagram);
            if !interaction.is_some_and(|i| model.is_ancestor(i, element)) {
                return Err(ModelError::Refused(Refusal::OtherInteraction));
            }
            if model.view_of(diagram)?.presentations_of(element).next().is_some() {
                return Err(ModelError::Refused(Refusal::AlreadyShown));
            }
            timing::add_lane(tx, diagram, element)
        });
        if let Some(lane) = lane {
            self.select(vec![lane]);
        }
    }

    /// The presentation of `element` on the active timing diagram, if it shows it.
    fn timing_presentation(&self, element: Id) -> Option<Id> {
        let view = self.doc.model().view(self.active_timing()?)?;
        view.presentations_of(element).next().map(|p| p.id)
    }

    /// Draws a message of `tool`'s sort from lane `source` at time `send` to lane `target` at
    /// time `receive` on the active timing diagram and selects it.
    pub fn connect_timing(
        &mut self,
        tool: EdgeTool,
        source: Id,
        target: Id,
        send: f32,
        receive: f32,
    ) {
        let (Some(diagram), Some(sort)) = (self.active_timing(), tool.message_sort()) else {
            return;
        };
        let message = self.change("edit.connect", |tx| {
            timing::connect(tx, diagram, source, target, send, receive, sort, "")
        });
        if let Some(p) = message.and_then(|m| self.timing_presentation(m)) {
            self.select(vec![p]);
        }
    }

    /// Adds a duration constraint on lane `lane` from time `from` to `to`, drawn at height `y`,
    /// and selects it. Returns the constraint.
    pub fn add_timing_duration(&mut self, lane: Id, from: f32, to: f32, y: f32) -> Option<Id> {
        let diagram = self.active_timing()?;
        let constraint = self.change("edit.create", |tx| {
            timing::add_duration(tx, diagram, lane, from, to, y, NEW_DURATION)
        })?;
        self.select(self.timing_presentation(constraint).into_iter().collect());
        Some(constraint)
    }

    /// Adds a time constraint on lane `lane` at time `at` and selects it. Returns the
    /// constraint.
    pub fn add_timing_time(&mut self, lane: Id, at: f32) -> Option<Id> {
        let diagram = self.active_timing()?;
        let constraint = self.change("edit.create", |tx| {
            timing::add_time_constraint(tx, diagram, lane, at, NEW_TIME)
        })?;
        self.select(self.timing_presentation(constraint).into_iter().collect());
        Some(constraint)
    }

    /// Puts `lifeline` into state `state` from `tick` on, or without a state removes the
    /// change at `tick`.
    pub fn set_timing_state(
        &mut self,
        lifeline: Id,
        tick: u32,
        state: Option<u32>,
        continuous: bool,
    ) {
        self.change("edit.properties", |tx| match state {
            Some(state) => timing::set_state(tx, lifeline, tick, state, continuous),
            None => timing::set_timing(tx, lifeline, |t| t.clear(tick)),
        });
    }

    /// Gives `lifeline` the states `names`, top to bottom.
    pub fn set_timing_states(&mut self, lifeline: Id, names: Vec<String>) {
        let unchanged =
            timing::lifeline_timing(self.doc.model(), lifeline).is_some_and(|t| t.states == names);
        if !unchanged {
            self.change("edit.properties", |tx| timing::set_states(tx, lifeline, names));
        }
    }

    /// Inserts a tick before tick `index` of `diagram` (at the end past the last), or with
    /// `remove` removes tick `index`. An axis numbered 0, 1, 2, … stays numbered so.
    pub fn edit_tick(&mut self, diagram: Id, index: usize, remove: bool) {
        let Some(props) = timing::props(self.doc.model(), diagram) else { return };
        let max = umlcraft_model::timing::MAX_TICKS;
        // `timing::insert_tick` leaves a full axis as it is: say so instead.
        if !remove && props.ticks.len() >= max {
            self.message = Some(t!("status.axis_full", max = max).to_string());
            return;
        }
        let numbered = numbered(&props.ticks);
        self.change("edit.properties", |tx| {
            if remove {
                timing::remove_tick(tx, diagram, index)?;
            } else {
                timing::insert_tick(tx, diagram, index, "")?;
            }
            if numbered {
                timing::set_props(tx, diagram, |p| {
                    for (i, tick) in p.ticks.iter_mut().enumerate() {
                        tick.label = i.to_string();
                    }
                })?;
            }
            Ok(())
        });
    }

    /// Gives the axis of `diagram` the tick labels `labels`; the ticks keep their widths, new
    /// ones get the usual one. Changes and times past the last tick stay, but are not drawn.
    pub fn set_tick_labels(&mut self, diagram: Id, labels: Vec<String>) {
        let Some(props) = timing::props(self.doc.model(), diagram) else { return };
        let ticks: Vec<Tick> = labels
            .into_iter()
            .enumerate()
            .map(|(i, label)| Tick {
                label,
                width: props.ticks.get(i).map_or(UNIT_WIDTH, |t| t.width),
            })
            .collect();
        if ticks != props.ticks {
            self.change("edit.properties", |tx| {
                timing::set_props(tx, diagram, |p| p.ticks = ticks)
            });
        }
    }

    /// Sets the unit of the axis of `diagram` and whether it is shown.
    pub fn set_timing_unit(&mut self, diagram: Id, unit: Option<String>, visible: Option<bool>) {
        self.change("edit.properties", |tx| {
            timing::set_props(tx, diagram, |p| {
                if let Some(unit) = unit {
                    p.unit = unit;
                }
                if let Some(visible) = visible {
                    p.unit_visible = visible;
                }
            })
        });
    }

    /// When the message `message` on the active timing diagram is sent and received.
    pub fn timing_message_times(&self, message: Id) -> Option<(f32, f32)> {
        let view = self.doc.model().view(self.active_timing()?)?;
        view.presentations_of(message).find_map(|p| match p.shape {
            Shape::TimingMessage { send, receive, .. } => Some((send, receive)),
            _ => None,
        })
    }

    /// Sets when the message `message` on the active timing diagram is sent or received.
    pub fn set_timing_message_times(
        &mut self,
        message: Id,
        send: Option<f32>,
        receive: Option<f32>,
    ) {
        let Some(diagram) = self.active_timing() else { return };
        let Some((s, r)) = self.timing_message_times(message) else { return };
        if send.is_none_or(|v| v == s) && receive.is_none_or(|v| v == r) {
            return;
        }
        let Some(p) = self.timing_presentation(message) else { return };
        self.change("edit.move", |tx| timing::set_message_times(tx, diagram, p, send, receive));
    }

    /// Moves what is selected on the active timing diagram by (`dx`, `dy`) as one undo step:
    /// lanes up or down into another place, messages along the axis, duration constraints
    /// along it and up and down, time constraints' labels anywhere, notes anywhere.
    pub fn move_timing(&mut self, presentations: &[Id], dx: f32, dy: f32) {
        let Some(diagram) = self.active_timing() else { return };
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let model = self.doc.model();
        let Some(view) = model.view(diagram) else { return };
        let mut nodes: Vec<(Id, Rect)> = Vec::new();
        let mut shifted: Vec<Id> = Vec::new();
        for p in presentations.iter().filter_map(|&p| view.get(p)) {
            match &p.shape {
                Shape::TimingMessage { .. }
                | Shape::TimingSpan { .. }
                | Shape::TimingMark { .. } => {
                    shifted.push(p.id);
                }
                _ => {
                    let Some(bounds) = p.bounds() else { continue };
                    let lane = p
                        .element
                        .and_then(|e| model.get(e))
                        .is_some_and(|e| matches!(e.kind(), ElementKind::Lifeline(_)));
                    let dx = if lane { 0.0 } else { dx };
                    nodes.push((p.id, bounds.translate(dx, dy)));
                }
            }
        }
        if nodes.is_empty() && shifted.is_empty() {
            return;
        }
        let label = t!("edit.move").to_string();
        let measure = &*self.measure;
        let result = edit::apply(&mut self.doc, label, measure, |tx| {
            for &p in &shifted {
                timing::drag(tx, diagram, p, dx, dy, measure)?;
            }
            if nodes.is_empty() { Ok(()) } else { edit::set_node_bounds(tx, diagram, &nodes) }
        });
        self.report(result);
    }
}

#[cfg(test)]
mod tests {
    use umlcraft_model::{Document, MessageSort, Model, Shape};
    use umlcraft_notation::palette::{EdgeTool, NodeTool};
    use umlcraft_notation::scene::{self, ApproxMeasure, Figure};
    use umlcraft_notation::timing::{self, Layout};

    use super::{parse_ticks, parse_time, ticks_text};
    use crate::workspace::{NewItem, Workspace};
    use umlcraft_model::{DiagramKind, ElementKind, Id, Point};

    /// A workspace with a new timing diagram open, made as the "New diagram" menu makes it.
    fn workspace() -> (Workspace, Id) {
        let mut ws = Workspace::new(Document::new(Model::new("m")), None);
        let root = ws.doc.model().root();
        let diagram = ws.add_item(root, NewItem::Diagram(DiagramKind::Timing)).unwrap();
        assert_eq!(ws.active_timing(), Some(diagram));
        (ws, diagram)
    }

    fn lanes(ws: &Workspace, diagram: Id) -> Vec<(Id, Id)> {
        let view = ws.doc.model().view(diagram).unwrap();
        timing::lanes(ws.doc.model(), view).iter().map(|(p, l)| (p.id, *l)).collect()
    }

    #[test]
    fn a_new_timing_diagram_belongs_to_an_interaction_and_has_an_axis() {
        let (ws, diagram) = workspace();
        let model = ws.doc.model();
        let owner = model.get(diagram).and_then(|d| d.owner()).unwrap();
        assert!(matches!(model.get(owner).unwrap().kind(), ElementKind::Interaction));
        assert_eq!(timing::props(model, diagram).unwrap().ticks.len(), 10);
    }

    #[test]
    fn lanes_states_messages_and_constraints_from_the_canvas() {
        let (mut ws, diagram) = workspace();
        let user = ws.create_node(NodeTool::Lifeline, Point::new(300.0, 300.0)).unwrap();
        let door = ws.create_node(NodeTool::Lifeline, Point::new(10.0, 10.0)).unwrap();
        assert_eq!(ws.doc.model().get(user).unwrap().name(), "Lifeline1");
        let lanes = lanes(&ws, diagram);
        assert_eq!(lanes.iter().map(|l| l.1).collect::<Vec<_>>(), [user, door]);
        let (a, b) = (lanes[0].0, lanes[1].0);
        ws.set_timing_states(user, vec!["Idle".into(), "Busy".into()]);
        ws.set_timing_states(door, vec!["Closed".into(), "Open".into()]);
        ws.set_timing_state(user, 0, Some(0), false);
        ws.set_timing_state(user, 3, Some(1), false);
        ws.set_timing_state(door, 0, Some(0), false);
        ws.set_timing_state(door, 4, Some(1), true);
        let changes = &timing::lifeline_timing(ws.doc.model(), user).unwrap().changes;
        assert_eq!(changes.iter().map(|c| (c.tick, c.state)).collect::<Vec<_>>(), [(0, 0), (3, 1)]);
        ws.connect_timing(EdgeTool::AsyncMessage, a, b, 3.0, 3.5);
        let message = ws.selected_element.unwrap();
        assert!(matches!(
            ws.doc.model().get(message).unwrap().kind(),
            ElementKind::Message(m) if m.sort == MessageSort::Asynchronous
        ));
        let layout = Layout::of(ws.doc.model(), diagram, &ApproxMeasure).unwrap();
        let y = layout.lanes[0].rect.bottom() - 5.0;
        let duration = ws.add_timing_duration(a, 1.0, 3.0, y).unwrap();
        ws.add_timing_time(b, 4.0).unwrap();
        let built = scene::build(ws.doc.model(), diagram, &Default::default(), &ApproxMeasure);
        assert!(built.nodes.iter().any(|n| matches!(n.figure, Figure::TimingSpan { .. })));
        assert!(built.nodes.iter().any(|n| matches!(n.figure, Figure::TimeTick { .. })));
        assert_eq!(built.edges.len(), 1);

        // Dragging moves times, not bounds.
        let span =
            ws.doc.model().view(diagram).unwrap().presentations_of(duration).next().unwrap().id;
        ws.move_nodes(&[span], 50.0, 0.0);
        let shape = ws.doc.model().view(diagram).unwrap().get(span).unwrap().shape.clone();
        assert!(matches!(shape, Shape::TimingSpan { from, to, .. } if from == 2.0 && to == 4.0));
        let edge = built.edges[0].id;
        ws.move_nodes(&[edge], -25.0, 40.0);
        assert_eq!(ws.timing_message_times(message), Some((2.5, 3.0)));
        ws.set_timing_message_times(message, None, Some(6.0));
        assert_eq!(ws.timing_message_times(message), Some((2.5, 6.0)));

        // A lane dragged above the other goes first.
        ws.move_nodes(&[b], 0.0, -120.0);
        assert_eq!(lanes_of(&ws, diagram), [door, user]);

        // Deleting a lifeline takes its lane, its messages and its constraints along.
        ws.select(vec![b]);
        ws.delete_selection();
        let view = ws.doc.model().view(diagram).unwrap();
        assert!(
            view.presentations().iter().all(|p| !matches!(
                p.shape,
                Shape::TimingMessage { .. } | Shape::TimingMark { .. }
            ))
        );
        assert!(!ws.doc.model().contains(message));
    }

    fn lanes_of(ws: &Workspace, diagram: Id) -> Vec<Id> {
        lanes(ws, diagram).into_iter().map(|l| l.1).collect()
    }

    #[test]
    fn removing_a_lane_from_the_diagram_removes_what_hangs_on_it() {
        let (mut ws, diagram) = workspace();
        ws.create_node(NodeTool::Lifeline, Point::new(0.0, 0.0)).unwrap();
        ws.create_node(NodeTool::Lifeline, Point::new(0.0, 0.0)).unwrap();
        let lanes = lanes(&ws, diagram);
        ws.connect_timing(EdgeTool::Message, lanes[0].0, lanes[1].0, 1.0, 2.0);
        ws.add_timing_time(lanes[1].0, 2.0).unwrap();
        ws.select(vec![lanes[1].0]);
        ws.remove_selection_from_diagram();
        let view = ws.doc.model().view(diagram).unwrap();
        assert_eq!(view.presentations().len(), 1, "only the first lane is left");
        // Shown again from the model tree.
        ws.show_element(lanes[1].1, Point::new(0.0, 0.0));
        assert_eq!(lanes_of(&ws, diagram), [lanes[0].1, lanes[1].1]);
        ws.show_element(lanes[1].1, Point::new(0.0, 0.0));
        assert!(ws.message.is_some(), "already shown");
    }

    #[test]
    fn ticks_are_inserted_removed_and_renamed() {
        let (mut ws, diagram) = workspace();
        ws.edit_tick(diagram, 2, false);
        let labels = |ws: &Workspace| {
            timing::props(ws.doc.model(), diagram)
                .unwrap()
                .ticks
                .iter()
                .map(|t| t.label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&ws).len(), 11);
        assert_eq!(labels(&ws)[10], "10", "numbered again");
        ws.edit_tick(diagram, 0, true);
        ws.edit_tick(diagram, 0, true);
        assert_eq!(labels(&ws), ["0", "1", "2", "3", "4", "5", "6", "7", "8"]);
        ws.set_tick_labels(diagram, parse_ticks("0, t, , t+1"));
        assert_eq!(labels(&ws), ["0", "t", "", "t+1"]);
        ws.edit_tick(diagram, 4, false);
        assert_eq!(labels(&ws), ["0", "t", "", "t+1", ""], "named ticks keep their names");
        ws.set_timing_unit(diagram, Some("ms".into()), Some(true));
        let props = timing::props(ws.doc.model(), diagram).unwrap();
        assert_eq!((props.unit.as_str(), props.unit_visible), ("ms", true));
    }

    /// A tick inserted into a full axis changes nothing, records no undo step and says why.
    #[test]
    fn a_full_axis_takes_no_tick() {
        let (mut ws, diagram) = workspace();
        let max = umlcraft_model::timing::MAX_TICKS;
        ws.set_tick_labels(diagram, (0..max).map(|i| i.to_string()).collect());
        let before = timing::props(ws.doc.model(), diagram).unwrap().ticks.clone();
        assert_eq!(before.len(), max);
        let depth = ws.doc.undo_depth();
        ws.message = None;
        ws.edit_tick(diagram, 3, false);
        assert_eq!(timing::props(ws.doc.model(), diagram).unwrap().ticks, before);
        assert_eq!(ws.doc.undo_depth(), depth, "no empty undo step");
        assert!(ws.message.is_some(), "a hint why nothing happened");
    }

    #[test]
    fn texts_of_the_panel() {
        assert_eq!(parse_ticks("0 1  2"), ["0", "1", "2"]);
        assert_eq!(parse_ticks("a b, c"), ["a b", "c"]);
        assert!(parse_ticks("  ").is_empty());
        let ticks = umlcraft_model::TimingProps::numbered(3).ticks;
        assert_eq!(parse_ticks(&ticks_text(&ticks)), ["0", "1", "2"]);
        assert_eq!(parse_time("2,5"), Some(2.5));
        assert_eq!(parse_time("-1"), None);
        assert_eq!(super::time_text(2.0), "2");
        assert_eq!(super::time_text(2.25), "2.25");
    }
}
