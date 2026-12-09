//! MCP over stdio: JSON-RPC 2.0 messages, one per line, on stdin and stdout. Only what a tool
//! server needs: `server/discover`, `tools/list` and `tools/call`, and for clients before
//! 2026-07-28 `initialize` and `ping`; besides, the skills of [`crate::skills`] with
//! `skills/list`, `skills/get` and `resources/read` (and an empty `resources/list`).
//!
//! Since 2026-07-28 there is no handshake: each request names its version in
//! `params._meta["io.modelcontextprotocol/protocolVersion"]`, and its result carries a
//! `resultType`. A request without that key is answered as before, as the server keeps no
//! state between requests either way.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

use crate::skills;
use crate::tools::{self, Reply};

/// The version that declares itself in each request, without `initialize`.
const MODERN: &str = "2026-07-28";

/// The versions agreed on by `initialize`, newest first.
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Where a request since 2026-07-28 names its version.
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";

/// How long a client may keep the tool list, the skills and `server/discover`'s answer: they
/// change only with a new build.
const TTL_MS: u64 = 3_600_000;

/// The extension that serves skills.
const SKILLS: &str = "io.modelcontextprotocol/skills";

/// What runs the tools: the app or a headless project ([`crate::backend::Auto`]).
pub trait Backend {
    fn call(&mut self, name: &str, args: &Value) -> Reply;
}

/// Answers requests from `input` on `output` until `input` ends. A line that is not UTF-8 or
/// not JSON gets a parse error, and the next line is read.
pub fn serve(
    backend: &mut dyn Backend,
    mut input: impl BufRead,
    mut output: impl Write,
) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if input.read_until(b'\n', &mut bytes)? == 0 {
            return Ok(());
        }
        let Ok(line) = std::str::from_utf8(&bytes) else {
            let response = error(Value::Null, -32700, "parse error: the line is not UTF-8");
            writeln!(output, "{response}")?;
            output.flush()?;
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        // As deep as a project's structograms, beyond serde_json's limit of 128.
        let response = match umlcraft_format::parse_value(line) {
            Ok(Value::Array(batch)) if batch.is_empty() => {
                Some(error(Value::Null, -32600, "invalid request: an empty batch"))
            }
            Ok(Value::Array(batch)) => {
                let answers: Vec<Value> =
                    batch.iter().filter_map(|message| answer(backend, message)).collect();
                (!answers.is_empty()).then(|| Value::Array(answers))
            }
            Ok(message) => answer(backend, &message),
            Err(err) => Some(error(Value::Null, -32700, &format!("parse error: {err}"))),
        };
        if let Some(response) = response {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
}

/// The response to one message; none for notifications and responses. A request without a
/// method name gets an error, so the client does not wait for it.
fn answer(backend: &mut dyn Backend, message: &Value) -> Option<Value> {
    let Some(fields) = message.as_object() else {
        return Some(error(Value::Null, -32600, "invalid request: not an object"));
    };
    let id = fields.get("id").cloned();
    let method = match fields.get("method") {
        Some(Value::String(method)) => method.as_str(),
        // A response to a request of ours (none are sent) needs no answer.
        None if fields.contains_key("result") || fields.contains_key("error") => return None,
        _ => {
            let why = "invalid request: `method` is missing or not a string";
            return Some(error(id.unwrap_or(Value::Null), -32600, why));
        }
    };
    // A notification gets no answer.
    let id = id?;
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    // A request since 2026-07-28 names its version; `server/discover` exists only since then.
    let modern = match &params["_meta"][VERSION_KEY] {
        Value::Null => method == "server/discover",
        Value::String(version) if version == MODERN => true,
        asked => return Some(unsupported(id, asked)),
    };
    let mut result = match method {
        "server/discover" => json!({
            "supportedVersions": [MODERN],
            "capabilities": { "tools": {}, "resources": {}, "extensions": { SKILLS: {} } },
            "_meta": { "io.modelcontextprotocol/serverInfo": server_info() },
            "instructions": tools::INSTRUCTIONS,
        }),
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or(LEGACY[0]);
            let version = LEGACY.iter().find(|v| **v == asked).unwrap_or(&LEGACY[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": server_info(),
                "instructions": tools::INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools::list() }),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(error(id, -32602, "tools/call needs a tool name"));
            };
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            backend.call(name, &args).to_json()
        }
        "skills/list" => skills::list(),
        // Skill files are read by their URI; the list offers none of them as resources.
        "resources/list" => json!({ "resources": [] }),
        "resources/templates/list" => json!({ "resourceTemplates": [] }),
        "skills/get" | "resources/read" => {
            let Some(uri) = params["uri"].as_str() else {
                return Some(error(id, -32602, &format!("{method} needs a `uri`")));
            };
            let found = if method == "skills/get" { skills::get(uri) } else { skills::read(uri) };
            let Some(found) = found else {
                let what = if method == "skills/get" { "Skill" } else { "Resource" };
                return Some(json!({ "jsonrpc": "2.0", "id": id, "error": {
                    "code": -32602, "message": format!("{what} not found"), "data": { "uri": uri },
                } }));
            };
            found
        }
        _ => return Some(error(id, -32601, &format!("unknown method `{method}`"))),
    };
    if modern {
        result["resultType"] = json!("complete");
        if !matches!(method, "tools/call" | "initialize" | "ping") {
            // The same for every client: the list does not depend on who asks.
            result["ttlMs"] = json!(TTL_MS);
            result["cacheScope"] = json!("public");
        }
    }
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn server_info() -> Value {
    json!({ "name": "umlcraft", "title": "UmlCraft", "version": env!("CARGO_PKG_VERSION") })
}

/// The answer to a request that names a version this server does not speak. A client may pick
/// one of `supported`: the modern one in `_meta`, the others through `initialize`.
fn unsupported(id: Value, asked: &Value) -> Value {
    let supported: Vec<&str> = std::iter::once(MODERN).chain(LEGACY).collect();
    json!({ "jsonrpc": "2.0", "id": id, "error": {
        "code": -32022,
        "message": "Unsupported protocol version",
        "data": { "supported": supported, "requested": asked },
    } })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Access, Headless};

    struct Local(Headless);

    impl Backend for Local {
        fn call(&mut self, name: &str, args: &Value) -> Reply {
            tools::call(&mut self.0, &Access::default(), name, args)
        }
    }

    fn exchange(lines: &[Value]) -> Vec<Value> {
        let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
        exchange_bytes(input.as_bytes())
    }

    fn exchange_bytes(input: &[u8]) -> Vec<Value> {
        let mut output = Vec::new();
        serve(&mut Local(Headless::new()), input, &mut output).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn malformed_messages_get_errors_and_the_server_goes_on() {
        let mut input = Vec::new();
        input.extend_from_slice(b"\xff\xfe not utf-8\n");
        input.extend_from_slice(b"[]\n");
        input.extend_from_slice(b"{ not json\n");
        for message in [
            json!({ "jsonrpc": "2.0", "id": 1 }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": 7 }),
            json!(5),
            // A response and a notification: no answer.
            json!({ "jsonrpc": "2.0", "id": 3, "result": {} }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" }),
        ] {
            input.extend_from_slice(format!("{message}\n").as_bytes());
        }
        let answers = exchange_bytes(&input);
        let codes: Vec<Value> = answers.iter().map(|a| a["error"]["code"].clone()).collect();
        assert_eq!(
            Value::Array(codes),
            json!([-32700, -32600, -32700, -32600, -32600, -32600, null])
        );
        assert_eq!(answers[3]["id"], 1);
        assert_eq!(answers[4]["id"], 2);
        assert_eq!(answers[6], json!({ "jsonrpc": "2.0", "id": 4, "result": {} }));
    }

    /// A structogram as deep as a project may hold nests far deeper than serde_json's limit
    /// of 128 in a request; it goes in and comes out whole.
    #[test]
    fn a_structogram_as_deep_as_a_project_holds_goes_through() {
        let mut body = json!([{ "kind": "instruction", "text": "x := 1" }]);
        for _ in 1..umlcraft_nsd::read::MAX_DEPTH {
            body = json!([{ "kind": "while", "text": "x > 0", "body": body }]);
        }
        let tree = json!({ "title": "deep", "body": body });
        let calls = json!([
            { "tool": "create_structogram", "arguments": { "structogram": tree } },
            { "tool": "get_structogram", "arguments": { "id": "$0.element" } },
        ]);
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                              "params": { "name": "batch", "arguments": { "calls": calls } } });
        let mut output = Vec::new();
        serve(&mut Local(Headless::new()), format!("{request}\n").as_bytes(), &mut output).unwrap();
        // The answer is as deep: read back without serde_json's limit too.
        let answer = umlcraft_format::parse_value(std::str::from_utf8(&output).unwrap()).unwrap();
        assert_eq!(answer["result"]["isError"], false, "{answer}");
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        let done = umlcraft_format::parse_value(text).unwrap();
        assert_eq!(done["results"][1]["structogram"]["body"], tree["body"]);
    }

    #[test]
    fn a_session_initializes_lists_and_calls() {
        let answers = exchange(&[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": { "protocolVersion": "2025-03-26", "capabilities": {},
                                "clientInfo": { "name": "test", "version": "1" } } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                    "params": { "name": "get_document", "arguments": {} } }),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "nope" }),
        ]);
        // The notification gets no answer.
        assert_eq!(answers.len(), 4);
        assert_eq!(answers[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(answers[0]["result"]["serverInfo"]["name"], "umlcraft");
        assert!(answers[1]["result"]["tools"].as_array().unwrap().len() > 20);
        assert_eq!(answers[2]["result"]["isError"], false);
        assert_eq!(answers[3]["error"]["code"], -32601);
        // No fields of 2026-07-28 in answers to an older client.
        assert!(answers[1]["result"].get("resultType").is_none());
    }

    /// A client of 2026-07-28 asks `server/discover` and then calls tools without `initialize`,
    /// naming the version in each request.
    #[test]
    fn a_modern_client_discovers_and_calls_without_a_handshake() {
        let meta = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                           "io.modelcontextprotocol/clientCapabilities": {},
                           "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" } });
        let answers = exchange(&[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover",
                    "params": { "_meta": meta } }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list",
                    "params": { "_meta": meta } }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                    "params": { "_meta": meta, "name": "get_document", "arguments": {} } }),
        ]);
        let discovered = &answers[0]["result"];
        assert_eq!(discovered["resultType"], "complete");
        assert_eq!(discovered["supportedVersions"], json!(["2026-07-28"]));
        assert_eq!(
            discovered["capabilities"],
            json!({ "tools": {}, "resources": {},
                    "extensions": { "io.modelcontextprotocol/skills": {} } })
        );
        assert_eq!(discovered["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "umlcraft");
        assert_eq!(discovered["cacheScope"], "public");
        assert!(discovered["ttlMs"].as_u64().unwrap() > 0);
        let listed = &answers[1]["result"];
        assert_eq!(listed["resultType"], "complete");
        assert_eq!(listed["cacheScope"], "public");
        assert!(listed["tools"].as_array().unwrap().len() > 20);
        let called = &answers[2]["result"];
        assert_eq!(called["resultType"], "complete");
        assert_eq!(called["isError"], false);
        assert!(called.get("ttlMs").is_none());
    }

    /// A client loads the skill as the skills extension describes: list, then read each file.
    #[test]
    fn a_modern_client_lists_and_reads_the_skill() {
        let meta = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28" });
        let skill = "skill://uml-modeling/SKILL.md";
        let answers = exchange(&[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "skills/list",
                    "params": { "_meta": meta } }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "skills/get",
                    "params": { "_meta": meta, "uri": skill } }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/read",
                    "params": { "_meta": meta, "uri": skill } }),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/read",
                    "params": { "_meta": meta, "uri": "skill://uml-modeling/nope.md" } }),
            json!({ "jsonrpc": "2.0", "id": 5, "method": "skills/get",
                    "params": { "_meta": meta, "uri": "skill://nope/SKILL.md" } }),
            json!({ "jsonrpc": "2.0", "id": 6, "method": "resources/list",
                    "params": { "_meta": meta } }),
        ]);
        let listed = &answers[0]["result"];
        assert_eq!(listed["resultType"], "complete");
        assert_eq!(listed["cacheScope"], "public");
        assert_eq!(listed["skills"][0]["uri"], skill);
        assert!(listed["skills"][0]["resources"].as_array().unwrap().len() > 1);
        assert_eq!(answers[1]["result"]["skill"], listed["skills"][0]);
        let read = &answers[2]["result"];
        assert_eq!(read["resultType"], "complete");
        assert!(read["ttlMs"].as_u64().is_some());
        let text = read["contents"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("---\nname: uml-modeling\n"));
        assert_eq!(listed["skills"][0]["resources"][0]["size"], text.len());
        for answer in &answers[3..5] {
            assert_eq!(answer["error"]["code"], -32602);
            assert!(answer["error"]["data"]["uri"].is_string());
        }
        assert_eq!(answers[5]["result"]["resources"], json!([]));
    }

    #[test]
    fn an_unknown_version_in_a_request_names_the_supported_ones() {
        let answers = exchange(&[json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/list",
            "params": { "_meta": { "io.modelcontextprotocol/protocolVersion": "1900-01-01" } } })]);
        let error = &answers[0]["error"];
        assert_eq!(answers[0]["id"], 7);
        assert_eq!(error["code"], -32022);
        assert_eq!(error["data"]["requested"], "1900-01-01");
        assert_eq!(error["data"]["supported"][0], "2026-07-28");
        assert!(error["data"]["supported"].as_array().unwrap().contains(&json!("2025-06-18")));
    }
}
