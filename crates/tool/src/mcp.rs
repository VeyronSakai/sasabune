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
                "instructions": "最初に guide を読む。シーンやコードを変えたら check と test を呼び、shot で見た目を確かめる。",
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
        other => return Some(failure(id, -32601, &format!("`{other}` には対応していません"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Arguments that decide how a run advances. They become the CLI options of the same names.
const PROGRESS: [(&str, &str, &str); 5] = [
    ("scene", "string", "開くシーン。省くとゲームの最初のシーン"),
    ("seed", "integer", "乱数の種。省くと 0"),
    (
        "inputs",
        "array",
        "1 回ごとの入力の列。形はゲームの Input による。続くところは {\"repeat\": 30, \"input\": {...}} と書ける",
    ),
    ("ticks", "integer", "進める回数。1 秒は 60 回。inputs より多ければ、残りは何も操作しない"),
    ("replay", "string", "inputs の代わりに使う記録のファイル。エンジンのフォルダからのパス"),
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
                if name == "new_game" { "作るゲームの名前" } else { "ゲームの名前" };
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
    let record = json!({ "record": { "type": "string", "description": "記録を保存するファイル" } });
    vec![
        tool("guide", "ゲームの書き方の案内を読む。", &[], json!({}), &[]),
        tool("new_game", "games/ に新しいゲームのひな形を作る。", &[], json!({}), &game),
        tool("check", "すべてのシーンを検査し、問題を場所つきで返す。", &[], json!({}), &game),
        tool("schema", "シーンに書ける内容を JSON Schema で返す。", &[], json!({}), &game),
        tool("test", "ゲームのテストを実行する。", &[], json!({}), &game),
        tool("run", "画面なしで実行し、最後の状態のハッシュを返す。", &all, record.clone(), &game),
        tool(
            "query",
            "進めた後の、エンティティの位置とコンポーネントを返す。",
            &all,
            json!({ "entity": { "type": "string", "description": "調べるエンティティのパス。例: Main/Player" },
                "every": { "type": "integer", "description": "この回数ごとに、途中の状態も返す" } }),
            &game,
        ),
        tool(
            "shot",
            "進めた後の画面を画像で返す。",
            &all,
            json!({ "size": { "type": "string", "description": "幅x高さ。省くと 720x1280" } }),
            &game,
        ),
        tool(
            "explore",
            "起こりうる状態を調べ、ルールを破る操作の列や詰みを探す。Game::rules が要る。",
            &["scene", "seed"],
            json!({
                "record": record["record"],
                "max_states": { "type": "integer", "description": "調べる状態の数の上限" },
            }),
            &game,
        ),
        tool(
            "replay",
            "記録を再生し、同じ状態になるかを確かめる。",
            &[],
            json!({ "file": { "type": "string", "description": "記録のファイル" } }),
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
    let tool =
        known.iter().find(|tool| tool["name"] == name).ok_or("そのような道具はありません")?;
    let properties = &tool["inputSchema"]["properties"];
    if let Some(unknown) = arguments.keys().find(|key| properties.get(key.as_str()).is_none()) {
        return Err(format!("`{name}` に `{unknown}` という引数はありません"));
    }
    let game = arguments.get("game").and_then(Value::as_str).ok_or("game が必要です")?;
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
