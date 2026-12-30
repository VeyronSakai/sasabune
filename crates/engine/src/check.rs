use crate::assets::Assets;
use crate::diagnostic::Diagnostic;
use crate::registry::Registry;
use crate::scene::Loader;
use crate::world::World;

/// Expands every scene and returns the problems found. Empty means there are none.
pub fn check(assets: &Assets, registry: &Registry, start_scene: &str) -> Vec<Diagnostic> {
    let mut loader = Loader::new(assets, registry.clone());
    for path in assets.scenes() {
        loader.load(path, &mut World::new(0));
    }
    let mut problems = loader.finish();
    if !assets.contains(start_scene) {
        problems.push(missing_start(start_scene));
    }
    problems
}

pub(crate) fn load(
    assets: &Assets,
    registry: Registry,
    scene: &str,
    seed: u64,
) -> Result<World, Vec<Diagnostic>> {
    if !assets.contains(scene) {
        return Err(vec![missing_start(scene)]);
    }
    let mut world = World::new(seed);
    let mut loader = Loader::new(assets, registry);
    loader.load(scene, &mut world);
    let problems = loader.finish();
    if !problems.is_empty() {
        return Err(problems);
    }
    loader.read_all();
    world.set_loader(loader);
    Ok(world)
}

fn missing_start(scene: &str) -> Diagnostic {
    Diagnostic::new(scene, "", "missing-start-scene", "the scene to open first does not exist")
}
