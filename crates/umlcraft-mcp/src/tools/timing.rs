//! Timing diagrams: one lane per lifeline below the other, each with the states its lifeline
//! can be in and a line through them along a time axis of ticks. Lanes lay themselves out,
//! and messages and constraints are placed by times in ticks, not by coordinates, so
//! `create_element`, `connect`, `update_element` and `get_diagram` take their own path here.

use super::*;
use umlcraft_model::{LifelineTiming, StateChange, Tick, TimingProps};
use umlcraft_notation::timing;

/// The axis settings of a timing diagram, which `create_diagram` and `update_element` take.
const AXIS_KEYS: [&str; 3] = ["ticks", "unit", "show_unit"];

/// What `update_element` changes of a message or constraint drawn on a timing diagram.
const TIME_KEYS: [&str; 6] = ["send", "receive", "from", "to", "at", "y"];

/// Writes `ticks`, `unit` and `show_unit` into a timing diagram's `kind`. New tick labels
/// keep the widths of the ticks they replace.
pub(super) fn set_axis(kind: &mut ElementKind, args: &Value) -> Result<(), String> {
    let Some(key) = AXIS_KEYS.into_iter().find(|k| args.get(k).is_some()) else { return Ok(()) };
    let axis = match kind {
        ElementKind::Diagram(p) if p.diagram == DiagramKind::Timing => &mut p.timing,
        _ => return Err(format!("only timing diagrams take `{key}`")),
    };
    if let Some(ticks) = args.get("ticks") {
        let labels = tick_labels(ticks)?;
        let old = std::mem::take(&mut axis.ticks);
        axis.ticks = labels
            .into_iter()
            .enumerate()
            .map(|(i, label)| Tick {
                width: old.get(i).map_or(Tick::new("").width, |t| t.width),
                label,
            })
            .collect();
    }
    if let Some(unit) = args.get("unit") {
        axis.unit = unit.as_str().ok_or("`unit` is text, e.g. `ms`")?.trim().to_owned();
    }
    if let Some(on) = bool_arg(args, "show_unit")? {
        axis.unit_visible = on;
    }
    Ok(())
}

/// The labels `ticks` gives: a list of labels, or a count of ticks numbered from 0.
fn tick_labels(ticks: &Value) -> Result<Vec<String>, String> {
    let max = umlcraft_model::timing::MAX_TICKS;
    let wrong =
        || format!("`ticks` is a list of 1 to {max} labels, or a number of ticks from 1 to {max}");
    let labels: Vec<String> = match ticks {
        Value::Number(n) => {
            let n = n.as_u64().filter(|&n| (1..=max as u64).contains(&n)).ok_or_else(wrong)?;
            return Ok(TimingProps::numbered(n as usize)
                .ticks
                .into_iter()
                .map(|t| t.label)
                .collect());
        }
        Value::Array(items) => items
            .iter()
            .map(|v| match v {
                Value::String(s) => Ok(s.trim().to_owned()),
                Value::Number(n) => Ok(n.to_string()),
                _ => Err(format!("a tick's label is text or a number, not {v}")),
            })
            .collect::<Result<_, _>>()?,
        _ => return Err(wrong()),
    };
    if labels.is_empty() || labels.len() > max {
        return Err(wrong());
    }
    Ok(labels)
}

/// The states `args` gives as `states`: names, none empty, none twice.
fn states_arg(args: &Value) -> Result<Option<Vec<String>>, String> {
    let Some(value) = args.get("states") else { return Ok(None) };
    let items = value.as_array().ok_or("`states` is a list of names")?;
    let mut names: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let name = item.as_str().ok_or("`states` is a list of names")?.trim().to_owned();
        if name.is_empty() {
            return Err("a state needs a name".into());
        }
        if names.contains(&name) {
            return Err(format!("the state `{name}` is listed twice"));
        }
        names.push(name);
    }
    Ok(Some(names))
}

/// The changes `args` gives as `timeline`, with each state by name or index among `states`;
/// ticks below `ticks` (the most ticks of the axes the lifeline is drawn on), if known.
fn timeline_arg(
    args: &Value,
    states: &[String],
    ticks: Option<usize>,
) -> Result<Option<Vec<StateChange>>, String> {
    let Some(value) = args.get("timeline") else { return Ok(None) };
    let items = value.as_array().ok_or("`timeline` is a list of {tick, state, continuous}")?;
    let last = umlcraft_model::timing::MAX_TICKS - 1;
    let mut changes = Vec::with_capacity(items.len());
    for item in items {
        let tick = item
            .get("tick")
            .and_then(Value::as_u64)
            .and_then(|t| u32::try_from(t).ok())
            .filter(|&t| t as usize <= last)
            .ok_or_else(|| {
                format!("each change of `timeline` has a `tick`, a whole number from 0 to {last}")
            })?;
        if let Some(n) = ticks.filter(|&n| tick as usize >= n) {
            return Err(format!(
                "tick {tick} is past the axis, which has {n} ticks (0 to {}); `ticks` on the \
                 diagram gives it more",
                n.saturating_sub(1)
            ));
        }
        let listed = || {
            if states.is_empty() {
                "the lifeline has no states yet; give `states` first".to_owned()
            } else {
                format!("its states are {}", states.join(", "))
            }
        };
        let state = match item.get("state") {
            Some(Value::String(name)) => {
                let name = name.trim();
                states
                    .iter()
                    .position(|s| s == name)
                    .ok_or_else(|| format!("the lifeline has no state `{name}`; {}", listed()))?
            }
            Some(Value::Number(n)) => n
                .as_u64()
                .map(|i| i as usize)
                .filter(|&i| i < states.len())
                .ok_or_else(|| format!("state {n} is no index of a state; {}", listed()))?,
            _ => return Err("each change of `timeline` has a `state`, a name or an index".into()),
        };
        let continuous = bool_arg(item, "continuous")?.unwrap_or(false);
        changes.push(StateChange { tick, state: state as u32, continuous });
    }
    Ok(Some(changes))
}

/// The most ticks of the timing diagrams `lifeline` has a lane on, if any.
fn ticks_of(model: &Model, lifeline: Id) -> Option<usize> {
    model
        .views()
        .filter(|&(_, v)| v.presentations_of(lifeline).next().is_some())
        .filter_map(|(d, _)| timing::props(model, d))
        .map(|p| p.ticks.len())
        .max()
}

/// The lane on `diagram` that `id` names: a lifeline or its lane.
fn lane(model: &Model, diagram: Id, id: Id) -> Result<Id, String> {
    let view = model.view(diagram).ok_or("not a diagram")?;
    let presentation = on_diagram(model, diagram, id)?;
    timing::lanes(model, view)
        .iter()
        .find(|(p, _)| p.id == presentation)
        .map(|(p, _)| p.id)
        .ok_or_else(|| format!("{id} is no lifeline of this timing diagram"))
}

/// A time in ticks from `args`, between 0 and the end of the axis.
fn time(args: &Value, key: &str, ticks: usize) -> Result<Option<f32>, String> {
    let Some(t) = opt_num(args, key) else { return Ok(None) };
    if !t.is_finite() || t < 0.0 || t > ticks as f32 {
        return Err(format!(
            "`{key}` is a time in ticks from 0 to {ticks} (the end of the axis), e.g. 2.5 for \
             halfway between the third tick and the fourth"
        ));
    }
    Ok(Some(t))
}

fn axis_len(model: &Model, diagram: Id) -> usize {
    timing::props(model, diagram).map_or(0, |p| p.ticks.len())
}

/// `create_element` with tool `lifeline` on a timing diagram: a lifeline `name` (standing for
/// `classifier`) in a new lane below the others, with its `states` and `timeline`.
pub(super) fn create_lifeline(host: &mut dyn Host, diagram: Id, args: &Value) -> Outcome {
    if let Some(key) = ["x", "y", "on"].into_iter().find(|k| args.get(k).is_some()) {
        return Err(format!(
            "the lanes of a timing diagram lay themselves out, one below the other; no `{key}`"
        ));
    }
    let model = host.document().model();
    let represents = uml::classifier(model, args)?.flatten();
    let name = match opt_str(args, "name") {
        Some(name) => name.trim().to_owned(),
        // `: Type` alone reads well; a lifeline of no type needs a name.
        None if represents.is_some() => String::new(),
        None => {
            let view = model.view(diagram).ok_or("not a diagram")?;
            format!("Lifeline{}", timing::lanes(model, view).len() + 1)
        }
    };
    let states = states_arg(args)?;
    let timeline =
        timeline_arg(args, states.as_deref().unwrap_or_default(), Some(axis_len(model, diagram)))?;
    let (lifeline, lane) = change(host, "create_element", |tx| {
        let (lifeline, lane) = timing::add_lifeline(tx, diagram, &name, represents)?;
        if let Some(states) = &states {
            timing::set_states(tx, lifeline, states.clone())?;
        }
        if let Some(changes) = &timeline {
            timing::set_timing(tx, lifeline, |t| t.changes = changes.clone())?;
        }
        Ok((lifeline, lane))
    })?;
    host.show_diagram(diagram);
    let model = host.document().model();
    let mut reply = json!({
        "element": lifeline,
        "presentation": lane,
        "kind": kind_name(model, lifeline),
        "name": timing::lifeline_text(model, lifeline),
    });
    if let Some(t) = timing::lifeline_timing(model, lifeline) {
        lane_timing(t, &mut reply);
    }
    Ok(Reply::json(reply))
}

/// `connect` on a timing diagram: a message from lane `source` to lane `target`, sent at
/// `send` and received at `receive`; a duration constraint on lane `source` from `from` to
/// `to`, drawn at height `y`; a time constraint on lane `source` at `at`.
pub(super) fn connect(host: &mut dyn Host, diagram: Id, tool: EdgeTool, args: &Value) -> Outcome {
    let model = host.document().model();
    let source = lane(model, diagram, id_arg(args, "source")?)?;
    let ticks = axis_len(model, diagram);
    let name = opt_str(args, "name").map(str::trim).unwrap_or_default().to_owned();
    let misplaced = |keys: &[&'static str]| keys.iter().copied().find(|k| args.get(k).is_some());
    let (element, presentation) = match tool {
        EdgeTool::Message | EdgeTool::AsyncMessage | EdgeTool::Reply => {
            if let Some(key) = misplaced(&["from", "to", "at", "y"]) {
                return Err(format!(
                    "a message on a timing diagram takes `send` and `receive`, not `{key}`"
                ));
            }
            let target = match opt_id(args, "target")? {
                Some(t) => lane(model, diagram, t)?,
                None => return Err("`target` is missing".into()),
            };
            let (send, receive) = match (time(args, "send", ticks)?, time(args, "receive", ticks)?)
            {
                (Some(s), Some(r)) => (s, r),
                (Some(s), None) => (s, (s + 0.5).min(ticks as f32)),
                (None, Some(r)) => ((r - 0.5).max(0.0), r),
                (None, None) => {
                    let s = next_send(model, diagram).min(ticks as f32);
                    (s, (s + 0.5).min(ticks as f32))
                }
            };
            if receive < send {
                return Err(format!(
                    "a message is received after it is sent, not at {receive} before {send}"
                ));
            }
            let sort = tool.message_sort().unwrap_or(MessageSort::Synchronous);
            change(host, "connect", |tx| {
                let message =
                    timing::connect(tx, diagram, source, target, send, receive, sort, "")?;
                if !name.is_empty() {
                    if sort == MessageSort::Reply {
                        tx.rename(message, name.clone())?;
                    } else {
                        set_call(tx, message, &name)?;
                    }
                }
                Ok((message, presentation_of(tx.model(), diagram, message)))
            })?
        }
        EdgeTool::DurationConstraint => {
            if let Some(key) = misplaced(&["target", "send", "receive", "at"]) {
                return Err(format!(
                    "a duration constraint on a timing diagram takes the lifeline `source`, `from`, `to` and `y`, not `{key}`"
                ));
            }
            let (Some(from), Some(to)) = (time(args, "from", ticks)?, time(args, "to", ticks)?)
            else {
                return Err("a duration constraint needs `from` and `to`, times in ticks".into());
            };
            let y = match opt_num(args, "y") {
                Some(y) => y,
                None => {
                    let (doc, measure) = host.parts();
                    let layout = timing::Layout::of(doc.model(), diagram, measure);
                    layout
                        .and_then(|l| {
                            l.lane(source).map(|l| l.rect.bottom() - timing::SPAN_BAR / 2.0)
                        })
                        .unwrap_or(0.0)
                }
            };
            let text = unbraced(&name);
            change(host, "connect", |tx| {
                let c = timing::add_duration(tx, diagram, source, from, to, y, &text)?;
                Ok((c, presentation_of(tx.model(), diagram, c)))
            })?
        }
        EdgeTool::TimeConstraint => {
            if let Some(key) = misplaced(&["target", "send", "receive", "from", "to", "y"]) {
                return Err(format!(
                    "a time constraint on a timing diagram takes the lifeline `source` and `at`, not `{key}`"
                ));
            }
            let at =
                time(args, "at", ticks)?.ok_or("a time constraint needs `at`, a time in ticks")?;
            let text = unbraced(&name);
            change(host, "connect", |tx| {
                let c = timing::add_time_constraint(tx, diagram, source, at, &text)?;
                Ok((c, presentation_of(tx.model(), diagram, c)))
            })?
        }
        _ => return Err(format!("a timing diagram has no tool `{}` for `connect`", tool.key())),
    };
    host.show_diagram(diagram);
    let model = host.document().model();
    let mut reply = json!({
        "presentation": presentation,
        "element": element,
        "kind": kind_name(model, element),
    });
    if let Some(p) = model.view(diagram).and_then(|v| v.get(presentation)) {
        times(p, &mut reply);
    }
    Ok(Reply::json(reply))
}

/// When a message drawn without times is sent: the next whole tick after the last message
/// received, else tick 1.
fn next_send(model: &Model, diagram: Id) -> f32 {
    let last = model.view(diagram).into_iter().flat_map(|v| v.presentations()).filter_map(|p| {
        match p.shape {
            Shape::TimingMessage { send, receive, .. } => Some(send.max(receive)),
            _ => None,
        }
    });
    last.reduce(f32::max).map_or(1.0, |t| t.floor() + 1.0)
}

fn presentation_of(model: &Model, diagram: Id, element: Id) -> Id {
    model
        .view(diagram)
        .and_then(|v| v.presentations_of(element).next().map(|p| p.id))
        .unwrap_or(element)
}

/// What `update_element` changes on a lifeline's states, or on the times of a message or
/// constraint drawn on timing diagrams.
pub(super) struct Changes {
    lifeline: Option<LaneChange>,
    shapes: Vec<(Id, Id, Shape)>,
}

/// New states and a new timeline of a lifeline.
struct LaneChange {
    lifeline: Id,
    states: Option<Vec<String>>,
    timeline: Option<Vec<StateChange>>,
}

impl Changes {
    /// `states` and `timeline` of a lifeline; `send`, `receive`, `from`, `to`, `at` and `y`
    /// of a message or constraint on timing diagrams (on each one showing it).
    pub(super) fn parse(
        model: &Model,
        id: Id,
        kind: &ElementKind,
        args: &Value,
    ) -> Result<Option<Self>, String> {
        let mut changes = Self { lifeline: None, shapes: Vec::new() };
        if args.get("states").is_some() || args.get("timeline").is_some() {
            if !matches!(kind, ElementKind::Lifeline(_)) {
                let key = if args.get("states").is_some() { "states" } else { "timeline" };
                return Err(format!("only lifelines take `{key}`, not a {}", kind.type_name()));
            }
            let states = states_arg(args)?;
            let current = timing::lifeline_timing(model, id).map(|t| t.states.clone());
            let names = states.clone().or(current).unwrap_or_default();
            let timeline = timeline_arg(args, &names, ticks_of(model, id))?;
            changes.lifeline = Some(LaneChange { lifeline: id, states, timeline });
        }
        if let Some(key) = TIME_KEYS.into_iter().find(|k| args.get(k).is_some()) {
            let drawn: Vec<(Id, &umlcraft_model::Presentation)> = model
                .views()
                .filter(|&(d, _)| model.diagram_kind(d) == Some(DiagramKind::Timing))
                .flat_map(|(d, v)| v.presentations_of(id).map(move |p| (d, p)))
                .collect();
            if drawn.is_empty() {
                return Err(format!(
                    "only messages and constraints drawn on a timing diagram take `{key}`"
                ));
            }
            for (diagram, p) in drawn {
                let ticks = axis_len(model, diagram);
                let mut shape = p.shape.clone();
                let allowed: &[&str] = match &mut shape {
                    Shape::TimingMessage { send, receive, .. } => {
                        if let Some(t) = time(args, "send", ticks)? {
                            *send = t;
                        }
                        if let Some(t) = time(args, "receive", ticks)? {
                            *receive = t;
                        }
                        if *receive < *send {
                            return Err(format!(
                                "a message is received after it is sent, not at {receive} before {send}"
                            ));
                        }
                        &["send", "receive"]
                    }
                    Shape::TimingSpan { from, to, y } => {
                        if let Some(t) = time(args, "from", ticks)? {
                            *from = t;
                        }
                        if let Some(t) = time(args, "to", ticks)? {
                            *to = t;
                        }
                        (*from, *to) = (from.min(*to), from.max(*to));
                        if let Some(v) = opt_num(args, "y") {
                            *y = v;
                        }
                        &["from", "to", "y"]
                    }
                    Shape::TimingMark { at, .. } => {
                        if let Some(t) = time(args, "at", ticks)? {
                            *at = t;
                        }
                        &["at"]
                    }
                    _ => &[],
                };
                if let Some(key) =
                    TIME_KEYS.into_iter().find(|k| args.get(k).is_some() && !allowed.contains(k))
                {
                    let what = kind.type_name();
                    return Err(if allowed.is_empty() {
                        format!("a {what} has no `{key}`")
                    } else {
                        format!("a {what} on a timing diagram takes {}, not `{key}`", list(allowed))
                    });
                }
                changes.shapes.push((diagram, p.id, shape));
            }
        }
        Ok((changes.lifeline.is_some() || !changes.shapes.is_empty()).then_some(changes))
    }

    pub(super) fn apply(&self, tx: &mut Tx<'_>) -> Result<(), ModelError> {
        if let Some(LaneChange { lifeline, states, timeline }) = &self.lifeline {
            if let Some(states) = states {
                timing::set_states(tx, *lifeline, states.clone())?;
            }
            if let Some(changes) = timeline {
                timing::set_timing(tx, *lifeline, |t| t.changes = changes.clone())?;
            }
        }
        for (diagram, presentation, shape) in &self.shapes {
            tx.update_presentation(*diagram, *presentation, |p| p.shape = shape.clone())?;
        }
        Ok(())
    }
}

fn list(keys: &[&str]) -> String {
    keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", ")
}

/// Whether presentation `id` is a message or constraint drawn on a timing diagram, which
/// `update_element` changes through its element.
pub(super) fn is_timed(model: &Model, id: Id) -> Option<Id> {
    model.views().find_map(|(_, v)| {
        let p = v.get(id)?;
        matches!(
            p.shape,
            Shape::TimingMessage { .. } | Shape::TimingSpan { .. } | Shape::TimingMark { .. }
        )
        .then_some(p.element)
        .flatten()
    })
}

/// The states and changes of a lane, as `get_diagram` and `create_element` give them.
fn lane_timing(t: &LifelineTiming, out: &mut Value) {
    out["states"] = json!(t.states);
    let changes: Vec<Value> = t
        .changes
        .iter()
        .map(|c| {
            let mut change = json!({
                "tick": c.tick,
                "state": t.states.get(c.state as usize).map_or("", String::as_str),
            });
            if c.continuous {
                change["continuous"] = json!(true);
            }
            change
        })
        .collect();
    out["timeline"] = json!(changes);
}

/// What `update_element` replies beyond the summary of a lifeline (its states and timeline)
/// or of a message or constraint (its times on the first timing diagram showing it).
pub(super) fn describe_element(model: &Model, id: Id, out: &mut Value) {
    if let Some(t) = timing::lifeline_timing(model, id) {
        lane_timing(t, out);
        return;
    }
    let timed = model
        .views()
        .filter(|&(d, _)| model.diagram_kind(d) == Some(DiagramKind::Timing))
        .find_map(|(_, v)| v.presentations_of(id).next());
    if let Some(p) = timed {
        times(p, out);
    }
}

/// The times of a message or constraint presentation, into `out`.
pub(super) fn times(p: &umlcraft_model::Presentation, out: &mut Value) {
    match p.shape {
        Shape::TimingMessage { send, receive, .. } => {
            out["send"] = json!(send);
            out["receive"] = json!(receive);
        }
        Shape::TimingSpan { from, to, y } => {
            out["from"] = json!(from);
            out["to"] = json!(to);
            out["y"] = json!(y);
        }
        Shape::TimingMark { at, .. } => out["at"] = json!(at),
        _ => {}
    }
}

/// What `get_diagram` adds for a timing diagram: the axis, the lanes with their states and
/// timelines, the messages and the constraints.
pub(super) fn describe(model: &Model, diagram: Id, scene: &scene::Scene, reply: &mut Value) {
    let Some(view) = model.view(diagram) else { return };
    if let Some(p) = timing::props(model, diagram) {
        reply["ticks"] = json!(p.ticks.iter().map(|t| t.label.as_str()).collect::<Vec<_>>());
        reply["unit"] = json!(p.unit);
        reply["show_unit"] = json!(p.unit_visible);
    }
    let lanes = timing::lanes(model, view);
    let lifeline_of = |lane: Id| lanes.iter().find(|(p, _)| p.id == lane).map(|&(_, l)| l);
    let lane_values: Vec<Value> = lanes
        .iter()
        .map(|&(p, lifeline)| {
            let mut lane = json!({
                "presentation": p.id,
                "lifeline": lifeline,
                "name": timing::lifeline_text(model, lifeline),
            });
            lane_timing(
                timing::lifeline_timing(model, lifeline).unwrap_or(&LifelineTiming::default()),
                &mut lane,
            );
            lane
        })
        .collect();
    let mut messages = Vec::new();
    let mut constraints = Vec::new();
    for p in view.presentations() {
        let element = p.element.and_then(|e| model.get(e));
        let name = element.map_or("", |e| e.name());
        match p.shape {
            Shape::TimingMessage { source, target, .. } => {
                let sort = match element.map(|e| e.kind()) {
                    Some(ElementKind::Message(m)) => m.sort,
                    _ => MessageSort::Synchronous,
                };
                let mut m = json!({
                    "presentation": p.id,
                    "element": p.element,
                    "sort": SORTS.iter().find(|(_, s)| *s == sort).map_or("", |(n, _)| n),
                    // As drawn: `[guard] name(arguments)`, parentheses only with arguments.
                    "name": scene
                        .edge(p.id)
                        .and_then(|e| e.labels.first())
                        .map_or("", |l| l.text.as_str()),
                    "from": lifeline_of(source),
                    "to": lifeline_of(target),
                });
                times(p, &mut m);
                messages.push(m);
            }
            Shape::TimingSpan { .. } | Shape::TimingMark { .. } => {
                let lifeline = match element.map(|e| e.kind()) {
                    Some(ElementKind::DurationConstraint(c)) => Some(c.from),
                    Some(ElementKind::TimeConstraint(c)) => Some(c.message),
                    _ => None,
                };
                let mut c = json!({
                    "presentation": p.id,
                    "element": p.element,
                    "kind": p.element.map_or("", |e| kind_name(model, e)),
                    "text": name,
                    "lifeline": lifeline,
                });
                times(p, &mut c);
                constraints.push(c);
            }
            _ => {}
        }
    }
    reply["lanes"] = json!(lane_values);
    reply["messages"] = json!(messages);
    reply["constraints"] = json!(constraints);
}
