//! ゲームの実行ファイルに付くコマンド。結果は標準出力に JSON で書く。
//!
//! 終了コードは、成功が 0、問題が見つかったときが 1、使い方の誤りや読み書きの失敗が 2、
//! `explore` が上限に達し、問題がないと言い切れないときが 3。

use std::fs;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;

use glam::EulerRot;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::assets::Assets;
use crate::json::{self, ReadError};
use crate::sim::{Game, Replay, ReplayError, Simulation};
use crate::{Diagnostic, Entity, ExploreError, World, check, explore};

const USAGE: &str = "\
使い方: <ゲーム> <コマンド> [--assets <フォルダ>]
  check                     すべてのシーンを検査する
  schema                    シーンに書ける内容を JSON Schema で出す
  run --headless [進め方] [--record <ファイル>]
                            画面なしで実行する
  run [--scene <パス>] [--seed <数>] [--record <ファイル>]
                            窓を開いて遊ぶ
  view [進め方]             窓を開き、一時停止、巻き戻し、選択をしながら見る
  query [進め方] [--entity <パス>] [--every <回数>]
                            進めた後の状態を出す。--every を付けると、途中の状態もその間隔で出す
  shot --output <ファイル> [進め方] [--size <幅>x<高さ>]
                            進めた後の画面を PNG で保存する
  explore [--scene <パス>] [--seed <数>] [--max-states <数>] [--record <ファイル>]
                            起こりうる状態を調べ、ルールを破る操作の列を探す
  replay <ファイル>         記録を再生し、同じ状態になるかを確かめる

進め方: [--scene <パス>] [--seed <数>] [--inputs <ファイル>] [--ticks <回数>]
        または --replay <ファイル> [--ticks <回数>]
        --ticks が入力より多ければ、残りは何も操作しない
        入力は配列で書き、同じものが続くところは {\"repeat\": 30, \"input\": ...} と書ける";

/// 失敗の種類。
#[derive(Debug)]
pub enum Failure {
    /// ゲームの側に問題が見つかった。
    Found(Value),
    /// コマンドを実行できなかった。
    Unusable { code: &'static str, message: String },
}

pub fn unusable(code: &'static str, message: impl ToString) -> Failure {
    Failure::Unusable { code, message: message.to_string() }
}

fn found(problems: &[Diagnostic]) -> Failure {
    Failure::Found(json!({ "ok": false, "diagnostics": problems }))
}

/// 開始の状態と、進め方。
pub struct Session<G: Game> {
    pub assets: Assets,
    pub scene: String,
    pub seed: u64,
    pub inputs: Vec<G::Input>,
}

impl<G: Game> Session<G> {
    pub fn start(&self) -> Result<Simulation<G>, Failure> {
        Simulation::start(&self.assets, &self.scene, self.seed).map_err(|problems| found(&problems))
    }

    fn finish(&self) -> Result<Simulation<G>, Failure> {
        let mut simulation = self.start()?;
        self.inputs.iter().for_each(|input| simulation.step(input));
        Ok(simulation)
    }

    fn record(&self) -> Result<Replay<G::Input>, Failure> {
        Replay::record::<G>(&self.assets, &self.scene, self.seed, self.inputs.clone())
            .map_err(|problems| found(&problems))
    }
}

/// 画面を使うコマンド。中核は描画を知らないので、`app` が実装を渡す。
pub trait Screen<G: Game> {
    /// PNG を作る。読めない画像などの問題は 2 つ目の値で返す。
    fn shot(
        &self,
        assets: &Assets,
        world: &World,
        size: [u32; 2],
    ) -> Result<(Vec<u8>, Vec<String>), Failure>;
    /// 窓を開く。閉じられたら、そこまでの入力を返す。
    fn open(&self, session: Session<G>, viewer: bool) -> Result<Vec<G::Input>, Failure>;
}

/// 画面を使わないゲームの `main` から呼ぶ。`assets` は `--assets` がないときに使うフォルダ。
pub fn main<G: Game>(assets: &str) -> ExitCode {
    main_with::<G>(assets, None)
}

pub fn main_with<G: Game>(assets: &str, screen: Option<&dyn Screen<G>>) -> ExitCode {
    let (output, code) = match execute::<G>(std::env::args().skip(1).collect(), assets, screen) {
        Ok(output) if output["complete"] == false => (output, 3),
        Ok(output) => (output, 0),
        Err(Failure::Found(output)) => (output, 1),
        Err(Failure::Unusable { code, message }) => {
            (json!({ "ok": false, "error": { "code": code, "message": message } }), 2)
        }
    };
    println!("{output:#}");
    ExitCode::from(code)
}

fn execute<G: Game>(
    args: Vec<String>,
    assets: &str,
    screen: Option<&dyn Screen<G>>,
) -> Result<Value, Failure> {
    let mut args = args.into_iter();
    let command = args.next().ok_or_else(|| unusable("usage", USAGE))?;
    let mut options = Options::parse(args, assets)?;
    let screen = || screen.ok_or_else(|| unusable("screen", "このゲームは画面に対応していません"));
    match command.as_str() {
        "check" => {
            options.finish()?;
            let problems = check(&options.open()?, &G::registry(), G::START_SCENE);
            if !problems.is_empty() {
                return Err(found(&problems));
            }
            Ok(json!({ "ok": true, "diagnostics": [] }))
        }
        "schema" => {
            options.finish()?;
            Ok(G::registry().schema())
        }
        "run" => {
            let headless = std::mem::take(&mut options.headless);
            let record = options.record.take();
            if !headless
                && (options.inputs.is_some() || options.ticks.is_some() || options.replay.is_some())
            {
                return Err(unusable(
                    "usage",
                    "入力を指定して実行するときは --headless を付けてください",
                ));
            }
            let mut session = options.session::<G>()?;
            options.finish()?;
            if !headless {
                let (scene, seed) = (session.scene.clone(), session.seed);
                let inputs = screen()?.open(session, false)?;
                session = Session { assets: options.open()?, scene, seed, inputs };
            }
            let replay = session.record()?;
            if let Some(path) = &record {
                write_replay(path, &replay)?;
            }
            Ok(json!({
                "ok": true,
                "seed": session.seed,
                "ticks": replay.inputs.len(),
                "hash": replay.hashes.last(),
                "record": record,
            }))
        }
        "view" => {
            let session = options.session::<G>()?;
            options.finish()?;
            screen()?.open(session, true)?;
            Ok(json!({ "ok": true }))
        }
        "query" => {
            let filter = options.entity.take();
            let every = options.every.take();
            let session = options.session::<G>()?;
            options.finish()?;
            let list = |world: &World| -> Vec<Value> {
                world
                    .entities()
                    .map(|entity| (world.path(entity).unwrap_or_default(), entity))
                    .filter(|(path, _)| filter.as_ref().is_none_or(|filter| path == filter))
                    .map(|(path, entity)| describe(world, &path, entity))
                    .collect()
            };
            if let Some(every) = every {
                let mut simulation = session.start()?;
                let mut samples = vec![json!({ "tick": 0, "entities": list(simulation.world()) })];
                for (index, input) in session.inputs.iter().enumerate() {
                    simulation.step(input);
                    if (index + 1) % every == 0 {
                        samples.push(
                            json!({ "tick": index + 1, "entities": list(simulation.world()) }),
                        );
                    }
                }
                return Ok(json!({ "ok": true, "samples": samples }));
            }
            let simulation = session.finish()?;
            let world = simulation.world();
            let entities = list(world);
            if let Some(filter) = filter.as_ref().filter(|_| entities.is_empty()) {
                return Err(unusable(
                    "query",
                    format!("`{filter}` というエンティティはありません"),
                ));
            }
            let (sounds, native) = world.requests();
            Ok(json!({
                "ok": true,
                "tick": world.tick(),
                "hash": world.hash(),
                "entities": entities,
                "sounds": sounds,
                "native": native,
            }))
        }
        "shot" => {
            let output =
                options.output.take().ok_or_else(|| unusable("usage", "--output が必要です"))?;
            let size = options.size.take().unwrap_or([720, 1280]);
            let session = options.session::<G>()?;
            options.finish()?;
            let simulation = session.finish()?;
            let (png, warnings) = screen()?.shot(&session.assets, simulation.world(), size)?;
            fs::write(&output, png).map_err(|e| unusable("write", format!("{output}: {e}")))?;
            let result = json!({ "ok": warnings.is_empty(), "output": output, "size": size, "warnings": warnings });
            if warnings.is_empty() { Ok(result) } else { Err(Failure::Found(result)) }
        }
        "explore" => {
            let limit = options.max_states.take().unwrap_or(1_000_000);
            let record = options.record.take();
            let mut session = options.session::<G>()?;
            options.finish()?;
            if !session.inputs.is_empty() {
                return Err(unusable(
                    "usage",
                    "explore は開始の状態から調べます。入力は指定できません",
                ));
            }
            let result = explore::<G>(&session.assets, &session.scene, session.seed, limit)
                .map_err(|error| match error {
                    ExploreError::Scene(problems) => found(&problems),
                    ExploreError::NoRules => {
                        unusable("explore", "このゲームは Game::rules を実装していません")
                    }
                })?;
            let mut findings = Vec::new();
            for (index, finding) in result.findings.iter().enumerate() {
                let path = record.as_ref().map(|path| match index {
                    0 => path.clone(),
                    _ => format!("{path}.{}", index + 1),
                });
                if let Some(path) = &path {
                    session.inputs = finding.inputs.clone();
                    write_replay(path, &session.record()?)?;
                }
                findings.push(json!({
                    "kind": finding.kind,
                    "message": finding.kind.to_string(),
                    "inputs": finding.inputs,
                    "record": path,
                }));
            }
            let output = json!({
                "ok": findings.is_empty(),
                "complete": result.complete,
                "states": result.states,
                "findings": findings,
            });
            if result.findings.is_empty() { Ok(output) } else { Err(Failure::Found(output)) }
        }
        "replay" => {
            let path = options.file.take().ok_or_else(|| unusable("usage", USAGE))?;
            options.finish()?;
            let replay: Replay<G::Input> = read_file(&path)?;
            let simulation = replay.verify::<G>(&options.open()?).map_err(|error| match error {
                ReplayError::Scene(problems) => found(&problems),
                ReplayError::Diverged { tick, expected, actual } => Failure::Found(json!({
                    "ok": false,
                    "diverged": { "tick": tick, "expected": expected, "actual": actual },
                })),
                ReplayError::Format(format) => {
                    unusable("replay", format!("記録の形式 {format} には対応していません"))
                }
                ReplayError::Game(game) => unusable(
                    "replay",
                    format!("`{game}` の記録です。このゲームは `{}` です", G::NAME),
                ),
                ReplayError::HashCount { expected, actual } => unusable(
                    "replay",
                    format!("ハッシュが {expected} 個必要ですが、{actual} 個です"),
                ),
            })?;
            Ok(
                json!({ "ok": true, "ticks": replay.inputs.len(), "hash": simulation.world().hash() }),
            )
        }
        other => Err(unusable("usage", format!("`{other}` というコマンドはありません\n{USAGE}"))),
    }
}

/// エンティティ 1 つの中身。回転はシーンのファイルと同じく度数で表す。
pub fn describe(world: &World, path: &str, entity: Entity) -> Value {
    let transform = world.transform(entity).copied().unwrap_or_default();
    let (y, x, z) = transform.rotation.to_euler(EulerRot::YXZ);
    let rotation = [x, y, z].map(f32::to_degrees);
    json!({
        "path": path,
        "origin": world.origin(entity),
        "transform": {
            "position": transform.position,
            "rotation": rotation,
            "scale": transform.scale,
        },
        "components": world.components(entity),
    })
}

fn write_replay<I: Serialize>(path: &str, replay: &Replay<I>) -> Result<(), Failure> {
    let text = serde_json::to_string(replay).map_err(|error| unusable("write", error))?;
    fs::write(path, text + "\n").map_err(|error| unusable("write", format!("{path}: {error}")))
}

fn read_file<T: DeserializeOwned>(path: &str) -> Result<T, Failure> {
    let text = fs::read_to_string(path).map_err(|e| unusable("read", format!("{path}: {e}")))?;
    let value = json::parse(&text).map_err(|e| unusable("read", format!("{path}: {e}")))?;
    json::read(&value)
        .map_err(|ReadError { at, message }| unusable("read", format!("{path}: {at}: {message}")))
}

/// 入力の列を読む。`{"repeat": 回数, "input": 入力}` は、その回数だけ並べたものとして扱う。
fn read_inputs<I: DeserializeOwned + Clone>(path: &str) -> Result<Vec<I>, Failure> {
    const MAX: usize = 1_000_000;
    let mut inputs = Vec::new();
    for (index, value) in read_file::<Vec<Value>>(path)?.iter().enumerate() {
        let repeat = value.as_object().filter(|map| map.len() == 2 && map.contains_key("input"));
        let (count, input) = match repeat.and_then(|map| map.get("repeat")?.as_u64()) {
            Some(count) => (usize::try_from(count).unwrap_or(MAX), &value["input"]),
            None => (1, value),
        };
        let input: I = json::read(input).map_err(|ReadError { at, message }| {
            unusable("read", format!("{path}: [{index}] {at}: {message}"))
        })?;
        if inputs.len().saturating_add(count) > MAX {
            return Err(unusable("read", format!("{path}: 入力は {MAX} 回までです")));
        }
        inputs.extend(std::iter::repeat_n(input, count));
    }
    Ok(inputs)
}

/// 各コマンドは使う項目を取り出してから `finish` を呼ぶ。残りがあれば、使えない指定としてエラーになる。
#[derive(Default)]
struct Options {
    assets: PathBuf,
    headless: bool,
    inputs: Option<String>,
    ticks: Option<usize>,
    seed: Option<u64>,
    record: Option<String>,
    replay: Option<String>,
    scene: Option<String>,
    max_states: Option<usize>,
    entity: Option<String>,
    every: Option<NonZeroUsize>,
    output: Option<String>,
    size: Option<[u32; 2]>,
    file: Option<String>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>, assets: &str) -> Result<Self, Failure> {
        let mut options = Self { assets: assets.into(), ..Self::default() };
        while let Some(arg) = args.next() {
            let mut value =
                || args.next().ok_or_else(|| unusable("usage", format!("{arg} に値がありません")));
            let number = |error| unusable("usage", format!("{arg}: {error}"));
            match arg.as_str() {
                "--headless" => options.headless = true,
                "--assets" => options.assets = value()?.into(),
                "--inputs" => options.inputs = Some(value()?),
                "--ticks" => options.ticks = Some(value()?.parse().map_err(number)?),
                "--seed" => options.seed = Some(value()?.parse().map_err(number)?),
                "--scene" => options.scene = Some(value()?),
                "--max-states" => options.max_states = Some(value()?.parse().map_err(number)?),
                "--record" => options.record = Some(value()?),
                "--replay" => options.replay = Some(value()?),
                "--entity" => options.entity = Some(value()?),
                "--every" => options.every = Some(value()?.parse().map_err(number)?),
                "--output" => options.output = Some(value()?),
                "--size" => options.size = Some(parse_size(&value()?)?),
                _ if arg.starts_with('-') || options.file.is_some() => {
                    return Err(unusable("usage", format!("`{arg}` は使えません\n{USAGE}")));
                }
                _ => options.file = Some(arg),
            }
        }
        Ok(options)
    }

    fn open(&self) -> Result<Assets, Failure> {
        Assets::open(&self.assets)
            .map_err(|error| unusable("assets", format!("{}: {error}", self.assets.display())))
    }

    fn session<G: Game>(&mut self) -> Result<Session<G>, Failure> {
        let mut session = if let Some(path) = self.replay.take() {
            let replay: Replay<G::Input> = read_file(&path)?;
            Session {
                assets: self.open()?,
                scene: replay.scene,
                seed: replay.seed,
                inputs: replay.inputs,
            }
        } else {
            Session {
                assets: self.open()?,
                scene: self.scene.take().unwrap_or_else(|| G::START_SCENE.into()),
                seed: self.seed.take().unwrap_or(0),
                inputs: self.inputs.take().map_or(Ok(Vec::new()), |path| read_inputs(&path))?,
            }
        };
        if let Some(ticks) = self.ticks.take() {
            session.inputs.resize(ticks, G::Input::default());
        }
        Ok(session)
    }

    fn finish(&self) -> Result<(), Failure> {
        let unused = self.headless
            || self.inputs.is_some()
            || self.ticks.is_some()
            || self.seed.is_some()
            || self.record.is_some()
            || self.replay.is_some()
            || self.scene.is_some()
            || self.max_states.is_some()
            || self.entity.is_some()
            || self.every.is_some()
            || self.output.is_some()
            || self.size.is_some()
            || self.file.is_some();
        if unused {
            return Err(unusable(
                "usage",
                format!("このコマンドでは使えない指定があります\n{USAGE}"),
            ));
        }
        Ok(())
    }
}

fn parse_size(text: &str) -> Result<[u32; 2], Failure> {
    text.split_once('x')
        .and_then(|(width, height)| Some([width.parse().ok()?, height.parse().ok()?]))
        .filter(|size| size.iter().all(|side| (1..=4096).contains(side)))
        .ok_or_else(|| {
            unusable("usage", "--size は 720x1280 のように、1 から 4096 で書いてください")
        })
}
