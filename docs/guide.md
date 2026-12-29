# ゲームの書き方

ゲームは `games/<名前>` に置く Rust のパッケージで、シーンの JSON とロジックのコードからなる。

## 作業の流れ

1. `new_game` でひな形を作る。
2. `assets/` のシーンと `src/lib.rs` を書く。
3. `check` でシーンを、`test` でロジックを確かめる。
4. `query` で状態を、`shot` で見た目を確かめる。
5. パズルのように状態の数が限られるなら、`rules` を書いて `explore` で詰みを探す。

MCP の道具は次のコマンドと同じ処理をする。使える指定はコマンドを付けずに実行すると出る。

```bash
cargo run -p engine-tool -- new <名前>
cargo run -p <名前> -- check
cargo run -p <名前> -- query --ticks 60 --entity Main/Player
cargo run -p <名前> -- query --ticks 600 --every 60 --entity Main/Player --inputs target/inputs.json
cargo run -p <名前> -- shot --output target/a.png --ticks 60
cargo run -p <名前> -- run
cargo run -p <名前> -- view
cargo test -p <名前>
```

`run` は窓を開いて遊ぶ。`view` は、一時停止、巻き戻し、選んだものの定義場所の表示ができる。

`query` に `--every` を付けると、その間隔ごとの状態が並ぶ。入力のファイルには 1 回分ずつの入力を並べ、同じ入力が続くところは `repeat` でまとめる。

```json
[{ "repeat": 60, "input": { "x": 1 } }, { "x": 0 }]
```

## シーン

ファイル名は `<名前>.scene.json` にする。プレハブはなく、シーンの中に別のシーンを置く。

```json
{
  "params": { "hp": { "type": "u32", "default": 3 } },
  "root": {
    "name": "Enemy",
    "components": { "Health": { "max": "$hp" } },
    "children": [
      {
        "name": "Bar",
        "scene": "ui/bar.scene.json",
        "args": { "width": 2 },
        "transform": { "position": [0, 1.2, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1] }
      }
    ]
  }
}
```

- 引数の型は `bool`、`i32`、`u32`、`f32`、`string`。既定値が必要で、使わない引数はエラーになる。
- 置く側が変えられるのは `args` と `transform` だけ。`scene` を書いたエンティティには `components` と `children` を書けない。
- `root` には `transform` を書けない。
- 同じ親の下では名前を重ねられない。
- `$` で始まる文字列は `$$` と書く。

右手系で、Y が上、-Z が前、1 単位は 1 メートル。回転は度数で書く。2D は XY 平面に置き、Z が大きいものほど手前に描く。

## 用意されたコンポーネント

項目の一覧は `schema` で分かる。

| 名前 | 内容 |
|---|---|
| `Camera` | 映す範囲と背景の色。`{"projection": {"orthographic": {"width": 9, "height": 16}}, "background": [0, 0, 0]}` か `{"perspective": {"fov": 60}}` |
| `Sprite` | 画像か、色を付けた長方形 |
| `Text` | 文字。中央ぞろえ |
| `Mesh` | 箱（`box`）、球（`sphere`）、円柱（`cylinder`） |
| `Model` | glTF のモデル。`.glb` にまとめる |
| `Sun` | 平行光線と影。3D では必ず置く |
| `UiRect` | UI の範囲。`Sprite`、`Text`、`Button` と一緒に付ける |
| `Button` | 押せる範囲 |
| `Hidden` | 自分と子を描かず、ボタンも押せなくする。物理には影響しない |
| `Music` | 繰り返し流す音楽 |

色は 0 から 1 の `[赤, 緑, 青, 不透明度]`。画像は PNG と JPEG、音は WAV、OGG、MP3、FLAC を使える。

UI の単位は画面の短い辺を 360 とする長さ。中心は「親の左下 + 親の大きさ × `anchor` + `offset`」、大きさは「`size` + 親の大きさ × `fill`」になる。

UI は画面の形に合わせて並べ替わらない。縦画面と横画面のどちらで遊ぶかを決めて配置する。

3D では、カメラ、`Sun`、床、動くものを次のように置く。光は `Sun` の前（-Z）へ進むので、X の回転を負にすると上から照らす。

```json
{
  "root": {
    "name": "Main",
    "children": [
      {
        "name": "Camera",
        "transform": { "position": [0, 8, 8], "rotation": [-45, 0, 0] },
        "components": {
          "Camera": { "projection": { "perspective": { "fov": 50 } }, "background": [0.1, 0.1, 0.2] }
        }
      },
      { "name": "Sun", "transform": { "rotation": [-60, 30, 0] }, "components": { "Sun": {} } },
      {
        "name": "Floor",
        "components": {
          "Mesh": { "shape": "box", "size": [10, 1, 10] },
          "Collider3d": { "shape": { "box": [10, 1, 10] } }
        }
      },
      {
        "name": "Ball",
        "transform": { "position": [0, 2, 0] },
        "components": {
          "Mesh": { "shape": "sphere", "size": [1, 1, 1] },
          "Body3d": { "kind": "dynamic" },
          "Collider3d": { "shape": { "ball": 0.5 } }
        }
      }
    ]
  }
}
```

カメラに対象を追わせるには、物理の後の処理で、対象の位置にずれを足して `world.transform_mut(camera)` に入れる。例は `games/marble` にある。

## ロジック

`Game` を実装し、状態を進める関数を `systems` に書いた順に動かす。1 秒は 60 回で、`engine::TICKS_PER_SECOND` を使う。

```rust
fn hurt(world: &mut World, input: &Input) {
    let targets: Vec<Entity> = world.query::<Health>().map(|(entity, _)| entity).collect();
    for entity in targets {
        if let Some(health) = world.get_mut::<Health>(entity) {
            health.max = health.max.saturating_sub(input.damage);
        }
    }
}
```

- 次の状態は今の `World` と入力だけで決める。時刻や `HashMap`、標準の `f32::sin` などは使えない。三角関数は `engine::libm`、乱数は `world.random_u64()` を使う。
- 状態はすべてコンポーネントに置く。`static` な変数や `#[serde(skip)]` を使わない。
- 消すには `world.despawn`、後でまた使うものを隠すには `Hidden` を付ける。
- 実行中にシーンを置くには `world.spawn_scene(パス, 名前, json!({ 引数 }), 親, Transform)` を使う。1 つずつ作るなら `world.spawn(名前, 親, Transform)` と `world.insert` を使う。
- 別の面に進むときと最初からやり直すときは、`world.change_scene(パス, json!({ 引数 }))` を使う。その回の処理が終わった後ですべてを消し、シーンを開く。残るのは経過した回数と乱数だけなので、引き継ぐ値は引数で渡す。
- 音は `world.play(パス)` で鳴らす。パスはコンポーネントに `AssetPath` 型の項目を作り、シーンに書く。ファイルがなければ `check` で分かる。

`World` でよく使う関数は次のとおり。

```rust
fn query<T>(&self) -> impl Iterator<Item = (Entity, &T)>
fn get<T>(&self, entity: Entity) -> Option<&T>
fn get_mut<T>(&mut self, entity: Entity) -> Option<&mut T>
fn insert<T>(&mut self, entity: Entity, component: T) -> bool
fn remove<T>(&mut self, entity: Entity) -> Option<T>
fn transform(&self, entity: Entity) -> Option<&Transform>
fn transform_mut(&mut self, entity: Entity) -> Option<&mut Transform>
fn children(&self, entity: Entity) -> &[Entity]
fn parent(&self, entity: Entity) -> Option<Entity>
fn name(&self, entity: Entity) -> Option<&str>
fn path(&self, entity: Entity) -> Option<String>  // 例: "Main/Player"
fn tick(&self) -> u64
```

## 操作

`Game::input` で、画面と機器の状態をゲームの入力に変える。ゲームのロジックからは機器の状態に触れない。

- キー: `frame.held(Key::Left)`、`frame.pressed(Key::Space)`
- ボタン: `frame.clicked::<Restart>()`。ボタンのエンティティに自分のコンポーネント `Restart` を付けておく。値も読めるので、`LevelButton { level: 3 }` のように使える。
- 押し続けるボタン: `frame.holding::<Control>()`。指ごとに調べるので、移動とジャンプを同時に押せる。
- 払う動き: `frame.swiped()`
- 2D で押した位置: `frame.pointer_on_plane()`
- 指そのもの: `frame.pointer()`、すべての指なら `frame.devices.pointers`。`position` と `start`（押し始めた位置）は UI の単位で、左下からの位置を表す。引いて操作するなら `pointer.position - pointer.start` を使う。

キーは `Up`、`Down`、`Left`、`Right`、`Space`、`Enter`、`Escape`、`Char('A')` など。指の `phase` は `Pressed`（この回に押した）、`Held`、`Released`（この回に離した）のどれか。

テストでは `Devices::click(world, "Main/Restart")` で、ボタンを押した状態を作れる。隠れているボタンなら `None` になる。

```rust
let mut simulation =
    Simulation::<Main>::start(&Assets::open(ASSETS).unwrap(), Main::START_SCENE, 0).unwrap();
simulation.step(&Input { x: 1, ..Input::default() });

let devices = Devices::click(simulation.world(), "Main/Restart").unwrap();
let input = Main::input(&Frame { world: simulation.world(), devices: &devices });
simulation.step(&input);
```

## 物理

`register` で `physics::d2::register(registry)`、`systems` で `physics::d2::system()` を呼ぶ。3D なら `d3` を使う。速度を決める処理の後、結果を見る処理の前に置く。

```json
"Body2d": { "kind": "dynamic", "lock_rotation": true },
"Collider2d": { "shape": { "capsule": { "height": 1.8, "radius": 0.4 } } }
```

- 形は `{"box": [幅, 高さ]}`、`{"ball": 半径}`、`{"capsule": {...}}`。`Body` を付けなければ動かない壁になる。
- 動かすときは `Body` の `velocity` を変える。
- `"sensor": true` の当たり判定は、通り抜けられるが重なりは分かる。
- コードでの型の名前は `physics::d2::Body` と `physics::d2::Collider`、シーンでの名前は `Body2d` と `Collider2d` になる。3D も同じ形で、`d3` と `Body3d` を使う。

物理の結果は次の関数で調べる。3D では `Vec2` にあたる値が 3 つの数になる。

```rust
fn touches(world: &World, entity: Entity) -> Vec<Touch>  // 触れている相手
fn grounded(world: &World, entity: Entity) -> bool       // 足場に乗っているか
fn raycast(world: &World, from: [f32; 2], direction: [f32; 2], distance: f32, ignore: Option<Entity>)
    -> Option<(Entity, f32)>                             // 線が最初に当たる相手と距離
```

`Touch` の `other` は相手、`normal` は相手から自分へ向かう向き。センサーとの重なりでは `normal` が 0 になる。

## 詰みの検査

`Game::rules` に、選べる操作、常に成り立つ条件、クリアの条件を書く。手数のようにルールに影響しない値は別のコンポーネントに分け、`const RECORD_ONLY: bool = true;` を付ける。付けないと、状態の数が限りなく増える。例は `games/escape` と `games/sokoban` にある。

## iOS と Android

`src/lib.rs` に `app::mobile!(Main);` を書き、`mobile.json` にアプリの名前と ID を書く。どちらもひな形に入っている。

```bash
cargo run -p engine-tool -- build ios <名前>
cargo run -p engine-tool -- build android <名前>
```

iOS はシミュレータ用のアプリ、Android は APK ができる。`--release` で配布用、iOS の `--device` で実機用になる。実機に入れるには `mobile.json` の `ios_team` に Apple の開発チームの ID を書く。Android の配布用のファイル（AAB）には署名が付かないので、自分の鍵で署名する。

| `mobile.json` の項目 | 内容 |
|---|---|
| `name`、`id`、`version`、`build` | アプリの名前、ストアで見分ける ID、版、版ごとに増やす番号 |
| `landscape` | 横画面にするなら `true` |
| `icon` | 1024x1024 の PNG |
| `plugins` | 使うプラグインのフォルダ。例: `["plugins/fake_ads"]` |
| `ios_info` | `Info.plist` に足す項目 |
| `android_meta_data` | `AndroidManifest.xml` に足す `meta-data` |

必要な道具は、iOS が Xcode、Android が SDK、NDK、Gradle。場所は環境変数 `IOS_DEVELOPER_DIR`、`ANDROID_HOME`、`ANDROID_NDK_HOME`、`GRADLE` で指定できる。

## ネイティブの SDK

広告や課金の SDK は、`plugins/<名前>` に Swift と Java で書いたプラグインから呼ぶ。`plugins/fake_ads` を写して作る。

```json
{
  "name": "ads",
  "ios": {
    "class": "MyAds",
    "packages": [{ "url": "https://github.com/...", "version": "1.0.0", "products": ["..."] }]
  },
  "android": { "class": "myads.MyAds", "dependencies": ["group:name:1.0.0"] }
}
```

ゲームからは `world.call_native("ads", json!({ "show": "rewarded" }))` で頼む。返事は後の回に `frame.devices.native` に届くので、`Game::input` でゲームの入力に変える。返事も入力として記録されるので、再生のときに SDK は要らない。例は `games/jumper` にある。

パソコンの `run` と `view` では、プラグインの代わりに返事をする処理をゲームの `main` で登録する。

```rust
use std::process::ExitCode;

use engine::serde_json::json;

fn main() -> ExitCode {
    app::native::stand_in(|request| {
        (request.plugin == "ads").then(|| json!({ "rewarded": true }))
    });
    app::main::<my_game::Main>(my_game::ASSETS)
}
```

返した値は同じプラグインからの返事として届く。`None` を返した要求はターミナルに表示される。iOS と Android はこの `main` を通らないので、代役は使われない。
