//! Finds the part of a window that differs between two frames.
//!
//! [`scene_damage`] compares the scene on screen with the next one and returns
//! pixel rectangles that contain every difference. The rectangles may be too
//! large but never too small: a layer that is drawn through a texture of its
//! own is damaged as a whole, because a change inside it can move the grid the
//! rest of the layer is sampled on.
//!
//! [`restrict_plan`] then cuts a planned frame down to the damage. It leaves
//! the draw instances alone and only narrows where they may write, so every
//! pixel inside the damage gets the value a full redraw gives it.

use rui_core::geom::{Affine, Rect};
use rui_core::hash::FastSet;
use rui_core::scene::{Clip, GlyphRun, ImageSource, Layer, Scene, SceneItem, SurfaceId};

use crate::layers::{FramePlan, Kind, Run, TextureRef, clip_limit};
use crate::path::{command_bounds, pad_bounds, stroke_pad};
use crate::{
    intersect_scissor, is_pure_translation, quantize_scale_step, rect_bounds, shadow_instance,
    transform_rect_aabb, transform_scale, union_bounds,
};

/// Rectangles kept apart; more are merged. Every rectangle repeats the draw
/// runs it touches, so many small ones cost more than they save.
const MAX_RECTS: usize = 4;

/// Pixels added around every damaged rectangle for offset snapping,
/// antialiasing, and texture filtering.
const PAD_PX: f32 = 2.0;

/// Damaged rectangles `[x, y, width, height]` in pixels. They do not overlap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Damage {
    rects: Vec<[u32; 4]>,
}

impl Damage {
    pub(crate) fn rects(&self) -> &[[u32; 4]] {
        &self.rects
    }

    /// Number of damaged pixels.
    pub(crate) fn area(&self) -> u64 {
        self.rects.iter().map(|rect| area(*rect)).sum()
    }

    pub(crate) fn touches(&self, rect: [u32; 4]) -> bool {
        self.rects
            .iter()
            .any(|damaged| intersect_scissor(*damaged, rect).is_some())
    }

    fn contains(&self, rect: [u32; 4]) -> bool {
        self.rects
            .iter()
            .any(|damaged| union(*damaged, rect) == *damaged)
    }

    /// Adds a rectangle, merging it with every one it overlaps.
    fn add(&mut self, rect: [u32; 4]) {
        if rect[2] == 0 || rect[3] == 0 {
            return;
        }
        let mut merged = rect;
        while let Some(index) = self
            .rects
            .iter()
            .position(|other| intersect_scissor(*other, merged).is_some())
        {
            merged = union(merged, self.rects.swap_remove(index));
        }
        self.rects.push(merged);
        if self.rects.len() > MAX_RECTS {
            let mut best = (0, 1, u64::MAX);
            for first in 0..self.rects.len() {
                for second in first + 1..self.rects.len() {
                    let (a, b) = (self.rects[first], self.rects[second]);
                    let growth = area(union(a, b)).saturating_sub(area(a) + area(b));
                    if growth < best.2 {
                        best = (first, second, growth);
                    }
                }
            }
            let second = self.rects.swap_remove(best.1);
            let first = self.rects.swap_remove(best.0);
            self.add(union(first, second));
        }
    }
}

fn area(rect: [u32; 4]) -> u64 {
    u64::from(rect[2]) * u64::from(rect[3])
}

fn union(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let x = a[0].min(b[0]);
    let y = a[1].min(b[1]);
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let bottom = (a[1] + a[3]).max(b[1] + b[3]);
    [x, y, right - x, bottom - y]
}

/// Returns the damage between two scenes drawn at the same size and scale, or
/// `None` when only a full redraw is safe.
pub(crate) fn scene_damage(
    old: &Scene,
    new: &Scene,
    width_px: u32,
    height_px: u32,
    scale: f32,
    changed_surfaces: &FastSet<SurfaceId>,
) -> Option<Damage> {
    let mut diff = SceneDiff {
        damage: Damage::default(),
        scale,
        unbounded: false,
        changed_surfaces,
    };
    let place = Place {
        offset_px: (0.0, 0.0),
        clip: [0, 0, width_px, height_px],
        rounded_clips: 0,
        render_scale: scale,
    };
    // Layers are appended and removed at the end, so the common prefix pairs
    // up exactly and the extra layers on either side contribute their own
    // bounds. A count mismatch alone is no reason for a full redraw.
    let common = old.layers().len().min(new.layers().len());
    for (old, new) in old.layers()[..common].iter().zip(&new.layers()[..common]) {
        diff.layers(old, new, place);
    }
    for layer in &old.layers()[common..] {
        diff.add(layer_bounds(layer, scale), place);
    }
    for layer in &new.layers()[common..] {
        diff.add(layer_bounds(layer, scale), place);
    }
    (!diff.unbounded).then_some(diff.damage)
}

/// Tests whether planned items land inside the damage, in the coordinate
/// space of one pass. Planning uses it to skip what a partial frame does not
/// redraw; the kept picture already shows everything outside the damage.
/// The bounds are the same conservative ones [`scene_damage`] uses, so an
/// item is skipped only when it cannot touch a damaged pixel.
#[derive(Clone, Copy)]
pub(crate) struct DamageFilter<'a> {
    damage: &'a Damage,
    scale: f32,
    offset_px: (f32, f32),
    clip: [u32; 4],
}

impl<'a> DamageFilter<'a> {
    pub(crate) fn new(
        damage: &'a Damage,
        scale: f32,
        offset_px: (f32, f32),
        clip: [u32; 4],
    ) -> Self {
        Self {
            damage,
            scale,
            offset_px,
            clip,
        }
    }

    /// Whether anything drawn inside `scissor` can reach the damage.
    pub(crate) fn intersects_scissor(&self, scissor: [u32; 4]) -> bool {
        let Some(visible) = intersect_scissor(self.clip, scissor) else {
            return false;
        };
        self.damage.touches(visible)
    }

    /// Whether the item's conservative bounds reach the damage.
    pub(crate) fn touches_item(&self, item: &SceneItem, render_scale: f32) -> bool {
        self.touches_bounds(item_bounds(item, render_scale))
    }

    /// Whether the layer's conservative bounds reach the damage.
    pub(crate) fn touches_layer(&self, layer: &Layer, render_scale: f32) -> bool {
        self.touches_bounds(layer_bounds(layer, render_scale))
    }

    fn touches_bounds(&self, bounds: Bounds) -> bool {
        match bounds {
            Bounds::Empty => false,
            // Without finite bounds the item stays, like the damage
            // computation itself treats such a change as unbounded.
            Bounds::Unknown => true,
            Bounds::Rect(_) => self
                .to_pixels(bounds)
                .is_some_and(|rect| self.damage.touches(rect)),
        }
    }

    /// Rounds local bounds outwards to padded window pixels, like
    /// [`SceneDiff::to_pixels`].
    fn to_pixels(self, bounds: Bounds) -> Option<[u32; 4]> {
        let rect = bounds_to_pixels(bounds, self.scale, self.offset_px)?;
        intersect_scissor(rect, self.clip)
    }
}

/// Rounding of local bounds to padded window pixels, shared by the damage
/// computation and the planning filter.
fn bounds_to_pixels(bounds: Bounds, scale: f32, offset_px: (f32, f32)) -> Option<[u32; 4]> {
    let Bounds::Rect(bounds) = bounds else {
        return None;
    };
    // The float to integer conversion saturates, which clamps to the window
    // origin; the caller intersects with the clip on the far side.
    let x0 = (bounds[0] * scale + offset_px.0 - PAD_PX).floor() as u32;
    let y0 = (bounds[1] * scale + offset_px.1 - PAD_PX).floor() as u32;
    let x1 = (bounds[2] * scale + offset_px.0 + PAD_PX).ceil() as u32;
    let y1 = (bounds[3] * scale + offset_px.1 + PAD_PX).ceil() as u32;
    (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0])
}

/// Where the items of a layer land in the window.
#[derive(Clone, Copy)]
struct Place {
    offset_px: (f32, f32),
    clip: [u32; 4],
    rounded_clips: usize,
    /// Physical pixels per logical unit in the enclosing pass, including
    /// quantized ancestor steps.
    render_scale: f32,
}

#[cfg(test)]
thread_local! {
    /// Item comparisons, for the test that bounds the work of a diff.
    static COMPARED_ITEMS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct SceneDiff<'a> {
    damage: Damage,
    scale: f32,
    /// A change without finite bounds was found.
    unbounded: bool,
    /// Repainted surfaces and all manually registered textures.
    changed_surfaces: &'a FastSet<SurfaceId>,
}

impl SceneDiff<'_> {
    /// Whether two items are equal for the diff. A manually registered
    /// surface always counts as changed, so its bounds are damaged every
    /// frame.
    fn same_item(&self, old: &SceneItem, new: &SceneItem) -> bool {
        #[cfg(test)]
        COMPARED_ITEMS.with(|count| count.set(count.get() + 1));
        match (old, new) {
            (SceneItem::Surface(old), SceneItem::Surface(new))
                if self.changed_surfaces.contains(&old.id)
                    || self.changed_surfaces.contains(&new.id) =>
            {
                false
            }
            (SceneItem::Layer(old), SceneItem::Layer(new)) => self.same_layer(old, new),
            _ => same_item(old, new),
        }
    }

    fn same_layer(&self, old: &Layer, new: &Layer) -> bool {
        old.opacity == new.opacity
            && old.transform == new.transform
            && old.clips == new.clips
            && old.items.len() == new.items.len()
            && old
                .items
                .iter()
                .zip(&new.items)
                .all(|(old, new)| self.same_item(old, new))
    }

    fn layers(&mut self, old: &Layer, new: &Layer, place: Place) {
        // A layer that was not painted again shares its items with the last
        // frame. Only a surface can change without its item changing.
        if self.changed_surfaces.is_empty()
            && old.items.is_same_list(&new.items)
            && old.opacity == new.opacity
            && old.transform == new.transform
            && old.clips == new.clips
        {
            return;
        }
        let rounded_clips = place.rounded_clips + new.clips.len();
        let inline = |layer: &Layer| {
            layer.opacity >= 1.0
                && is_pure_translation(layer.transform)
                && !layer
                    .items
                    .iter()
                    .any(|item| matches!(item, SceneItem::Blur(blur) if !blur.backdrop))
        };
        if old.transform != new.transform
            || old.clips != new.clips
            || rounded_clips > clip_limit()
            || !inline(old)
            || !inline(new)
        {
            // Only this branch needs to know up front whether anything
            // differs; the item walk below finds equal items on its own.
            // Comparing here for every layer would repeat the comparison once
            // per nesting level.
            if self.same_layer(old, new) {
                return;
            }
            self.add(layer_bounds(old, place.render_scale), place);
            self.add(layer_bounds(new, place.render_scale), place);
            return;
        }
        let mut clip = place.clip;
        for shape in &new.clips {
            let Some(visible) = self
                .to_pixels(clip_bounds(shape), place)
                .and_then(|bounds| intersect_scissor(clip, bounds))
            else {
                return;
            };
            clip = visible;
        }
        let inner = Place {
            offset_px: (
                place.offset_px.0 + new.transform.m31 * self.scale,
                place.offset_px.1 + new.transform.m32 * self.scale,
            ),
            clip,
            rounded_clips,
            render_scale: place.render_scale,
        };
        self.items(&old.items, &new.items, inner);
    }

    fn items(&mut self, old: &[SceneItem], new: &[SceneItem], place: Place) {
        if old.len() == new.len() {
            self.paired_items(old, new, place);
            return;
        }
        let prefix = old
            .iter()
            .zip(new)
            .take_while(|(old, new)| self.same_item(old, new))
            .count();
        let (old, new) = (&old[prefix..], &new[prefix..]);
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(old, new)| self.same_item(old, new))
            .count();
        let old = &old[..old.len() - suffix];
        let new = &new[..new.len() - suffix];
        for item in old.iter().chain(new) {
            self.add(item_bounds(item, place.render_scale), place);
        }
    }

    /// Diffs lists of equal length item by item, comparing every item once.
    fn paired_items(&mut self, old: &[SceneItem], new: &[SceneItem], place: Place) {
        for (old, new) in old.iter().zip(new) {
            match (old, new) {
                (SceneItem::Layer(old), SceneItem::Layer(new)) => self.layers(old, new, place),
                _ if self.same_item(old, new) => {}
                _ => {
                    self.add(item_bounds(old, place.render_scale), place);
                    self.add(item_bounds(new, place.render_scale), place);
                }
            }
        }
    }

    fn add(&mut self, bounds: Bounds, place: Place) {
        match bounds {
            Bounds::Empty => {}
            Bounds::Unknown => self.unbounded = true,
            Bounds::Rect(_) => {
                if let Some(rect) = self
                    .to_pixels(bounds, place)
                    .and_then(|rect| intersect_scissor(rect, place.clip))
                {
                    self.damage.add(rect);
                }
            }
        }
    }

    /// Rounds local bounds outwards to padded window pixels.
    fn to_pixels(&self, bounds: Bounds, place: Place) -> Option<[u32; 4]> {
        bounds_to_pixels(bounds, self.scale, place.offset_px)
    }
}

/// Compares items without layers and surfaces: [`SceneDiff::same_item`]
/// handles those, because layers recurse and manual surfaces always count as
/// changed.
fn same_item(old: &SceneItem, new: &SceneItem) -> bool {
    match (old, new) {
        (SceneItem::Image(old), SceneItem::Image(new)) => {
            // Comparing pixels would cost more than redrawing them.
            let same_source = match (&old.source, &new.source) {
                (ImageSource::Rgba(old), ImageSource::Rgba(new)) => {
                    std::sync::Arc::ptr_eq(old, new)
                }
                (old, new) => old == new,
            };
            same_source
                && old.rect == new.rect
                && old.radii == new.radii
                && old.fit == new.fit
                && old.tint == new.tint
        }
        (SceneItem::GlyphRun(old), SceneItem::GlyphRun(new)) => same_glyph_run(old, new),
        _ => old == new,
    }
}

/// Whether two runs draw the same pixels. Advance and source cluster do not
/// reach the screen. Text that was not shaped again shares its glyph list.
fn same_glyph_run(old: &GlyphRun, new: &GlyphRun) -> bool {
    old.font == new.font
        && old.font_size == new.font_size
        && old.color == new.color
        && (old.glyphs.is_same_list(&new.glyphs)
            || old.glyphs.len() == new.glyphs.len()
                && old.glyphs.iter().zip(&new.glyphs).all(|(old, new)| {
                    old.glyph_id == new.glyph_id && old.x == new.x && old.y == new.y
                }))
}

/// Conservative bounds in the space of the enclosing layer.
#[derive(Clone, Copy)]
pub(crate) enum Bounds {
    /// Draws nothing.
    Empty,
    /// `[left, top, right, bottom]`.
    Rect([f32; 4]),
    /// Not finite.
    Unknown,
}

impl Bounds {
    fn new(rect: Option<[f32; 4]>) -> Self {
        match rect {
            Some(rect) if rect.iter().all(|side| side.is_finite()) => Self::Rect(rect),
            Some(_) => Self::Unknown,
            None => Self::Empty,
        }
    }

    fn union(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::Empty, bounds) | (bounds, Self::Empty) => bounds,
            (Self::Rect(a), Self::Rect(b)) => Self::Rect(union_bounds(a, b)),
        }
    }
}

fn rect_bounds_of(rect: Rect) -> Bounds {
    Bounds::new(rect_bounds(
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    ))
}

fn clip_bounds(clip: &Clip) -> Bounds {
    rect_bounds_of(clip.rect)
}

pub(crate) fn item_bounds(item: &SceneItem, render_scale: f32) -> Bounds {
    match item {
        SceneItem::Quad(quad) => rect_bounds_of(quad.rect),
        SceneItem::Image(image) => rect_bounds_of(image.rect),
        SceneItem::Surface(surface) => rect_bounds_of(surface.rect),
        SceneItem::Shadow(shadow) => {
            Bounds::new(shadow_instance(shadow, 1.0, 0, (0.0, 0.0)).map(|instance| {
                let [x, y, width, height] = instance.bounds;
                [x, y, x + width, y + height]
            }))
        }
        SceneItem::GlyphRun(run) => glyph_run_bounds(run),
        SceneItem::Path(path) => Bounds::new(command_bounds(&path.commands).and_then(|bounds| {
            pad_bounds(bounds, path.stroke.as_ref().map(stroke_pad).unwrap_or(0.0))
        })),
        // A backdrop blur writes inside its rectangle and samples around it.
        // `restrict_plan` adds the sampled region when the damage touches it.
        SceneItem::Blur(blur) => rect_bounds_of(blur.rect),
        SceneItem::Layer(layer) => layer_bounds(layer, render_scale),
    }
}

/// Bounds of the ink of a glyph run. Glyphs may leave their advance box, so
/// the box grows by a full em on every side.
pub(crate) fn glyph_run_bounds(run: &GlyphRun) -> Bounds {
    let em = run.font_size.max(0.0);
    let mut bounds: Option<[f32; 4]> = None;
    for glyph in &run.glyphs {
        let glyph_bounds = [
            glyph.x - em,
            glyph.y - 2.0 * em,
            glyph.x + glyph.advance.max(em) + em,
            glyph.y + em,
        ];
        bounds = Some(match bounds {
            Some(existing) => union_bounds(existing, glyph_bounds),
            None => glyph_bounds,
        });
    }
    Bounds::new(bounds)
}

pub(crate) fn layer_bounds(layer: &Layer, parent_render_scale: f32) -> Bounds {
    let render_scale = parent_render_scale * quantize_scale_step(transform_scale(layer.transform));
    let mut bounds = Bounds::Empty;
    let mut spread = 0.0f32;
    for item in &layer.items {
        bounds = bounds.union(item_bounds(item, render_scale));
        if let SceneItem::Blur(blur) = item
            && !blur.backdrop
        {
            // Three standard deviations, plus the old allowance and slack for
            // rounding and filtering at small render scales. The renderer
            // rounds its blur margin up to at least one physical pixel, which
            // occupies more local units as the render scale decreases.
            let padding = if render_scale.is_finite() && render_scale > 0.0 {
                4.0 + 2.0 / render_scale
            } else {
                f32::INFINITY
            };
            spread = spread.max(blur.radius.max(0.0) * 3.0 + padding);
        }
    }
    let Bounds::Rect(rect) = bounds else {
        return bounds;
    };
    let local = [
        rect[0] - spread,
        rect[1] - spread,
        rect[2] + spread,
        rect[3] + spread,
    ];
    match transform_bounds(layer.transform, local) {
        Some(mapped) => Bounds::new(Some(mapped)),
        None => Bounds::Unknown,
    }
}

fn transform_bounds(transform: Affine, rect: [f32; 4]) -> Option<[f32; 4]> {
    transform_rect_aabb(transform, rect[0], rect[1], rect[2], rect[3])
}

/// Cuts the plan down to what the damage needs and returns the damage that has
/// to be redrawn, which backdrop blurs can enlarge.
///
/// A backdrop blur reads the window around its element while the frame is
/// drawn. Outside the damage the kept picture already shows the finished
/// frame, including what lies above the blur, so a blur the damage touches is
/// redrawn with everything it reads.
pub(crate) fn restrict_plan(plan: &mut FramePlan, damage: Damage) -> Damage {
    let mut damage = damage;
    let reads: Vec<[u32; 4]> = plan
        .target_blurs
        .iter()
        .flat_map(|attachment| {
            let copied = attachment.cmd.copy.map(|(region, _)| region);
            // The layer that owns the blur can reach further than the region.
            let layer = (!attachment.then.is_empty())
                .then(|| plan.target_runs.get(attachment.at).map(|run| run.scissor))
                .flatten();
            match (copied, layer) {
                (Some(copied), Some(layer)) => Some(union(copied, layer)),
                (copied, layer) => copied.or(layer),
            }
        })
        .collect();
    while let Some(region) = reads
        .iter()
        .find(|region| damage.touches(**region) && !damage.contains(**region))
    {
        damage.add(*region);
    }

    let mut runs: Vec<Run> = Vec::new();
    let mut starts = Vec::with_capacity(plan.target_runs.len() + 1);
    for run in &plan.target_runs {
        starts.push(runs.len());
        for rect in damage.rects() {
            if let Some(scissor) = intersect_scissor(run.scissor, *rect) {
                runs.push(Run {
                    scissor,
                    ..run.clone()
                });
            }
        }
    }
    starts.push(runs.len());
    plan.target_runs = runs;
    plan.target_blurs.retain(|attachment| {
        attachment
            .cmd
            .copy
            .is_none_or(|(region, _)| damage.touches(region))
    });
    for attachment in &mut plan.target_blurs {
        attachment.at = starts[attachment.at.min(starts.len() - 1)];
    }

    // Offscreen passes feed composites; keep those a remaining run reads.
    let mut needed = vec![false; plan.offscreen.len()];
    for attachment in &plan.target_blurs {
        for &index in &attachment.then {
            needed[index] = true;
        }
    }
    let mut slots: Vec<usize> = composite_slots(&plan.target_runs).collect();
    for index in (0..plan.offscreen.len()).filter(|index| needed[*index]) {
        slots.extend(composite_slots(&plan.offscreen[index].runs));
    }
    while let Some(slot) = slots.pop() {
        for (index, pass) in plan.offscreen.iter().enumerate() {
            if pass.slot == slot && !needed[index] {
                needed[index] = true;
                slots.extend(composite_slots(&pass.runs));
            }
        }
    }
    for (pass, needed) in plan.offscreen.iter_mut().zip(needed) {
        pass.skipped = !needed;
    }
    damage
}

fn composite_slots(runs: &[Run]) -> impl Iterator<Item = usize> + '_ {
    runs.iter().filter_map(|run| match (run.kind, run.texture) {
        (Kind::Composite, Some(TextureRef::Composite(slot))) => Some(slot),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::geom::{Corners, Point};
    use rui_core::scene::{Blur, LayerId, PositionedGlyph};

    fn bounds_rect(bounds: Bounds) -> [f32; 4] {
        match bounds {
            Bounds::Rect(rect) => rect,
            Bounds::Empty | Bounds::Unknown => panic!("expected finite bounds"),
        }
    }

    #[test]
    fn blur_damage_padding_grows_at_small_render_scales() {
        let mut layer = Layer::new(LayerId(1));
        layer.items.push(SceneItem::Blur(Blur {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            radii: Corners::ZERO,
            radius: 1.0,
            backdrop: false,
        }));

        let ordinary = bounds_rect(layer_bounds(&layer, 1.0));
        let small = bounds_rect(layer_bounds(&layer, 0.125));
        assert!(small[2] - small[0] > ordinary[2] - ordinary[0]);
        assert!(small[3] - small[1] > ordinary[3] - ordinary[1]);
    }

    /// `depth` nested layers, each with ten quads and one text run.
    fn nested_scene(depth: u64, moved: f32) -> Scene {
        let mut layer = Layer::new(LayerId(depth + 1));
        layer.items.push(quad_item(moved, 5.0));
        for level in 0..depth {
            let mut outer = Layer::new(LayerId(level + 1));
            outer
                .items
                .extend((0..10).map(|index| quad_item(index as f32 * 12.0, 60.0)));
            outer.items.push(SceneItem::Layer(layer));
            layer = outer;
        }
        let mut scene = Scene::new();
        scene.push_layer(layer);
        scene
    }

    fn quad_item(x: f32, y: f32) -> SceneItem {
        SceneItem::Quad(rui_core::scene::Quad {
            rect: Rect::new(x, y, 10.0, 10.0),
            radii: Corners::ZERO,
            fill: rui_core::scene::Brush::Solid(rui_style::Rgba::BLACK),
            border: None,
        })
    }

    #[test]
    fn nested_layers_compare_every_item_once() {
        let none = FastSet::default();
        for depth in [1, 8] {
            let before = COMPARED_ITEMS.with(std::cell::Cell::get);
            let damage = scene_damage(
                &nested_scene(depth, 20.0),
                &nested_scene(depth, 22.0),
                200,
                200,
                1.0,
                &none,
            )
            .expect("finite damage");
            let compared = COMPARED_ITEMS.with(std::cell::Cell::get) - before;
            assert_eq!(compared, depth as usize * 10 + 1);
            assert_eq!(damage.rects(), [[18, 3, 16, 14]]);
        }
        let same = nested_scene(4, 20.0);
        let damage = scene_damage(&same, &nested_scene(4, 20.0), 200, 200, 1.0, &none);
        assert_eq!(damage, Some(Damage::default()));
    }

    #[test]
    fn a_shared_layer_is_skipped_unless_a_surface_changed() {
        let id = SurfaceId(7);
        let mut kept = Layer::new(LayerId(2));
        kept.items
            .extend((0..10).map(|index| quad_item(index as f32 * 12.0, 60.0)));
        kept.items
            .push(SceneItem::Surface(rui_core::scene::Surface {
                id,
                rect: Rect::new(100.0, 100.0, 20.0, 20.0),
                radii: Corners::ZERO,
                opacity: 1.0,
            }));
        let scene = |moved: f32, kept: Layer| {
            let mut root = Layer::new(LayerId(1));
            root.items.push(quad_item(moved, 5.0));
            root.items.push(SceneItem::Layer(kept));
            let mut scene = Scene::new();
            scene.push_layer(root);
            scene
        };
        let (old, new) = (scene(20.0, kept.clone()), scene(22.0, kept.clone()));

        let before = COMPARED_ITEMS.with(std::cell::Cell::get);
        let damage = scene_damage(&old, &new, 200, 200, 1.0, &FastSet::default());
        assert_eq!(COMPARED_ITEMS.with(std::cell::Cell::get) - before, 1);
        assert_eq!(damage.expect("finite damage").rects(), [[18, 3, 16, 14]]);

        // A changed surface is found inside the shared layer.
        let changed = FastSet::from_iter([id]);
        let damage = scene_damage(&old, &new, 200, 200, 1.0, &changed).expect("finite damage");
        assert_eq!(damage.rects().len(), 2);

        // A shared layer that moved is no longer the same picture.
        let mut moved = kept.clone();
        moved.transform = Affine::translate(0.0, 4.0);
        let damage = scene_damage(
            &old,
            &scene(20.0, moved),
            200,
            200,
            1.0,
            &FastSet::default(),
        );
        assert!(!damage.expect("finite damage").rects().is_empty());
    }

    #[test]
    fn glyph_runs_differ_by_what_they_draw() {
        let run = |change: fn(&mut Vec<PositionedGlyph>)| {
            let mut glyphs = (0..40)
                .map(|index| PositionedGlyph {
                    glyph_id: index,
                    x: index as f32 * 8.0,
                    y: 10.0,
                    advance: 8.0,
                    cluster: index as usize,
                })
                .collect();
            change(&mut glyphs);
            GlyphRun {
                font: rui_core::traits::FontId(0),
                font_size: 12.0,
                color: rui_style::Rgba::BLACK,
                glyphs: glyphs.into(),
            }
        };
        let base = run(|_| {});
        assert!(same_glyph_run(&base, &run(|_| {})));
        assert!(same_glyph_run(&base, &run(|glyphs| glyphs[39].cluster = 7)));
        assert!(!same_glyph_run(&base, &run(|glyphs| glyphs[39].x += 0.5)));
        assert!(!same_glyph_run(&base, &run(|glyphs| glyphs[17].y += 0.5)));
        assert!(!same_glyph_run(
            &base,
            &run(|glyphs| glyphs[0].glyph_id = 9)
        ));
        assert!(!same_glyph_run(&base, &run(|glyphs| glyphs.truncate(39))));

        // Runs that share one glyph list.
        let mut shared = base.clone();
        assert!(same_glyph_run(&base, &shared));
        shared.font_size = 13.0;
        assert!(!same_glyph_run(&base, &shared));
        let mut moved = base.clone();
        moved.glyphs.translate(Point::new(0.0, 0.5));
        assert!(!same_glyph_run(&base, &moved));
        moved.glyphs.translate(Point::new(0.0, -0.5));
        assert!(same_glyph_run(&base, &moved));
    }
}
