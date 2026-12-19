//! `import_mermaid`: Mermaid code as diagrams, made by the calls `umlcraft_mermaid` reads it
//! as. Unlike a `batch`, a call UmlCraft refuses (a relationship UML does not allow) does not
//! undo the import: it is left out and reported, with the calls that depend on it.

use super::*;

pub(super) fn import_mermaid(host: &mut dyn Host, access: &Access, args: &Value) -> Outcome {
    let text = str_arg(args, "text")?;
    let owner = match opt_id(args, "owner")? {
        Some(owner) => owner,
        None => host.document().model().root(),
    };
    let name = opt_str(args, "name").filter(|n| !n.trim().is_empty()).unwrap_or("Mermaid");
    let import =
        umlcraft_mermaid::translate(text, &owner.to_string(), name).map_err(|e| e.to_string())?;
    let depth = host.document().undo_depth();
    let mark = host.document().mark();
    let mut results: Vec<Value> = Vec::with_capacity(import.calls.len());
    let mut failed: Vec<String> = Vec::new();
    let diagram_calls: Vec<usize> = import.diagrams.iter().map(|d| d.call).collect();
    for (i, c) in import.calls.iter().enumerate() {
        let tool = c["tool"].as_str().unwrap_or_default();
        // A call that needs what a refused one would have made is left out with it.
        let Ok(arguments) = resolve(&c["arguments"], &results) else {
            results.push(Value::Null);
            continue;
        };
        let reply = call(host, access, tool, &arguments);
        let text: String = reply
            .content
            .iter()
            .filter_map(|c| match c {
                Content::Text(text) => Some(text.as_str()),
                Content::Image(_) | Content::EncodedImage(_) => None,
            })
            .collect();
        if reply.is_error {
            if diagram_calls.contains(&i) {
                host.parts().0.roll_back(mark);
                return Err(text);
            }
            let what = arguments.get("name").and_then(Value::as_str).unwrap_or_default();
            failed.push(if what.is_empty() {
                format!("{tool}: {text}")
            } else {
                format!("{tool} `{what}`: {text}")
            });
            results.push(Value::Null);
            continue;
        }
        results.push(umlcraft_format::parse_value(&text).unwrap_or(Value::String(text)));
    }
    let label = host.label("import_mermaid");
    host.parts().0.squash_since(depth, label);
    let diagrams: Vec<Value> = import
        .diagrams
        .iter()
        .map(|d| {
            let made = &results[d.call];
            json!({ "diagram": made["diagram"], "kind": made["kind"], "name": made["name"] })
        })
        .collect();
    if let Some(last) =
        diagrams.last().and_then(|d| d["diagram"].as_str()).and_then(|d| parse_id(d).ok())
    {
        host.show_diagram(last);
    }
    let skipped: Vec<Value> =
        import.skipped.iter().map(|s| json!({ "line": s.line, "text": s.text })).collect();
    Ok(Reply::json(json!({ "diagrams": diagrams, "skipped": skipped, "failed": failed })))
}
