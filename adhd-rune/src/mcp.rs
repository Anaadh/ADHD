//! `adhd --mcp`: an MCP server on stdio that passes each tool call to a running ADHD window, and
//! `adhd --music`, which the shell commands `play`, `skip`, `prev` and `np` use.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

use crate::control;

const INSTRUCTIONS: &str = "Controls the tabs of the ADHD terminal this agent may be running in. Call list_tabs \
    first; the entry with self=true is your own tab, so do not type into it or close it. The browser_* tools drive \
    a browser window the user watches live beside the terminal. notes_pads lists and manages the user's persistent \
    scratch pads; notes_read and notes_write read and change them.";

/// Asks the window. The reply has `ok`, `text` and sometimes `image` and `mime`.
fn ask(request: &Value) -> Value {
    let failed = |text: &str| json!({"ok": false, "text": text});
    match control::call(&request.to_string()) {
        None => failed("No ADHD window is running. Start ADHD first."),
        Some(reply) => serde_json::from_str(&reply)
            .unwrap_or_else(|_| failed("ADHD sent a reply that is not JSON.")),
    }
}

/// `--music <action>`. Returns the exit code.
pub fn music(action: &str) -> i32 {
    let action = if action.is_empty() { "status" } else { action };
    let reply = ask(&json!({"tool": "music", "args": {"action": action.to_lowercase()}}));
    let _ = writeln!(
        std::io::stdout(),
        "{}",
        reply["text"].as_str().unwrap_or_default()
    );
    i32::from(reply["ok"] != true)
}

pub fn serve() {
    let caller = std::env::var("ADHD_TAB").unwrap_or_default();
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle(&line, &caller, ask)
            && writeln!(out, "{reply}").and_then(|()| out.flush()).is_err()
        {
            return;
        }
    }
}

/// Answers one JSON-RPC message. Notifications have no answer.
fn handle(line: &str, caller: &str, ask: impl Fn(&Value) -> Value) -> Option<Value> {
    let error = |id: &Value, code: i32, message: String| {
        Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
    };
    let Some(message) = serde_json::from_str::<Value>(line)
        .ok()
        .filter(Value::is_object)
    else {
        return error(&Value::Null, -32700, "Parse error".into());
    };
    let id = message.get("id")?;
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "adhd", "version": env!("CARGO_PKG_VERSION")},
            "instructions": INSTRUCTIONS,
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let args = if params["arguments"].is_object() {
                params["arguments"].clone()
            } else {
                json!({})
            };
            let reply = ask(&json!({"tool": params["name"], "caller": caller, "args": args}));
            let ok = reply["ok"] == true;
            let mut content =
                vec![json!({"type": "text", "text": reply["text"].as_str().unwrap_or_default()})];
            if ok && reply["image"].is_string() {
                content.push(
                    json!({"type": "image", "data": reply["image"], "mimeType": reply["mime"]}),
                );
            }
            json!({"content": content, "isError": !ok})
        }
        method => return error(id, -32601, format!("Method not found: {method}")),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

pub fn tools() -> Value {
    serde_json::from_str(include_str!("tools.json")).expect("tools.json is checked by a test")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_answered() {
        let ask = |request: &Value| {
            assert_eq!(
                (&request["tool"], &request["caller"]),
                (&json!("read_tab"), &json!("3"))
            );
            json!({"ok": true, "text": "hello"})
        };
        let call = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"read_tab","arguments":{"id":1}}}"#;
        let reply = handle(call, "3", ask).unwrap();
        assert_eq!(
            (&reply["id"], &reply["result"]["content"][0]["text"]),
            (&json!(7), &json!("hello"))
        );
        let none = |_: &Value| unreachable!();
        assert!(handle(r#"{"method":"notifications/initialized"}"#, "", none).is_none());
        assert_eq!(handle("{", "", none).unwrap()["error"]["code"], -32700);
        let list = handle(r#"{"id":1,"method":"tools/list"}"#, "", none).unwrap();
        assert!(
            list["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["inputSchema"]["type"] == "object")
        );
    }
}
