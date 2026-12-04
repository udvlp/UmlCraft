//! Timing diagrams: Astah gives each one a collaboration of its own with an interaction. The
//! interaction's constraints tagged `jude.uml.time_unit` are the ticks of the time axis, in
//! order; a lifeline's constraints tagged `jude.uml.state_condition` are its states, top to
//! bottom. A state invariant per lifeline and tick says which state the lifeline is in there,
//! drawn as a state line (`StateLinePresentation`) that hangs on the tick's
//! `TimeUnitPresentation`. Messages run between two state lines, at a ratio along each;
//! duration constraints span two ticks, time constraints mark a state invariant.

use umlcraft_model::timing::{MAX_TICKS, UNIT_WIDTH};
use umlcraft_model::{LifelineTiming, StateChange, Tick, TimingProps};

use super::*;

/// Astah's tag on the constraints that are a lifeline's states.
const STATE_TAG: &str = "jude.uml.state_condition";
/// Astah's tag on the constraints that are the ticks of the time axis.
const TICK_TAG: &str = "jude.uml.time_unit";
/// Astah's tag on a state invariant whose line slopes to the next state.
const CONTINUOUS_TAG: &str = "jude.uml.continuous";

/// Where Astah draws a new time constraint's label, from the state line.
const MARK_OFFSET: Point = Point::new(21.67, -33.07);

impl Importer<'_> {
    /// Whether the Astah constraint `c` is a state or a tick of a timing diagram rather than a
    /// constraint to show.
    pub(super) fn is_timing_constraint(&self, c: ObjId) -> bool {
        self.tag(c, STATE_TAG) == "true" || self.tag(c, TICK_TAG) == "true"
    }

    /// The interaction behind the timing diagram `diagram`.
    fn timing_source(&self, diagram: ObjId) -> Option<ObjId> {
        let collaboration = self.r.obj(diagram, "collaboration")?;
        self.r.list(collaboration, "interactions").first().copied()
    }

    /// The tick constraints of the interaction, left to right.
    fn ticks(&self, interaction: ObjId) -> Vec<ObjId> {
        let mut ticks: Vec<ObjId> = self
            .r
            .list(interaction, "constraint")
            .into_iter()
            .filter(|&c| self.tag(c, TICK_TAG) == "true")
            .collect();
        ticks.truncate(MAX_TICKS);
        ticks
    }

    /// Text of a constraint: its body, else its name.
    fn constraint_text(&self, c: ObjId) -> String {
        Some(self.r.text(c, "body")).filter(|b| !b.is_empty()).unwrap_or_else(|| self.r.name(c))
    }

    /// The tick a state line hangs on, by its `TimeUnitPresentation`.
    fn state_line_tick(&self, line: ObjId, ticks: &HashMap<ObjId, u32>) -> Option<u32> {
        self.r
            .list(line, "servers")
            .into_iter()
            .filter(|&s| self.r.class(s) == "TimeUnitPresentation")
            .find_map(|s| self.r.obj(s, "model").and_then(|m| ticks.get(&m).copied()))
    }

    /// The tick of a state invariant, from its state line.
    fn invariant_tick(&self, invariant: ObjId, ticks: &HashMap<ObjId, u32>) -> Option<u32> {
        self.r
            .list(invariant, "presentation")
            .into_iter()
            .filter(|&p| self.r.class(p) == "StateLinePresentation")
            .find_map(|p| self.state_line_tick(p, ticks))
    }

    /// The states of a classifier role and when it changes between them.
    fn lifeline_timing(&self, role: ObjId, ticks: &HashMap<ObjId, u32>) -> LifelineTiming {
        let r = self.r;
        let states: Vec<ObjId> = r
            .list(role, "constraint")
            .into_iter()
            .filter(|&c| self.tag(c, STATE_TAG) == "true")
            .collect();
        let mut timing = LifelineTiming {
            states: states.iter().map(|&s| self.constraint_text(s)).collect(),
            changes: Vec::new(),
        };
        let invariants = r.list(role, "coveredBy");
        let invariants = invariants.into_iter().filter(|&i| r.class(i) == "UStateInvariantImp");
        for (index, invariant) in invariants.enumerate() {
            let Some(state) = r
                .obj(invariant, "invariant")
                .and_then(|c| states.iter().position(|&s| s == c))
                .and_then(|s| u32::try_from(s).ok())
            else {
                continue;
            };
            // Astah lists a lifeline's invariants by tick; the state line says for sure.
            let Some(tick) =
                self.invariant_tick(invariant, ticks).or_else(|| u32::try_from(index).ok())
            else {
                continue;
            };
            let continuous = self.tag(invariant, CONTINUOUS_TAG) == "true";
            timing.changes.push(StateChange { tick, state, continuous });
        }
        timing.normalize();
        timing
    }

    /// Creates the interaction behind a timing diagram: a lifeline per classifier role with
    /// its states and timeline, the messages from left to right, and the duration and time
    /// constraints on the lifelines.
    pub(super) fn timing(&mut self, owner: Id, diagram: ObjId) -> Option<Id> {
        let r = self.r;
        let collaboration = r.obj(diagram, "collaboration")?;
        let source = self.timing_source(diagram)?;
        let data = ElementData::new(r.name(diagram), ElementKind::Interaction);
        let interaction = self.create(owner, data, Some(source))?;
        let ticks: HashMap<ObjId, u32> = self.ticks(source).into_iter().zip(0..).collect();

        let roles: Vec<ObjId> = r
            .list(collaboration, "ownedElementOwnership")
            .into_iter()
            .filter_map(|o| r.obj(o, "ownedElement"))
            .filter(|&o| r.class(o) == "UClassifierRoleImp")
            .collect();
        for &role in &roles {
            let represents = r.obj(role, "base").and_then(|b| self.classifier(b));
            let timing = self.lifeline_timing(role, &ticks);
            let kind = ElementKind::Lifeline(LifelineProps { represents, timing });
            let data = self.data(role, kind, &[]);
            self.create(interaction, data, Some(role));
        }

        // Astah lists the messages in the order they were drawn; the axis orders them.
        let mut messages = r.list(source, "message");
        let sent_at = |m: ObjId| {
            r.list(m, "presentation")
                .into_iter()
                .find_map(|p| r.points(p, "allPoints").first().map(|pt| pt.x))
                .unwrap_or(f32::MAX)
        };
        messages.sort_by(|&a, &b| sent_at(a).total_cmp(&sent_at(b)));
        for message in messages {
            self.message(interaction, message);
        }

        // Duration and time constraints belong to the lifeline they are drawn on.
        for &role in &roles {
            let Some(&lifeline) = self.ids.get(&role) else { continue };
            let owned: Vec<ObjId> = r
                .list(role, "ownedElementOwnership")
                .into_iter()
                .filter_map(|o| r.obj(o, "ownedElement"))
                .collect();
            for constraint in owned {
                self.timing_constraint(interaction, constraint, lifeline);
            }
        }
        Some(interaction)
    }

    /// A duration or time constraint on `lifeline`; a time constraint's state invariant tells
    /// its lifeline better.
    fn timing_constraint(&mut self, interaction: Id, constraint: ObjId, lifeline: Id) {
        let r = self.r;
        let kind = match r.class(constraint) {
            "UDurationConstraintImp" => ElementKind::DurationConstraint(DurationConstraintProps {
                from: lifeline,
                to: lifeline,
            }),
            "UTimeConstraintImp" => {
                let covered = r
                    .list(constraint, "constrainedElement")
                    .into_iter()
                    .flat_map(|i| r.list(i, "covereds"))
                    .find_map(|l| self.ids.get(&l).copied())
                    .filter(|id| {
                        matches!(
                            self.model.get(*id).map(|e| e.kind()),
                            Some(ElementKind::Lifeline(_))
                        )
                    });
                ElementKind::TimeConstraint(TimeConstraintProps {
                    message: covered.unwrap_or(lifeline),
                })
            }
            _ => {
                self.skip(constraint);
                return;
            }
        };
        let mut data = self.data(constraint, kind, &[]);
        let body = r.text(constraint, "body");
        if !body.is_empty() {
            data.name = body;
        }
        self.create(interaction, data, Some(constraint));
    }

    /// The time axis of a timing diagram: the ticks' labels, and their distances from the
    /// x of their `TimeUnitPresentation`s.
    pub(super) fn timing_props(&self, diagram: ObjId) -> TimingProps {
        let r = self.r;
        let ticks = self.timing_source(diagram).map(|s| self.ticks(s)).unwrap_or_default();
        let last =
            r.g.field(diagram, "unitWidth")
                .and_then(Value::as_i64)
                .and_then(|w| u16::try_from(w).ok())
                .filter(|&w| w > 0)
                .unwrap_or(UNIT_WIDTH);
        let xs: Vec<Option<f32>> = ticks.iter().map(|&t| self.tick_x(diagram, t)).collect();
        let ticks = ticks
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let width = match (xs[i], xs.get(i + 1).copied().flatten()) {
                    (Some(a), Some(b)) => (b - a).round().clamp(1.0, f32::from(u16::MAX)) as u16,
                    (_, None) if i + 1 == xs.len() => last,
                    _ => UNIT_WIDTH,
                };
                Tick { label: self.constraint_text(t), width }
            })
            .collect();
        TimingProps {
            ticks,
            unit: r.text(diagram, "unit"),
            unit_visible: r.g.bool_field(diagram, "unitVisible") == Some(true),
        }
    }

    /// The x of a tick on `diagram`, from its `TimeUnitPresentation` there.
    fn tick_x(&self, diagram: ObjId, tick: ObjId) -> Option<f32> {
        self.r
            .list(tick, "presentation")
            .into_iter()
            .filter(|&p| self.r.class(p) == "TimeUnitPresentation")
            .filter(|&p| self.r.obj(p, "diagram").is_none_or(|d| d == diagram))
            .find_map(|p| self.r.point_at(p, "location"))
            .map(|at| at.x)
    }

    /// Recreates a timing diagram: a lane per lifeline in Astah's order, then the messages,
    /// duration and time constraints, notes and their anchors. Astah's frame starts where
    /// UmlCraft's does, so nothing moves.
    pub(super) fn timing_presentations(&mut self, diagram: Id, object: ObjId) {
        let r = self.r;
        let sources = self.presentations_back_to_front(object);
        let ticks: HashMap<ObjId, u32> = self
            .timing_source(object)
            .map(|s| self.ticks(s))
            .unwrap_or_default()
            .into_iter()
            .zip(0..)
            .collect();
        let class = |p: ObjId| r.class(p);

        // Lanes, top to bottom.
        let mut lanes: Vec<(ObjId, Id, Rect)> = sources
            .iter()
            .filter(|&&p| class(p) == "LifelinePresentation")
            .filter_map(|&p| {
                let &lifeline = r.obj(p, "model").and_then(|m| self.ids.get(&m))?;
                let is_lifeline = matches!(
                    self.model.get(lifeline).map(|e| e.kind()),
                    Some(ElementKind::Lifeline(_))
                );
                Some((p, lifeline, self.rect(p).filter(|_| is_lifeline)?))
            })
            .collect();
        lanes.sort_by(|a, b| a.2.y.total_cmp(&b.2.y));
        let mut presentation_of: HashMap<ObjId, Id> = HashMap::new();
        let mut lane_of: HashMap<Id, Id> = HashMap::new();
        for (p, lifeline, bounds) in lanes {
            let mut style = self.fill(p);
            let role = r.obj(p, "model");
            // Astah colors the state lines; the lane keeps the color for them.
            style.stroke = self.ink(p, "line.color").or_else(|| {
                sources
                    .iter()
                    .filter(|&&s| class(s) == "StateLinePresentation")
                    .filter(|&&s| {
                        let invariant = r.obj(s, "model");
                        invariant.is_some_and(|i| {
                            r.list(i, "covereds").into_iter().any(|c| Some(c) == role)
                        })
                    })
                    .find_map(|&s| self.ink(s, "line.color"))
            });
            let presentation = Presentation {
                id: Id::generate(),
                element: Some(lifeline),
                shape: Shape::Node { bounds, regions: None },
                style,
            };
            if let Some(id) = self.insert(diagram, presentation, None) {
                presentation_of.insert(p, id);
                lane_of.entry(lifeline).or_insert(id);
            }
        }

        // Notes, free texts and lines.
        for &p in &sources {
            match class(p) {
                "TextPresentation" | "LinePresentation" => {
                    if let Some(presentation) = self.free_shape(p, Point::default()) {
                        self.insert(diagram, presentation, None);
                    }
                }
                "NotePresentation" => {
                    let Some((p, node)) = self.node(diagram, DiagramKind::Timing, p) else {
                        continue;
                    };
                    let presentation = Presentation {
                        id: Id::generate(),
                        element: node.element,
                        shape: Shape::Node { bounds: node.bounds, regions: node.regions },
                        style: node.style,
                    };
                    if let Some(id) = self.insert(diagram, presentation, None) {
                        presentation_of.insert(p, id);
                    }
                }
                _ => {}
            }
        }

        // The time where a message's end sits: its state line's tick and the ratio along it.
        let time = |this: &Self, line: Option<ObjId>, ratio: Option<f64>| -> Option<f32> {
            let tick = this.state_line_tick(line?, &ticks)?;
            let ratio = ratio.unwrap_or(0.5).clamp(0.0, 1.0) as f32;
            Some(tick as f32 + ratio)
        };
        let element_of =
            |this: &Self, p: ObjId| r.obj(p, "model").and_then(|m| this.ids.get(&m)).copied();
        for &p in &sources {
            let shape = match class(p) {
                "TimingMessagePresentation" => {
                    let Some(message) = element_of(self, p) else { continue };
                    let ends = match self.model.get(message).map(|e| e.kind()) {
                        Some(ElementKind::Message(m)) => Some((m.from, m.to)),
                        _ => None,
                    };
                    let servers = r.list(p, "servers");
                    let lanes = ends
                        .and_then(|(from, to)| Some((*lane_of.get(&from)?, *lane_of.get(&to)?)));
                    let send = time(self, servers.first().copied(), r.num(p, "sourceEndX"));
                    let receive = time(self, servers.get(1).copied(), r.num(p, "targetEndX"));
                    let (Some((source, target)), Some(send), Some(receive)) =
                        (lanes, send, receive)
                    else {
                        self.lost_presentations += 1;
                        continue;
                    };
                    (
                        message,
                        Shape::TimingMessage {
                            source,
                            target,
                            send,
                            receive,
                            labels: EdgeLabels::default(),
                        },
                    )
                }
                "TimingDurationConstraintPresentation" => {
                    let Some(constraint) = element_of(self, p) else { continue };
                    // The ticks it spans: those it hangs on, else those it constrains.
                    let mut spanned: Vec<u32> = r
                        .list(p, "servers")
                        .into_iter()
                        .filter_map(|s| r.obj(s, "model").and_then(|m| ticks.get(&m).copied()))
                        .collect();
                    if spanned.len() != 2
                        && let Some(model) = r.obj(p, "model")
                    {
                        spanned = r
                            .list(model, "constrainedElement")
                            .into_iter()
                            .filter_map(|t| ticks.get(&t).copied())
                            .collect();
                    }
                    let y = r
                        .points(p, "allPoints")
                        .into_iter()
                        .chain(r.points(p, "points"))
                        .next()
                        .map(|pt| pt.y);
                    let (&[a, b], Some(y)) = (&spanned[..], y) else {
                        self.lost_presentations += 1;
                        continue;
                    };
                    let (from, to) = (a.min(b) as f32, a.max(b) as f32);
                    (constraint, Shape::TimingSpan { from, to, y })
                }
                "TimingTimeConstraintPresentation" => {
                    let Some(constraint) = element_of(self, p) else { continue };
                    let line = r
                        .list(p, "servers")
                        .into_iter()
                        .find(|&s| class(s) == "StateLinePresentation");
                    let at = line.and_then(|l| self.state_line_tick(l, &ticks));
                    let lifeline = match self.model.get(constraint).map(|e| e.kind()) {
                        Some(ElementKind::TimeConstraint(t)) => Some(t.message),
                        _ => None,
                    };
                    let lane = lifeline.and_then(|l| lane_of.get(&l).copied());
                    let (Some(lane), Some(at)) = (lane, at) else {
                        self.lost_presentations += 1;
                        continue;
                    };
                    let offset = r.point_at(p, "localMovement").filter(|o| *o != Point::default());
                    (
                        constraint,
                        Shape::TimingMark {
                            lane,
                            at: at as f32,
                            offset: offset.unwrap_or(MARK_OFFSET),
                        },
                    )
                }
                _ => continue,
            };
            let (element, shape) = shape;
            let presentation = Presentation {
                id: Id::generate(),
                element: Some(element),
                shape,
                style: Style { stroke: self.ink(p, "line.color"), ..Style::default() },
            };
            self.insert(diagram, presentation, None);
        }

        for &p in &sources {
            if class(p) == "NoteAnchorPresentation" {
                self.edge(diagram, p, &presentation_of, Point::default());
            }
        }
    }
}
