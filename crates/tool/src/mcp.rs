//! The MCP server. Reads and writes one JSON-RPC message per line.
//!
//! Every tool only calls the game's executable or cargo. They go through `cargo run` each time, so
//! source changes take effect without restarting the server.

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::{fs, io};

use serde_json::{Map, Value, json};

use crate::project;

const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub fn serve(root: &Path) -> Result<(), String> {
    let mut output = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) => answer(root, &request),
            Err(error) => Some(failure(Value::Null, -32700, &error.to_string())),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}").and_then(|()| output.flush()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn failure(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Notifications get no reply.
fn answer(root: &Path, request: &Value) -> Option<Value> {
    let id = request.get("id")?.clone();
    let params = &request["params"];
    let result = match request["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let wanted = params["protocolVersion"].as_str().unwrap_or_default();
            let version =
                VERSIONS.iter().find(|version| **version == wanted).unwrap_or(&VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "engine", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Read guide first. After changing scenes or code, call check and test, then use shot to see how it looks.",
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let empty = Map::new();
            let arguments = params["arguments"].as_object().unwrap_or(&empty);
            match call(root, params["name"].as_str().unwrap_or_default(), arguments) {
                Ok((content, is_error)) => json!({ "content": content, "isError": is_error }),
                Err(message) => {
                    json!({ "content": [{ "type": "text", "text": message }], "isError": true })
                }
            }
        }
        other => return Some(failure(id, -32601, &format!("`{other}` is not supported"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Arguments that decide how a run advances. They become the CLI options of the same names.
const PROGRESS: [(&str, &str, &str); 5] = [
    ("scene", "string", "Scene to open. Defaults to the game's first scene"),
    ("seed", "integer", "Random seed. Defaults to 0"),
    (
        "inputs",
        "array",
        "List of inputs, one per tick. The shape depends on the game's Input. Write {\"repeat\": 30, \"input\": {...}} for a run of the same input",
    ),
    (
        "ticks",
        "integer",
        "Number of ticks to advance, at 60 per second. Ticks beyond inputs run with no input",
    ),
    ("replay", "string", "Recording to use instead of inputs, as a path from the engine folder"),
];

fn tools() -> Vec<Value> {
    let tool = |name: &str,
                description: &str,
                progress: &[&str],
                extra: Value,
                required: &[&str]| {
        let mut properties = Map::new();
        if name != "guide" {
            let what =
                if name == "new_game" { "Name of the game to create" } else { "Name of the game" };
            properties.insert("game".into(), json!({ "type": "string", "description": what }));
        }
        for (key, kind, about) in PROGRESS.iter().filter(|(key, ..)| progress.contains(key)) {
            properties.insert((*key).into(), json!({ "type": kind, "description": about }));
        }
        properties.extend(extra.as_object().cloned().unwrap_or_default());
        json!({
            "name": name,
            "description": description,
            "inputSchema": { "type": "object", "properties": properties, "required": required },
        })
    };
    let all = ["scene", "seed", "inputs", "ticks", "replay"];
    let game = ["game"];
    let record =
        json!({ "record": { "type": "string", "description": "File to save the recording to" } });
    vec![
        tool("guide", "Read the guide to writing a game.", &[], json!({}), &[]),
        tool("new_game", "Create the skeleton of a new game in games/.", &[], json!({}), &game),
        tool(
            "check",
            "Check every scene and return the problems with their locations.",
            &[],
            json!({}),
            &game,
        ),
        tool("schema", "Return a JSON Schema of what a scene can contain.", &[], json!({}), &game),
        tool("test", "Run the game's tests.", &[], json!({}), &game),
        tool(
            "run",
            "Run without a screen and return the hash of the final state.",
            &all,
            record.clone(),
            &game,
        ),
        tool(
            "query",
            "Advance the game and return the transforms and components of its entities.",
            &all,
            json!({ "entity": { "type": "string", "description": "Path of the entity to inspect. Example: Main/Player" },
                "every": { "type": "integer", "description": "Also return the state every this many ticks" } }),
            &game,
        ),
        tool(
            "shot",
            "Advance the game and return the screen as an image.",
            &all,
            json!({ "size": { "type": "string", "description": "Width x height. Defaults to 720x1280" } }),
            &game,
        ),
        tool(
            "explore",
            "Search the reachable states for dead ends and inputs that break the rules. Needs Game::rules.",
            &["scene", "seed"],
            json!({
                "record": record["record"],
                "max_states": { "type": "integer", "description": "Maximum number of states to search" },
            }),
            &game,
        ),
        tool(
            "replay",
            "Play back a recording and check that it reaches the same states.",
            &[],
            json!({ "file": { "type": "string", "description": "Recording file" } }),
            &["game", "file"],
        ),
    ]
}

type Content = (Vec<Value>, bool);

fn text(text: impl Into<String>) -> Value {
    json!({ "type": "text", "text": text.into() })
}

fn call(root: &Path, name: &str, arguments: &Map<String, Value>) -> Result<Content, String> {
    if name == "guide" {
        let guide = fs::read_to_string(root.join("docs/guide.md")).map_err(|e| e.to_string())?;
        return Ok((vec![text(guide)], false));
    }
    let known = tools();
    let tool = known.iter().find(|tool| tool["name"] == name).ok_or("there is no such tool")?;
    let properties = &tool["inputSchema"]["properties"];
    if let Some(unknown) = arguments.keys().find(|key| properties.get(key.as_str()).is_none()) {
        return Err(format!("`{name}` has no argument `{unknown}`"));
    }
    let game = arguments.get("game").and_then(Value::as_str).ok_or("game is required")?;
    if name == "new_game" {
        return project::create(root, game).map(|message| (vec![text(message)], false));
    }
    project::check_game(root, game)?;
    let mut command = Command::new("cargo");
    command.current_dir(root);
    if name == "test" {
        command.args(["test", "--quiet", "--package", game]);
        let (success, stdout, stderr) = run(command)?;
        return Ok((vec![text(format!("{stdout}{stderr}"))], !success));
    }

    let work = root.join("target/mcp");
    fs::create_dir_all(&work).map_err(|error| error.to_string())?;
    command.args(["run", "--quiet", "--package", game, "--", name]);
    if name == "run" {
        command.arg("--headless");
    }
    let shot = work.join(format!("{game}.png"));
    if name == "shot" {
        command.arg("--output").arg(&shot);
    }
    for (key, value) in arguments.iter().filter(|(key, _)| *key != "game") {
        let value = match (key.as_str(), value) {
            ("inputs", value) => {
                let path = work.join(format!("{game}.inputs.json"));
                fs::write(&path, value.to_string()).map_err(|error| error.to_string())?;
                path.into_os_string()
            }
            (_, Value::String(value)) => value.into(),
            (_, value) => value.to_string().into(),
        };
        if key != "file" {
            command.arg(format!("--{}", key.replace('_', "-")));
        }
        command.arg(value);
    }
    let (success, stdout, stderr) = run(command)?;
    let mut content = vec![text(format!("{stdout}{stderr}"))];
    if name == "shot"
        && serde_json::from_str::<Value>(&stdout).is_ok_and(|r| r["output"].is_string())
    {
        let png = fs::read(&shot).map_err(|error| error.to_string())?;
        content.push(json!({ "type": "image", "mimeType": "image/png", "data": base64(&png) }));
    }
    Ok((content, !success))
}

fn run(mut command: Command) -> Result<(bool, String, String), String> {
    // Standard input is used to communicate with the client, so do not pass it to the child.
    let output = command.stdin(Stdio::null()).output().map_err(|error| error.to_string())?;
    let read = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    Ok((output.status.success(), read(output.stdout), read(output.stderr)))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let at = |index: usize| u32::from(chunk.get(index).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for position in 0..4 {
            if position <= chunk.len() {
                out.push(TABLE[(bits >> (18 - position * 6)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_に変える() {
        assert_eq!(
            ["", "f", "fo", "foo", "foob"].map(|t| base64(t.as_bytes())),
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }

    #[test]
    fn 通知に答えず_知らないものは断る() {
        let root = Path::new(".");
        assert!(answer(root, &json!({ "method": "notifications/initialized" })).is_none());
        let reply = answer(root, &json!({ "id": 1, "method": "nothing" })).unwrap();
        assert_eq!(reply["error"]["code"], -32601);
        let bad = json!({ "id": 2, "method": "tools/call",
            "params": { "name": "check", "arguments": { "game": "../x" } } });
        assert_eq!(answer(root, &bad).unwrap()["result"]["isError"], true);
        let odd = json!({ "id": 3, "method": "tools/call",
            "params": { "name": "check", "arguments": { "game": "x", "output": "y" } } });
        assert_eq!(answer(root, &odd).unwrap()["result"]["isError"], true);
    }
}
