//! Generational arena used for copyable reactive handles.

/// Index and generation of an arena entry. Copyable handles carry this value by
/// value; a stale generation never resolves to a newer entry in the same slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct EntityId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl EntityId {
    pub(crate) fn packed(self) -> u64 {
        ((self.index as u64) << 32) | self.generation as u64
    }
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

pub(crate) struct Arena<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
}

impl<T> Arena<T> {
    pub(crate) fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }

    fn next_generation(generation: u32) -> u32 {
        let next = generation.wrapping_add(1);
        if next == 0 { 1 } else { next }
    }

    pub(crate) fn insert(&mut self, value: T) -> EntityId {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            debug_assert!(slot.value.is_none());
            slot.value = Some(value);
            EntityId {
                index,
                generation: slot.generation,
            }
        } else {
            let index = u32::try_from(self.slots.len()).expect("reactive arena overflow");
            self.slots.push(Slot {
                generation: 1,
                value: Some(value),
            });
            EntityId {
                index,
                generation: 1,
            }
        }
    }

    pub(crate) fn reserve(&mut self) -> EntityId {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            debug_assert!(slot.value.is_none());
            EntityId {
                index,
                generation: slot.generation,
            }
        } else {
            let index = u32::try_from(self.slots.len()).expect("reactive arena overflow");
            self.slots.push(Slot {
                generation: 1,
                value: None,
            });
            EntityId {
                index,
                generation: 1,
            }
        }
    }

    pub(crate) fn put(&mut self, id: EntityId, value: T) {
        let slot = self
            .slots
            .get_mut(id.index as usize)
            .expect("reserved reactive slot disappeared");
        debug_assert_eq!(slot.generation, id.generation);
        debug_assert!(slot.value.is_none());
        slot.value = Some(value);
    }

    pub(crate) fn get(&self, id: EntityId) -> Option<&T> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.value.as_ref()
    }

    pub(crate) fn get_mut(&mut self, id: EntityId) -> Option<&mut T> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.value.as_mut()
    }

    pub(crate) fn contains(&self, id: EntityId) -> bool {
        self.get(id).is_some()
    }

    pub(crate) fn remove(&mut self, id: EntityId) -> Option<T> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        let value = slot.value.take()?;
        slot.generation = Self::next_generation(slot.generation);
        self.free.push(id.index);
        Some(value)
    }
}
