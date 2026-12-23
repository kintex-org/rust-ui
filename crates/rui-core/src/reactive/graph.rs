//! Thread-local reactive graph: signals, memos, effects, ownership, and debug state.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::marker::PhantomData;
use std::rc::{Rc, Weak};

use super::arena::{Arena, EntityId};
use super::executor::{SharedExecutor, TaskEntry};
use super::owner::{Owner, OwnerInner, target_owner};

pub(crate) type CellAny = Rc<RefCell<Box<dyn Any>>>;
pub(crate) type DebugFormatter = fn(&dyn Any) -> Option<String>;

fn debug_formatter<T: fmt::Debug + 'static>(value: &dyn Any) -> Option<String> {
    value.downcast_ref::<T>().map(|value| format!("{value:?}"))
}

const MAX_EFFECT_RUNS_PER_FLUSH: usize = 1_000;
const MAX_TOTAL_EFFECT_RUNS_PER_LIVE_EFFECT: usize = 8;
// Bound dynamic growth so a loop that keeps creating effects cannot lift the budget forever.
const MAX_TOTAL_EFFECT_RUNS_PER_FLUSH: usize = 64_000;
const MAX_EFFECT_NESTING: usize = 64;
const SMALL_EDGE_LIMIT: usize = 16;

struct ObservedDeps {
    deps: Vec<(EntityId, u64)>,
    index: Option<HashMap<EntityId, usize>>,
}

impl ObservedDeps {
    fn new() -> Self {
        Self {
            deps: Vec::new(),
            index: None,
        }
    }

    fn track(&mut self, id: EntityId, version: u64) {
        if let Some(index) = &mut self.index {
            if let Some(&position) = index.get(&id) {
                self.deps[position].1 = version;
            } else {
                let position = self.deps.len();
                self.deps.push((id, version));
                index.insert(id, position);
            }
        } else if let Some(entry) = self.deps.iter_mut().find(|(source, _)| *source == id) {
            entry.1 = version;
        } else {
            self.deps.push((id, version));
            if self.deps.len() > SMALL_EDGE_LIMIT {
                self.index = Some(
                    self.deps
                        .iter()
                        .enumerate()
                        .map(|(position, (source, _))| (*source, position))
                        .collect(),
                );
            }
        }
    }

    fn into_deps(self) -> Vec<(EntityId, u64)> {
        self.deps
    }
}

pub(crate) enum Subscribers {
    Small(Vec<EntityId>),
    Large(BTreeSet<EntityId>),
}

impl Subscribers {
    fn new() -> Self {
        Self::Small(Vec::new())
    }

    fn insert(&mut self, id: EntityId) -> bool {
        match self {
            Self::Small(vec) => {
                if vec.contains(&id) {
                    false
                } else {
                    vec.push(id);
                    if vec.len() > SMALL_EDGE_LIMIT {
                        let set: BTreeSet<EntityId> = vec.drain(..).collect();
                        *self = Self::Large(set);
                    }
                    true
                }
            }
            Self::Large(set) => set.insert(id),
        }
    }

    fn remove(&mut self, id: EntityId) -> bool {
        match self {
            Self::Small(vec) => {
                if let Some(position) = vec.iter().position(|entry| *entry == id) {
                    vec.remove(position);
                    true
                } else {
                    false
                }
            }
            Self::Large(set) => set.remove(&id),
        }
    }

    fn to_vec(&self) -> Vec<EntityId> {
        match self {
            Self::Small(vec) => vec.clone(),
            Self::Large(set) => set.iter().copied().collect(),
        }
    }

    fn for_each(&self, mut f: impl FnMut(EntityId)) {
        match self {
            Self::Small(vec) => {
                for id in vec {
                    f(*id);
                }
            }
            Self::Large(set) => {
                for id in set {
                    f(*id);
                }
            }
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Small(vec) => vec.len(),
            Self::Large(set) => set.len(),
        }
    }
}

pub(crate) struct SignalNode {
    pub(crate) cell: CellAny,
    pub(crate) debug: Option<DebugFormatter>,
}

pub(crate) struct MemoNode {
    pub(crate) value: CellAny,
    pub(crate) recompute: Rc<dyn Fn(EntityId) -> bool>,
    pub(crate) dirty: bool,
    pub(crate) computing: bool,
    pub(crate) debug: Option<DebugFormatter>,
    pub(crate) origin: Weak<OwnerInner>,
    pub(crate) run_owner: Option<Owner>,
}

pub(crate) struct EffectNode {
    pub(crate) f: Rc<RefCell<Box<dyn FnMut()>>>,
    pub(crate) origin: Weak<OwnerInner>,
    pub(crate) run_owner: Option<Owner>,
    pub(crate) sequence: u64,
    pub(crate) queued: bool,
}

pub(crate) enum NodeKind {
    Signal(SignalNode),
    Memo(MemoNode),
    Effect(EffectNode),
}

pub(crate) struct Node {
    pub(crate) kind: NodeKind,
    pub(crate) owner: Option<Weak<OwnerInner>>,
    pub(crate) name: Option<String>,
    pub(crate) deps: Vec<(EntityId, u64)>,
    pub(crate) subscribers: Subscribers,
    pub(crate) version: u64,
}

pub(crate) struct Runtime {
    pub(crate) nodes: Arena<Node>,
    pub(crate) tasks: Arena<TaskEntry>,
    pub(crate) shared: std::sync::Arc<SharedExecutor>,
    pub(crate) pending_effects: BTreeSet<(u64, EntityId)>,
    pub(crate) batch_depth: u32,
    pub(crate) suppress_flush: u32,
    pub(crate) flushing: bool,
    pub(crate) next_effect_seq: u64,
    pub(crate) flush_runs: HashMap<EntityId, usize>,
    pub(crate) flush_total_runs: usize,
    pub(crate) flush_total_limit: usize,
    pub(crate) flush_total_limit_ceiling: usize,
    pub(crate) live_effects: usize,
    pub(crate) deferred_task_polls: Vec<EntityId>,
}

impl Runtime {
    fn new() -> Self {
        Self {
            nodes: Arena::new(),
            tasks: Arena::new(),
            shared: std::sync::Arc::new(SharedExecutor::new()),
            pending_effects: BTreeSet::new(),
            batch_depth: 0,
            suppress_flush: 0,
            flushing: false,
            next_effect_seq: 0,
            flush_runs: HashMap::new(),
            flush_total_runs: 0,
            flush_total_limit: 0,
            flush_total_limit_ceiling: 0,
            live_effects: 0,
            deferred_task_polls: Vec::new(),
        }
    }

    pub(crate) fn take_node(&mut self, id: EntityId) -> Option<Node> {
        let node = self.nodes.remove(id)?;
        if matches!(&node.kind, NodeKind::Effect(_)) {
            self.live_effects = self.live_effects.saturating_sub(1);
        }
        if let NodeKind::Effect(effect) = &node.kind
            && effect.queued
        {
            self.pending_effects.remove(&(effect.sequence, id));
        }
        for (source, _) in &node.deps {
            if let Some(source_node) = self.nodes.get_mut(*source) {
                source_node.subscribers.remove(id);
            }
        }
        node.subscribers.for_each(|observer| {
            if let Some(observer_node) = self.nodes.get_mut(observer) {
                observer_node.deps.retain(|(source, _)| *source != id);
            }
        });
        Some(node)
    }
}

thread_local! {
    pub(crate) static RT: RefCell<Runtime> = RefCell::new(Runtime::new());
    static OBSERVER: Cell<Option<EntityId>> = const { Cell::new(None) };
    static COLLECTED: RefCell<Vec<ObservedDeps>> = const { RefCell::new(Vec::new()) };
    static EFFECT_STACK: RefCell<Vec<EntityId>> = const { RefCell::new(Vec::new()) };
}

fn describe_node(id: EntityId, node: &Node) -> String {
    let kind = match &node.kind {
        NodeKind::Signal(_) => "signal",
        NodeKind::Memo(_) => "memo",
        NodeKind::Effect(_) => "effect",
    };
    match &node.name {
        Some(name) => format!("{kind} '{name}' (index {})", id.index),
        None => format!("{kind} #{}/{}", id.index, id.generation),
    }
}

struct ObserveGuard {
    previous: Option<EntityId>,
    active: bool,
}

impl ObserveGuard {
    fn enter(observer: EntityId) -> Self {
        let previous = OBSERVER.with(|observer_slot| observer_slot.replace(Some(observer)));
        COLLECTED.with(|collected| collected.borrow_mut().push(ObservedDeps::new()));
        Self {
            previous,
            active: true,
        }
    }

    fn finish(mut self) -> Vec<(EntityId, u64)> {
        let deps = COLLECTED
            .with(|collected| collected.borrow_mut().pop())
            .map(ObservedDeps::into_deps)
            .unwrap_or_default();
        OBSERVER.with(|observer_slot| observer_slot.set(self.previous));
        self.active = false;
        deps
    }
}

impl Drop for ObserveGuard {
    fn drop(&mut self) {
        if self.active {
            COLLECTED.with(|collected| {
                let _ = collected.borrow_mut().pop();
            });
            OBSERVER.with(|observer_slot| observer_slot.set(self.previous));
        }
    }
}

pub(crate) fn run_observed_versions<R>(
    observer: EntityId,
    f: impl FnOnce() -> R,
) -> (R, Vec<(EntityId, u64)>) {
    let guard = ObserveGuard::enter(observer);
    let output = f();
    let deps = guard.finish();
    (output, deps)
}

fn track(id: EntityId, version: u64) {
    if OBSERVER.with(Cell::get).is_none() {
        return;
    }
    COLLECTED.with(|collected| {
        if let Some(top) = collected.borrow_mut().last_mut() {
            top.track(id, version);
        }
    });
}

pub(crate) fn current_effect_id() -> Option<EntityId> {
    EFFECT_STACK.with(|stack| stack.borrow().last().copied())
}

pub(crate) fn merge_node_deps(rt: &mut Runtime, observer: EntityId, extra: Vec<(EntityId, u64)>) {
    let Runtime { nodes, .. } = rt;
    if !nodes.contains(observer) {
        return;
    }
    let mut index: Option<HashMap<EntityId, usize>> = nodes
        .get(observer)
        .filter(|node| node.deps.len() > SMALL_EDGE_LIMIT)
        .map(|node| {
            node.deps
                .iter()
                .enumerate()
                .map(|(position, (source, _))| (*source, position))
                .collect()
        });
    for (source, version) in extra {
        if source == observer || !nodes.contains(source) {
            continue;
        }
        if let Some(source_node) = nodes.get_mut(source) {
            source_node.subscribers.insert(observer);
        }
        if let Some(observer_node) = nodes.get_mut(observer) {
            let existing = index.as_ref().and_then(|map| map.get(&source).copied());
            if let Some(position) = existing {
                observer_node.deps[position].1 = version;
            } else if let Some(map) = index.as_mut() {
                let position = observer_node.deps.len();
                observer_node.deps.push((source, version));
                map.insert(source, position);
            } else if let Some(entry) = observer_node
                .deps
                .iter_mut()
                .find(|(dependency, _)| *dependency == source)
            {
                entry.1 = version;
            } else {
                observer_node.deps.push((source, version));
                if observer_node.deps.len() > SMALL_EDGE_LIMIT {
                    index = Some(
                        observer_node
                            .deps
                            .iter()
                            .enumerate()
                            .map(|(position, (source, _))| (*source, position))
                            .collect(),
                    );
                }
            }
        }
    }
}

fn commit_node_deps(rt: &mut Runtime, observer: EntityId, deps: Vec<(EntityId, u64)>) {
    let Runtime { nodes, .. } = rt;
    if !nodes.contains(observer) {
        return;
    }
    let filtered: Vec<(EntityId, u64)> = deps
        .into_iter()
        .filter(|(source, _)| *source != observer && nodes.contains(*source))
        .collect();
    let previous_deps = nodes
        .get(observer)
        .map(|node| node.deps.clone())
        .unwrap_or_default();
    let new_ids: Option<HashSet<EntityId>> = if filtered.len() > SMALL_EDGE_LIMIT {
        Some(filtered.iter().map(|(source, _)| *source).collect())
    } else {
        None
    };
    for (source, _) in &previous_deps {
        let kept = match &new_ids {
            Some(set) => set.contains(source),
            None => filtered.iter().any(|(id, _)| id == source),
        };
        if !kept && let Some(source_node) = nodes.get_mut(*source) {
            source_node.subscribers.remove(observer);
        }
    }
    for (source, _) in &filtered {
        if let Some(source_node) = nodes.get_mut(*source) {
            source_node.subscribers.insert(observer);
        }
    }
    if let Some(observer_node) = nodes.get_mut(observer) {
        observer_node.deps = filtered;
    }
}

/// Replaces the dependency set of an observer node with `deps`.
///
/// Used by the frame pipeline to subscribe an invalidation effect to the
/// signals a canvas draw closure read, without running the effect body.
pub(crate) fn replace_observer_deps(observer: EntityId, deps: Vec<(EntityId, u64)>) {
    RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        commit_node_deps(&mut rt, observer, deps);
    });
}

fn propagate_maybe_dirty(rt: &mut Runtime, source: EntityId) {
    let Runtime {
        nodes,
        pending_effects,
        ..
    } = rt;
    let mut stack = vec![source];
    let mut visited = HashSet::new();
    visited.insert(source);
    while let Some(current) = stack.pop() {
        let subscribers = match nodes.get(current) {
            Some(node) => node.subscribers.to_vec(),
            None => continue,
        };
        for subscriber in subscribers {
            let Some(node) = nodes.get_mut(subscriber) else {
                continue;
            };
            match &mut node.kind {
                NodeKind::Signal(_) => {}
                NodeKind::Memo(memo) => {
                    memo.dirty = true;
                    if visited.insert(subscriber) {
                        stack.push(subscriber);
                    }
                }
                NodeKind::Effect(effect) => {
                    if !effect.queued {
                        effect.queued = true;
                        pending_effects.insert((effect.sequence, subscriber));
                    }
                }
            }
        }
    }
}

pub(crate) fn notify_source_changed(id: EntityId) {
    let changed = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let Some(node) = rt.nodes.get_mut(id) else {
            return false;
        };
        node.version = node.version.wrapping_add(1);
        propagate_maybe_dirty(&mut rt, id);
        true
    });
    if changed {
        flush_effects();
    }
}

struct ComputingGuard {
    id: EntityId,
    armed: bool,
}

impl ComputingGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ComputingGuard {
    fn drop(&mut self) {
        if self.armed {
            self.armed = false;
            RT.with(|rt| {
                let mut rt = rt.borrow_mut();
                if let Some(node) = rt.nodes.get_mut(self.id)
                    && let NodeKind::Memo(memo) = &mut node.kind
                {
                    memo.computing = false;
                }
            });
        }
    }
}

fn refresh_memo(id: EntityId) {
    enum Step {
        Clean,
        Recompute {
            recompute: Rc<dyn Fn(EntityId) -> bool>,
            deps: Vec<(EntityId, u64)>,
        },
    }

    let step = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let Some(node) = rt.nodes.get_mut(id) else {
            return Step::Clean;
        };
        let label = describe_node(id, node);
        let Node { kind, deps, .. } = node;
        let NodeKind::Memo(memo) = kind else {
            return Step::Clean;
        };
        if !memo.dirty {
            return Step::Clean;
        }
        if memo.computing {
            panic!("reactive cycle detected: {label} depends on itself");
        }
        memo.computing = true;
        let recompute = memo.recompute.clone();
        let deps = deps.clone();
        Step::Recompute { recompute, deps }
    });
    let Step::Recompute { recompute, deps } = step else {
        return;
    };
    let mut guard = ComputingGuard { id, armed: true };

    let mut changed = false;
    for (dep, seen) in &deps {
        let dirty_memo = RT.with(|rt| {
            let rt = rt.borrow();
            matches!(
                rt.nodes.get(*dep),
                Some(node) if matches!(&node.kind, NodeKind::Memo(memo) if memo.dirty)
            )
        });
        if dirty_memo {
            refresh_memo(*dep);
        }
        let version = RT.with(|rt| {
            let rt = rt.borrow();
            rt.nodes.get(*dep).map(|node| node.version)
        });
        if version != Some(*seen) {
            changed = true;
            break;
        }
    }

    if !changed {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            if let Some(node) = rt.nodes.get_mut(id)
                && let NodeKind::Memo(memo) = &mut node.kind
            {
                memo.dirty = false;
                memo.computing = false;
            }
        });
        guard.disarm();
        return;
    }

    let setup = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let node = rt.nodes.get_mut(id)?;
        let NodeKind::Memo(memo) = &mut node.kind else {
            return None;
        };
        Some((memo.origin.clone(), memo.run_owner.take()))
    });
    let Some((origin_weak, previous_run_owner)) = setup else {
        return;
    };
    if let Some(previous) = previous_run_owner {
        previous.dispose();
    }
    let Some(origin_inner) = origin_weak.upgrade() else {
        return;
    };
    let origin = Owner {
        inner: origin_inner,
    };
    if origin.is_disposed() {
        return;
    }
    let run_owner = origin.child();
    let stored = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        if let Some(node) = rt.nodes.get_mut(id)
            && let NodeKind::Memo(memo) = &mut node.kind
        {
            memo.run_owner = Some(run_owner.clone());
            true
        } else {
            false
        }
    });
    if !stored {
        run_owner.dispose();
        return;
    }

    let value_changed = run_owner.with(|| recompute(id));
    let applied = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let Some(node) = rt.nodes.get_mut(id) else {
            return false;
        };
        let Node { kind, version, .. } = node;
        let NodeKind::Memo(memo) = kind else {
            return false;
        };
        memo.dirty = false;
        memo.computing = false;
        if value_changed {
            *version = version.wrapping_add(1);
        }
        true
    });
    guard.disarm();

    if applied && value_changed {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            propagate_maybe_dirty(&mut rt, id);
        });
    }
}

pub(crate) fn schedule_effect_if_deps_changed(id: EntityId) {
    RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let snapshot = match rt.nodes.get(id) {
            Some(node) => match &node.kind {
                NodeKind::Effect(effect) => Some((effect.sequence, node.deps.clone())),
                _ => None,
            },
            None => None,
        };
        let Some((sequence, deps)) = snapshot else {
            return;
        };
        let changed = deps.iter().any(|(dep, seen)| match rt.nodes.get(*dep) {
            Some(node) => {
                node.version != *seen || matches!(&node.kind, NodeKind::Memo(memo) if memo.dirty)
            }
            None => true,
        });
        if !changed {
            return;
        }
        let mut queue = false;
        if let Some(node) = rt.nodes.get_mut(id)
            && let NodeKind::Effect(effect) = &mut node.kind
            && !effect.queued
        {
            effect.queued = true;
            queue = true;
        }
        if queue {
            rt.pending_effects.insert((sequence, id));
        }
    });
}

fn prepare_effect(id: EntityId) -> bool {
    let deps = RT.with(|rt| {
        let rt = rt.borrow();
        let node = rt.nodes.get(id)?;
        match &node.kind {
            NodeKind::Effect(_) if !node.deps.is_empty() => Some(node.deps.clone()),
            _ => None,
        }
    });
    let Some(deps) = deps else {
        return false;
    };
    let mut changed = false;
    for (dep, seen) in deps {
        let dirty_memo = RT.with(|rt| {
            let rt = rt.borrow();
            matches!(
                rt.nodes.get(dep),
                Some(node) if matches!(&node.kind, NodeKind::Memo(memo) if memo.dirty)
            )
        });
        if dirty_memo {
            refresh_memo(dep);
        }
        let version = RT.with(|rt| {
            let rt = rt.borrow();
            rt.nodes.get(dep).map(|node| node.version)
        });
        if version != Some(seen) {
            changed = true;
            break;
        }
    }
    if !changed {
        return false;
    }
    RT.with(|rt| {
        let rt = rt.borrow();
        matches!(
            rt.nodes.get(id),
            Some(node) if matches!(&node.kind, NodeKind::Effect(_))
        )
    })
}

struct FlushGuard;

impl Drop for FlushGuard {
    fn drop(&mut self) {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.flushing = false;
            rt.flush_runs.clear();
            rt.flush_total_runs = 0;
            rt.flush_total_limit = 0;
            rt.flush_total_limit_ceiling = 0;
        });
    }
}

struct SuppressFlushGuard;

impl SuppressFlushGuard {
    fn enter() -> Self {
        RT.with(|rt| {
            rt.borrow_mut().suppress_flush += 1;
        });
        Self
    }
}

impl Drop for SuppressFlushGuard {
    fn drop(&mut self) {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.suppress_flush = rt.suppress_flush.saturating_sub(1);
        });
    }
}

struct EffectStackGuard;

impl EffectStackGuard {
    fn enter(id: EntityId) -> Self {
        let label = RT.with(|rt| {
            let rt = rt.borrow();
            rt.nodes
                .get(id)
                .map(|node| describe_node(id, node))
                .unwrap_or_else(|| format!("effect #{}", id.packed()))
        });
        let too_deep = EFFECT_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            if stack.len() >= MAX_EFFECT_NESTING {
                true
            } else {
                stack.push(id);
                false
            }
        });
        if too_deep {
            panic!(
                "reactive loop detected: effect nesting exceeded {MAX_EFFECT_NESTING} levels at {label}"
            );
        }
        Self
    }
}

impl Drop for EffectStackGuard {
    fn drop(&mut self) {
        EFFECT_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

struct EffectInitGuard {
    id: Option<EntityId>,
}

impl EffectInitGuard {
    fn disarm(&mut self) {
        self.id = None;
    }
}

impl Drop for EffectInitGuard {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            let removed = RT.with(|rt| {
                let mut rt = rt.borrow_mut();
                rt.take_node(id)
            });
            if let Some(mut node) = removed {
                if let Some(owner) = node.owner.as_ref().and_then(Weak::upgrade) {
                    owner.owned_nodes.borrow_mut().retain(|entry| *entry != id);
                }
                if let NodeKind::Effect(effect) = &mut node.kind
                    && let Some(run_owner) = effect.run_owner.take()
                {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run_owner.dispose();
                    }));
                }
            }
        }
    }
}

fn abort_effect_node(id: EntityId) {
    let removed = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.take_node(id)
    });
    if let Some(mut node) = removed {
        if let Some(owner) = node.owner.as_ref().and_then(Weak::upgrade) {
            owner.owned_nodes.borrow_mut().retain(|entry| *entry != id);
        }
        if let NodeKind::Effect(effect) = &mut node.kind
            && let Some(run_owner) = effect.run_owner.take()
        {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_owner.dispose();
            }));
        }
        drop(node);
    }
}

fn run_effect_node(id: EntityId) -> bool {
    let previous = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        match rt.nodes.get_mut(id) {
            Some(node) => match &mut node.kind {
                NodeKind::Effect(effect) => effect.run_owner.take(),
                _ => None,
            },
            None => None,
        }
    });
    if let Some(owner) = previous {
        owner.dispose();
    }

    let snapshot = RT.with(|rt| {
        let rt = rt.borrow();
        let node = rt.nodes.get(id)?;
        let NodeKind::Effect(effect) = &node.kind else {
            return None;
        };
        Some((effect.f.clone(), effect.origin.clone()))
    });
    let Some((f, origin_weak)) = snapshot else {
        return false;
    };
    let Some(origin_inner) = origin_weak.upgrade() else {
        let removed = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.take_node(id)
        });
        drop(removed);
        return false;
    };
    let origin = Owner {
        inner: origin_inner,
    };
    if origin.is_disposed() {
        let removed = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.take_node(id)
        });
        drop(removed);
        return false;
    }

    let run_owner = origin.child();
    let stored = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        if let Some(node) = rt.nodes.get_mut(id)
            && let NodeKind::Effect(effect) = &mut node.kind
        {
            effect.run_owner = Some(run_owner.clone());
            true
        } else {
            false
        }
    });
    if !stored {
        run_owner.dispose();
        return false;
    }

    let (_, deps) = {
        let _stack = EffectStackGuard::enter(id);
        run_owner.with(|| {
            run_observed_versions(id, || {
                (f.borrow_mut())();
            })
        })
    };

    let committed = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let exists = rt
            .nodes
            .get(id)
            .map(|node| matches!(&node.kind, NodeKind::Effect(_)))
            .unwrap_or(false);
        if exists {
            commit_node_deps(&mut rt, id, deps);
        }
        exists
    });
    if !committed {
        return false;
    }
    schedule_effect_if_deps_changed(id);
    super::executor::drain_deferred_task_polls();
    true
}

/// Runs all pending effects if no [`batch`] is open and no flush is already running.
///
/// Effects run synchronously after the outermost [`batch`] completes. Event
/// dispatchers (for example [`crate::tree::UiTree::handle_event`]) wrap their work
/// in a batch, and callers can call this function explicitly after mutating
/// signals from outside a batch to ensure every queued effect has run.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{effect, flush_effects, signal};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let count = signal(0_i32);
/// let seen = Rc::new(Cell::new(0));
/// let target = seen.clone();
/// let _effect = effect(move || target.set(count.get()));
/// count.set(4);
/// flush_effects();
/// assert_eq!(seen.get(), 4);
/// ```
///
/// Within an open batch, flushing is deferred until the outermost batch ends:
///
/// ```rust
/// use rui_core::reactive::{batch, effect, flush_effects, signal};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let count = signal(0_i32);
/// let seen = Rc::new(Cell::new(0));
/// let target = seen.clone();
/// let _effect = effect(move || target.set(count.get()));
/// batch(|| {
///     count.set(2);
///     flush_effects();
///     assert_eq!(seen.get(), 0);
/// });
/// assert_eq!(seen.get(), 2);
/// ```
pub fn flush_effects() {
    let start = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        if rt.batch_depth > 0 || rt.flushing || rt.suppress_flush > 0 {
            return false;
        }
        rt.flushing = true;
        rt.flush_runs.clear();
        rt.flush_total_runs = 0;
        let initial_limit = MAX_EFFECT_RUNS_PER_FLUSH.max(
            rt.live_effects
                .saturating_mul(MAX_TOTAL_EFFECT_RUNS_PER_LIVE_EFFECT),
        );
        rt.flush_total_limit = initial_limit;
        rt.flush_total_limit_ceiling = initial_limit.max(MAX_TOTAL_EFFECT_RUNS_PER_FLUSH);
        true
    });
    if !start {
        return;
    }
    let _guard = FlushGuard;
    loop {
        let next = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            loop {
                let &(sequence, id) = rt.pending_effects.iter().next()?;
                rt.pending_effects.remove(&(sequence, id));
                let valid = if let Some(node) = rt.nodes.get_mut(id)
                    && let NodeKind::Effect(effect) = &mut node.kind
                    && effect.sequence == sequence
                {
                    effect.queued = false;
                    true
                } else {
                    false
                };
                if valid {
                    return Some(id);
                }
            }
        });
        let Some(id) = next else {
            break;
        };
        if !prepare_effect(id) {
            continue;
        }
        let (runs, total, total_limit, label) = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            let runs = {
                let count = rt.flush_runs.entry(id).or_insert(0);
                *count += 1;
                *count
            };
            let live_limit = MAX_EFFECT_RUNS_PER_FLUSH.max(
                rt.live_effects
                    .saturating_mul(MAX_TOTAL_EFFECT_RUNS_PER_LIVE_EFFECT),
            );
            let grown_limit = live_limit.min(rt.flush_total_limit_ceiling);
            if grown_limit > rt.flush_total_limit {
                rt.flush_total_limit = grown_limit;
            }
            rt.flush_total_runs += 1;
            let total = rt.flush_total_runs;
            let total_limit = rt.flush_total_limit;
            let label = rt
                .nodes
                .get(id)
                .map(|node| describe_node(id, node))
                .unwrap_or_else(|| format!("effect #{}", id.packed()));
            (runs, total, total_limit, label)
        });
        if runs > MAX_EFFECT_RUNS_PER_FLUSH {
            abort_effect_node(id);
            panic!(
                "reactive loop detected: {label} ran more than {MAX_EFFECT_RUNS_PER_FLUSH} times in a single flush; an effect likely updates a signal it reads"
            );
        }
        if total > total_limit {
            abort_effect_node(id);
            panic!(
                "reactive loop detected: more than {total_limit} effect runs in a single flush (last: {label}); effects likely trigger each other in a cycle"
            );
        }
        let _ = run_effect_node(id);
    }
}

/// A reactive value handle.
///
/// The handle is `Copy` regardless of `T`; values live in a thread-local arena with
/// generation counters. Reading through [`Signal::get`] or [`Signal::with`] tracks
/// the current observer (effect or memo), while the `_untracked` variants do not.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::signal;
///
/// let count = signal(1_i32);
/// let copy = count;
/// copy.set(2);
/// assert_eq!(count.get(), 2);
/// ```
pub struct Signal<T> {
    pub(crate) id: EntityId,
    _marker: PhantomData<*const T>,
}

impl<T> Copy for Signal<T> {}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signal")
            .field("id", &self.id.packed())
            .finish()
    }
}

fn signal_lookup(id: EntityId) -> Option<(CellAny, u64)> {
    RT.with(|rt| {
        let rt = rt.borrow();
        let node = rt.nodes.get(id)?;
        let NodeKind::Signal(signal) = &node.kind else {
            return None;
        };
        Some((signal.cell.clone(), node.version))
    })
}

pub(crate) fn signal_cell(id: EntityId) -> Option<CellAny> {
    signal_lookup(id).map(|(cell, _)| cell)
}

pub(crate) fn signal_subscriber_count(id: EntityId) -> usize {
    RT.with(|rt| {
        let rt = rt.borrow();
        rt.nodes.get(id).map_or(0, |node| node.subscribers.len())
    })
}

/// Releases a signal before its owner is disposed, unless an effect or memo
/// still observes it. Returns whether the signal is gone.
pub(crate) fn release_unobserved_signal(id: EntityId) -> bool {
    let removed = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        match rt.nodes.get(id) {
            None => Some(None),
            Some(node) if node.subscribers.len() > 0 => None,
            Some(_) => Some(rt.take_node(id)),
        }
    });
    let Some(node) = removed else {
        return false;
    };
    if let Some(owner) = node
        .as_ref()
        .and_then(|node| node.owner.as_ref())
        .and_then(Weak::upgrade)
    {
        let mut owned = owner.owned_nodes.borrow_mut();
        // Short-lived signals are usually among the newest.
        if let Some(index) = owned.iter().rposition(|owned| *owned == id) {
            owned.remove(index);
        }
    }
    true
}

fn stale_signal(id: EntityId) -> ! {
    panic!(
        "signal was disposed: its owner is gone or the handle is stale (index {}, generation {})",
        id.index, id.generation
    );
}

impl<T: 'static> Signal<T> {
    /// Returns the reactive graph identifier of this signal.
    pub(crate) fn entity_id(&self) -> EntityId {
        self.id
    }

    fn expect_lookup(&self) -> (CellAny, u64) {
        signal_lookup(self.id).unwrap_or_else(|| stale_signal(self.id))
    }

    /// Reads the value, tracking the current reactive observer.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(5_i32);
    /// assert_eq!(count.get(), 5);
    /// ```
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Reads the value, returning `None` when the handle is disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, signal};
    ///
    /// let owner = Owner::new();
    /// let count = owner.with(|| signal(5_i32));
    /// assert_eq!(count.try_get(), Some(5));
    /// owner.dispose();
    /// assert_eq!(count.try_get(), None);
    /// ```
    pub fn try_get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with(Clone::clone)
    }

    /// Reads the value without tracking the current observer.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(5_i32);
    /// assert_eq!(count.get_untracked(), 5);
    /// ```
    pub fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        self.with_untracked(Clone::clone)
    }

    /// Reads the value without tracking, returning `None` when disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(5_i32);
    /// assert_eq!(count.try_get_untracked(), Some(5));
    /// ```
    pub fn try_get_untracked(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with_untracked(Clone::clone)
    }

    /// Borrows the value for the duration of the closure and tracks the observer.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let name = signal(String::from("hello"));
    /// assert_eq!(name.with(|value| value.len()), 5);
    /// ```
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let (cell, version) = self.expect_lookup();
        track(self.id, version);
        let borrowed = cell.borrow();
        let value = borrowed.downcast_ref::<T>().expect("signal type mismatch");
        f(value)
    }

    /// Borrows the value while tracking, returning `None` when disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(3_i32);
    /// assert_eq!(count.try_with(|value| value * 2), Some(6));
    /// ```
    pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let (cell, version) = signal_lookup(self.id)?;
        track(self.id, version);
        let borrowed = cell.borrow();
        let value = borrowed.downcast_ref::<T>().expect("signal type mismatch");
        Some(f(value))
    }

    /// Borrows the value without tracking the current observer.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let values = signal(vec![1, 2, 3]);
    /// assert_eq!(values.with_untracked(|v| v.len()), 3);
    /// ```
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let (cell, _) = self.expect_lookup();
        let borrowed = cell.borrow();
        let value = borrowed.downcast_ref::<T>().expect("signal type mismatch");
        f(value)
    }

    /// Borrows the value without tracking, returning `None` when disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(2_i32);
    /// assert_eq!(count.try_with_untracked(|value| value + 1), Some(3));
    /// ```
    pub fn try_with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let (cell, _) = signal_lookup(self.id)?;
        let borrowed = cell.borrow();
        let value = borrowed.downcast_ref::<T>().expect("signal type mismatch");
        Some(f(value))
    }

    /// Replaces the value and notifies subscribers.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(0_i32);
    /// count.set(10);
    /// assert_eq!(count.get(), 10);
    /// ```
    pub fn set(&self, value: T) {
        let (cell, _) = self.expect_lookup();
        {
            *cell.borrow_mut() = Box::new(value);
        }
        notify_source_changed(self.id);
    }

    /// Replaces the value if the handle is alive, returning whether it applied.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(0_i32);
    /// assert!(count.try_set(4));
    /// assert_eq!(count.get(), 4);
    /// ```
    pub fn try_set(&self, value: T) -> bool {
        let Some((cell, _)) = signal_lookup(self.id) else {
            return false;
        };
        {
            *cell.borrow_mut() = Box::new(value);
        }
        notify_source_changed(self.id);
        true
    }

    /// Mutates the value in place and notifies subscribers.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(1_i32);
    /// count.update(|value| *value += 2);
    /// assert_eq!(count.get(), 3);
    /// ```
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let (cell, _) = self.expect_lookup();
        {
            let mut borrowed = cell.borrow_mut();
            let value = borrowed.downcast_mut::<T>().expect("signal type mismatch");
            f(value);
        }
        notify_source_changed(self.id);
    }

    /// Mutates the value if the handle is alive, returning whether it applied.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let count = signal(1_i32);
    /// assert!(count.try_update(|value| *value += 4));
    /// assert_eq!(count.get(), 5);
    /// ```
    pub fn try_update(&self, f: impl FnOnce(&mut T)) -> bool {
        let Some((cell, _)) = signal_lookup(self.id) else {
            return false;
        };
        {
            let mut borrowed = cell.borrow_mut();
            let value = borrowed.downcast_mut::<T>().expect("signal type mismatch");
            f(value);
        }
        notify_source_changed(self.id);
        true
    }

    /// Assigns a debug name and a `Debug` formatter for the `state` inspect view.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, signal};
    ///
    /// let owner = Owner::new();
    /// let count = owner.with(|| signal(7_i32).named("count"));
    /// let signals = owner.signals();
    /// assert_eq!(signals[0].name.as_deref(), Some("count"));
    /// assert_eq!(signals[0].debug_value.as_deref(), Some("7"));
    /// drop(count);
    /// ```
    pub fn named(self, name: impl Into<String>) -> Self
    where
        T: fmt::Debug,
    {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            if let Some(node) = rt.nodes.get_mut(self.id) {
                node.name = Some(name.into());
                if let NodeKind::Signal(signal) = &mut node.kind {
                    signal.debug = Some(debug_formatter::<T>);
                }
            }
        });
        self
    }

    /// Assigns a debug name without requiring a `Debug` formatter.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, signal};
    ///
    /// let owner = Owner::new();
    /// let _handle = owner.with(|| signal(1_u8).with_name("raw"));
    /// assert_eq!(owner.signals()[0].name.as_deref(), Some("raw"));
    /// ```
    pub fn with_name(self, name: impl Into<String>) -> Self {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            if let Some(node) = rt.nodes.get_mut(self.id) {
                node.name = Some(name.into());
            }
        });
        self
    }

    /// Returns the assigned debug name, or `None` when unnamed or disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let named = signal(1_u8).named("counter");
    /// assert_eq!(named.name().as_deref(), Some("counter"));
    /// ```
    pub fn name(&self) -> Option<String> {
        RT.with(|rt| {
            let rt = rt.borrow();
            rt.nodes.get(self.id).and_then(|node| node.name.clone())
        })
    }

    /// Returns inspect metadata for this signal, or `None` when it was disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::signal;
    ///
    /// let info = signal(3_u32).named("count").info().expect("alive");
    /// assert_eq!(info.name.as_deref(), Some("count"));
    /// assert_eq!(info.debug_value.as_deref(), Some("3"));
    /// ```
    pub fn info(&self) -> Option<SignalInfo> {
        signal_info(self.id)
    }
}

fn signal_info(id: EntityId) -> Option<SignalInfo> {
    let snapshot = RT.with(|rt| {
        let rt = rt.borrow();
        let node = rt.nodes.get(id)?;
        let NodeKind::Signal(signal) = &node.kind else {
            return None;
        };
        Some((node.name.clone(), signal.debug, signal.cell.clone()))
    })?;
    let (name, formatter, cell) = snapshot;
    let debug_value = match formatter {
        Some(formatter) => cell
            .try_borrow()
            .ok()
            .and_then(|borrowed| formatter(&**borrowed)),
        None => None,
    };
    Some(SignalInfo {
        id: id.packed(),
        name,
        debug_value,
    })
}

/// Debug metadata of a signal for the inspect `state` view.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{SignalInfo};
///
/// let info = SignalInfo {
///     id: 1,
///     name: Some(String::from("count")),
///     debug_value: Some(String::from("3")),
/// };
/// assert_eq!(info.debug_value.as_deref(), Some("3"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalInfo {
    /// Packed arena identifier of the signal.
    pub id: u64,
    /// Optional debug name assigned via `named` or `with_name`.
    pub name: Option<String>,
    /// Formatted debug value when the signal was named with a `Debug` type.
    pub debug_value: Option<String>,
}

impl Owner {
    /// Lists the signals directly owned by this owner for the inspect `state` view.
    ///
    /// Signals owned by child owners or by effect run owners are not included.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, signal};
    ///
    /// let owner = Owner::new();
    /// owner.with(|| {
    ///     let _count = signal(3_i32).named("count");
    ///     let _label = signal(String::from("hello")).named("label");
    /// });
    /// let infos = owner.signals();
    /// assert_eq!(infos.len(), 2);
    /// assert_eq!(infos[0].name.as_deref(), Some("count"));
    /// assert_eq!(infos[0].debug_value.as_deref(), Some("3"));
    /// owner.dispose();
    /// assert!(owner.signals().is_empty());
    /// ```
    pub fn signals(&self) -> Vec<SignalInfo> {
        let ids: Vec<EntityId> = self.inner.owned_nodes.borrow().clone();
        ids.into_iter().filter_map(signal_info).collect()
    }
}

/// Creates a reactive signal with an initial value.
///
/// ```rust
/// use rui_core::reactive::signal;
///
/// let counter = signal(0_u32);
/// assert_eq!(counter.get(), 0);
/// counter.update(|value| *value += 1);
/// assert_eq!(counter.get(), 1);
/// ```
pub fn signal<T: 'static>(value: T) -> Signal<T> {
    let cell: CellAny = Rc::new(RefCell::new(Box::new(value)));
    let owner = target_owner();
    let id = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.nodes.insert(Node {
            kind: NodeKind::Signal(SignalNode { cell, debug: None }),
            owner: Some(Rc::downgrade(&owner.inner)),
            name: None,
            deps: Vec::new(),
            subscribers: Subscribers::new(),
            version: 1,
        })
    });
    owner.inner.owned_nodes.borrow_mut().push(id);
    Signal {
        id,
        _marker: PhantomData,
    }
}

/// Creates a named signal for a field generated by `#[derive(Store)]`, including a
/// `Debug` formatter for inspect `state`.
///
/// A store derive is expected to expand each field to a signal owned by the current
/// owner and to provide accessors returning that signal:
///
/// ```ignore
/// #[derive(Store)]
/// struct Counter {
///     count: i32,
///     label: String,
/// }
///
/// // Expected expansion:
/// #[derive(Clone)]
/// struct CounterStore {
///     pub count: Signal<i32>,
///     pub label: Signal<String>,
/// }
///
/// impl CounterStore {
///     pub fn new(count: i32, label: String) -> Self {
///         Self {
///             count: crate::__rt::reactive::store_field("Counter.count", count),
///             label: crate::__rt::reactive::store_field("Counter.label", label),
///         }
///     }
///     pub fn count(&self) -> Signal<i32> {
///         self.count
///     }
///     pub fn label(&self) -> Signal<String> {
///         self.label
///     }
/// }
///
/// impl crate::__rt::reactive::Store for CounterStore {
///     fn signals(&self) -> Vec<crate::__rt::reactive::SignalInfo> {
///         [self.count.info(), self.label.info()]
///             .into_iter()
///             .flatten()
///             .collect()
///     }
/// }
/// ```
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{Owner, store_field};
///
/// let owner = Owner::new();
/// let count = owner.with(|| store_field("Counter.count", 4_i32));
/// assert_eq!(count.get(), 4);
/// assert_eq!(owner.signals()[0].debug_value.as_deref(), Some("4"));
/// ```
pub fn store_field<T: fmt::Debug + 'static>(name: impl Into<String>, value: T) -> Signal<T> {
    signal(value).named(name)
}

/// Creates a named signal for a `#[derive(Store)]` field whose type is not `Debug`.
///
/// The debug value in [`Owner::signals`] is `None`; the debug name is still
/// recorded for inspect `state`.
///
/// ```rust
/// use rui_core::reactive::{Owner, store_field_opaque};
///
/// struct Opaque;
/// let owner = Owner::new();
/// let _handle = owner.with(|| store_field_opaque("State.opaque", Opaque));
/// let infos = owner.signals();
/// assert_eq!(infos[0].name.as_deref(), Some("State.opaque"));
/// assert_eq!(infos[0].debug_value, None);
/// ```
pub fn store_field_opaque<T: 'static>(name: impl Into<String>, value: T) -> Signal<T> {
    signal(value).with_name(name)
}

/// Runtime contract for stores generated by `#[derive(Store)]`.
///
/// A derived store holds one [`Signal`] per field, created with [`store_field`] (or
/// [`store_field_opaque`] for non-`Debug` fields). Nested store fields recursively
/// call the nested store constructor and flatten their [`Store::signals`] into this
/// list. The derive implementation itself lives in `rui-macros`.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{Signal, SignalInfo, Store, store_field};
///
/// #[derive(Clone)]
/// struct CounterStore {
///     count: Signal<i32>,
/// }
///
/// impl CounterStore {
///     fn new(count: i32) -> Self {
///         Self {
///             count: store_field("Counter.count", count),
///         }
///     }
/// }
///
/// impl Store for CounterStore {
///     fn signals(&self) -> Vec<SignalInfo> {
///         self.count.info().into_iter().collect()
///     }
/// }
///
/// let store = CounterStore::new(2);
/// store.count.set(3);
/// assert_eq!(store.signals()[0].debug_value.as_deref(), Some("3"));
/// ```
pub trait Store: 'static {
    /// Returns inspect metadata for every signal backing this store.
    ///
    /// ```rust
    /// use rui_core::reactive::{SignalInfo, Store, store_field};
    ///
    /// #[derive(Clone)]
    /// struct S { value: rui_core::reactive::Signal<u8> }
    /// impl Store for S {
    ///     fn signals(&self) -> Vec<SignalInfo> {
    ///         self.value.info().into_iter().collect()
    ///     }
    /// }
    /// let store = S { value: store_field("S.value", 1_u8) };
    /// assert_eq!(store.signals().len(), 1);
    /// ```
    fn signals(&self) -> Vec<SignalInfo>;
}

/// A read-only derived value cached until a dependency actually changes.
///
/// Memos are evaluated at most once per change, even in diamond dependency graphs,
/// and only notify their dependents when the recomputed value differs.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{memo, signal};
///
/// let count = signal(2_i32);
/// let doubled = memo(move || count.get() * 2);
/// assert_eq!(doubled.get(), 4);
/// count.set(5);
/// assert_eq!(doubled.get(), 10);
/// ```
pub struct Memo<T> {
    id: EntityId,
    _marker: PhantomData<*const T>,
}

impl<T> Copy for Memo<T> {}

impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for Memo<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Memo")
            .field("id", &self.id.packed())
            .finish()
    }
}

impl<T: 'static> Memo<T> {
    fn with_inner<R>(&self, tracked: bool, f: impl FnOnce(&T) -> R) -> Option<R> {
        let exists = RT.with(|rt| {
            let rt = rt.borrow();
            matches!(
                rt.nodes.get(self.id),
                Some(node) if matches!(&node.kind, NodeKind::Memo(_))
            )
        });
        if !exists {
            return None;
        }
        refresh_memo(self.id);
        let (cell, version) = RT.with(|rt| {
            let rt = rt.borrow();
            let node = rt.nodes.get(self.id)?;
            let NodeKind::Memo(memo) = &node.kind else {
                return None;
            };
            Some((memo.value.clone(), node.version))
        })?;
        if tracked {
            track(self.id, version);
        }
        let borrowed = cell.borrow();
        let value = borrowed.downcast_ref::<T>().expect("memo type mismatch");
        Some(f(value))
    }

    fn stale(&self) -> ! {
        panic!(
            "memo was disposed: its owner is gone or the handle is stale (index {}, generation {})",
            self.id.index, self.id.generation
        );
    }

    /// Reads the memoized value, recomputing it if a dependency changed.
    ///
    /// Reading a memo tracks the current observer like a signal.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(3_i32);
    /// let doubled = memo(move || count.get() * 2);
    /// assert_eq!(doubled.get(), 6);
    /// ```
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Reads the memoized value, returning `None` when the memo was disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::{Owner, memo, signal};
    ///
    /// let owner = Owner::new();
    /// let doubled = owner.with(|| {
    ///     let count = signal(3_i32);
    ///     memo(move || count.get() * 2)
    /// });
    /// assert_eq!(doubled.try_get(), Some(6));
    /// owner.dispose();
    /// assert_eq!(doubled.try_get(), None);
    /// ```
    pub fn try_get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with(Clone::clone)
    }

    /// Reads the memoized value, recomputing it if needed, without tracking.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(2_i32);
    /// let doubled = memo(move || count.get() * 2);
    /// assert_eq!(doubled.get_untracked(), 4);
    /// ```
    pub fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        self.with_untracked(Clone::clone)
    }

    /// Reads the memoized value untracked, returning `None` when disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(2_i32);
    /// let doubled = memo(move || count.get() * 2);
    /// assert_eq!(doubled.try_get_untracked(), Some(4));
    /// ```
    pub fn try_get_untracked(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with_untracked(Clone::clone)
    }

    /// Borrows the memoized value for the duration of the closure.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let text = signal(String::from("abc"));
    /// let upper = memo(move || text.get().to_uppercase());
    /// assert_eq!(upper.with(|value| value.len()), 3);
    /// ```
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with_inner(true, f).unwrap_or_else(|| self.stale())
    }

    /// Borrows the memoized value while tracking, returning `None` when disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(2_i32);
    /// let doubled = memo(move || count.get() * 2);
    /// assert_eq!(doubled.try_with(|value| *value), Some(4));
    /// ```
    pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.with_inner(true, f)
    }

    /// Borrows the memoized value without tracking.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let text = signal(String::from("abc"));
    /// let upper = memo(move || text.get().to_uppercase());
    /// assert_eq!(upper.with_untracked(|value| value.len()), 3);
    /// ```
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.with_inner(false, f).unwrap_or_else(|| self.stale())
    }

    /// Borrows the memoized value untracked, returning `None` when disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(2_i32);
    /// let doubled = memo(move || count.get() * 2);
    /// assert_eq!(doubled.try_with_untracked(|value| *value), Some(4));
    /// ```
    pub fn try_with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.with_inner(false, f)
    }

    /// Assigns a debug name and formatter to the memo.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(2_i32);
    /// let doubled = memo(move || count.get() * 2).named("doubled");
    /// assert_eq!(doubled.name().as_deref(), Some("doubled"));
    /// ```
    pub fn named(self, name: impl Into<String>) -> Self
    where
        T: fmt::Debug,
    {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            if let Some(node) = rt.nodes.get_mut(self.id) {
                node.name = Some(name.into());
                if let NodeKind::Memo(memo) = &mut node.kind {
                    memo.debug = Some(debug_formatter::<T>);
                }
            }
        });
        self
    }

    /// Assigns a debug name without a `Debug` formatter.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(2_i32);
    /// let doubled = memo(move || count.get() * 2).with_name("doubled");
    /// assert_eq!(doubled.name().as_deref(), Some("doubled"));
    /// ```
    pub fn with_name(self, name: impl Into<String>) -> Self {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            if let Some(node) = rt.nodes.get_mut(self.id) {
                node.name = Some(name.into());
            }
        });
        self
    }

    /// Returns the assigned debug name, or `None` when unnamed or disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::{memo, signal};
    ///
    /// let count = signal(2_i32);
    /// let doubled = memo(move || count.get() * 2).named("doubled");
    /// assert_eq!(doubled.name().as_deref(), Some("doubled"));
    /// ```
    pub fn name(&self) -> Option<String> {
        RT.with(|rt| {
            let rt = rt.borrow();
            rt.nodes.get(self.id).and_then(|node| node.name.clone())
        })
    }
}

/// Creates a memoized derived value.
///
/// Each evaluation runs in a child owner of the creating owner that is disposed before
/// the next recomputation; `use_context` still sees the creating owner's context, and
/// signals, effects, and cleanups created by the computation belong to the run owner.
///
/// ```rust
/// use rui_core::reactive::{memo, signal};
///
/// let first = signal(1_i32);
/// let sum = memo(move || first.get() + 1);
/// assert_eq!(sum.get(), 2);
/// ```
pub fn memo<T: PartialEq + 'static>(f: impl Fn() -> T + 'static) -> Memo<T> {
    let compute: Rc<RefCell<Box<dyn FnMut() -> T>>> = Rc::new(RefCell::new(Box::new(f)));
    let owner = target_owner();
    let run_owner = owner.child();
    let temporary_observer = EntityId {
        index: u32::MAX,
        generation: 0,
    };
    let (initial, deps) =
        run_owner.with(|| run_observed_versions(temporary_observer, || (compute.borrow_mut())()));
    let value_cell: CellAny = Rc::new(RefCell::new(Box::new(initial)));
    let compute_for_recompute = compute.clone();
    let cell_for_recompute = value_cell.clone();
    let recompute: Rc<dyn Fn(EntityId) -> bool> = Rc::new(move |id| {
        let (new_value, deps) =
            run_observed_versions(id, || (compute_for_recompute.borrow_mut())());
        let changed = {
            let mut borrowed = cell_for_recompute.borrow_mut();
            let old = borrowed.downcast_mut::<T>().expect("memo type mismatch");
            if *old == new_value {
                false
            } else {
                *old = new_value;
                true
            }
        };
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            commit_node_deps(&mut rt, id, deps);
        });
        changed
    });
    let origin_for_node = Rc::downgrade(&owner.inner);
    let origin_for_memo = origin_for_node.clone();
    let id = RT.with(move |rt| {
        let mut rt = rt.borrow_mut();
        let id = rt.nodes.insert(Node {
            kind: NodeKind::Memo(MemoNode {
                value: value_cell,
                recompute,
                dirty: false,
                computing: false,
                debug: None,
                origin: origin_for_memo,
                run_owner: Some(run_owner),
            }),
            owner: Some(origin_for_node),
            name: None,
            deps: Vec::new(),
            subscribers: Subscribers::new(),
            version: 1,
        });
        commit_node_deps(&mut rt, id, deps);
        id
    });
    owner.inner.owned_nodes.borrow_mut().push(id);
    Memo {
        id,
        _marker: PhantomData,
    }
}

/// Handle to an effect created with [`effect`].
///
/// Dropping the handle does not stop the effect; call [`Effect::dispose`] to cancel
/// it, dispose its current run owner, and run its cleanups.
///
/// # Example
///
/// ```rust
/// use rui_core::reactive::{effect, signal};
///
/// let count = signal(0);
/// let handle = effect(move || {
///     let _ = count.get();
/// });
/// handle.dispose();
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Effect {
    id: EntityId,
}

impl fmt::Debug for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Effect")
            .field("id", &self.id.packed())
            .finish()
    }
}

impl Effect {
    /// Returns the reactive graph identifier of this effect.
    pub(crate) fn entity_id(&self) -> EntityId {
        self.id
    }

    /// Stops the effect, detaches its subscriptions, disposes its run owner, and runs
    /// registered cleanups.
    ///
    /// ```rust
    /// use rui_core::reactive::{effect, signal};
    ///
    /// let count = signal(0);
    /// let handle = effect(move || {
    ///     let _ = count.get();
    /// });
    /// handle.dispose();
    /// count.set(1);
    /// assert!(handle.is_disposed());
    /// ```
    pub fn dispose(self) {
        let removed = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.take_node(self.id)
        });
        if let Some(mut node) = removed {
            if let Some(owner) = node.owner.as_ref().and_then(Weak::upgrade) {
                owner.owned_nodes.borrow_mut().retain(|id| *id != self.id);
            }
            if let NodeKind::Effect(effect) = &mut node.kind
                && let Some(owner) = effect.run_owner.take()
            {
                owner.dispose();
            }
        }
    }

    /// Returns whether the effect has been disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::effect;
    ///
    /// let handle = effect(|| {});
    /// assert!(!handle.is_disposed());
    /// handle.dispose();
    /// assert!(handle.is_disposed());
    /// ```
    pub fn is_disposed(&self) -> bool {
        RT.with(|rt| {
            let rt = rt.borrow();
            !matches!(
                rt.nodes.get(self.id),
                Some(node) if matches!(&node.kind, NodeKind::Effect(_))
            )
        })
    }

    /// Assigns a debug name used in loop diagnostics.
    ///
    /// ```rust
    /// use rui_core::reactive::effect;
    ///
    /// let handle = effect(|| {}).named("sync-title");
    /// assert_eq!(handle.name().as_deref(), Some("sync-title"));
    /// ```
    pub fn named(self, name: impl Into<String>) -> Self {
        RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            if let Some(node) = rt.nodes.get_mut(self.id) {
                node.name = Some(name.into());
            }
        });
        self
    }

    /// Returns the assigned debug name, or `None` when unnamed or disposed.
    ///
    /// ```rust
    /// use rui_core::reactive::effect;
    ///
    /// let handle = effect(|| {}).named("sync");
    /// assert_eq!(handle.name().as_deref(), Some("sync"));
    /// ```
    pub fn name(&self) -> Option<String> {
        RT.with(|rt| {
            let rt = rt.borrow();
            rt.nodes.get(self.id).and_then(|node| node.name.clone())
        })
    }
}

/// Runs an effect immediately and re-runs it whenever a signal or memo it reads
/// changes.
///
/// Effects run synchronously after the outermost [`batch`] completes. Each
/// execution runs inside its own child owner that is disposed before the next run,
/// so cleanups, nested effects, and signals created inside the effect are released
/// before re-execution. Context lookup still reaches the creation site.
///
/// ```rust
/// use rui_core::reactive::{effect, signal};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let count = signal(0);
/// let runs = Rc::new(Cell::new(0));
/// let runs_seen = runs.clone();
/// let _handle = effect(move || {
///     let _ = count.get();
///     runs_seen.set(runs_seen.get() + 1);
/// });
/// count.set(1);
/// assert_eq!(runs.get(), 2);
/// ```
pub fn effect(f: impl Fn() + 'static) -> Effect {
    let owner = target_owner();
    let cell: Rc<RefCell<Box<dyn FnMut()>>> = Rc::new(RefCell::new(Box::new(f)));
    let id = RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.next_effect_seq = rt.next_effect_seq.wrapping_add(1);
        let sequence = rt.next_effect_seq;
        let id = rt.nodes.insert(Node {
            kind: NodeKind::Effect(EffectNode {
                f: cell,
                origin: Rc::downgrade(&owner.inner),
                run_owner: None,
                sequence,
                queued: false,
            }),
            owner: Some(Rc::downgrade(&owner.inner)),
            name: None,
            deps: Vec::new(),
            subscribers: Subscribers::new(),
            version: 0,
        });
        rt.live_effects += 1;
        id
    });
    owner.inner.owned_nodes.borrow_mut().push(id);
    let mut init_guard = EffectInitGuard { id: Some(id) };
    let suppress = SuppressFlushGuard::enter();
    let ran = run_effect_node(id);
    if ran {
        init_guard.disarm();
    }
    drop(suppress);
    if ran {
        flush_effects();
    }
    Effect { id }
}

/// Runs a closure while deferring effect flushes until the outermost batch ends.
///
/// ```rust
/// use rui_core::reactive::{batch, effect, signal};
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// let count = signal(0);
/// let runs = Rc::new(Cell::new(0));
/// let runs_seen = runs.clone();
/// let _handle = effect(move || {
///     let _ = count.get();
///     runs_seen.set(runs_seen.get() + 1);
/// });
/// batch(|| {
///     count.set(1);
///     count.set(2);
/// });
/// assert_eq!(runs.get(), 2);
/// ```
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    RT.with(|rt| rt.borrow_mut().batch_depth += 1);
    let _guard = BatchGuard;
    f()
}

struct BatchGuard;

impl Drop for BatchGuard {
    fn drop(&mut self) {
        let should_flush = RT.with(|rt| {
            let mut rt = rt.borrow_mut();
            rt.batch_depth = rt.batch_depth.saturating_sub(1);
            rt.batch_depth == 0
        });
        if should_flush && !std::thread::panicking() {
            flush_effects();
        }
    }
}

struct UntrackGuard {
    previous: Option<EntityId>,
}

impl Drop for UntrackGuard {
    fn drop(&mut self) {
        OBSERVER.with(|observer_slot| observer_slot.set(self.previous));
    }
}

/// Runs a closure without tracking reactive reads.
///
/// ```rust
/// use rui_core::reactive::{signal, untrack};
///
/// let count = signal(1_i32);
/// let value = untrack(|| count.get());
/// assert_eq!(value, 1);
/// ```
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    let previous = OBSERVER.with(|observer_slot| observer_slot.replace(None));
    let _guard = UntrackGuard { previous };
    f()
}

/// A reusable observer that runs a callback when tracked signals change.
///
/// The observer wraps an effect whose dependency set is installed externally:
/// [`SignalObserver::run`] executes a closure while attributing its signal
/// reads to the observer, so a change of any read signal runs the `on_change`
/// callback synchronously. After the callback runs, the observer is
/// unsubscribed until the next `run` re-installs the dependencies; a renderer
/// that re-runs its tracked work on every repaint re-arms the observer
/// naturally. Dropping the observer disposes the underlying effect.
///
/// # Example
///
/// ```rust
/// use std::cell::Cell;
/// use std::rc::Rc;
/// use rui_core::reactive::{SignalObserver, signal};
///
/// let count = signal(0);
/// let fires = Rc::new(Cell::new(0));
/// let seen = Rc::clone(&fires);
/// let observer = SignalObserver::new(move || seen.set(seen.get() + 1));
///
/// observer.run(|| {
///     let _ = count.get();
/// });
/// count.set(1);
/// assert_eq!(fires.get(), 1);
///
/// // The callback unsubscribed the observer; the next run re-arms it.
/// observer.run(|| {
///     let _ = count.get();
/// });
/// count.set(2);
/// assert_eq!(fires.get(), 2);
/// ```
pub struct SignalObserver {
    effect: Option<Effect>,
}

impl SignalObserver {
    /// Creates an observer that runs `on_change` when a signal read during
    /// [`SignalObserver::run`] changes.
    ///
    /// The synchronous initial run of the underlying effect is skipped; the
    /// callback fires only for changes after the first `run`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::SignalObserver;
    ///
    /// let observer = SignalObserver::new(|| {});
    /// ```
    pub fn new(on_change: impl Fn() + 'static) -> Self {
        let first = Rc::new(Cell::new(true));
        let initial = Rc::clone(&first);
        let effect = effect(move || {
            if initial.replace(false) {
                // Skip the synchronous initial run; nothing is tracked yet.
                return;
            }
            on_change();
        });
        Self {
            effect: Some(effect),
        }
    }

    /// Runs `f` while tracking its signal reads into this observer.
    ///
    /// The reads become the observer's dependencies: when one of them changes,
    /// the `on_change` callback runs. A disposed observer runs `f` untracked.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::reactive::{SignalObserver, signal};
    ///
    /// let count = signal(0);
    /// let observer = SignalObserver::new(|| {});
    /// let value = observer.run(|| count.get());
    /// assert_eq!(value, 0);
    /// ```
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        match &self.effect {
            Some(effect) if !effect.is_disposed() => {
                let id = effect.entity_id();
                let (output, deps) = run_observed_versions(id, f);
                replace_observer_deps(id, deps);
                output
            }
            _ => f(),
        }
    }
}

impl Drop for SignalObserver {
    fn drop(&mut self) {
        if let Some(effect) = self.effect.take() {
            effect.dispose();
        }
    }
}
