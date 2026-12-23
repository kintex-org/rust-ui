//! Editor-Shell: reference app for the engine's editor.
//!
//! Prototype of a 3D editor with menu bar, dockable panels (hierarchy
//! left, inspector right, console and assets bottom), a central
//! `Viewport` with wgpu 3D scene, and an inspector with sliders and
//! input fields. The app uses exclusively the `rui` facade
//! (`rui::prelude`, `rui::primitives`, `rui::viewport`) and theme classes.
//!
//! The scene logic ([`Scene`]) is separate from the UI and testable without
//! a window and GPU; the application state lives in [`EditorState`].
//!
//! # Example
//!
//! ```rust
//! use std::rc::Rc;
//! use editor_shell::{EditorState, editor_view};
//! use rui::prelude::*;
//!
//! let state = Rc::new(EditorState::new());
//! let mut tree = UiTree::new();
//! let root = tree.mount_view(editor_view(Rc::clone(&state)));
//! assert!(tree.node(root).is_some());
//! ```

mod icons;
mod inspector;
mod panels;
mod renderer;
mod scene;
mod stage;
mod state;
mod ui;

pub use scene::{Axis, Camera, Material, ObjectId, Scene, SceneObject};
pub use state::{ConsoleLine, Dock, DockLayout, EDITOR_SURFACE, EditorState, PanelId};
pub use ui::editor_view;
