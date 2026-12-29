# sasabune

AI エージェントがゲームを書き、動かし、検査するための Rust 製ゲームエンジン。2D と 3D のゲームを、macOS、iOS、Android で動かせる。開発の初期段階で、実機ではまだ確かめていない。

- [ゲームの書き方](docs/guide.md)

## 試し方

```bash
cargo run -p marble -- run
cargo run -p jumper -- view
cargo run -p escape -- explore
```

1 つ目は 3D の玉転がしを遊ぶ。2 つ目は 2D のジャンプゲームを、巻き戻しのできるビューアで開く。3 つ目は脱出ゲームの詰みを探す。

新しいゲームは次のコマンドで作る。

```bash
cargo run -p engine-tool -- new <名前>
```

Claude Code から MCP サーバーで同じ操作を使うには、このフォルダの直下に次の内容で `.mcp.json` を作る。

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

コマンドの結果は JSON で出る。終了コードは、成功が 0、ゲームの問題が見つかったときが 1、使い方の誤りや読み書きの失敗が 2、調べきれなかったときが 3 になる。

## 構成

| 場所 | 内容 |
|---|---|
| `crates/engine` | シーンの読み込みと検査、状態の更新、記録と再生、詰みの探索、CLI |
| `crates/physics` | 2D と 3D の物理 |
| `crates/app` | 描画、文字、音、ビューア、iOS と Android での起動 |
| `crates/tool` | ひな形の作成、スマートフォン向けのビルド、MCP サーバー |
| `plugins/fake_ads` | 広告の SDK の代わりをする、プラグインの見本 |
| `games` | 見本のゲーム |

## テスト

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo kani -p engine
```

## ライセンス

[MIT](LICENSE-MIT) と [Apache License 2.0](LICENSE-APACHE) のどちらかを選んで使える。

このリポジトリに送られたコードは、送った人が別に断らない限り、同じ 2 つのライセンスで提供されたものとして扱う。
