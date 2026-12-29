//! Checks the colors of rendered images. These need a GPU, so CI runs them only on macOS.

use std::fs;
use std::sync::{Arc, Mutex, MutexGuard};

use engine::cli::Session;
use engine::glam::Vec2;
use engine::schemars::{self, JsonSchema};
use engine::serde::{Deserialize, Serialize};
use engine::view::Button;
use engine::{Assets, Component, Devices, Frame, Game, Phase, Registry, Simulation, System, World};

use crate::host::Host;
use crate::shot::Camera;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
struct Start {}
impl Component for Start {
    const NAME: &'static str = "Start";
}

/// Native replies all arrive in a single global queue, so tests that use `Host` run one at a time.
fn alone() -> MutexGuard<'static, ()> {
    static HOST: Mutex<()> = Mutex::new(());
    HOST.lock().unwrap_or_else(|error| error.into_inner())
}

struct Sample;
impl Game for Sample {
    const NAME: &'static str = "sample";
    const START_SCENE: &'static str = "main.scene.json";
    type Input = bool;

    fn register(registry: &mut Registry) {
        registry.component::<Start>();
    }

    fn systems() -> Vec<System<bool>> {
        fn step(world: &mut World, started: &bool) {
            let moving: Vec<_> =
                world.entities().filter(|e| world.name(*e) == Some("Moving")).collect();
            for entity in moving {
                world.transform_mut(entity).unwrap().position.x += 0.01;
            }
            if *started {
                world.call_native("test", engine::serde_json::json!({ "started": true }));
            }
        }
        vec![System { name: "step", run: step }]
    }

    fn input(frame: &Frame) -> bool {
        frame.clicked::<Start>().is_some()
            || frame.devices.native.iter().any(|message| message.payload["again"] == true)
    }
}

const TWO: &str = r#"{ "root": { "name": "Main", "children": [
    { "name": "Camera", "components": { "Camera": {
        "projection": { "orthographic": { "width": 4, "height": 4 } }, "background": [0, 0, 1] } } },
    { "name": "Front", "transform": { "position": [1, 1, 1] },
      "components": { "Sprite": { "size": [1, 1], "color": [1, 0, 0, 1] } } },
    { "name": "Back", "transform": { "position": [1, 1, 0] },
      "components": { "Sprite": { "size": [2, 2], "color": [0, 1, 0, 1] } } },
    { "name": "Moving", "transform": { "position": [-1.5, -1.5, 0] },
      "components": { "Sprite": { "size": [0.5, 0.5] } } },
    { "name": "Title", "transform": { "position": [-1, 1, 0] },
      "components": { "Text": { "text": "あA", "size": 0.8 } } },
    { "name": "Panel", "components": {
        "UiRect": { "anchor": [0.5, 0], "offset": [0, 90], "size": [100, 40] },
        "Sprite": { "color": [1, 1, 0, 1] }, "Button": {}, "Start": {} } }
] } }"#;

const THREE: &str = r#"{ "root": { "name": "Main", "children": [
    { "name": "Camera", "transform": { "position": [0, 5, 0], "rotation": [-90, 0, 0] },
      "components": { "Camera": { "projection": { "perspective": { "fov": 60 } }, "background": [0, 0, 0] } } },
    { "name": "Sun", "transform": { "rotation": [-45, 90, 0] }, "components": { "Sun": { "ambient": 0.1 } } },
    { "name": "Floor", "components": { "Mesh": { "shape": "box", "size": [10, 0.1, 10] } } },
    { "name": "Ball", "transform": { "position": [0, 1, 0] },
      "components": { "Mesh": { "shape": "sphere", "color": [1, 0, 0, 1] } } },
    { "name": "Triangle", "transform": { "position": [-2, 0.2, 1.5] },
      "components": { "Model": { "file": "triangle.gltf" } } }
] } }"#;

/// A green triangle facing up, with sides of 1 meter.
fn triangle() -> String {
    let points: [f32; 9] = [-0.5, 0.0, 0.5, 0.5, 0.0, 0.5, 0.0, 0.0, -0.5];
    // `data:` URIs are only supported in Base64, so encode by hand.
    let raw: Vec<u8> = points.iter().flat_map(|p| p.to_le_bytes()).collect();
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let base64: String = raw
        .chunks_exact(3)
        .flat_map(|c| {
            let n = u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]);
            [18, 12, 6, 0].map(|shift| table[(n >> shift) as usize & 63] as char)
        })
        .collect();
    format!(
        r#"{{ "asset": {{ "version": "2.0" }}, "scene": 0, "scenes": [{{ "nodes": [0] }}],
        "nodes": [{{ "mesh": 0 }}],
        "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "material": 0 }}] }}],
        "materials": [{{ "pbrMetallicRoughness": {{ "baseColorFactor": [0, 1, 0, 1] }} }}],
        "accessors": [{{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [-0.5, 0, -0.5], "max": [0.5, 0, 0.5] }}],
        "bufferViews": [{{ "buffer": 0, "byteLength": 36 }}],
        "buffers": [{{ "byteLength": 36, "uri": "data:application/octet-stream;base64,{base64}" }}] }}"#
    )
}

fn session(main: &str) -> (tempfile::TempDir, Session<Sample>) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.scene.json"), main).unwrap();
    fs::write(dir.path().join("triangle.gltf"), triangle()).unwrap();
    let assets = Assets::open(dir.path()).unwrap();
    let session =
        Session { assets, scene: Sample::START_SCENE.into(), seed: 0, inputs: Vec::new() };
    (dir, session)
}

struct Picture(image::RgbaImage);

impl Picture {
    /// The color at a position where the top left is (0, 0) and the bottom right is (1, 1).
    fn at(&self, x: f32, y: f32) -> [u8; 3] {
        let (width, height) = self.0.dimensions();
        let pixel = self.0.get_pixel((x * width as f32) as u32, (y * height as f32) as u32);
        [pixel[0], pixel[1], pixel[2]]
    }
}

fn save(name: &str, png: &[u8]) -> Picture {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/shots");
    fs::create_dir_all(dir).unwrap();
    fs::write(format!("{dir}/{name}.png"), png).unwrap();
    Picture(image::load_from_memory(png).unwrap().into_rgba8())
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "GPU が要る")]
fn 平面の重なりと文字と_ui_を描く() {
    let (_dir, session) = session(TWO);
    let simulation: Simulation<Sample> = session.start().unwrap();
    let (png, warnings) =
        Camera::new().unwrap().shoot(&session.assets, simulation.world(), [400, 400], &[]).unwrap();
    let picture = save("two", &png);
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(picture.at(0.5, 0.95), [0, 0, 255], "背景");
    assert_eq!(picture.at(0.75, 0.25), [255, 0, 0], "先に書いても、Z が大きいものが手前");
    assert_eq!(picture.at(0.6, 0.25), [0, 255, 0]);
    assert_eq!(picture.at(0.5, 0.75), [255, 255, 0], "UI");
    let white = picture.0.pixels().filter(|p| p.0 == [255; 4]).count();
    assert!(white > 2800, "文字と白い四角: {white}");
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "GPU が要る")]
fn 立体とモデルと影を描く() {
    let (_dir, session) = session(THREE);
    let simulation: Simulation<Sample> = session.start().unwrap();
    let (png, warnings) =
        Camera::new().unwrap().shoot(&session.assets, simulation.world(), [400, 400], &[]).unwrap();
    let picture = save("three", &png);
    assert_eq!(warnings, Vec::<String>::new());
    let [r, g, b] = picture.at(0.5, 0.5);
    assert!(r > 100 && g < 30 && b < 30, "球: {:?}", [r, g, b]);
    let [r, g, b] = picture.at(0.16, 0.76);
    assert!(g > 100 && r < 30 && b < 30, "モデル: {:?}", [r, g, b]);
    // The light comes from the +X side, so the shadow falls on the -X side.
    let (lit, dark) = (picture.at(0.7, 0.5)[0], picture.at(0.3, 0.5)[0]);
    assert!(lit > dark + 60, "明るい床 {lit}、影 {dark}");
}

#[test]
fn ボタンを押すと入力になり_ネイティブに伝わって返事が次の入力になる() {
    let _alone = alone();
    let (_dir, session) = session(TWO);
    let simulation: Simulation<Sample> = session.start().unwrap();
    let world = simulation.world();
    let button = world.query::<Button>().next().unwrap().0;
    let click = Devices::click(world, &world.path(button).unwrap()).unwrap();
    assert!(Sample::input(&Frame { world, devices: &click }));

    let received = Arc::new(Mutex::new(Vec::new()));
    let log = received.clone();
    crate::native::stand_in(move |message| {
        let mut log = log.lock().unwrap();
        log.push(message.clone());
        (log.len() == 1).then(|| engine::serde_json::json!({ "again": true }))
    });
    let position = click.pointers[0].position;
    let mut host = Host::new(session, false, None).unwrap();
    host.pointer(0, Phase::Pressed, position);
    host.advance(0.017);
    host.pointer(0, Phase::Released, position);
    host.advance(0.017);
    host.advance(0.017);
    host.advance(0.017);
    assert_eq!(host.inputs, [false, true, true, false]);
    let received = received.lock().unwrap();
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].payload["started"], true);
}

#[test]
fn ビューアで巻き戻しても同じ状態になり_続きから遊べる() {
    let _alone = alone();
    let (_dir, session) = session(TWO);
    let mut host = Host::new(session, true, None).unwrap();
    let mut hashes = vec![host.world().hash()];
    for _ in 0..150 {
        host.advance(1.0 / 60.0 + 1e-5);
        if host.world().tick() as usize == hashes.len() {
            hashes.push(host.world().hash());
        }
    }
    let end = host.world().tick() as usize;
    assert!(end >= 149);
    for tick in [0, 59, 60, 61, 130, end] {
        host.seek(tick);
        assert_eq!(host.world().hash(), hashes[tick], "{tick}");
    }
    host.nudge(-10);
    assert_eq!(host.world().hash(), hashes[end - 10]);
    host.advance(1.0);
    assert_eq!(host.world().hash(), hashes[end - 10], "一時停止中は進まない");
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "GPU が要る")]
fn ビューアで選ぶと_書かれた場所が出る() {
    let _alone = alone();
    let (_dir, session) = session(TWO);
    let mut host = Host::new(session, true, None).unwrap();
    host.resize(Vec2::new(360.0, 640.0), Devices::idle(Vec2::new(360.0, 640.0)).safe);
    host.advance(0.5);
    host.pointer(0, Phase::Pressed, Vec2::new(30.0, 20.0));
    host.pointer(0, Phase::Released, Vec2::new(30.0, 20.0));
    // A width of 4 meters maps to 360, so (1, 1) is 90 away from the center along each axis.
    host.pointer(0, Phase::Pressed, Vec2::new(270.0, 410.0));
    let overlays = host.overlays();
    let shown = overlays.iter().any(|overlay| {
        matches!(overlay, crate::render::Overlay::Label { text, .. }
            if text.contains("Main/Front") && text.contains("main.scene.json#root.children[1]"))
    });
    assert!(shown);
    let (png, _) =
        Camera::new().unwrap().shoot(host.assets(), host.world(), [540, 960], &overlays).unwrap();
    save("viewer", &png);
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "GPU が要る")]
fn 画面が色を変換しなくても同じ色になる() {
    let (_dir, session) = session(THREE);
    let simulation: Simulation<Sample> = session.start().unwrap();
    let shoot = |format| {
        let mut camera = Camera::with_format(format).unwrap();
        let (png, _) = camera.shoot(&session.assets, simulation.world(), [400, 400], &[]).unwrap();
        save("format", &png)
    };
    let expected = shoot(wgpu::TextureFormat::Rgba8UnormSrgb);
    let actual = shoot(wgpu::TextureFormat::Rgba8Unorm);
    for at in [(0.5, 0.5), (0.16, 0.76), (0.3, 0.5), (0.8, 0.8)] {
        let (a, b) = (expected.at(at.0, at.1), actual.at(at.0, at.1));
        assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1), "{at:?}: {a:?} {b:?}");
    }
}
