//! parley and fontique backed text system implementing [`rui_core::traits::TextSystem`].
//!
//! # Status (M0)
//!
//! Font registration, shaping, hit-testing, glyph rasterization, and the layout
//! cache are delivered by the `text-system` task. The editor behind
//! [`rui_core::traits::TextEditor`] is delivered by the `text-input` task.

/// Editable text buffer behind `TextEditor`.
pub mod editor;
/// Font discovery and registration backend.
pub mod fonts;
/// Shaping and paragraph layout backend.
pub mod layout;
/// Glyph rasterization backend.
pub mod raster;

use std::cell::RefCell;
use std::rc::Rc;

use rui_core::traits::{
    EditorFactory, FontId, GlyphBitmap, GlyphRasterRequest, InlineSpanPadding, ParagraphStyle,
    TextEditor, TextError, TextLayout, TextSpan, TextSystem,
};

use crate::editor::ParleyEditor;
use crate::fonts::FontStore;
use crate::layout::LayoutCache;

/// Text backend backed by parley for shaping and fontique for font discovery.
///
/// Bundled copies of Inter, JetBrains Mono, and Twemoji Mozilla are registered
/// with deterministic generic-family mappings, so the default sans-serif family
/// resolves to Inter and emoji fall back to Twemoji Mozilla. System fonts are
/// discovered in addition to the bundled fonts unless
/// [`without_system_fonts`](Self::without_system_fonts) is used.
///
/// # Example
///
/// ```rust
/// use rui_core::traits::{ParagraphStyle, TextSpan, TextStyle, TextSystem};
/// use rui_style::Rgba;
/// use rui_text::ParleyTextSystem;
///
/// let mut text = ParleyTextSystem::without_system_fonts();
/// let spans = [TextSpan::new("hello", TextStyle::new(16.0, Rgba::BLACK))];
/// let layout = text
///     .layout(&spans, &ParagraphStyle::default(), Some(200.0), 1.0)
///     .unwrap();
/// assert!(layout.size().width > 0.0);
/// assert!(layout.size().height > 0.0);
/// ```
pub struct ParleyTextSystem {
    fonts: Rc<RefCell<FontStore>>,
    layouts: LayoutCache,
}

/// A text system whose font store is being built on a background thread.
///
/// Created by [`ParleyTextSystem::start_with_system_fonts`]. Call
/// [`finish`](Self::finish) on the thread that will use the text system to
/// wait for the background build and obtain the finished system.
///
/// # Example
///
/// ```rust
/// use rui_text::ParleyTextSystem;
///
/// let pending = ParleyTextSystem::start_with_system_fonts();
/// let text = pending.finish();
/// ```
pub struct PendingTextSystem {
    handle: std::thread::JoinHandle<FontStore>,
}

impl PendingTextSystem {
    /// Waits for the background font store build and returns the text system.
    ///
    /// Panics when the build thread panicked, mirroring the bundled-font
    /// invariants that [`ParleyTextSystem::new`] already asserts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::{ParagraphStyle, TextSpan, TextStyle, TextSystem};
    /// use rui_style::Rgba;
    /// use rui_text::ParleyTextSystem;
    ///
    /// let pending = ParleyTextSystem::start_with_system_fonts();
    /// let mut text = pending.finish();
    /// let spans = [TextSpan::new("hello", TextStyle::new(16.0, Rgba::BLACK))];
    /// let layout = text.layout(&spans, &ParagraphStyle::default(), None, 1.0).unwrap();
    /// assert!(layout.size().width > 0.0);
    /// ```
    pub fn finish(self) -> ParleyTextSystem {
        let store = self
            .handle
            .join()
            .expect("font store build thread panicked");
        ParleyTextSystem::from_font_store(store)
    }
}

/// Editor factory vending [`ParleyEditor`] instances that share the font store
/// of the creating [`ParleyTextSystem`].
struct ParleyEditorFactory {
    fonts: Rc<RefCell<FontStore>>,
}

impl EditorFactory for ParleyEditorFactory {
    fn create_editor(&self) -> Box<dyn TextEditor> {
        Box::new(ParleyEditor::new(Rc::clone(&self.fonts)))
    }
}

impl ParleyTextSystem {
    /// Creates a text system with the bundled fonts and system font discovery.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::{ParagraphStyle, TextSpan, TextStyle, TextSystem};
    /// use rui_style::Rgba;
    /// use rui_text::ParleyTextSystem;
    ///
    /// let mut text = ParleyTextSystem::new();
    /// let spans = [TextSpan::new("hello", TextStyle::new(16.0, Rgba::BLACK))];
    /// let layout = text.layout(&spans, &ParagraphStyle::default(), None, 1.0).unwrap();
    /// assert!(layout.size().width > 0.0);
    /// ```
    pub fn new() -> Self {
        Self::from_font_store(FontStore::new(true))
    }

    /// Starts building a text system with the bundled fonts and system font
    /// discovery on a background thread, returning immediately.
    ///
    /// Building the font store includes the system font scan, the most
    /// expensive part of text system construction. Starting it on a background
    /// thread lets the caller initialize other subsystems (GPU, platform,
    /// window) concurrently; call [`PendingTextSystem::finish`] on the thread
    /// that will use the text system to wait for the build. The finished
    /// system is equivalent to [`new`](Self::new): the first layout that needs
    /// a font waits for the scan, so no text ever renders with missing fonts.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_text::ParleyTextSystem;
    ///
    /// let pending = ParleyTextSystem::start_with_system_fonts();
    /// // Initialize other subsystems while the font scan runs.
    /// let text = pending.finish();
    /// ```
    pub fn start_with_system_fonts() -> PendingTextSystem {
        PendingTextSystem {
            handle: std::thread::spawn(|| FontStore::new(true)),
        }
    }

    /// Creates a text system with only the bundled fonts and no system fonts.
    ///
    /// Fallback families are restricted to the registered fonts, which makes
    /// shaping and rasterization deterministic across machines and suitable for
    /// tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::{ParagraphStyle, TextSpan, TextStyle, TextSystem};
    /// use rui_style::Rgba;
    /// use rui_text::ParleyTextSystem;
    ///
    /// let mut text = ParleyTextSystem::without_system_fonts();
    /// let spans = [TextSpan::new("deterministic", TextStyle::new(14.0, Rgba::BLACK))];
    /// let layout = text.layout(&spans, &ParagraphStyle::default(), None, 1.0).unwrap();
    /// assert!(layout.lines().len() <= 1);
    /// ```
    pub fn without_system_fonts() -> Self {
        Self::from_font_store(FontStore::new(false))
    }

    /// Wraps a built font store into a text system.
    fn from_font_store(store: FontStore) -> Self {
        let fonts = Rc::new(RefCell::new(store));
        let layouts = LayoutCache::new(fonts.borrow().generation());
        Self { fonts, layouts }
    }

    /// Returns an editor factory whose editors share this system's fonts.
    ///
    /// App runners install the factory on the [`UiTree`](rui_core::tree::UiTree)
    /// before mounting the root view so primitives can create editors while
    /// mounting.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_core::traits::EditorFactory;
    /// use rui_text::ParleyTextSystem;
    ///
    /// let text = ParleyTextSystem::without_system_fonts();
    /// let factory = text.editor_factory();
    /// let editor = factory.create_editor();
    /// assert_eq!(editor.text(), "");
    /// ```
    pub fn editor_factory(&self) -> Rc<dyn EditorFactory> {
        Rc::new(ParleyEditorFactory {
            fonts: Rc::clone(&self.fonts),
        })
    }
}

impl Default for ParleyTextSystem {
    fn default() -> Self {
        Self::new()
    }
}

/// # Example
///
/// ```no_run
/// use rui_core::traits::{ParagraphStyle, TextSystem};
/// use rui_text::ParleyTextSystem;
///
/// let mut text = ParleyTextSystem::new();
/// let layout = text.layout(&[], &ParagraphStyle::default(), Some(300.0), 1.0);
/// let _ = layout.map(|layout| layout.size());
/// ```
impl TextSystem for ParleyTextSystem {
    fn register_font(&mut self, name: &str, data: Vec<u8>) -> Result<FontId, TextError> {
        let id = self.fonts.borrow_mut().register_font(name, data)?;
        self.layouts.clear();
        Ok(id)
    }

    fn layout(
        &mut self,
        spans: &[TextSpan],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        let layout = layout::layout(
            &mut self.fonts.borrow_mut(),
            &mut self.layouts,
            spans,
            paragraph,
            max_width,
            scale,
        )?;
        Ok(layout)
    }

    fn layout_with_inline_padding(
        &mut self,
        spans: &[TextSpan],
        padding: &[InlineSpanPadding],
        paragraph: &ParagraphStyle,
        max_width: Option<f32>,
        scale: f32,
    ) -> Result<Rc<dyn TextLayout>, TextError> {
        let layout = layout::layout_with_inline_padding(
            &mut self.fonts.borrow_mut(),
            &mut self.layouts,
            spans,
            padding,
            paragraph,
            max_width,
            scale,
        )?;
        Ok(layout)
    }

    fn rasterize_glyph(&mut self, request: &GlyphRasterRequest<'_>) -> Option<GlyphBitmap> {
        let fonts = self.fonts.borrow();
        let instance = fonts.instance(request.font)?;
        raster::rasterize(instance, request)
    }

    fn create_editor(&mut self) -> Box<dyn TextEditor> {
        Box::new(ParleyEditor::new(Rc::clone(&self.fonts)))
    }
}
