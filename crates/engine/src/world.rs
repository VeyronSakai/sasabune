use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use glam::Mat4;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use xxhash_rust::xxh3::Xxh3;

use crate::assets::AssetPath;
use crate::diagnostic::Diagnostic;
use crate::entity::{Entities, Entity};
use crate::input::NativeMessage;
use crate::registry::{Component, Resource};
use crate::scene::{Args, Loader};
use crate::transform::Transform;

/// A hash computed from the entire state. The same state gives the same value even on a different
/// OS or CPU.
///
/// The exception is NaN, whose bit pattern can vary by CPU. Do not leave NaN in the state.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StateHash(u128);

impl fmt::Display for StateHash {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl fmt::Debug for StateHash {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for StateHash {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for StateHash {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        u128::from_str_radix(&text, 16).map(Self).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Serialize)]
struct Node {
    name: String,
    parent: Option<Entity>,
    children: Vec<Entity>,
    transform: Transform,
}

struct Column<T>(Vec<Option<T>>);

trait AnyColumn {
    fn remove(&mut self, index: usize);
    fn is_record_only(&self) -> bool;
    fn json(&self, index: usize) -> Option<Value>;
    fn hash(&self, hasher: &mut Xxh3);
    fn clone_box(&self) -> Box<dyn AnyColumn>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: Component> AnyColumn for Column<T> {
    fn remove(&mut self, index: usize) {
        if let Some(slot) = self.0.get_mut(index) {
            *slot = None;
        }
    }
    fn is_record_only(&self) -> bool {
        T::RECORD_ONLY
    }
    fn json(&self, index: usize) -> Option<Value> {
        let value = self.0.get(index)?.as_ref()?;
        Some(serde_json::to_value(value).unwrap_or_else(|error| error.to_string().into()))
    }
    fn hash(&self, hasher: &mut Xxh3) {
        // Trailing empty slots depend on past history, so include only the slots that have a value.
        for (index, value) in self.0.iter().enumerate() {
            if let Some(value) = value {
                feed(hasher, &(T::NAME, index as u32, value));
            }
        }
    }
    fn clone_box(&self) -> Box<dyn AnyColumn> {
        Box::new(Column(self.0.clone()))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

trait AnyResource {
    fn hash(&self, hasher: &mut Xxh3);
    fn clone_box(&self) -> Box<dyn AnyResource>;
    fn as_any(&self) -> &dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

impl<T: Resource> AnyResource for T {
    fn hash(&self, hasher: &mut Xxh3) {
        feed(hasher, &(T::NAME, self));
    }
    fn clone_box(&self) -> Box<dyn AnyResource> {
        Box::new(self.clone())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

fn feed(hasher: &mut Xxh3, value: &impl Serialize) {
    let bytes = postcard::to_allocvec(value).expect("the state cannot be serialized");
    hasher.update(&bytes);
}

/// The entire state of the game. Apart from the input, anything that affects the result of `step`
/// lives only here.
pub struct World {
    tick: u64,
    random: u64,
    entities: Entities,
    nodes: Vec<Option<Node>>,
    columns: BTreeMap<&'static str, (TypeId, Box<dyn AnyColumn>)>,
    resources: BTreeMap<&'static str, Box<dyn AnyResource>>,
    /// Where it was written in the scene file. It does not affect the rules, so it is left out of
    /// the hash.
    origins: BTreeMap<Entity, String>,
    /// The sounds to play and the native requests for this tick. They only go out; the game cannot
    /// read them.
    sounds: Vec<AssetPath>,
    native: Vec<NativeMessage>,
    /// Scenes already read. They do not change during execution.
    loader: Option<Rc<RefCell<Loader>>>,
    /// The scene to open at the end of this tick.
    next_scene: Option<(String, Args)>,
}

impl Clone for World {
    fn clone(&self) -> Self {
        Self {
            tick: self.tick,
            random: self.random,
            entities: self.entities.clone(),
            nodes: self.nodes.clone(),
            columns: self
                .columns
                .iter()
                .map(|(name, (id, column))| (*name, (*id, column.clone_box())))
                .collect(),
            resources: self
                .resources
                .iter()
                .map(|(n, value)| (*n, (**value).clone_box()))
                .collect(),
            origins: self.origins.clone(),
            sounds: self.sounds.clone(),
            native: self.native.clone(),
            loader: self.loader.clone(),
            next_scene: self.next_scene.clone(),
        }
    }
}

impl World {
    pub fn new(seed: u64) -> Self {
        Self {
            tick: 0,
            random: seed,
            entities: Entities::default(),
            nodes: Vec::new(),
            columns: BTreeMap::new(),
            resources: BTreeMap::new(),
            origins: BTreeMap::new(),
            sounds: Vec::new(),
            native: Vec::new(),
            loader: None,
            next_scene: None,
        }
    }

    pub(crate) fn set_loader(&mut self, loader: Loader) {
        self.loader = Some(Rc::new(RefCell::new(loader)));
    }

    /// Places a scene. Write `args` like `json!({ "speed": 3 })`.
    ///
    /// On failure, places nothing and returns the reason. Also fails if `parent` is already gone.
    pub fn spawn_scene(
        &mut self,
        path: &str,
        name: impl Into<String>,
        args: Value,
        parent: Option<Entity>,
        transform: Transform,
    ) -> Result<Entity, Vec<Diagnostic>> {
        let failed = |code, message: &str| Err(vec![Diagnostic::new(path, "", code, message)]);
        let Value::Object(args) = args else {
            return failed("invalid-args", "the arguments must be a JSON object");
        };
        if parent.is_some_and(|parent| !self.contains(parent)) {
            return failed("missing-parent", "the parent entity does not exist");
        }
        let Some(loader) = self.loader.clone() else {
            return failed("no-scenes", "this World was not started from a scene");
        };
        let mut loader = loader.borrow_mut();
        let args = args.into_iter().collect();
        let entity = loader.place(path, &args, Some(&name.into()), parent, transform, self);
        let problems = loader.finish();
        match entity {
            Some(entity) if problems.is_empty() => Ok(entity),
            _ => {
                entity.map(|entity| self.despawn(entity));
                Err(problems)
            }
        }
    }

    /// Once this tick's processing ends, removes everything and opens `path`. Opening the same
    /// scene starts over from the beginning.
    ///
    /// Only the number of elapsed ticks and the random number state remain, so pass values to carry
    /// over in `args`. Panics if the scene cannot be opened. Mistakes in the scene are found
    /// beforehand by `check`.
    pub fn change_scene(&mut self, path: impl Into<String>, args: Value) {
        let Value::Object(args) = args else {
            panic!("the arguments of change_scene must be a JSON object");
        };
        self.next_scene = Some((path.into(), args.into_iter().collect()));
    }

    pub(crate) fn finish_scene_change(&mut self) {
        let Some((path, args)) = self.next_scene.take() else { return };
        let Some(loader) = self.loader.clone() else {
            panic!("this World was not started from a scene");
        };
        self.entities = Entities::default();
        self.nodes.clear();
        self.columns.clear();
        self.resources.clear();
        self.origins.clear();
        let mut loader = loader.borrow_mut();
        loader.place(&path, &args, None, None, Transform::IDENTITY, self);
        let problems = loader.finish();
        assert!(problems.is_empty(), "cannot open `{path}`: {problems:#?}");
    }

    /// The number of ticks advanced since the start.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub(crate) fn advance(&mut self) {
        self.tick += 1;
    }

    pub(crate) fn clear_requests(&mut self) {
        self.sounds.clear();
        self.native.clear();
    }

    /// Plays a sound once.
    pub fn play(&mut self, sound: AssetPath) {
        self.sounds.push(sound);
    }

    /// Sends a request to a native plugin. The reply arrives in `Devices::native`.
    pub fn call_native(&mut self, plugin: impl Into<String>, payload: Value) {
        self.native.push(NativeMessage { plugin: plugin.into(), payload });
    }

    #[doc(hidden)]
    pub fn requests(&self) -> (&[AssetPath], &[NativeMessage]) {
        (&self.sounds, &self.native)
    }

    pub fn resource<T: Resource>(&self) -> Option<&T> {
        (**self.resources.get(T::NAME)?).as_any().downcast_ref()
    }

    pub fn insert_resource<T: Resource>(&mut self, resource: T) {
        self.resources.insert(T::NAME, Box::new(resource));
    }

    /// Takes it out. Put it back with `insert_resource` when done.
    pub fn take_resource<T: Resource>(&mut self) -> Option<T> {
        let resource = self.resources.remove(T::NAME)?;
        resource.into_any().downcast().ok().map(|resource| *resource)
    }

    /// The next random number (SplitMix64).
    pub fn random_u64(&mut self) -> u64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Returns `None` if `parent` is already gone.
    pub fn spawn(
        &mut self,
        name: impl Into<String>,
        parent: Option<Entity>,
        transform: Transform,
    ) -> Option<Entity> {
        if parent.is_some_and(|parent| !self.contains(parent)) {
            return None;
        }
        let entity = self.entities.spawn();
        let index = entity.index as usize;
        if self.nodes.len() <= index {
            self.nodes.resize(index + 1, None);
        }
        self.nodes[index] =
            Some(Node { name: name.into(), parent, children: Vec::new(), transform });
        if let Some(parent) = parent.and_then(|parent| self.node_mut(parent)) {
            parent.children.push(entity);
        }
        Some(entity)
    }

    /// Removes the children as well. Returns `false` if it is already gone.
    pub fn despawn(&mut self, entity: Entity) -> bool {
        let Some(node) = self.node(entity) else { return false };
        if let Some(parent) = node.parent.and_then(|parent| self.node_mut(parent)) {
            parent.children.retain(|child| *child != entity);
        }
        let mut stack = vec![entity];
        while let Some(entity) = stack.pop() {
            let index = entity.index as usize;
            if let Some(node) = self.nodes[index].take() {
                stack.extend(node.children.iter().rev());
            }
            for (_, column) in self.columns.values_mut() {
                column.remove(index);
            }
            self.entities.despawn(entity);
            self.origins.remove(&entity);
        }
        true
    }

    pub fn contains(&self, entity: Entity) -> bool {
        self.entities.contains(entity)
    }

    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.entities.iter()
    }

    pub fn name(&self, entity: Entity) -> Option<&str> {
        self.node(entity).map(|node| node.name.as_str())
    }

    pub fn parent(&self, entity: Entity) -> Option<Entity> {
        self.node(entity)?.parent
    }

    /// Where it was written in the scene file. Entities created during execution have none.
    pub fn origin(&self, entity: Entity) -> Option<&str> {
        self.origins.get(&entity).map(String::as_str)
    }

    pub(crate) fn set_origin(&mut self, entity: Entity, origin: String) {
        self.origins.insert(entity, origin);
    }

    /// The names and values of the attached components.
    pub fn components(&self, entity: Entity) -> BTreeMap<&'static str, Value> {
        if !self.contains(entity) {
            return BTreeMap::new();
        }
        let index = entity.index as usize;
        self.columns.iter().filter_map(|(name, (_, c))| Some((*name, c.json(index)?))).collect()
    }

    pub fn children(&self, entity: Entity) -> &[Entity] {
        self.node(entity).map_or(&[], |node| &node.children)
    }

    /// The names from the topmost entity down, joined with `/`.
    pub fn path(&self, entity: Entity) -> Option<String> {
        let mut node = self.node(entity)?;
        let mut names = vec![node.name.as_str()];
        while let Some(parent) = node.parent {
            node = self.node(parent)?;
            names.push(&node.name);
        }
        names.reverse();
        Some(names.join("/"))
    }

    pub fn transform(&self, entity: Entity) -> Option<&Transform> {
        self.node(entity).map(|node| &node.transform)
    }

    pub fn transform_mut(&mut self, entity: Entity) -> Option<&mut Transform> {
        self.node_mut(entity).map(|node| &mut node.transform)
    }

    /// The transform matrix to world space.
    pub fn world_matrix(&self, entity: Entity) -> Option<Mat4> {
        let mut node = self.node(entity)?;
        let mut matrix = node.transform.to_matrix();
        while let Some(parent) = node.parent {
            node = self.node(parent)?;
            matrix = node.transform.to_matrix() * matrix;
        }
        Some(matrix)
    }

    /// If the entity is gone, does nothing and returns `false`.
    pub fn insert<T: Component>(&mut self, entity: Entity, component: T) -> bool {
        if !self.contains(entity) {
            return false;
        }
        let (id, column) = self
            .columns
            .entry(T::NAME)
            .or_insert_with(|| (TypeId::of::<T>(), Box::new(Column::<T>(Vec::new()))));
        assert!(*id == TypeId::of::<T>(), "two components are named `{}`", T::NAME);
        let column = &mut column
            .as_any_mut()
            .downcast_mut::<Column<T>>()
            .expect("the type was already checked")
            .0;
        let index = entity.index as usize;
        if column.len() <= index {
            column.resize_with(index + 1, || None);
        }
        column[index] = Some(component);
        true
    }

    pub fn remove<T: Component>(&mut self, entity: Entity) -> Option<T> {
        if !self.contains(entity) {
            return None;
        }
        self.column_mut::<T>()?.get_mut(entity.index as usize)?.take()
    }

    pub fn get<T: Component>(&self, entity: Entity) -> Option<&T> {
        if !self.contains(entity) {
            return None;
        }
        self.column::<T>()?.get(entity.index as usize)?.as_ref()
    }

    pub fn get_mut<T: Component>(&mut self, entity: Entity) -> Option<&mut T> {
        if !self.contains(entity) {
            return None;
        }
        self.column_mut::<T>()?.get_mut(entity.index as usize)?.as_mut()
    }

    /// The entities that have a `T`. The order is always the same.
    pub fn query<T: Component>(&self) -> impl Iterator<Item = (Entity, &T)> {
        self.column::<T>()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, value)| Some((self.entities.at(index)?, value.as_ref()?)))
    }

    pub fn hash(&self) -> StateHash {
        let mut hasher = Xxh3::new();
        feed(&mut hasher, &(self.tick, self.random, &self.entities, &self.nodes));
        for (_, column) in self.columns.values() {
            column.hash(&mut hasher);
        }
        self.resources.values().for_each(|resource| (**resource).hash(&mut hasher));
        StateHash(hasher.digest128())
    }

    /// A hash that excludes the number of elapsed ticks and records that do not affect the rules.
    pub(crate) fn rule_hash(&self) -> StateHash {
        let mut hasher = Xxh3::new();
        feed(&mut hasher, &(self.random, &self.entities, &self.nodes));
        for (_, column) in self.columns.values().filter(|(_, column)| !column.is_record_only()) {
            column.hash(&mut hasher);
        }
        self.resources.values().for_each(|resource| (**resource).hash(&mut hasher));
        StateHash(hasher.digest128())
    }

    fn column<T: Component>(&self) -> Option<&Vec<Option<T>>> {
        let (_, column) = self.columns.get(T::NAME)?;
        column.as_any().downcast_ref::<Column<T>>().map(|column| &column.0)
    }

    fn column_mut<T: Component>(&mut self) -> Option<&mut Vec<Option<T>>> {
        let (_, column) = self.columns.get_mut(T::NAME)?;
        column.as_any_mut().downcast_mut::<Column<T>>().map(|column| &mut column.0)
    }

    fn node(&self, entity: Entity) -> Option<&Node> {
        if !self.contains(entity) {
            return None;
        }
        self.nodes[entity.index as usize].as_ref()
    }

    fn node_mut(&mut self, entity: Entity) -> Option<&mut Node> {
        if !self.contains(entity) {
            return None;
        }
        self.nodes[entity.index as usize].as_mut()
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use schemars::JsonSchema;

    use super::*;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Health(u32);
    impl Component for Health {
        const NAME: &'static str = "Health";
    }

    #[test]
    fn 親を消すと子とコンポーネントも消える() {
        let mut world = World::new(0);
        let parent = world.spawn("Parent", None, Transform::IDENTITY).unwrap();
        let child = world.spawn("Child", Some(parent), Transform::IDENTITY).unwrap();
        world.insert(child, Health(3));
        assert!(world.despawn(parent));
        assert!(world.get::<Health>(child).is_none());
        assert_eq!(world.query::<Health>().count(), 0);
        assert!(world.spawn("Orphan", Some(parent), Transform::IDENTITY).is_none());

        // Even if the same slot is reused, the old ID cannot touch it.
        let reused = world.spawn("New", None, Transform::IDENTITY).unwrap();
        world.insert(reused, Health(9));
        assert!(world.get::<Health>(parent).is_none());
        assert!(!world.insert(parent, Health(1)));
    }

    #[test]
    fn 親の変換が子に掛かる() {
        let mut world = World::new(0);
        let parent = Transform { position: Vec3::X, scale: Vec3::splat(2.0), ..Default::default() };
        let parent = world.spawn("Parent", None, parent).unwrap();
        let child = Transform { position: Vec3::new(0.0, 0.0, -3.0), ..Default::default() };
        let child = world.spawn("Child", Some(parent), child).unwrap();
        let position = world.world_matrix(child).unwrap().transform_point3(Vec3::ZERO);
        assert_eq!(position, Vec3::new(1.0, 0.0, -6.0));
    }

    #[test]
    fn 複製は同じハッシュになり_変更すると変わる() {
        let mut world = World::new(7);
        let entity = world.spawn("A", None, Transform::IDENTITY).unwrap();
        world.insert(entity, Health(3));
        let mut copy = world.clone();
        assert_eq!(world.hash(), copy.hash());
        copy.get_mut::<Health>(entity).unwrap().0 = 2;
        assert_ne!(world.hash(), copy.hash());
        assert_eq!(world.get::<Health>(entity), Some(&Health(3)));
        let mut copy = world.clone();
        copy.random_u64();
        assert_ne!(world.hash(), copy.hash());
    }
}
