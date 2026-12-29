# sasabune

A game engine written in Rust, built for AI agents to write, run and check games. It runs 2D and 3D games on macOS, iOS and Android.

It is at an early stage. The sample games have run on an iPhone, but not yet on a physical Android device. Command output and the text in the sample games are currently in Japanese.

- [Writing a game](docs/guide.md)

## Getting started

```bash
cargo run -p marble -- run
cargo run -p jumper -- view
cargo run -p escape -- explore
```

The first command plays a 3D marble game. The second opens a 2D platformer in a viewer that can rewind. The third searches an escape game for dead ends.

Create a new game with:

```bash
cargo run -p engine-tool -- new <name>
```

To use the same operations from Claude Code through the MCP server, create `.mcp.json` in the root of this repository:

```json
{
  "mcpServers": {
    "engine": {
      "command": "cargo",
      "args": ["run", "--quiet", "--package", "engine-tool", "--", "mcp"]
    }
  }
}
```

Games print their results as JSON and use these exit codes:

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | A problem was found in the game |
| 2 | Wrong usage, or a file could not be read or written |
| 3 | The search stopped before covering every state |

## Layout

| Path | Contents |
|---|---|
| `crates/engine` | Scene loading and checking, state updates, recording and replay, dead-end search, CLI |
| `crates/physics` | 2D and 3D physics |
| `crates/app` | Rendering, text, audio, the viewer, and startup on iOS and Android |
| `crates/tool` | Project skeletons, mobile builds, the MCP server |
| `plugins/fake_ads` | A sample plugin that stands in for an ad SDK |
| `games` | Sample games |

## Tests

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo kani -p engine
```

The last command needs [Kani](https://model-checking.github.io/kani/).

## License

[MIT](LICENSE)
