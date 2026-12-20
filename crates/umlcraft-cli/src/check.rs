//! `umlcraft-cli check`: the model check for scripts and CI. It runs the MCP tool
//! `check_model` on a project of its own and prints a finding a line, as compilers do; it fails
//! when the model has errors.

use std::path::PathBuf;

use serde_json::{Value, json};
use umlcraft_mcp::{Access, Headless};

use crate::export::reply;

/// What `check` was asked for.
#[derive(Debug, PartialEq)]
struct Request {
    project: PathBuf,
    severity: Option<String>,
    json: bool,
}

fn parse(args: &[&str]) -> Result<Request, String> {
    let mut project = None;
    let (mut severity, mut json) = (None, false);
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        match arg {
            "--severity" if severity.is_none() => {
                let value = args.next().ok_or("--severity needs a value")?;
                if !matches!(*value, "error" | "warning" | "hint") {
                    return Err(format!("--severity is error, warning or hint, not `{value}`"));
                }
                severity = Some(value.to_string());
            }
            "--severity" => return Err("--severity is given twice".into()),
            "--json" => json = true,
            _ if arg.starts_with('-') => return Err(format!("unknown option `{arg}`")),
            _ if project.is_none() => project = Some(PathBuf::from(arg)),
            _ => return Err(format!("one project only, not also `{arg}`")),
        }
    }
    let project = project.ok_or("check needs a project (.ucraft)")?;
    Ok(Request { project, severity, json })
}

/// Runs `umlcraft-cli check` with the arguments after `check`; `usage` follows a mistake in
/// them.
pub fn run(args: &[&str], usage: &str) -> Result<(), String> {
    if args.iter().any(|a| matches!(*a, "--help" | "-h")) {
        println!("{usage}");
        return Ok(());
    }
    let Request { project, severity, json } = parse(args).map_err(|e| format!("{e}\n\n{usage}"))?;
    let doc = umlcraft_mcp::host::open(&project)?;
    let mut host = Headless::with(doc, Some(project));
    let mut call = json!({});
    if let Some(severity) = severity {
        call["severity"] = json!(severity);
    }
    let found = reply(umlcraft_mcp::tools::call_guarded(
        &mut host,
        &Access::default(),
        "check_model",
        &call,
    ))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&found).unwrap_or_default());
    } else {
        for finding in found["findings"].as_array().into_iter().flatten() {
            println!("{}", line(finding));
        }
    }
    match found["errors"].as_u64().unwrap_or(0) {
        0 => Ok(()),
        1 => Err("the model has an error".into()),
        n => Err(format!("the model has {n} errors")),
    }
}

/// A finding as compilers print theirs: `error: Shop::Order: … [rule]`.
fn line(finding: &Value) -> String {
    let text = |key: &str| finding[key].as_str().unwrap_or_default();
    let location = match text("location") {
        "" => String::new(),
        location => format!("{location}: "),
    };
    format!("{}: {location}{} [{}]", text("severity"), text("message"), text("rule"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_checked() {
        let plain = parse(&["p.ucraft"]).unwrap();
        assert_eq!(plain, Request { project: "p.ucraft".into(), severity: None, json: false });
        let errors = parse(&["--severity", "error", "p.ucraft", "--json"]).unwrap();
        assert_eq!(errors.severity.as_deref(), Some("error"));
        assert!(errors.json);
        for wrong in [
            &[][..],
            &["p.ucraft", "q.ucraft"],
            &["p.ucraft", "--severity"],
            &["p.ucraft", "--severity", "fatal"],
            &["p.ucraft", "--severity", "hint", "--severity", "error"],
            &["p.ucraft", "--fix"],
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn findings_print_as_compilers_print_theirs() {
        let finding = json!({
            "severity": "error",
            "rule": "duplicate-name",
            "location": "Shop",
            "message": "class `Order` is not the only one in `Shop`",
        });
        assert_eq!(
            line(&finding),
            "error: Shop: class `Order` is not the only one in `Shop` [duplicate-name]"
        );
        let top = json!({ "severity": "hint", "rule": "r", "location": "", "message": "m" });
        assert_eq!(line(&top), "hint: m [r]");
    }
}
