//! Font registration and fallback resolution.
//!
//! Bundled fonts are embedded from `crates/rui-text/assets` and registered
//! under stable family names. System font discovery can be disabled for
//! deterministic tests.
//!
//! # Example
//!
//! ```rust
//! use rui_core::traits::{TextError, TextSystem};
//! use rui_text::ParleyTextSystem;
//!
//! let mut text = ParleyTextSystem::without_system_fonts();
//! let result = text.register_font("Not a font", vec![0, 1, 2, 3]);
//! assert!(matches!(result, Err(TextError::FontLoad(_))));
//! ```

use std::collections::HashMap;
use std::sync::Arc;

use fontique::{
    Blob, Collection, CollectionOptions, FallbackKey, FamilyId, FontInfoOverride, GenericFamily,
    Script, ScriptExt, SourceCache, SourceCacheOptions,
};
use rui_core::traits::{FontId, TextError};
use rui_style::Rgba;

/// Bundled font families, with their family override and font data.
const BUNDLED_FONTS: &[(&str, &[u8])] = &[
    ("Inter", include_bytes!("../assets/InterVariable.ttf")),
    (
        "Inter",
        include_bytes!("../assets/InterVariable-Italic.ttf"),
    ),
    (
        "JetBrains Mono",
        include_bytes!("../assets/JetBrainsMono-Variable.ttf"),
    ),
    (
        "JetBrains Mono",
        include_bytes!("../assets/JetBrainsMono-VariableItalic.ttf"),
    ),
    (
        "Twemoji Mozilla",
        include_bytes!("../assets/TwemojiMozilla.ttf"),
    ),
];

/// One shaped font face instance behind a [`FontId`].
pub(crate) struct FontInstance {
    /// Font face data.
    pub(crate) data: parley::FontData,
    /// Normalized variation coordinates with trailing zero axes trimmed.
    pub(crate) coords: Vec<i16>,
    /// Synthetic oblique skew angle in degrees.
    pub(crate) skew: Option<f32>,
    /// Whether synthetic bold emboldening applies.
    pub(crate) embolden: bool,
}

/// Hashable identity of a font face instance.
#[derive(Clone, PartialEq, Eq, Hash)]
struct InstanceKey {
    blob: u64,
    index: u32,
    coords: Vec<i16>,
    skew_bits: Option<u32>,
    embolden: bool,
}

/// Registered font faces and the fontique collection used by parley.
pub(crate) struct FontStore {
    /// parley font database and source cache.
    pub(crate) font_cx: parley::FontContext,
    /// Reusable layout context for shaping runs.
    layout_cx: parley::LayoutContext<Rgba>,
    /// Font instances mapping by `FontId` index.
    instances: Vec<FontInstance>,
    /// Interned font instances keyed by face, variation coordinates, and synthesis.
    instance_ids: HashMap<InstanceKey, FontId>,
    /// Whether system font discovery is enabled.
    system_fonts: bool,
    /// Registered family identifiers in preference order for fallback.
    families: Vec<FamilyId>,
    /// Bumped whenever a font is registered, invalidating cached layouts.
    generation: u64,
}

impl FontStore {
    /// Creates a font store with the bundled fonts and optional system fonts.
    pub(crate) fn new(system_fonts: bool) -> Self {
        let mut store = Self {
            font_cx: parley::FontContext {
                collection: Collection::new(CollectionOptions {
                    shared: false,
                    system_fonts,
                }),
                source_cache: SourceCache::new(SourceCacheOptions { shared: false }),
            },
            layout_cx: parley::LayoutContext::new(),
            instances: Vec::new(),
            instance_ids: HashMap::new(),
            system_fonts,
            families: Vec::new(),
            generation: 0,
        };
        for &(name, bytes) in BUNDLED_FONTS {
            store
                .add_blob(name, Blob::new(Arc::new(bytes)))
                .expect("bundled font data must be valid");
        }
        store.configure_generics();
        store.configure_fallbacks();
        store
    }

    /// Returns the current font registration generation.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the face instance for a font handle.
    pub(crate) fn instance(&self, id: FontId) -> Option<&FontInstance> {
        self.instances.get(id.0 as usize)
    }

    /// Returns mutable font and layout contexts for shaping.
    pub(crate) fn contexts(
        &mut self,
    ) -> (&mut parley::FontContext, &mut parley::LayoutContext<Rgba>) {
        (&mut self.font_cx, &mut self.layout_cx)
    }

    /// Interns a shaped font instance and returns its stable `FontId`.
    pub(crate) fn intern(
        &mut self,
        data: &parley::FontData,
        coords: &[i16],
        skew: Option<f32>,
        embolden: bool,
    ) -> FontId {
        let coords = normalized_coords(coords);
        let skew = skew.filter(|angle| angle.is_finite() && *angle != 0.0);
        let key = InstanceKey {
            blob: data.data.id(),
            index: data.index,
            coords: coords.clone(),
            skew_bits: skew.map(f32::to_bits),
            embolden,
        };
        if let Some(id) = self.instance_ids.get(&key) {
            return *id;
        }
        let id = FontId(self.instances.len() as u32);
        self.instances.push(FontInstance {
            data: parley::FontData::new(data.data.clone(), data.index),
            coords,
            skew,
            embolden,
        });
        self.instance_ids.insert(key, id);
        id
    }

    /// Validates and registers a font under the given family name.
    pub(crate) fn register_font(&mut self, name: &str, data: Vec<u8>) -> Result<FontId, TextError> {
        if name.trim().is_empty() {
            return Err(TextError::FontLoad(
                "font family name must not be empty".to_owned(),
            ));
        }
        if data.is_empty() {
            return Err(TextError::FontLoad(
                "font data must not be empty".to_owned(),
            ));
        }
        validate_font(&data, name)?;
        self.add_blob(name, Blob::from(data))
    }

    /// Registers one font blob and updates generic and fallback mappings.
    fn add_blob(&mut self, name: &str, blob: Blob<u8>) -> Result<FontId, TextError> {
        validate_font(blob.data(), name)?;
        let registered = self.font_cx.collection.register_fonts(
            blob.clone(),
            Some(FontInfoOverride {
                family_name: Some(name),
                ..Default::default()
            }),
        );
        let mut first = None;
        for (family_id, infos) in registered {
            if !self.families.contains(&family_id) {
                self.families.push(family_id);
            }
            for info in infos {
                let face = parley::FontData::new(blob.clone(), info.index());
                let id = self.intern(&face, &[], None, false);
                if first.is_none() {
                    first = Some(id);
                }
            }
        }
        let id = first.ok_or_else(|| {
            TextError::FontLoad(format!(
                "font data for family '{name}' does not contain a usable face"
            ))
        })?;
        self.generation = self.generation.wrapping_add(1);
        self.configure_generics();
        self.configure_fallbacks();
        Ok(id)
    }

    /// Maps the generic families to the bundled fonts.
    fn configure_generics(&mut self) {
        self.map_generic(GenericFamily::SansSerif, "Inter");
        self.map_generic(GenericFamily::UiSansSerif, "Inter");
        self.map_generic(GenericFamily::SystemUi, "Inter");
        self.map_generic(GenericFamily::Monospace, "JetBrains Mono");
        self.map_generic(GenericFamily::UiMonospace, "JetBrains Mono");
        self.map_generic(GenericFamily::Emoji, "Twemoji Mozilla");
    }

    /// Assigns one generic family to a registered family by name.
    fn map_generic(&mut self, generic: GenericFamily, family_name: &str) {
        let Some(family_id) = self.font_cx.collection.family_id(family_name) else {
            return;
        };
        self.font_cx
            .collection
            .set_generic_families(generic, std::iter::once(family_id));
    }

    /// Installs deterministic script fallbacks when system fonts are disabled.
    fn configure_fallbacks(&mut self) {
        if self.system_fonts || self.families.is_empty() {
            return;
        }
        let families = self.families.clone();
        let mut scripts: Vec<Script> = <Script as ScriptExt>::all_samples()
            .iter()
            .map(|(script, _)| *script)
            .collect();
        for raw in [*b"Zyyy", *b"Zinh", *b"Zzzz"] {
            let script = Script::from_bytes(raw);
            if !scripts.contains(&script) {
                scripts.push(script);
            }
        }
        for script in scripts {
            self.font_cx
                .collection
                .set_fallbacks(FallbackKey::new(script, None), families.iter().copied());
        }
    }
}

/// Trims trailing zero variation coordinates so default axes share one key.
fn normalized_coords(coords: &[i16]) -> Vec<i16> {
    let mut end = coords.len();
    while end > 0 && coords[end - 1] == 0 {
        end -= 1;
    }
    coords[..end].to_vec()
}

/// Checks that font data contains a readable face at index zero.
fn validate_font(data: &[u8], name: &str) -> Result<(), TextError> {
    if data.is_empty() {
        return Err(TextError::FontLoad(format!(
            "font data for family '{name}' must not be empty"
        )));
    }
    skrifa::FontRef::from_index(data, 0).map_err(|err| {
        TextError::FontLoad(format!(
            "font data for family '{name}' is not a readable OpenType font: {err}"
        ))
    })?;
    Ok(())
}
