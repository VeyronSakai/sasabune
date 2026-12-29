# Writing a game

A game is a Rust package in `games/<name>`, made of scene JSON files and logic code.

## Workflow

1. Create a skeleton with `new_game`.
2. Write the scenes in `assets/` and the logic in `src/lib.rs`.
3. Check the scenes with `check` and the logic with `test`.
4. Inspect the state with `query` and the visuals with `shot`.
5. If the number of states is limited, as in a puzzle, write `rules` and look for dead ends with `explore`.

The MCP tools do the same work as the commands below. Run a game without a command to see the available options.

```bash
cargo run -p engine-tool -- new <name>
cargo run -p <name> -- check
cargo run -p <name> -- query --ticks 60 --entity Main/Player
cargo run -p <name> -- query --ticks 600 --every 60 --entity Main/Player --inputs target/inputs.json
cargo run -p <name> -- shot --output target/a.png --ticks 60
cargo run -p <name> -- run
cargo run -p <name> -- view
cargo test -p <name>
```

`run` opens a window to play in. `view` can pause, rewind and show where a selected object is defined.

With `--every`, `query` lists the state at that interval. An input file lists one input per tick, and `repeat` groups consecutive identical inputs.

```json
[{ "repeat": 60, "input": { "x": 1 } }, { "x": 0 }]
```

## Scenes

Name the files `<name>.scene.json`. There are no prefabs: place a scene inside another scene instead.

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

- Parameter types are `bool`, `i32`, `u32`, `f32` and `string`. A default value is required, and an unused parameter is an error.
- The placing scene can change only `args` and `transform`. An entity with `scene` cannot have `components` or `children`.
- `root` cannot have a `transform`.
- Names must be unique among the children of one parent.
- Write a string that starts with `$` as `$$`.

Coordinates are right-handed: Y is up, -Z is forward, and 1 unit is 1 meter. Rotations are in degrees. 2D content sits on the XY plane, and a larger Z is drawn closer to the viewer.

## Built-in components

Use `schema` to list the fields.

| Name | Description |
|---|---|
| `Camera` | Visible area and background color. `{"projection": {"orthographic": {"width": 9, "height": 16}}, "background": [0, 0, 0]}` or `{"perspective": {"fov": 60}}` |
| `Sprite` | An image or a colored rectangle |
| `Text` | Text, centered |
| `Mesh` | A box (`box`), sphere (`sphere`) or cylinder (`cylinder`) |
| `Model` | A glTF model, packed as a single `.glb` |
| `Sun` | Directional light and shadows. Always place one in 3D |
| `UiRect` | A UI area. Use it together with `Sprite`, `Text` or `Button` |
| `Button` | A pressable area |
| `Hidden` | Stops drawing the entity and its children, and disables their buttons. Does not affect physics |
| `Music` | Looping music |

Colors are `[red, green, blue, opacity]` from 0 to 1. Images can be PNG or JPEG, and sounds can be WAV, OGG, MP3 or FLAC.

UI lengths are in units where the shorter side of the screen is 360. The center is "bottom left of the parent + parent size × `anchor` + `offset`", and the size is "`size` + parent size × `fill`".

The UI does not rearrange itself to fit the shape of the screen. Decide whether the game is played in portrait or landscape before laying it out.

In 3D, place a camera, a `Sun`, a floor and a moving object as follows. Light travels toward the front (-Z) of the `Sun`, so a negative X rotation lights the scene from above.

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

To make the camera follow a target, add an offset to the target's position in a system that runs after physics, and store it through `world.transform_mut(camera)`. See `games/marble` for an example.

## Logic

Implement `Game`. The functions that advance the state run in the order listed in `systems`. There are 60 ticks per second; use `engine::TICKS_PER_SECOND`.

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

- The next state must depend only on the current `World` and the input. The clock, `HashMap` and standard functions such as `f32::sin` are not allowed. Use `engine::libm` for trigonometry and `world.random_u64()` for random numbers.
- Keep all state in components. Do not use `static` variables or `#[serde(skip)]`.
- Use `world.despawn` to remove an entity, and `Hidden` to hide one you will use again.
- To place a scene at run time, use `world.spawn_scene(path, name, json!({ args }), parent, Transform)`. To build entities one at a time, use `world.spawn(name, parent, Transform)` and `world.insert`.
- To move to another level or start over, use `world.change_scene(path, json!({ args }))`. It removes everything after the current tick finishes and then opens the scene. Only the tick count and the random state survive, so pass any values to carry over as arguments.
- Play sounds with `world.play(path)`. Give a component a field of type `AssetPath` and write the path in the scene. `check` reports missing files.

These are the most commonly used `World` functions.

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
fn path(&self, entity: Entity) -> Option<String>  // e.g. "Main/Player"
fn tick(&self) -> u64
```

## Input

`Game::input` turns the state of the screen and devices into the game's input. The game logic never touches device state.

- Keys: `frame.held(Key::Left)`, `frame.pressed(Key::Space)`
- Buttons: `frame.clicked::<Restart>()`. Attach your own `Restart` component to the button entity. Its values are readable too, so you can use something like `LevelButton { level: 3 }`.
- Held buttons: `frame.holding::<Control>()`. Each finger is checked separately, so a player can move and jump at the same time.
- Swipes: `frame.swiped()`
- Position pressed in 2D: `frame.pointer_on_plane()`
- The finger itself: `frame.pointer()`, or `frame.devices.pointers` for all fingers. `position` and `start` (where the press began) are in UI units, measured from the bottom left. For drag controls, use `pointer.position - pointer.start`.

Keys include `Up`, `Down`, `Left`, `Right`, `Space`, `Enter`, `Escape` and `Char('A')`. The `phase` of a finger is `Pressed` (pressed on this tick), `Held` or `Released` (released on this tick).

In tests, `Devices::click(world, "Main/Restart")` creates the state in which that button is clicked. It returns `None` if the button is hidden.

```rust
let mut simulation =
    Simulation::<Main>::start(&Assets::open(ASSETS).unwrap(), Main::START_SCENE, 0).unwrap();
simulation.step(&Input { x: 1, ..Input::default() });

let devices = Devices::click(simulation.world(), "Main/Restart").unwrap();
let input = Main::input(&Frame { world: simulation.world(), devices: &devices });
simulation.step(&input);
```

## Physics

Call `physics::d2::register(registry)` in `register` and `physics::d2::system()` in `systems`. Use `d3` for 3D. Place it after the systems that set velocities and before the systems that read the results.

```json
"Body2d": { "kind": "dynamic", "lock_rotation": true },
"Collider2d": { "shape": { "capsule": { "height": 1.8, "radius": 0.4 } } }
```

- Shapes are `{"box": [width, height]}`, `{"ball": radius}` and `{"capsule": {...}}`. Without a `Body`, a collider is an immovable wall.
- To move a body, change the `velocity` of its `Body`.
- A collider with `"sensor": true` can be passed through but still reports overlaps.
- The types are named `physics::d2::Body` and `physics::d2::Collider` in code, and `Body2d` and `Collider2d` in scenes. 3D works the same way, with `d3` and `Body3d`.

Use these functions to read the results. In 3D, the two-number vectors have three numbers.

```rust
fn touches(world: &World, entity: Entity) -> Vec<Touch>  // what the entity is touching
fn grounded(world: &World, entity: Entity) -> bool       // whether it stands on something
fn raycast(world: &World, from: [f32; 2], direction: [f32; 2], distance: f32, ignore: Option<Entity>)
    -> Option<(Entity, f32)>                             // the first entity hit and its distance
```

In a `Touch`, `other` is the other entity and `normal` points from it toward this entity. For overlaps with a sensor, `normal` is 0.

## Finding dead ends

In `Game::rules`, write the available actions, the conditions that must always hold and the condition for clearing the game. Move values that do not affect the rules, such as a move counter, into a separate component with `const RECORD_ONLY: bool = true;`. Without it, the number of states grows without limit. See `games/escape` and `games/sokoban` for examples.

## iOS and Android

Write `app::mobile!(Main);` in `src/lib.rs`, and the app name and ID in `mobile.json`. The skeleton already includes both.

```bash
cargo run -p engine-tool -- build ios <name>
cargo run -p engine-tool -- build android <name>
```

This builds a simulator app for iOS and an APK for Android. Add `--release` for a distribution build, and `--device` on iOS for a physical device. To install on a device, set `ios_team` in `mobile.json` to your Apple development team ID. The Android distribution file (AAB) is unsigned, so sign it with your own key.

| `mobile.json` field | Description |
|---|---|
| `name`, `id`, `version`, `build` | App name, store ID, version, and a number that increases with each version |
| `landscape` | `true` for landscape |
| `icon` | A 1024x1024 PNG |
| `plugins` | Folders of the plugins to use, e.g. `["plugins/fake_ads"]` |
| `ios_info` | Entries to add to `Info.plist` |
| `android_meta_data` | `meta-data` to add to `AndroidManifest.xml` |

iOS builds need Xcode. Android builds need the SDK, the NDK and Gradle. You can set their locations with the environment variables `IOS_DEVELOPER_DIR`, `ANDROID_HOME`, `ANDROID_NDK_HOME` and `GRADLE`.

## Native SDKs

Call ad and purchase SDKs from a plugin written in Swift and Java in `plugins/<name>`. Start from a copy of `plugins/fake_ads`.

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

The game sends a request with `world.call_native("ads", json!({ "show": "rewarded" }))`. The reply arrives in `frame.devices.native` on a later tick, so turn it into the game's input in `Game::input`. Replies are recorded as input, so replays do not need the SDK. See `games/jumper` for an example.

For `run` and `view` on a computer, register a function in the game's `main` that replies in place of the plugin.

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

The returned value arrives as a reply from the same plugin. Requests answered with `None` are printed to the terminal. iOS and Android do not run this `main`, so the stand-in is never used there.
