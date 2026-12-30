use serde::{Deserialize, Serialize};

/// An entity ID. Even if the slot of a deleted entity is reused, the generation differs, so old IDs
/// stay invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Entity {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl Entity {
    /// Packs the ID into a single number. Used to hand it to things that can only hold a number,
    /// such as the physics engine.
    pub fn to_bits(self) -> u64 {
        u64::from(self.generation) << 32 | u64::from(self.index)
    }

    pub fn from_bits(bits: u64) -> Self {
        Self { index: bits as u32, generation: (bits >> 32) as u32 }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Entities {
    /// Even generations are unused, odd generations are in use.
    generations: Vec<u32>,
    free: Vec<u32>,
}

impl Entities {
    pub fn spawn(&mut self) -> Entity {
        let index = self.free.pop().unwrap_or_else(|| {
            let index = u32::try_from(self.generations.len()).expect("too many entities");
            self.generations.push(0);
            index
        });
        let generation = &mut self.generations[index as usize];
        *generation += 1;
        Entity { index, generation: *generation }
    }

    pub fn despawn(&mut self, entity: Entity) -> bool {
        if !self.contains(entity) {
            return false;
        }
        let generation = &mut self.generations[entity.index as usize];
        *generation += 1;
        // Do not reuse a slot that has run out of generations. This keeps old IDs from becoming
        // valid again.
        if *generation < u32::MAX - 1 {
            self.free.push(entity.index);
        }
        true
    }

    pub fn contains(&self, entity: Entity) -> bool {
        entity.generation % 2 == 1
            && self.generations.get(entity.index as usize) == Some(&entity.generation)
    }

    pub fn at(&self, index: usize) -> Option<Entity> {
        let generation = *self.generations.get(index)?;
        (generation % 2 == 1).then_some(Entity { index: index as u32, generation })
    }

    pub fn iter(&self) -> impl Iterator<Item = Entity> + '_ {
        (0..self.generations.len()).filter_map(|index| self.at(index))
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// Whatever generation it starts from, a deleted ID stays invalid even after its slot is
    /// reused.
    #[kani::proof]
    #[kani::unwind(4)]
    fn 削除した_id_は再び有効にならない() {
        let start: u32 = kani::any();
        kani::assume(start % 2 == 0 && start < u32::MAX - 1);
        let mut entities = Entities { generations: vec![start], free: vec![0] };
        let old = entities.spawn();
        assert!(entities.contains(old));
        assert!(entities.despawn(old));
        assert!(!entities.contains(old));
        let new = entities.spawn();
        assert!(entities.contains(new));
        assert!(new != old);
        assert!(!entities.contains(old));
        assert!(!entities.despawn(old));
        assert!(entities.contains(new));
    }

    /// Given any ID, including ones never created, does not panic and treats only those in use as
    /// valid.
    #[kani::proof]
    #[kani::unwind(4)]
    fn どんな_id_でも_panic_しない() {
        let generations: [u32; 2] = kani::any();
        kani::assume(generations.iter().all(|generation| *generation < u32::MAX));
        let mut entities = Entities { generations: generations.to_vec(), free: Vec::new() };
        let entity = Entity { index: kani::any(), generation: kani::any() };
        let valid = entities.contains(entity);
        if valid {
            assert!(entity.index < 2 && entity.generation % 2 == 1);
        }
        assert!(entities.despawn(entity) == valid);
        assert!(!entities.contains(entity));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 再利用しても古い_id_は無効のまま() {
        let mut entities = Entities::default();
        let old = entities.spawn();
        assert!(entities.despawn(old));
        let new = entities.spawn();
        assert_eq!(old.index, new.index);
        assert!(!entities.contains(old));
        assert!(entities.contains(new));
        assert!(!entities.despawn(old));
    }

    #[test]
    fn 世代を使い切った場所は再利用しない() {
        let mut entities = Entities { generations: vec![u32::MAX - 3], free: vec![0] };
        let last = entities.spawn();
        assert!(entities.despawn(last));
        assert_eq!(entities.spawn().index, 1);
    }
}
