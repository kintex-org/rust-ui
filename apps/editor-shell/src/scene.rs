//! Scene logic of the editor shell: objects, selection, camera, and the math for
//! projection and picking.
//!
//! This module knows no UI and no wgpu; all functions are pure
//! data transformations and thus testable without a window and GPU. The renderer
//! (`renderer.rs`) and the views read exclusively from here.

use rui::prelude::{Point, Size};

/// Stable identifier of a scene object.
pub type ObjectId = u64;

/// Axis of a transformation value (position, rotation, scale).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// X axis.
    X,
    /// Y axis.
    Y,
    /// Z axis.
    Z,
}

impl Axis {
    /// All three axes in the order X, Y, Z.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Axis;
    ///
    /// assert_eq!(Axis::ALL.len(), 3);
    /// ```
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    /// Returns the index of the axis (0 for X, 1 for Y, 2 for Z).
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Axis;
    ///
    /// assert_eq!(Axis::Y.index(), 1);
    /// ```
    pub const fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }

    /// Returns the axis letter as a label.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Axis;
    ///
    /// assert_eq!(Axis::Z.label(), "Z");
    /// ```
    pub const fn label(self) -> &'static str {
        match self {
            Axis::X => "X",
            Axis::Y => "Y",
            Axis::Z => "Z",
        }
    }
}

/// Material of a scene object; determines the color in the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Material {
    /// Matte standard material.
    #[default]
    Standard,
    /// Shiny metal.
    Metal,
    /// Transparent glass.
    Glass,
    /// Self-illuminating surface.
    Emissive,
}

impl Material {
    /// All materials in the order of the selection list.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Material;
    ///
    /// assert_eq!(Material::ALL.len(), 4);
    /// ```
    pub const ALL: [Material; 4] = [
        Material::Standard,
        Material::Metal,
        Material::Glass,
        Material::Emissive,
    ];

    /// Stable identifier for select values and tests.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Material;
    ///
    /// assert_eq!(Material::Metal.id(), "metal");
    /// ```
    pub const fn id(self) -> &'static str {
        match self {
            Material::Standard => "standard",
            Material::Metal => "metal",
            Material::Glass => "glass",
            Material::Emissive => "emissive",
        }
    }

    /// Label for the UI.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Material;
    ///
    /// assert_eq!(Material::Glass.label(), "Glass");
    /// ```
    pub const fn label(self) -> &'static str {
        match self {
            Material::Standard => "Standard",
            Material::Metal => "Metal",
            Material::Glass => "Glass",
            Material::Emissive => "Emissive",
        }
    }

    /// Linear base color (RGB, 0..1) of the material.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Material;
    ///
    /// assert_eq!(Material::Standard.color(), [0.55, 0.56, 0.62]);
    /// ```
    pub const fn color(self) -> [f32; 3] {
        match self {
            Material::Standard => [0.55, 0.56, 0.62],
            Material::Metal => [0.72, 0.45, 0.20],
            Material::Glass => [0.30, 0.65, 0.85],
            Material::Emissive => [0.95, 0.75, 0.25],
        }
    }

    /// Resolves an identifier from [`Material::id`] back to a material.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Material;
    ///
    /// assert_eq!(Material::from_id("glass"), Some(Material::Glass));
    /// assert_eq!(Material::from_id("wood"), None);
    /// ```
    pub fn from_id(id: &str) -> Option<Material> {
        Material::ALL
            .into_iter()
            .find(|material| material.id() == id)
    }
}

/// An object in the 3D scene.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneObject {
    /// Stable identifier.
    pub id: ObjectId,
    /// Display name (does not need to be unique).
    pub name: String,
    /// Material and thus the color.
    pub material: Material,
    /// Position in world coordinates.
    pub position: [f32; 3],
    /// Rotation in degrees around X, Y, Z.
    pub rotation: [f32; 3],
    /// Scale per axis (1.0 = original size).
    pub scale: [f32; 3],
    /// Visibility in the viewport and in the hierarchy.
    pub visible: bool,
}

/// Orbit camera that points at the scene center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Horizontal angle in radians.
    pub yaw: f32,
    /// Vertical angle in radians (clamped to ±1.2).
    pub pitch: f32,
    /// Distance to the center (clamped to 2..20).
    pub distance: f32,
}

impl Camera {
    /// Default camera of the editor shell.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Camera;
    ///
    /// assert!(Camera::DEFAULT.distance > 0.0);
    /// ```
    pub const DEFAULT: Camera = Camera {
        yaw: 0.6,
        pitch: 0.35,
        distance: 7.0,
    };

    /// Minimum zoom distance.
    pub const MIN_DISTANCE: f32 = 2.0;
    /// Maximum zoom distance.
    pub const MAX_DISTANCE: f32 = 20.0;
    /// Maximum pitch angle in radians.
    pub const MAX_PITCH: f32 = 1.2;

    /// Position of the camera in world coordinates.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Camera;
    ///
    /// let eye = Camera::DEFAULT.eye();
    /// assert!(eye[1] > 0.0, "the camera looks from above");
    /// ```
    pub fn eye(self) -> [f32; 3] {
        let horizontal = self.distance * self.pitch.cos();
        [
            horizontal * self.yaw.sin(),
            self.distance * self.pitch.sin(),
            horizontal * self.yaw.cos(),
        ]
    }
}

/// The complete scene: objects, selection, and camera.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    objects: Vec<SceneObject>,
    selection: Option<ObjectId>,
    camera: Camera,
    next_id: ObjectId,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene {
    /// Creates the start scene with three objects; the first is selected.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let scene = Scene::new();
    /// assert_eq!(scene.objects().len(), 3);
    /// assert!(scene.selected().is_some());
    /// ```
    pub fn new() -> Self {
        let mut scene = Scene {
            objects: Vec::new(),
            selection: None,
            camera: Camera::DEFAULT,
            next_id: 1,
        };
        scene.add_object("Cube", Material::Standard, [0.0, 0.5, 0.0]);
        let block = scene.add_object("Block", Material::Metal, [-1.7, 0.7, 0.6]);
        scene.set_scale(block, Axis::Y, 1.4);
        scene.set_rotation(block, Axis::Y, 30.0);
        let plate = scene.add_object("Plate", Material::Glass, [1.7, 0.15, -0.5]);
        scene.set_scale(plate, Axis::X, 1.6);
        scene.set_scale(plate, Axis::Y, 0.3);
        scene.set_scale(plate, Axis::Z, 1.6);
        let first = scene.objects[0].id;
        scene.select(Some(first));
        scene
    }

    /// All objects in insertion order.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let scene = Scene::new();
    /// assert_eq!(scene.objects()[0].name, "Cube");
    /// ```
    pub fn objects(&self) -> &[SceneObject] {
        &self.objects
    }

    /// Finds an object by its ID.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// assert_eq!(scene.object(id).map(|object| object.name.as_str()), Some("Cube"));
    /// ```
    pub fn object(&self, id: ObjectId) -> Option<&SceneObject> {
        self.objects.iter().find(|object| object.id == id)
    }

    /// Mutable access to an object.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// scene.object_mut(id).unwrap().visible = false;
    /// assert!(!scene.object(id).unwrap().visible);
    /// ```
    pub fn object_mut(&mut self, id: ObjectId) -> Option<&mut SceneObject> {
        self.objects.iter_mut().find(|object| object.id == id)
    }

    /// The currently selected object.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// scene.select(None);
    /// assert!(scene.selected().is_none());
    /// ```
    pub fn selected(&self) -> Option<&SceneObject> {
        self.selection.and_then(|id| self.object(id))
    }

    /// ID of the selected object.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let scene = Scene::new();
    /// assert_eq!(scene.selected_id(), Some(scene.objects()[0].id));
    /// ```
    pub fn selected_id(&self) -> Option<ObjectId> {
        self.selection
    }

    /// Selects an object (or `None` to deselect).
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[1].id;
    /// scene.select(Some(id));
    /// assert_eq!(scene.selected_id(), Some(id));
    /// ```
    pub fn select(&mut self, id: Option<ObjectId>) {
        self.selection = id.filter(|id| self.object(*id).is_some());
    }

    /// The current camera.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Camera, Scene};
    ///
    /// let scene = Scene::new();
    /// assert_eq!(scene.camera(), Camera::DEFAULT);
    /// ```
    pub fn camera(&self) -> Camera {
        self.camera
    }

    /// Adds an object and returns its ID.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Material, Scene};
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.add_object("New", Material::Emissive, [0.0, 2.0, 0.0]);
    /// assert_eq!(scene.object(id).unwrap().name, "New");
    /// ```
    pub fn add_object(&mut self, name: &str, material: Material, position: [f32; 3]) -> ObjectId {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.push(SceneObject {
            id,
            name: name.to_string(),
            material,
            position,
            rotation: [0.0; 3],
            scale: [1.0; 3],
            visible: true,
        });
        id
    }

    /// Duplicates an object slightly offset and selects the copy.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// let copy = scene.duplicate(id).unwrap();
    /// assert_ne!(copy, id);
    /// assert_eq!(scene.selected_id(), Some(copy));
    /// assert_eq!(scene.objects().len(), 4);
    /// ```
    pub fn duplicate(&mut self, id: ObjectId) -> Option<ObjectId> {
        let source = self.object(id)?.clone();
        let copy_id = self.add_object(
            &format!("{} copy", source.name),
            source.material,
            [
                source.position[0] + 0.5,
                source.position[1],
                source.position[2] + 0.5,
            ],
        );
        if let Some(copy) = self.object_mut(copy_id) {
            copy.rotation = source.rotation;
            copy.scale = source.scale;
        }
        self.select(Some(copy_id));
        Some(copy_id)
    }

    /// Removes an object; the selection is cleared if it was selected.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// assert!(scene.remove(id));
    /// assert_eq!(scene.selected_id(), None);
    /// assert!(!scene.remove(id));
    /// ```
    pub fn remove(&mut self, id: ObjectId) -> bool {
        let before = self.objects.len();
        self.objects.retain(|object| object.id != id);
        if self.objects.len() == before {
            return false;
        }
        if self.selection == Some(id) {
            self.selection = None;
        }
        true
    }

    /// Renames an object; empty names are rejected.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// assert!(scene.rename(id, "Wall"));
    /// assert!(!scene.rename(id, "  "));
    /// ```
    pub fn rename(&mut self, id: ObjectId, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(object) = self.object_mut(id) else {
            return false;
        };
        object.name = name.to_string();
        true
    }

    /// Sets a position component.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Axis, Scene};
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// scene.set_position(id, Axis::X, 2.5);
    /// assert_eq!(scene.object(id).unwrap().position[0], 2.5);
    /// ```
    pub fn set_position(&mut self, id: ObjectId, axis: Axis, value: f32) {
        if let Some(object) = self.object_mut(id) {
            object.position[axis.index()] = value;
        }
    }

    /// Sets a rotation component in degrees.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Axis, Scene};
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// scene.set_rotation(id, Axis::Y, 45.0);
    /// assert_eq!(scene.object(id).unwrap().rotation[1], 45.0);
    /// ```
    pub fn set_rotation(&mut self, id: ObjectId, axis: Axis, value: f32) {
        if let Some(object) = self.object_mut(id) {
            object.rotation[axis.index()] = value;
        }
    }

    /// Sets a scale component (clamped to 0.05..8).
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Axis, Scene};
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// scene.set_scale(id, Axis::Z, 2.0);
    /// assert_eq!(scene.object(id).unwrap().scale[2], 2.0);
    /// ```
    pub fn set_scale(&mut self, id: ObjectId, axis: Axis, value: f32) {
        if let Some(object) = self.object_mut(id) {
            object.scale[axis.index()] = value.clamp(0.05, 8.0);
        }
    }

    /// Assigns a material.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Material, Scene};
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// scene.set_material(id, Material::Emissive);
    /// assert_eq!(scene.object(id).unwrap().material, Material::Emissive);
    /// ```
    pub fn set_material(&mut self, id: ObjectId, material: Material) {
        if let Some(object) = self.object_mut(id) {
            object.material = material;
        }
    }

    /// Sets the visibility.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let id = scene.objects()[0].id;
    /// scene.set_visible(id, false);
    /// assert!(!scene.object(id).unwrap().visible);
    /// ```
    pub fn set_visible(&mut self, id: ObjectId, visible: bool) {
        if let Some(object) = self.object_mut(id) {
            object.visible = visible;
        }
    }

    /// Orbits the camera by `dx`/`dy` (pointer movement in pixels).
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let yaw = scene.camera().yaw;
    /// scene.orbit(10.0, 0.0);
    /// assert!(scene.camera().yaw > yaw);
    /// ```
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.camera.yaw += dx * 0.01;
        self.camera.pitch =
            (self.camera.pitch + dy * 0.01).clamp(-Camera::MAX_PITCH, Camera::MAX_PITCH);
    }

    /// Zooms the camera by `delta` (scroll deltas in pixels; negative = zoom in).
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    ///
    /// let mut scene = Scene::new();
    /// let distance = scene.camera().distance;
    /// scene.zoom(-120.0);
    /// assert!(scene.camera().distance < distance);
    /// ```
    pub fn zoom(&mut self, delta: f32) {
        self.camera.distance =
            (self.camera.distance + delta * 0.01).clamp(Camera::MIN_DISTANCE, Camera::MAX_DISTANCE);
    }

    /// Resets the camera to the default.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::{Camera, Scene};
    ///
    /// let mut scene = Scene::new();
    /// scene.orbit(50.0, 50.0);
    /// scene.reset_camera();
    /// assert_eq!(scene.camera(), Camera::DEFAULT);
    /// ```
    pub fn reset_camera(&mut self) {
        self.camera = Camera::DEFAULT;
    }

    /// Selects the object whose projected center lies near `point`.
    ///
    /// `viewport` is the logical size of the viewport, `point` the
    /// pointer position within it. A candidate is every visible object whose
    /// center projects at most 28 pixels away from the click;
    /// among the candidates the one closest to the camera wins.
    ///
    /// # Example
    ///
    /// ```rust
    /// use editor_shell::Scene;
    /// use rui::prelude::{Point, Size};
    ///
    /// let mut scene = Scene::new();
    /// let size = Size::new(800.0, 600.0);
    /// // A click in the empty corner hits no object:
    /// assert_eq!(scene.pick(size, Point::new(2.0, 2.0)), None);
    /// // A hit can be selected directly:
    /// if let Some(id) = scene.pick(size, Point::new(400.0, 300.0)) {
    ///     scene.select(Some(id));
    /// }
    /// ```
    pub fn pick(&self, viewport: Size, point: Point) -> Option<ObjectId> {
        let aspect = viewport.width / viewport.height.max(1.0);
        let view_proj = self.view_proj(aspect);
        let mut best: Option<(f32, ObjectId)> = None;
        for object in &self.objects {
            if !object.visible {
                continue;
            }
            let center = [
                object.position[0],
                object.position[1] + object.scale[1] * 0.5,
                object.position[2],
            ];
            let Some((projected, depth)) = project(center, &view_proj, viewport) else {
                continue;
            };
            let distance = (projected.x - point.x).hypot(projected.y - point.y);
            if distance > PICK_RADIUS {
                continue;
            }
            let replace = match best {
                None => true,
                Some((best_depth, _)) => depth < best_depth,
            };
            if replace {
                best = Some((depth, object.id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// View-projection matrix of the camera for an aspect ratio.
    pub(crate) fn view_proj(&self, aspect: f32) -> Mat4 {
        mat4_multiply(
            &perspective(50.0_f32.to_radians(), aspect, 0.1, 100.0),
            &look_at(self.camera.eye(), [0.0, 0.6, 0.0], [0.0, 1.0, 0.0]),
        )
    }
}

/// Maximum distance in pixels that still counts as a hit when picking.
const PICK_RADIUS: f32 = 28.0;

/// Column-major 4x4 matrix matching the WGSL layout `mat4x4<f32>`.
pub(crate) type Mat4 = [f32; 16];

pub(crate) fn mat4_multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

pub(crate) fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y / 2.0).tan();
    let nf = 1.0 / (near - far);
    [
        f / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        (far + near) * nf,
        -1.0,
        0.0,
        0.0,
        2.0 * far * near * nf,
        0.0,
    ]
}

fn look_at(eye: [f32; 3], center: [f32; 3], up: [f32; 3]) -> Mat4 {
    let f = normalize([center[0] - eye[0], center[1] - eye[1], center[2] - eye[2]]);
    let s = normalize(cross(f, up));
    let u = cross(s, f);
    [
        s[0],
        u[0],
        -f[0],
        0.0,
        s[1],
        u[1],
        -f[1],
        0.0,
        s[2],
        u[2],
        -f[2],
        0.0,
        -dot(s, eye),
        -dot(u, eye),
        dot(f, eye),
        1.0,
    ]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length <= f32::EPSILON {
        return [0.0, 0.0, 0.0];
    }
    [v[0] / length, v[1] / length, v[2] / length]
}

/// Model matrix of an object: translation * rotation (Z*Y*X) * scale.
pub(crate) fn model_matrix(object: &SceneObject) -> Mat4 {
    let [rx, ry, rz] = object.rotation.map(f32::to_radians);
    let rotation = mat4_multiply(
        &rotation_z(rz),
        &mat4_multiply(&rotation_y(ry), &rotation_x(rx)),
    );
    let scaled = mat4_multiply(
        &rotation,
        &[
            object.scale[0],
            0.0,
            0.0,
            0.0,
            0.0,
            object.scale[1],
            0.0,
            0.0,
            0.0,
            0.0,
            object.scale[2],
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ],
    );
    let [x, y, z] = object.position;
    mat4_multiply(
        &[
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0,
        ],
        &scaled,
    )
}

fn rotation_x(angle: f32) -> Mat4 {
    let (sin, cos) = angle.sin_cos();
    [
        1.0, 0.0, 0.0, 0.0, 0.0, cos, sin, 0.0, 0.0, -sin, cos, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn rotation_y(angle: f32) -> Mat4 {
    let (sin, cos) = angle.sin_cos();
    [
        cos, 0.0, -sin, 0.0, 0.0, 1.0, 0.0, 0.0, sin, 0.0, cos, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn rotation_z(angle: f32) -> Mat4 {
    let (sin, cos) = angle.sin_cos();
    [
        cos, sin, 0.0, 0.0, -sin, cos, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

/// Transforms a point with a matrix (column-major, w=1).
pub(crate) fn transform_point(m: &Mat4, p: [f32; 3]) -> [f32; 4] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
        m[3] * p[0] + m[7] * p[1] + m[11] * p[2] + m[15],
    ]
}

/// Projects a world point into viewport pixels; `None` if it lies behind the
/// camera or outside the depth range. Returns the point and the
/// normalized depth (smaller = closer).
fn project(world: [f32; 3], view_proj: &Mat4, viewport: Size) -> Option<(Point, f32)> {
    let clip = transform_point(view_proj, world);
    if clip[3] <= 0.0 {
        return None;
    }
    let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
    if !(-1.0..=1.0).contains(&ndc[2]) {
        return None;
    }
    let x = (ndc[0] * 0.5 + 0.5) * viewport.width;
    let y = (1.0 - (ndc[1] * 0.5 + 0.5)) * viewport.height;
    Some((Point::new(x, y), ndc[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_scene_has_three_objects_and_a_selection() {
        let scene = Scene::new();
        assert_eq!(scene.objects().len(), 3);
        assert_eq!(scene.selected_id(), Some(scene.objects()[0].id));
        assert_eq!(scene.camera(), Camera::DEFAULT);
    }

    #[test]
    fn duplicate_offsets_and_selects_the_copy() {
        let mut scene = Scene::new();
        let source = scene.objects()[0].clone();
        let copy = scene.duplicate(source.id).unwrap();
        let copied = scene.object(copy).unwrap();
        assert_eq!(copied.name, format!("{} copy", source.name));
        assert_eq!(copied.material, source.material);
        assert_eq!(copied.scale, source.scale);
        assert!(copied.position[0] > source.position[0]);
        assert_eq!(scene.selected_id(), Some(copy));
    }

    #[test]
    fn remove_clears_the_selection_only_for_the_removed_object() {
        let mut scene = Scene::new();
        let first = scene.objects()[0].id;
        let second = scene.objects()[1].id;
        scene.select(Some(second));
        assert!(scene.remove(first));
        assert_eq!(scene.selected_id(), Some(second));
        assert!(scene.remove(second));
        assert_eq!(scene.selected_id(), None);
    }

    #[test]
    fn rename_rejects_empty_names() {
        let mut scene = Scene::new();
        let id = scene.objects()[0].id;
        assert!(!scene.rename(id, ""));
        assert!(!scene.rename(id, "   "));
        assert!(scene.rename(id, "  Wall  "));
        assert_eq!(scene.object(id).unwrap().name, "Wall");
    }

    #[test]
    fn scale_is_clamped() {
        let mut scene = Scene::new();
        let id = scene.objects()[0].id;
        scene.set_scale(id, Axis::X, 100.0);
        assert_eq!(scene.object(id).unwrap().scale[0], 8.0);
        scene.set_scale(id, Axis::X, -3.0);
        assert_eq!(scene.object(id).unwrap().scale[0], 0.05);
    }

    #[test]
    fn orbit_clamps_pitch_and_zoom_clamps_distance() {
        let mut scene = Scene::new();
        scene.orbit(0.0, 10_000.0);
        assert_eq!(scene.camera().pitch, Camera::MAX_PITCH);
        scene.orbit(0.0, -10_000.0);
        assert_eq!(scene.camera().pitch, -Camera::MAX_PITCH);
        scene.zoom(-100_000.0);
        assert_eq!(scene.camera().distance, Camera::MIN_DISTANCE);
        scene.zoom(100_000.0);
        assert_eq!(scene.camera().distance, Camera::MAX_DISTANCE);
    }

    #[test]
    fn pick_finds_the_front_object_at_its_projected_center() {
        let scene = Scene::new();
        let size = Size::new(800.0, 600.0);
        let aspect = size.width / size.height;
        let view_proj = scene.view_proj(aspect);
        // The cube sits at [0, 0.5, 0]; its center projects to
        // a point that pick must find again.
        let object = &scene.objects()[0];
        let center = [
            object.position[0],
            object.position[1] + object.scale[1] * 0.5,
            object.position[2],
        ];
        let (point, _) = project(center, &view_proj, size).expect("center projects");
        assert_eq!(scene.pick(size, point), Some(object.id));
    }

    #[test]
    fn pick_ignores_invisible_objects_and_empty_space() {
        let mut scene = Scene::new();
        let size = Size::new(800.0, 600.0);
        let id = scene.objects()[0].id;
        scene.set_visible(id, false);
        let aspect = size.width / size.height;
        let view_proj = scene.view_proj(aspect);
        let object = scene.object(id).unwrap();
        let center = [
            object.position[0],
            object.position[1] + 0.5,
            object.position[2],
        ];
        let (point, _) = project(center, &view_proj, size).expect("center projects");
        assert_eq!(scene.pick(size, point), None);
        assert_eq!(scene.pick(size, Point::new(2.0, 2.0)), None);
    }

    #[test]
    fn model_matrix_applies_scale_and_translation() {
        let mut scene = Scene::new();
        let id = scene.add_object("Test", Material::Standard, [1.0, 2.0, 3.0]);
        scene.set_scale(id, Axis::X, 2.0);
        let object = scene.object(id).unwrap().clone();
        let model = model_matrix(&object);
        // Local point (0.5, 0, 0) becomes (1 + 2*0.5, 2, 3) = (2, 2, 3).
        let world = transform_point(&model, [0.5, 0.0, 0.0]);
        assert!((world[0] - 2.0).abs() < 1e-5);
        assert!((world[1] - 2.0).abs() < 1e-5);
        assert!((world[2] - 3.0).abs() < 1e-5);
        assert!((world[3] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn material_ids_round_trip() {
        for material in Material::ALL {
            assert_eq!(Material::from_id(material.id()), Some(material));
        }
    }
}
