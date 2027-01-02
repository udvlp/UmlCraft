//! The tools that read the project and draw diagrams.

use super::*;

pub(super) fn get_document(host: &mut dyn Host, access: &Access) -> Outcome {
    let display = display_json(host.display());
    let model = host.document().model();
    let mut diagrams = Vec::new();
    let mut structograms = Vec::new();
    for id in model.subtree(model.root()) {
        if let Some(p) = model.get(id).and_then(|e| e.kind().as_structogram()) {
            structograms.push(json!({
                "id": id,
                "title": p.structogram.text().join(" "),
                "owner": model.get(id).and_then(|e| e.owner()),
                "operation": p.operation,
            }));
        }
        if model.diagram_kind(id).is_some() {
            let owner = model.get(id).and_then(|e| e.owner());
            diagrams.push(json!({
                "id": id,
                "name": model.get(id).map_or("", |e| e.name()),
                "kind": diagram_key_of(model, id),
                "owner": owner,
            }));
        }
    }
    let root = model.root();
    let mut reply = json!({
        "project": model.get(root).map_or("", |e| e.name()),
        "root": root,
        "file": host.path(),
        "unsaved_changes": host.document().is_dirty(),
        "live": host.live(),
        "can_undo": host.document().can_undo(),
        "can_redo": host.document().can_redo(),
        "diagrams": diagrams,
        "structograms": structograms,
        "shown_diagram": host.active_diagram(),
        "selection": host.selection(),
        "allowed_folders": if access.any {
            json!("any")
        } else {
            json!({ "read": access.read, "write": access.write })
        },
        "display": display,
    });
    // The user may be looking at an app this server cannot reach: say so rather than work on
    // a project of its own unnoticed.
    if !host.live() && crate::live::sandboxed_app_announced() {
        reply["hint"] = json!(
            "A UmlCraft Flatpak is running, but this server cannot reach it: that Flatpak \
             lacks the permissions the current one has (network and xdg-run/umlcraft); update \
             it. Until then changes go to a project of the server's own."
        );
    }
    Ok(Reply::json(reply))
}

pub(super) fn list_elements(host: &mut dyn Host, args: &Value) -> Outcome {
    let model = host.document().model();
    let under = opt_id(args, "under")?.unwrap_or(model.root());
    if !model.contains(under) {
        return Err(format!("no element {under}"));
    }
    let depth = opt_num(args, "depth").map_or(usize::MAX, |d| d.max(1.0) as usize);
    fn tree(model: &Model, id: Id, depth: usize) -> Value {
        let mut node = summary(model, id);
        let children = model.children(id);
        if !children.is_empty() {
            node["children"] = if depth > 1 {
                children.iter().map(|&c| tree(model, c, depth - 1)).collect()
            } else {
                json!(children.len())
            };
        }
        node
    }
    Ok(Reply::json(tree(model, under, depth.saturating_add(1))))
}

pub(super) fn check_model(host: &mut dyn Host, args: &Value) -> Outcome {
    use umlcraft_check::Severity;
    let least = match opt_str(args, "severity") {
        Some(s) => *Severity::ALL
            .iter()
            .find(|v| v.as_str() == s)
            .ok_or_else(|| format!("unknown severity `{s}`"))?,
        None => Severity::Hint,
    };
    let model = host.document().model();
    let findings = umlcraft_check::check(model);
    let count = |s: Severity| findings.iter().filter(|f| f.severity() == s).count();
    let listed: Vec<Value> = findings
        .iter()
        .filter(|f| f.severity() <= least)
        .map(|f| {
            let mut entry = json!({
                "severity": f.severity().as_str(),
                "rule": f.rule.code(),
                "element": f.element,
                "kind": model.get(f.element).map_or("", |e| e.kind().type_name()),
                "name": model.get(f.element).map_or("", |e| e.name()),
                "location": umlcraft_check::location(model, f.element),
                "message": f.message(model),
            });
            if let Some(related) = f.related {
                entry["related"] = json!(related);
            }
            entry
        })
        .collect();
    Ok(Reply::json(json!({
        "errors": count(Severity::Error),
        "warnings": count(Severity::Warning),
        "hints": count(Severity::Hint),
        "findings": listed,
    })))
}

pub(super) fn get_element(host: &mut dyn Host, args: &Value) -> Outcome {
    let model = host.document().model();
    let id = id_arg(args, "id")?;
    let element = model.get(id).ok_or_else(|| format!("no element {id}"))?;
    let mut shown_on = Vec::new();
    for (diagram, view) in model.views() {
        for p in view.presentations_of(id) {
            shown_on.push(json!({ "diagram": diagram, "presentation": p.id }));
        }
    }
    let mut value = json!({
        "id": id,
        "kind": element.kind().type_name(),
        "name": element.name(),
        "owner": element.owner(),
        "properties": serde_json::to_value(element.data()).unwrap_or(Value::Null),
        "children": model.children(id).iter().map(|&c| {
            let mut child = summary(model, c);
            if matches!(
                model.get(c).map(|e| e.kind()),
                Some(ElementKind::Attribute(_) | ElementKind::Operation(_))
            ) {
                child["text"] = json!(member::member_text(model, c));
            }
            child
        }).collect::<Vec<_>>(),
        "shown_on": shown_on,
    });
    if matches!(element.kind(), ElementKind::Attribute(_) | ElementKind::Operation(_)) {
        value["text"] = json!(member::member_text(model, id));
    }
    Ok(Reply::json(value))
}

pub(super) fn get_diagram(host: &mut dyn Host, args: &Value) -> Outcome {
    let (diagram, kind) = diagram_arg(host, args, "diagram")?;
    let (doc, measure) = host.parts();
    let model = doc.model();
    let scene = scene::build(model, diagram, &Preview::default(), measure);
    let view = model.view(diagram).ok_or("no view")?;
    let rect = |r: Rect| json!({ "x": r.x, "y": r.y, "width": r.width, "height": r.height });
    let mut nodes = Vec::new();
    let mut lines = Vec::new();
    let mut bars = Vec::new();
    let topics = umlcraft_notation::mindmap::Tree::of(view);
    let kind_is_timing = kind == DiagramKind::Timing;
    for p in view.presentations() {
        // Activation bars, so that a client can send a message from inside one (at its `y`).
        if let Shape::Activation { lifeline, top, height, .. } = p.shape {
            let element = view.get(lifeline).and_then(|l| l.element);
            bars.push(json!({
                "presentation": p.id,
                "lifeline": element,
                "top": top,
                "bottom": top + height,
            }));
            continue;
        }
        let kind = match (p.element, &p.shape) {
            (Some(e), _) => kind_name(model, e),
            (None, Shape::Text { .. }) => "text",
            (None, Shape::Image { .. }) => "image",
            (None, Shape::Line { .. }) => "line",
            (None, Shape::Topic { .. }) => "topic",
            (None, Shape::Edge { .. }) if umlcraft_notation::mindmap::is_link(view, p) => {
                "topicLink"
            }
            (None, Shape::Edge { .. }) => "noteAnchor",
            (None, _) => "",
        };
        let name = match &p.shape {
            Shape::Topic { text, .. } => text.clone(),
            _ => p.element.map(|e| member::display_name(model, e)).unwrap_or_default(),
        };
        // A topic hidden in a folded one is not drawn.
        if matches!(p.shape, Shape::Topic { .. }) && topics.is_hidden(p.id) {
            let mut node = json!({ "presentation": p.id, "kind": "topic", "name": name,
                                   "hidden": true });
            topics::describe(&topics, p.id, &mut node);
            nodes.push(node);
            continue;
        }
        // A timing diagram's message runs between lanes, placed by its times.
        if let Shape::TimingMessage { source, target, .. } = p.shape {
            let mut line = json!({
                "presentation": p.id,
                "element": p.element,
                "kind": kind,
                "name": name,
                "source": source,
                "target": target,
            });
            timing::times(p, &mut line);
            lines.push(line);
            continue;
        }
        if let Some((source, target)) = p.endpoints() {
            let mut line = json!({
                "presentation": p.id,
                "element": p.element,
                "kind": kind,
                "name": name,
                "source": source,
                "target": target,
            });
            if let Shape::Message { y, .. } = p.shape {
                line["y"] = json!(y);
            }
            line::describe(p, &mut line);
            // A transition's label as drawn: `trigger [guard] / effect`.
            if let Some(ElementKind::Transition(t)) =
                p.element.and_then(|e| model.get(e)).map(|e| e.kind())
            {
                let label = [name.as_str(), &t.label()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                line["label"] = json!(label);
            }
            lines.push(line);
        } else if let Some(bounds) = scene.node(p.id).map(|n| n.rect).or(p.bounds()) {
            let mut node = json!({
                "presentation": p.id,
                "element": p.element,
                "kind": kind,
                "name": name,
                "bounds": rect(bounds),
            });
            // Where each operand lies, for moving messages into it.
            if let (Shape::Fragment { separators, .. }, Some(fragment)) = (&p.shape, p.element) {
                let operands = model.children(fragment);
                let tops = std::iter::once(bounds.y).chain(separators.iter().map(|s| bounds.y + s));
                let bottoms = separators.iter().map(|s| bounds.y + s).chain([bounds.bottom()]);
                let operands: Vec<Value> = operands
                    .iter()
                    .zip(tops.zip(bottoms))
                    .map(|(o, (top, bottom))| json!({ "id": o, "top": top, "bottom": bottom }))
                    .collect();
                node["operands"] = json!(operands);
            }
            // Where each region of a state lies, for putting substates into it.
            let state = p.element.and_then(|e| model.get(e));
            let regions = match state.map(|e| e.kind()) {
                Some(ElementKind::State(_)) => scene::state_regions(model, p),
                _ => Vec::new(),
            };
            if !regions.is_empty() {
                let regions: Vec<Value> = regions
                    .iter()
                    .map(|r| json!({ "id": r.region, "bounds": rect(r.rect) }))
                    .collect();
                node["regions"] = json!(regions);
            }
            // What a state invariant, termination or constraint of a sequence diagram is on.
            match p.element.and_then(|e| model.get(e)).map(|e| e.kind()) {
                Some(
                    ElementKind::StateInvariant(StateInvariantProps { lifeline })
                    | ElementKind::Termination(TerminationProps { lifeline }),
                ) => node["lifeline"] = json!(lifeline),
                // On timing diagrams constraints are on a lifeline, at times.
                Some(ElementKind::DurationConstraint(c)) if kind_is_timing => {
                    node["lifeline"] = json!(c.from);
                    timing::times(p, &mut node);
                }
                Some(ElementKind::TimeConstraint(c)) if kind_is_timing => {
                    node["lifeline"] = json!(c.message);
                    timing::times(p, &mut node);
                }
                Some(ElementKind::DurationConstraint(c)) => {
                    node["messages"] = json!([c.from, c.to])
                }
                Some(ElementKind::TimeConstraint(c)) => node["messages"] = json!([c.message]),
                // What a note says, and the extension points a use case lists.
                Some(ElementKind::Comment(c)) => node["text"] = json!(c.body),
                Some(ElementKind::UseCase(_)) => {
                    node["extension_points"] = json!(extension_points(model, p.element))
                }
                _ => {}
            }
            if matches!(p.shape, Shape::Topic { .. }) {
                topics::describe(&topics, p.id, &mut node);
            }
            nodes.push(node);
        }
    }
    let tools = tools_of(model, diagram, kind);
    let keys = |node: bool| -> Vec<&str> {
        tools
            .iter()
            .filter(|t| {
                matches!(t, Tool::Node(_) | Tool::Topic) == node
                    && matches!(t, Tool::Node(_) | Tool::Edge(_) | Tool::Topic | Tool::TopicLink)
            })
            .map(|t| t.key())
            .collect()
    };
    let mut reply = json!({
        "id": diagram,
        "name": model.get(diagram).map_or("", |e| e.name()),
        "kind": diagram_key_of(model, diagram),
        "nodes": nodes,
        "lines": lines,
        "element_tools": keys(true),
        "relationship_tools": keys(false),
    });
    if matches!(model.get(diagram).map(|d| d.kind()), Some(ElementKind::Diagram(p)) if p.sysml) {
        reply["sysml"] = json!(true);
    }
    if kind == DiagramKind::Sequence {
        reply["bars"] = json!(bars);
    }
    // A timing diagram lists its axis, its lanes with their states, messages and constraints.
    if kind_is_timing {
        timing::describe(model, diagram, &scene, &mut reply);
    }
    // A requirement table lists its rows, which follow the model.
    if kind == DiagramKind::RequirementTable {
        let rows: Vec<Value> = umlcraft_notation::table::requirements(model, diagram)
            .into_iter()
            .filter_map(|(id, depth)| {
                let e = model.get(id)?;
                let ElementKind::Requirement(p) = e.kind() else { return None };
                Some(json!({
                    "element": id,
                    "identifier": p.identifier,
                    "name": e.name(),
                    "text": p.text,
                    "depth": depth,
                }))
            })
            .collect();
        reply["rows"] = json!(rows);
    }
    // A traceability map lists the elements it reaches.
    if kind == DiagramKind::TraceabilityMap {
        let topics: Vec<Value> = umlcraft_notation::trace::entries(model, diagram)
            .into_iter()
            .map(|e| {
                let mut topic = json!({
                    "element": e.element,
                    "name": member::display_name(model, e.element),
                    "kind": kind_name(model, e.element),
                    "level": e.level,
                });
                if let Some(parent) = e.parent {
                    topic["parent"] = json!(parent);
                    topic["side"] = json!(if e.left { "depends_on" } else { "depended_on_by" });
                    topic["relation"] = json!(e.relation);
                }
                topic
            })
            .collect();
        reply["topics"] = json!(topics);
    }
    // A CRUD matrix lists its axes and the letters of its cells.
    if kind == DiagramKind::CrudMatrix
        && let Some(p) = umlcraft_notation::crud::props(model, diagram)
    {
        let axis = |groups: &[umlcraft_model::CrudGroup]| -> Vec<Value> {
            groups
                .iter()
                .map(|g| {
                    let members: Vec<Value> = g
                        .members
                        .iter()
                        .map(|&m| json!({ "element": m, "name": model.get(m).map_or("", |e| e.name()) }))
                        .collect();
                    json!({
                        "diagram": g.diagram,
                        "name": g.diagram.and_then(|d| model.get(d)).map_or("", |d| d.name()),
                        "members": members,
                    })
                })
                .collect()
        };
        let cells: Vec<Value> = umlcraft_notation::crud::cells(model, diagram)
            .into_iter()
            .map(|(f, d, c)| json!({ "function": f, "data": d, "access": c.to_string() }))
            .collect();
        reply["rows"] = json!(axis(&p.rows));
        reply["columns"] = json!(axis(&p.columns));
        reply["cells"] = json!(cells);
    }
    Ok(Reply::json(reply))
}

/// Fonts for rasterizing, loaded once.
pub(super) fn fonts() -> Arc<resvg::usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    FONTS.get_or_init(|| Arc::new(umlcraft_pdf::system_fonts())).clone()
}

/// The most pixels a rasterized diagram gets (160 MB of pixmap). A larger diagram comes out
/// at a smaller scale, so a far-flung node cannot make one call allocate gigabytes.
pub(super) const MAX_PIXELS: f64 = 40_000_000.0;

/// The scale and the sides in pixels of an image of `width` × `height` units at `scale`, or
/// at less if that would exceed `MAX_PIXELS`.
pub(super) fn raster_size(width: f64, height: f64, scale: f64) -> Result<(f64, u32, u32), String> {
    if !(width > 0.0 && height > 0.0) {
        return Err("the diagram is empty".into());
    }
    // The largest scale whose sides, rounded up, keep to the budget: each side gains less than
    // a pixel, so (width·s + 1)(height·s + 1) ≤ MAX_PIXELS suffices. The root of that
    // quadratic, written so that no difference of near numbers loses it.
    let (sum, product, budget) = (width + height, width * height, MAX_PIXELS - 1.0);
    let fit = 2.0 * budget / (sum + (sum * sum + 4.0 * product * budget).sqrt());
    let scale = scale.min(fit);
    let side = |units: f64| (units * scale).ceil().max(1.0);
    // Each side is at most MAX_PIXELS here, well inside u32.
    Ok((scale, side(width) as u32, side(height) as u32))
}

/// The SVG export rasterized at `scale` pixels per logical unit, or at less if that would
/// exceed `MAX_PIXELS`.
pub(crate) fn png(svg: &str, scale: f32) -> Result<Vec<u8>, String> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options { fontdb: fonts(), ..usvg::Options::default() };
    let tree = usvg::Tree::from_str(svg, &options).map_err(|e| e.to_string())?;
    let (width, height) = (f64::from(tree.size().width()), f64::from(tree.size().height()));
    let (scale, w, h) = raster_size(width, height, f64::from(scale / svg::SCALE))?;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("the image is too large")?;
    let scale = scale as f32;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| e.to_string())
}

/// A diagram as SVG, as the app exports it: in fine units, which keep the letters evenly spaced
/// in programs such as Word. The image's size in pixels is that of [`svg::render`].
pub(super) fn diagram_svg(host: &mut dyn Host, diagram: Id) -> String {
    let (doc, measure) = host.parts();
    let scene = scene::build(doc.model(), diagram, &Preview::default(), measure);
    svg::render_scaled(&scene, measure, svg::FINE_UNITS)
}

/// The lifelines of a sequence diagram and its frame alone as SVG, the lines `length` long if
/// given.
pub(super) fn lifelines_svg(
    host: &mut dyn Host,
    diagram: Id,
    length: Option<f32>,
) -> Result<String, String> {
    if !is_sequence(host.document().model(), diagram) {
        return Err(format!("`lifelines_only` is for sequence diagrams, which {diagram} is not"));
    }
    let (doc, measure) = host.parts();
    let mut scene = scene::build(doc.model(), diagram, &Preview::default(), measure);
    sequence::lifelines_only(&mut scene, length);
    if !scene.nodes.iter().any(|n| matches!(n.figure, scene::Figure::Lifeline { .. })) {
        return Err(format!("the diagram {diagram} shows no lifelines"));
    }
    Ok(svg::render_scaled(&scene, measure, svg::FINE_UNITS))
}

/// A structogram as SVG, as the app shows and exports it.
pub(super) fn structogram_svg(d: &umlcraft_nsd::Diagram) -> String {
    let m = umlcraft_nsd::Metrics::for_platform();
    let layout = umlcraft_nsd::layout::Layout::of(d, m);
    umlcraft_nsd::svg::render_with(d, &layout, m, &umlcraft_nsd::svg::Palette::PLAIN)
}

pub(super) fn set_display(host: &mut dyn Host, args: &Value) -> Outcome {
    let mut display = host.display();
    for (key, setting) in [
        ("visibility_column", &mut display.visibility_column),
        ("abstract_stereotype", &mut display.abstract_stereotype),
        ("read_only_constraint", &mut display.read_only_constraint),
        ("guillemets", &mut display.guillemets),
    ] {
        if let Some(on) = bool_arg(args, key)? {
            *setting = on;
        }
    }
    if display != host.display() {
        host.set_display(display);
    }
    Ok(Reply::json(display_json(display)))
}

pub(super) fn display_json(display: Display) -> Value {
    json!({
        "visibility_column": display.visibility_column,
        "abstract_stereotype": display.abstract_stereotype,
        "read_only_constraint": display.read_only_constraint,
        "guillemets": display.guillemets,
    })
}

pub(super) fn render_diagram(host: &mut dyn Host, args: &Value) -> Outcome {
    let scale = opt_num(args, "scale").unwrap_or(1.0).clamp(0.5, 2.0);
    let image = match shown(host, args)? {
        // Structogram images are in pixels already.
        Shown::Structogram(d) => png(&structogram_svg(d), scale * svg::SCALE)?,
        Shown::Diagram(diagram) => png(&diagram_svg(host, diagram), scale)?,
    };
    Ok(Reply::image(image))
}

/// What `render_diagram` and `export_image` draw.
pub(super) enum Shown<'a> {
    Structogram(&'a umlcraft_nsd::Diagram),
    Diagram(Id),
}

/// The structogram or diagram `args` name as `diagram`, else the one shown.
pub(super) fn shown<'a>(host: &'a dyn Host, args: &Value) -> Result<Shown<'a>, String> {
    let model = host.document().model();
    let shown = opt_diagram(model, args, "diagram", true)?.or(host.active_diagram());
    match shown.and_then(|id| model.get(id)).and_then(|e| e.kind().as_structogram()) {
        Some(p) => Ok(Shown::Structogram(&p.structogram)),
        None => Ok(Shown::Diagram(diagram_arg(host, args, "diagram")?.0)),
    }
}
