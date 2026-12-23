//! Application state of the editor shell: scene, dock layout, console, and toasts.
//!
//! The state lives in signals so that views and the wgpu renderer read the same
//! state. All changes to the scene go through [`EditorState`], which thereby
//! marks the viewport for re-rendering.

use std::cell::{Cell, RefCell};

use rui::SurfaceId;
use rui::prelude::*;
use rui::primitives::toast::{Queue, ToastData};
use rui::render::WgpuRenderer;

use crate::renderer::SceneRenderer;
use crate::scene::{ObjectId, Scene};

/// Surface ID under which the viewport texture is registered.
pub const EDITOR_SURFACE: SurfaceId = SurfaceId(1);

/// Maximum number of console lines kept.
const CONSOLE_LIMIT: usize = 200;

/// One line of the console log with its running number.
///
/// The number counts up from the app start and never repeats, so it stays a
/// stable list key even when old lines fall out of the limited log.
///
/// # Example
///
/// ```rust
/// use editor_shell::EditorState;
///
/// let state = EditorState::new();
/// state.log("Hello");
/// let lines = state.console.get();
/// let line = lines.last().unwrap();
/// assert_eq!(line.number, 1);
/// assert_eq!(line.text, "Hello");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    /// Running number of the line; the first logged line after the start
    /// message is 1.
    pub number: u64,
    /// The logged message.
    pub text: String,
}

/// A panel that lies in a dock as a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelId {
    /// Object tree of the scene.
    Hierarchy,
    /// Search over the object names.
    Search,
    /// Transformation inspector of the selected object.
    Inspector,
    /// Camera values and reset.
    Camera,
    /// Log of the actions.
    Console,
    /// Material overview.
    Assets,
}

impl PanelId {
    /// All panels in a fixed order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::PanelId;
    ///
    /// assert_eq!(PanelId::ALL.len(), 6);
    /// ```
    pub const ALL: [PanelId; 6] = [
        PanelId::Hierarchy,
        PanelId::Search,
        PanelId::Inspector,
        PanelId::Camera,
        PanelId::Console,
        PanelId::Assets,
    ];

    /// Stable identifier for tab values and test IDs.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::PanelId;
    ///
    /// assert_eq!(PanelId::Hierarchy.id(), "hierarchy");
    /// ```
    pub const fn id(self) -> &'static str {
        match self {
            PanelId::Hierarchy => "hierarchy",
            PanelId::Search => "search",
            PanelId::Inspector => "inspector",
            PanelId::Camera => "camera",
            PanelId::Console => "console",
            PanelId::Assets => "assets",
        }
    }

    /// Label for tab and menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::PanelId;
    ///
    /// assert_eq!(PanelId::Console.label(), "Console");
    /// ```
    pub const fn label(self) -> &'static str {
        match self {
            PanelId::Hierarchy => "Hierarchy",
            PanelId::Search => "Search",
            PanelId::Inspector => "Inspector",
            PanelId::Camera => "Camera",
            PanelId::Console => "Console",
            PanelId::Assets => "Assets",
        }
    }

    /// Resolves an identifier from [`PanelId::id`] back to a panel.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::PanelId;
    ///
    /// assert_eq!(PanelId::from_id("assets"), Some(PanelId::Assets));
    /// assert_eq!(PanelId::from_id("null"), None);
    /// ```
    pub fn from_id(id: &str) -> Option<PanelId> {
        PanelId::ALL.into_iter().find(|panel| panel.id() == id)
    }
}

/// A dockable area of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dock {
    /// Left area (default: hierarchy and search).
    Left,
    /// Right area (default: inspector and camera).
    Right,
    /// Bottom area (default: console and assets).
    Bottom,
}

impl Dock {
    /// All docks in a fixed order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Dock;
    ///
    /// assert_eq!(Dock::ALL.len(), 3);
    /// ```
    pub const ALL: [Dock; 3] = [Dock::Left, Dock::Right, Dock::Bottom];

    /// Label for the move menu.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Dock;
    ///
    /// assert_eq!(Dock::Bottom.label(), "Bottom");
    /// ```
    pub const fn label(self) -> &'static str {
        match self {
            Dock::Left => "Left",
            Dock::Right => "Right",
            Dock::Bottom => "Bottom",
        }
    }
}

/// Distribution of the panels across the docks including active tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct DockLayout {
    /// Panels in the left dock.
    pub left: Vec<PanelId>,
    /// Panels in the right dock.
    pub right: Vec<PanelId>,
    /// Panels in the bottom dock.
    pub bottom: Vec<PanelId>,
    /// Active tab in the left dock.
    pub active_left: PanelId,
    /// Active tab in the right dock.
    pub active_right: PanelId,
    /// Active tab in the bottom dock.
    pub active_bottom: PanelId,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl DockLayout {
    /// Default distribution: hierarchy/search left, inspector/camera right,
    /// console/assets bottom.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, DockLayout, PanelId};
    ///
    /// let layout = DockLayout::new();
    /// assert_eq!(layout.panels(Dock::Left), &[PanelId::Hierarchy, PanelId::Search]);
    /// assert_eq!(layout.active(Dock::Bottom), PanelId::Console);
    /// ```
    pub fn new() -> Self {
        DockLayout {
            left: vec![PanelId::Hierarchy, PanelId::Search],
            right: vec![PanelId::Inspector, PanelId::Camera],
            bottom: vec![PanelId::Console, PanelId::Assets],
            active_left: PanelId::Hierarchy,
            active_right: PanelId::Inspector,
            active_bottom: PanelId::Console,
        }
    }

    /// Panels of a dock in tab order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, DockLayout, PanelId};
    ///
    /// let layout = DockLayout::new();
    /// assert_eq!(layout.panels(Dock::Right), &[PanelId::Inspector, PanelId::Camera]);
    /// ```
    pub fn panels(&self, dock: Dock) -> &[PanelId] {
        match dock {
            Dock::Left => &self.left,
            Dock::Right => &self.right,
            Dock::Bottom => &self.bottom,
        }
    }

    /// Active tab of a dock.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, DockLayout, PanelId};
    ///
    /// let layout = DockLayout::new();
    /// assert_eq!(layout.active(Dock::Left), PanelId::Hierarchy);
    /// ```
    pub fn active(&self, dock: Dock) -> PanelId {
        match dock {
            Dock::Left => self.active_left,
            Dock::Right => self.active_right,
            Dock::Bottom => self.active_bottom,
        }
    }

    /// Activates a tab that lies in the dock.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, DockLayout, PanelId};
    ///
    /// let mut layout = DockLayout::new();
    /// layout.set_active(Dock::Left, PanelId::Search);
    /// assert_eq!(layout.active(Dock::Left), PanelId::Search);
    /// ```
    pub fn set_active(&mut self, dock: Dock, panel: PanelId) {
        if !self.panels(dock).contains(&panel) {
            return;
        }
        match dock {
            Dock::Left => self.active_left = panel,
            Dock::Right => self.active_right = panel,
            Dock::Bottom => self.active_bottom = panel,
        }
    }

    /// Moves a panel to another dock and activates it there.
    ///
    /// Fails if the panel already lies in the target dock or the
    /// source dock would be empty afterwards.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, DockLayout, PanelId};
    ///
    /// let mut layout = DockLayout::new();
    /// assert!(layout.move_panel(PanelId::Search, Dock::Bottom));
    /// assert_eq!(layout.active(Dock::Bottom), PanelId::Search);
    /// assert!(!layout.move_panel(PanelId::Hierarchy, Dock::Right));
    /// ```
    pub fn move_panel(&mut self, panel: PanelId, target: Dock) -> bool {
        let source = Dock::ALL
            .into_iter()
            .find(|dock| self.panels(*dock).contains(&panel));
        let Some(source) = source else {
            return false;
        };
        if source == target {
            return false;
        }
        if self.panels(source).len() <= 1 {
            return false;
        }
        self.panels_mut(source).retain(|entry| *entry != panel);
        self.panels_mut(target).push(panel);
        self.set_active(target, panel);
        true
    }

    fn panels_mut(&mut self, dock: Dock) -> &mut Vec<PanelId> {
        match dock {
            Dock::Left => &mut self.left,
            Dock::Right => &mut self.right,
            Dock::Bottom => &mut self.bottom,
        }
    }
}

/// Entire state of the editor shell.
///
/// The views read the public signals reactively; the scene may only be changed
/// through the methods so that re-rendering of the viewport is marked.
pub struct EditorState {
    /// The scene with objects, selection, and camera.
    pub scene: Signal<Scene>,
    /// Distribution of the panels across the docks.
    pub docks: Signal<DockLayout>,
    /// Width of the left dock in logical pixels.
    pub left_width: Signal<f32>,
    /// Width of the right dock in logical pixels.
    pub right_width: Signal<f32>,
    /// Height of the bottom dock in logical pixels.
    pub bottom_height: Signal<f32>,
    /// Visibility of the left dock.
    pub left_visible: Signal<bool>,
    /// Visibility of the right dock.
    pub right_visible: Signal<bool>,
    /// Visibility of the bottom dock.
    pub bottom_visible: Signal<bool>,
    /// Console lines with their running numbers, oldest first.
    pub console: Signal<Vec<ConsoleLine>>,
    /// Object that is currently being renamed inline.
    pub renaming: Signal<Option<ObjectId>>,
    /// Search text of the search panel.
    pub search: Signal<String>,
    /// Toast queue of the app.
    pub toasts: Queue,
    renderer: RefCell<Option<SceneRenderer>>,
    viewport_size: Cell<(u32, u32)>,
    dirty: Cell<bool>,
    next_console_number: Cell<u64>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorState {
    /// Creates the state with start scene and default layout.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// assert_eq!(state.scene.get().objects().len(), 3);
    /// assert!(state.left_visible.get());
    /// ```
    pub fn new() -> Self {
        let state = EditorState {
            scene: signal(Scene::new()),
            docks: signal(DockLayout::new()),
            left_width: signal(240.0),
            right_width: signal(280.0),
            bottom_height: signal(168.0),
            left_visible: signal(true),
            right_visible: signal(true),
            bottom_visible: signal(true),
            console: signal(Vec::new()),
            renaming: signal(None),
            search: signal(String::new()),
            toasts: Queue::new(),
            renderer: RefCell::new(None),
            viewport_size: Cell::new((0, 0)),
            dirty: Cell::new(true),
            next_console_number: Cell::new(0),
        };
        state.log("Editor-Shell ready");
        state
    }

    /// Replaces the scene with the result of a change.
    fn change_scene(&self, change: impl FnOnce(&mut Scene)) {
        let mut scene = self.scene.get();
        change(&mut scene);
        self.scene.set(scene);
        self.dirty.set(true);
    }

    /// Selects an object and marks the re-render.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// let id = state.scene.get().objects()[1].id;
    /// state.select(Some(id));
    /// assert_eq!(state.selected_id(), Some(id));
    /// ```
    pub fn select(&self, id: Option<ObjectId>) {
        self.change_scene(|scene| scene.select(id));
    }

    /// ID of the selected object.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// assert!(state.selected_id().is_some());
    /// ```
    pub fn selected_id(&self) -> Option<ObjectId> {
        self.scene.get().selected_id()
    }

    /// Duplicates the selected object, logs and toasts the action.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// let before = state.scene.get().objects().len();
    /// assert!(state.duplicate_selected().is_some());
    /// assert_eq!(state.scene.get().objects().len(), before + 1);
    /// ```
    pub fn duplicate_selected(&self) -> Option<ObjectId> {
        let id = self.selected_id()?;
        let mut scene = self.scene.get();
        let copy = scene.duplicate(id)?;
        let name = scene
            .object(copy)
            .map(|object| object.name.clone())
            .unwrap_or_default();
        self.scene.set(scene);
        self.dirty.set(true);
        self.log(&format!("Duplicated: {name}"));
        self.toast(&format!("“{name}” duplicated"));
        Some(copy)
    }

    /// Deletes the selected object, logs and toasts the action.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// assert!(state.delete_selected());
    /// assert_eq!(state.selected_id(), None);
    /// ```
    pub fn delete_selected(&self) -> bool {
        let Some(id) = self.selected_id() else {
            return false;
        };
        let mut scene = self.scene.get();
        let name = scene
            .object(id)
            .map(|object| object.name.clone())
            .unwrap_or_default();
        if !scene.remove(id) {
            return false;
        }
        self.scene.set(scene);
        self.dirty.set(true);
        self.log(&format!("Deleted: {name}"));
        self.toast(&format!("“{name}” deleted"));
        true
    }

    /// Adds an object at the scene center and selects it.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// let before = state.scene.get().objects().len();
    /// let id = state.add_object("New");
    /// assert_eq!(state.scene.get().objects().len(), before + 1);
    /// assert_eq!(state.selected_id(), Some(id));
    /// ```
    pub fn add_object(&self, name: &str) -> ObjectId {
        let mut scene = self.scene.get();
        let id = scene.add_object(name, crate::scene::Material::Standard, [0.0, 0.5, 0.0]);
        scene.select(Some(id));
        self.scene.set(scene);
        self.dirty.set(true);
        id
    }

    /// Starts the inline renaming of an object.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// let id = state.selected_id().unwrap();
    /// state.start_rename(id);
    /// assert_eq!(state.renaming.get(), Some(id));
    /// ```
    pub fn start_rename(&self, id: ObjectId) {
        self.renaming.set(Some(id));
    }

    /// Adopts a new name and ends the renaming.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// let id = state.selected_id().unwrap();
    /// state.start_rename(id);
    /// assert!(state.finish_rename(id, "Wall"));
    /// assert_eq!(state.renaming.get(), None);
    /// ```
    pub fn finish_rename(&self, id: ObjectId, name: &str) -> bool {
        let mut scene = self.scene.get();
        let renamed = scene.rename(id, name);
        if renamed {
            self.scene.set(scene);
            self.log(&format!("Renamed to: {}", name.trim()));
        }
        self.renaming.set(None);
        renamed
    }

    /// Cancels the inline renaming.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// state.start_rename(state.selected_id().unwrap());
    /// state.cancel_rename();
    /// assert_eq!(state.renaming.get(), None);
    /// ```
    pub fn cancel_rename(&self) {
        self.renaming.set(None);
    }

    /// Changes the scene via a closure and marks the re-render.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Axis, EditorState};
    ///
    /// let state = EditorState::new();
    /// let id = state.selected_id().unwrap();
    /// state.with_scene_mut(|scene| scene.set_position(id, Axis::X, 1.5));
    /// assert_eq!(state.scene.get().object(id).unwrap().position[0], 1.5);
    /// ```
    pub fn with_scene_mut(&self, change: impl FnOnce(&mut Scene)) {
        self.change_scene(change);
    }

    /// Orbits the camera by pointer delta in pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// let yaw = state.scene.get().camera().yaw;
    /// state.orbit(10.0, 0.0);
    /// assert!(state.scene.get().camera().yaw > yaw);
    /// ```
    pub fn orbit(&self, dx: f32, dy: f32) {
        self.change_scene(|scene| scene.orbit(dx, dy));
    }

    /// Zooms the camera by a scroll delta in pixels.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// let distance = state.scene.get().camera().distance;
    /// state.zoom(-120.0);
    /// assert!(state.scene.get().camera().distance < distance);
    /// ```
    pub fn zoom(&self, delta: f32) {
        self.change_scene(|scene| scene.zoom(delta));
    }

    /// Resets the camera and toasts the action.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Camera, EditorState};
    ///
    /// let state = EditorState::new();
    /// state.orbit(40.0, 40.0);
    /// state.reset_camera();
    /// assert_eq!(state.scene.get().camera(), Camera::DEFAULT);
    /// ```
    pub fn reset_camera(&self) {
        self.change_scene(|scene| scene.reset_camera());
        self.log("Camera reset");
        self.toast("Camera reset");
    }

    /// Moves a panel to another dock.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, EditorState, PanelId};
    ///
    /// let state = EditorState::new();
    /// assert!(state.move_panel(PanelId::Assets, Dock::Left));
    /// assert!(state.docks.get().panels(Dock::Left).contains(&PanelId::Assets));
    /// ```
    pub fn move_panel(&self, panel: PanelId, target: Dock) -> bool {
        let mut layout = self.docks.get();
        if !layout.move_panel(panel, target) {
            return false;
        }
        self.docks.set(layout);
        self.log(&format!("Panel “{}” to {}", panel.label(), target.label()));
        self.toast(&format!("“{}” to {}", panel.label(), target.label()));
        true
    }

    /// Activates a tab via its identifier.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, EditorState, PanelId};
    ///
    /// let state = EditorState::new();
    /// state.set_active_by_id(Dock::Left, "search");
    /// assert_eq!(state.docks.get().active(Dock::Left), PanelId::Search);
    /// ```
    pub fn set_active_by_id(&self, dock: Dock, id: &str) {
        let Some(panel) = PanelId::from_id(id) else {
            return;
        };
        let mut layout = self.docks.get();
        layout.set_active(dock, panel);
        self.docks.set(layout);
    }

    /// Sets the visibility of a dock.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, EditorState};
    ///
    /// let state = EditorState::new();
    /// state.set_dock_visible(Dock::Left, false);
    /// assert!(!state.left_visible.get());
    /// ```
    pub fn set_dock_visible(&self, dock: Dock, visible: bool) {
        match dock {
            Dock::Left => self.left_visible.set(visible),
            Dock::Right => self.right_visible.set(visible),
            Dock::Bottom => self.bottom_visible.set(visible),
        }
    }

    /// Reads the visibility of a dock.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Dock, EditorState};
    ///
    /// let state = EditorState::new();
    /// assert!(state.dock_visible(Dock::Right));
    /// ```
    pub fn dock_visible(&self, dock: Dock) -> bool {
        match dock {
            Dock::Left => self.left_visible.get(),
            Dock::Right => self.right_visible.get(),
            Dock::Bottom => self.bottom_visible.get(),
        }
    }

    /// Appends a line to the console (limited to 200 lines).
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// state.log("Hello");
    /// assert!(state.console.get().iter().any(|line| line.text == "Hello"));
    /// ```
    pub fn log(&self, message: &str) {
        let number = self.next_console_number.get();
        self.next_console_number.set(number + 1);
        self.console.update(|lines| {
            lines.push(ConsoleLine {
                number,
                text: message.to_string(),
            });
            if lines.len() > CONSOLE_LIMIT {
                let excess = lines.len() - CONSOLE_LIMIT;
                lines.drain(0..excess);
            }
        });
    }

    /// Shows an info toast and logs the message.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// state.toast("Saved");
    /// assert!(!state.toasts.is_empty());
    /// ```
    pub fn toast(&self, message: &str) {
        self.toasts.push(ToastData::info(message));
        self.log(message);
    }

    /// Renders the scene into the viewport texture and registers it.
    ///
    /// Like `apps/cube`, the renderer is recreated on size changes;
    /// before the first layout message the function does nothing.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use editor_shell::EditorState;
    /// use rui::render::WgpuRenderer;
    ///
    /// let state = EditorState::new();
    /// let mut renderer = WgpuRenderer::new();
    /// state.render_frame(&mut renderer);
    /// ```
    pub fn render_frame(&self, renderer: &mut WgpuRenderer) {
        let (width, height) = self.viewport_size.get();
        if width == 0 || height == 0 {
            return;
        }
        let mut slot = self.renderer.borrow_mut();
        let recreate = slot
            .as_ref()
            .is_none_or(|existing| existing.size() != (width, height));
        if recreate {
            *slot = Some(SceneRenderer::new(
                renderer.device(),
                renderer.queue(),
                width,
                height,
            ));
        }
        let Some(scene_renderer) = slot.as_mut() else {
            return;
        };
        scene_renderer.render(renderer.device(), renderer.queue(), &self.scene.get());
        if let Err(error) = renderer.register_surface(EDITOR_SURFACE, scene_renderer.texture()) {
            eprintln!("editor-shell: failed to register surface: {error}");
        }
        self.dirty.set(false);
    }

    /// Reports the physical viewport size from a resize event.
    pub(crate) fn record_resize(&self, size: Size, scale: f32) {
        let width = (size.width * scale).round().max(1.0) as u32;
        let height = (size.height * scale).round().max(1.0) as u32;
        if self.viewport_size.get() != (width, height) {
            self.viewport_size.set((width, height));
            self.dirty.set(true);
        }
    }

    /// Takes back the re-render mark; `true` if rendering is needed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::EditorState;
    ///
    /// let state = EditorState::new();
    /// assert!(state.take_dirty());
    /// assert!(!state.take_dirty());
    /// ```
    pub fn take_dirty(&self) -> bool {
        self.dirty.replace(false)
    }
}
