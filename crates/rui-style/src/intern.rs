//! Shared interner for static strings and slices produced at runtime.
//!
//! Parsed classes and imported themes return `&'static` values. Interning keeps
//! repeated parses from leaking a new allocation for identical content and makes
//! equal content share the same pointer.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use crate::computed::ResolvedShadow;
use crate::condition::Condition;
use crate::prop::{GridTrack, Shadow};
use crate::theme::ThemeKeyframeStop;

struct Interner {
    strings: HashSet<&'static str>,
    conditions: Vec<&'static [Condition]>,
    tracks: Vec<&'static [GridTrack]>,
    shadows: Vec<&'static [Shadow]>,
    resolved_shadows: Vec<&'static [ResolvedShadow]>,
    keyframe_stops: Vec<&'static [ThemeKeyframeStop]>,
}

fn shared() -> &'static Mutex<Interner> {
    static INTERNER: OnceLock<Mutex<Interner>> = OnceLock::new();
    INTERNER.get_or_init(|| {
        Mutex::new(Interner {
            strings: HashSet::new(),
            conditions: Vec::new(),
            tracks: Vec::new(),
            shadows: Vec::new(),
            resolved_shadows: Vec::new(),
            keyframe_stops: Vec::new(),
        })
    })
}

pub(crate) fn intern_str(value: &str) -> &'static str {
    let mut interner = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = interner.strings.get(value).copied() {
        return existing;
    }
    let leaked: &'static str = Box::leak(value.to_string().into_boxed_str());
    interner.strings.insert(leaked);
    leaked
}

pub(crate) fn intern_conditions(conditions: &[Condition]) -> &'static [Condition] {
    let mut interner = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = interner
        .conditions
        .iter()
        .find(|existing| **existing == conditions)
    {
        return existing;
    }
    let leaked: &'static [Condition] = Box::leak(conditions.to_vec().into_boxed_slice());
    interner.conditions.push(leaked);
    leaked
}

pub(crate) fn intern_tracks(tracks: &[GridTrack]) -> &'static [GridTrack] {
    let mut interner = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = interner.tracks.iter().find(|existing| **existing == tracks) {
        return existing;
    }
    let leaked: &'static [GridTrack] = Box::leak(tracks.to_vec().into_boxed_slice());
    interner.tracks.push(leaked);
    leaked
}

pub(crate) fn intern_shadows(shadows: &[Shadow]) -> &'static [Shadow] {
    let mut interner = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = interner
        .shadows
        .iter()
        .find(|existing| **existing == shadows)
    {
        return existing;
    }
    let leaked: &'static [Shadow] = Box::leak(shadows.to_vec().into_boxed_slice());
    interner.shadows.push(leaked);
    leaked
}

pub(crate) fn intern_resolved_shadows(shadows: &[ResolvedShadow]) -> &'static [ResolvedShadow] {
    let mut interner = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = interner
        .resolved_shadows
        .iter()
        .find(|existing| **existing == shadows)
    {
        return existing;
    }
    let leaked: &'static [ResolvedShadow] = Box::leak(shadows.to_vec().into_boxed_slice());
    interner.resolved_shadows.push(leaked);
    leaked
}

pub(crate) fn intern_keyframe_stops(stops: &[ThemeKeyframeStop]) -> &'static [ThemeKeyframeStop] {
    let mut interner = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = interner
        .keyframe_stops
        .iter()
        .find(|existing| **existing == stops)
    {
        return existing;
    }
    let leaked: &'static [ThemeKeyframeStop] = Box::leak(stops.to_vec().into_boxed_slice());
    interner.keyframe_stops.push(leaked);
    leaked
}
