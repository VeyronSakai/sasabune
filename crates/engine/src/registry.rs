use std::any::Any;
use std::collections::BTreeMap;

use schemars::{JsonSchema, SchemaGenerator};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::assets::AssetPath;
use crate::entity::Entity;
use crate::json::{self, ReadError};
use crate::scene::SceneSource;
use crate::world::World;

/// Data attached to an entity. `NAME` is the name written in scene files.
///
/// Everything inside is serialized and included in the state hash. Do not use fields marked
/// `#[serde(skip)]`, as they would escape the reproducibility check.
pub trait Component: Any + Clone + Serialize + DeserializeOwned + JsonSchema {
    const NAME: &'static str;
    /// Set to `true` for records that do not affect the rules, such as move counts or elapsed time.
    /// `explore` treats states that differ only in these values as the same.
    const RECORD_ONLY: bool = false;
}

/// Data that exists only once in the whole game, such as the internal state of the physics engine.
/// Cannot be written in scenes.
pub trait Resource: Any + Clone + Serialize {
    const NAME: &'static str;
}

pub(crate) trait AnyComponent {
    fn insert(self: Box<Self>, world: &mut World, entity: Entity);
}

impl<T: Component> AnyComponent for T {
    fn insert(self: Box<Self>, world: &mut World, entity: Entity) {
        world.insert(entity, *self);
    }
}

pub(crate) struct ReadComponent {
    pub component: Box<dyn AnyComponent>,
    pub assets: Vec<String>,
}

#[derive(Clone)]
struct Entry {
    read: fn(&Value) -> Result<ReadComponent, ReadError>,
    schema: fn(&mut SchemaGenerator) -> Value,
}

/// The list of components that can be written in scene files.
#[derive(Clone)]
pub struct Registry {
    entries: BTreeMap<&'static str, Entry>,
}

impl Default for Registry {
    fn default() -> Self {
        let mut registry = Self { entries: BTreeMap::new() };
        crate::view::register(&mut registry);
        registry
    }
}

impl Registry {
    pub fn component<T: Component>(&mut self) -> &mut Self {
        let entry = Entry {
            read: |value| {
                let (component, assets) = AssetPath::collect(|| json::read::<T>(value));
                Ok(ReadComponent { component: Box::new(component?), assets })
            },
            schema: |generator| generator.subschema_for::<T>().into(),
        };
        let old = self.entries.insert(T::NAME, entry);
        assert!(old.is_none(), "component `{}` is registered twice", T::NAME);
        self
    }

    pub(crate) fn read(
        &self,
        name: &str,
        value: &Value,
    ) -> Option<Result<ReadComponent, ReadError>> {
        self.entries.get(name).map(|entry| (entry.read)(value))
    }

    pub(crate) fn names(&self) -> Vec<&'static str> {
        self.entries.keys().copied().collect()
    }

    /// The JSON Schema for scene files and components. It does not express `$param_name`, which can
    /// be written in place of a value.
    pub fn schema(&self) -> Value {
        let mut generator = SchemaGenerator::default();
        let scene: Value = generator.subschema_for::<SceneSource>().into();
        let components: serde_json::Map<String, Value> = self
            .entries
            .iter()
            .map(|(name, entry)| (name.to_string(), (entry.schema)(&mut generator)))
            .collect();
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "scene": scene,
            "components": components,
            "$defs": generator.take_definitions(true),
        })
    }
}
