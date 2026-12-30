//! Core of rust-ui: retained element tree, fine-grained reactivity, geometry,
//! events, focus, scene display lists, and backend traits.
//!
//! `rui-core` depends only on `rui-style` and `raw-window-handle`; it never links
//! wgpu, winit, parley, taffy, or accesskit directly. Concrete backends implement
//! the traits in [`traits`] and are wired together by the `rui` facade.
//!
//! # Example
//!
//! ```rust
//! use rui_core::reactive::signal;
//! use rui_core::tree::UiTree;
//! use rui_core::view::{div, text};
//!
//! let label = signal(String::from("Hello"));
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(div().child(text(label)));
//! assert!(tree.node(root).is_some());
//! ```

pub mod access;
pub mod anim;
pub mod canvas;
pub mod dialog;
pub mod events;
pub mod focus;
pub mod geom;
pub mod hash;
pub mod hot_patch;
pub mod hot_reload;
pub mod list;
pub mod overlay;
pub mod pipeline;
pub mod reactive;
pub mod scene;
pub mod scroll;
pub mod shortcut;
pub mod text_selection;
pub mod traits;
pub mod tree;
pub mod view;
pub mod window_drag;

pub use access::{
    AccessAction, AccessChecked, AccessInvalid, AccessLive, AccessNode, AccessOrientation,
    AccessRole, AccessUpdate,
};
pub use anim::{
    AnimProperty, AnimValue, AnimationState, Keyframe, KeyframeInstance, Keyframes,
    MotionPreferences, NodeAnimations, Spring, Transition, anim_keyframes, anim_keyframes_in_theme,
    anim_keyframes_with_theme, extract_targets,
};
pub use canvas::{CanvasCommand, CanvasContext, CanvasDraw, CanvasText};
pub use dialog::{
    DialogQueueGuard, DialogRequest, drain_dialog_requests, fail_pending_dialog_requests,
    open_file_dialog, save_file_dialog, take_dialog_requests,
};
pub use events::{
    Event, EventCtx, EventHandler, EventPhase, FileDropEvent, ImeEvent, InputEvent, Key, KeyEvent,
    KeyState, Modifiers, MouseButton, MouseButtons, NamedKey, PointerEvent, PointerId, PointerKind,
    PointerPhase, ScrollEvent, WindowEvent,
};
pub use focus::{FocusManager, FocusScope};
pub use geom::{Affine, Corners, Insets, Point, Rect, Size};
pub use hot_patch::{HotApplyReport, HotOverrides, HotPatch};
pub use list::{KeyedDiff, ListKey, reconcile_keys};
pub use overlay::{
    Align, Anchor, AnchorSource, ArrowPlacement, DismissConfig, DismissReason, Overlay,
    OverlayContext, OverlayId, OverlayOptions, OverlayStack, Placement, Portal, PositionOptions,
    PositionResult, Side, compute_position, position_overlay,
};
pub use pipeline::{FrameOutput, FrameServices};
pub use reactive::{
    AttrValue, Callback, Effect, IntoCallback, IntoProp, Memo, Owner, Prop, Resource,
    ResourceState, Signal, batch, effect, flush_effects, memo, on_cleanup, provide_context,
    resource, signal, spawn_local, untrack, use_context,
};
pub use scene::{
    Blur, Border, Brush, Clip, EncodedImage, GlyphIter, GlyphRun, Glyphs, Gradient, GradientStop,
    Image, ImageId, ImageLoadState, ImagePrimitive, ImageSource, ImageSrc, Layer, LayerId,
    LayerItems, LineCap, LineJoin, ObjectFit, PathCommand, PathPrimitive, PositionedGlyph, Quad,
    Scene, SceneItem, Shadow, Stroke, Surface, SurfaceId, image_load_state, set_image_load_state,
};
pub use scroll::{
    ScrollApply, ScrollAxis, ScrollMetrics, ScrollState, apply_scroll_delta, scroll_into_view_delta,
};
pub use shortcut::{
    Shortcut, ShortcutCtx, ShortcutError, ShortcutHandle, TextPlatform, use_shortcut,
};
pub use text_selection::TextRows;
pub use traits::{
    Affinity, AppHandler, AvailableSpace, Clipboard, Cursor, CursorMovement, DeleteGranularity,
    FileFilter, FontId, GlyphBitmap, GlyphFormat, GlyphRasterRequest, InlineSpanPadding,
    LayoutEngine, LayoutId, LayoutOutput, LineMetrics, MeasureInput, MemoryClipboard, MenuEntry,
    MenuSpec, NodeLayout, OpenDialogCallback, OpenDialogOptions, ParagraphStyle, Platform,
    PlatformError, Preedit, RenderError, Renderer, ResizeEdge, SaveDialogCallback,
    SaveDialogOptions, SelectionMode, TextEditor, TextError, TextHit, TextLayout, TextSelection,
    TextSpan, TextStyle, TextSystem, TitleBarOptions, TraySpec, UrlError, WindowCommand,
    WindowHandle, WindowId, WindowOptions, WindowTarget, validate_open_url,
};
pub use tree::{
    AttributeBinding, BoundsVersion, BuildCx, ClassBinding, ColorScheme, DirtyFlags, Node, NodeId,
    NodeKind, TreeHandle, UiTree,
};
pub use view::{
    AnyView, Children, ComponentView, Element, ElementPatch, ExitVisibility, For, Fragment,
    NodeRef, Presence, Show, SourceLocation, Switch, View, component, div, img, rich_text, svg,
    text,
};
pub use window_drag::DRAG_REGION_ATTRIBUTE;

/// Runtime support surface used by code generated from `view!`, `variants!`,
/// `#[component]`, and `#[story]`.
///
/// Every generated path begins with `::rui::__rt::`. Crates that use the macros
/// without depending on the `rui` facade (for example `rui-primitives`) declare
/// `extern crate rui_core as rui;` at their crate root.
///
/// # Example
///
/// ```rust
/// let _element = ::rui_core::__rt::view::div();
/// let _value = ::rui_core::__rt::signal(1_u32);
/// ```
pub mod __rt {
    /// Reactive primitives re-exported for macro expansions.
    pub mod reactive {
        pub use crate::reactive::*;
    }
    /// View builders and view types re-exported for macro expansions.
    pub mod view {
        pub use crate::view::*;
    }
    /// Event types re-exported for macro expansions.
    pub mod events {
        pub use crate::events::*;
    }
    /// Style types re-exported for macro expansions.
    pub mod style {
        pub use rui_style::*;
    }
    /// Accessibility types re-exported for macro expansions.
    pub mod access {
        pub use crate::access::*;
    }
    /// Tree types re-exported for macro expansions.
    pub mod tree {
        pub use crate::tree::*;
    }

    pub use crate::access::AccessRole;
    pub use crate::events::{Event, EventCtx, InputEvent, Modifiers};
    pub use crate::reactive::{
        AttrValue, Callback, Effect, IntoCallback, IntoProp, Memo, Owner, Prop, Resource,
        ResourceState, Signal, batch, effect, flush_effects, memo, on_cleanup, provide_context,
        resource, signal, spawn_local, untrack, use_context,
    };
    pub use crate::tree::{
        AttributeBinding, BuildCx, ClassBinding, DirtyFlags, NodeId, NodeKind, TreeHandle,
    };
    pub use crate::view::{
        AnyView, Children, ComponentView, Element, ElementPatch, ExitVisibility, For, Fragment,
        NodeRef, Presence, Show, SourceLocation, Switch, View, component, component_call,
        component_def, div, img, rich_text, svg, text,
    };
}
