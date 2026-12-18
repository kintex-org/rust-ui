//! Inspector panel: transformation, visibility, and material of the selected
//! object, bound bidirectionally to the scene.
//!
//! Sliders write into the scene on every change. The number and name fields
//! are uncontrolled and adopt their value on Enter; they hang off the scene
//! state via a `For` keyed by the canonical value, so that external changes
//! (slider, another object) remount the field and display it. Controlled fields
//! would be unsuitable here because the text field primitive restores the
//! prescribed value after each input unless `on_change` writes it back
//! synchronously.

use std::rc::Rc;

use rui::prelude::*;
use rui::primitives::slider::SliderValue;
use rui::primitives::{select, slider, switch, text_input};

use crate::scene::{Axis, Material, ObjectId, Scene, SceneObject};
use crate::state::EditorState;

/// Which transformation group a row edits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Transform {
    /// Position in world coordinates.
    Position,
    /// Rotation in degrees.
    Rotation,
    /// Scale per axis.
    Scale,
}

impl Transform {
    fn id(self) -> &'static str {
        match self {
            Transform::Position => "position",
            Transform::Rotation => "rotation",
            Transform::Scale => "scale",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Transform::Position => "Position",
            Transform::Rotation => "Rotation",
            Transform::Scale => "Scale",
        }
    }

    fn get(self, object: &SceneObject, axis: Axis) -> f32 {
        match self {
            Transform::Position => object.position[axis.index()],
            Transform::Rotation => object.rotation[axis.index()],
            Transform::Scale => object.scale[axis.index()],
        }
    }

    fn set(self, scene: &mut Scene, id: ObjectId, axis: Axis, value: f32) {
        match self {
            Transform::Position => scene.set_position(id, axis, value),
            Transform::Rotation => scene.set_rotation(id, axis, value),
            Transform::Scale => scene.set_scale(id, axis, value),
        }
    }

    fn min(self) -> f32 {
        match self {
            Transform::Position => -10.0,
            Transform::Rotation => -180.0,
            Transform::Scale => 0.05,
        }
    }

    fn max(self) -> f32 {
        match self {
            Transform::Position => 10.0,
            Transform::Rotation => 180.0,
            Transform::Scale => 8.0,
        }
    }

    fn step(self) -> f32 {
        match self {
            Transform::Position => 0.1,
            Transform::Rotation => 1.0,
            Transform::Scale => 0.05,
        }
    }
}

/// The inspector panel with the selected object or a hint.
pub(crate) fn inspector_panel(state: Rc<EditorState>) -> impl View {
    let ids = {
        let state = Rc::clone(&state);
        move || {
            state
                .scene
                .get()
                .selected_id()
                .into_iter()
                .collect::<Vec<_>>()
        }
    };
    let empty = {
        let state = Rc::clone(&state);
        memo(move || state.scene.get().selected_id().is_none())
    };
    let body_state = Rc::clone(&state);
    view! {
        <div class="h-full overflow-y-auto p-3" test_id="inspector">
            <For each={ids} key=|id| *id>
                {inspector_body(Rc::clone(&body_state), *item)}
            </For>
            <Show when={empty}>
                {text("No object selected")}
            </Show>
        </div>
    }
}

/// The inspector for an object; remounts on selection change.
fn inspector_body(state: Rc<EditorState>, id: ObjectId) -> impl View {
    let name = {
        let state = Rc::clone(&state);
        memo(move || {
            state
                .scene
                .get()
                .object(id)
                .map(|object| object.name.clone())
                .unwrap_or_default()
        })
    };
    let name_field_state = Rc::clone(&state);
    let name_values = move || vec![name.get()];
    let material = {
        let state = Rc::clone(&state);
        memo(move || {
            state
                .scene
                .get()
                .object(id)
                .map(|object| object.material)
                .unwrap_or(Material::Standard)
        })
    };
    let material_id = memo(move || material.get().id().to_string());
    let visible = {
        let state = Rc::clone(&state);
        memo(move || {
            state
                .scene
                .get()
                .object(id)
                .map(|object| object.visible)
                .unwrap_or(false)
        })
    };
    let on_visible = {
        let state = Rc::clone(&state);
        move |next: bool| state.with_scene_mut(|scene| scene.set_visible(id, next))
    };
    let on_material = {
        let state = Rc::clone(&state);
        move |value: String| {
            if let Some(material) = Material::from_id(&value) {
                state.with_scene_mut(|scene| scene.set_material(id, material));
            }
        }
    };
    view! {
        <div class="flex flex-col gap-4" test_id="inspector-body">
            <div class="flex flex-col gap-1">
                <span class="text-xs font-medium text-zinc-500">"Name"</span>
                <For each={name_values} key=|text| text.clone()>
                    {name_field(Rc::clone(&name_field_state), id, item.clone())}
                </For>
            </div>
            {transform_section(Rc::clone(&state), id, Transform::Position)}
            {transform_section(Rc::clone(&state), id, Transform::Rotation)}
            {transform_section(Rc::clone(&state), id, Transform::Scale)}
            <div class="flex items-center justify-between gap-2">
                <span class="text-sm">"Visible"</span>
                <switch::Root
                    checked={visible}
                    label="Visible"
                    test_id="inspector-visible"
                    on:change={on_visible}
                    class="inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full bg-zinc-300 p-0.5 transition-colors data-[state=checked]:bg-indigo-600 dark:bg-zinc-700 dark:data-[state=checked]:bg-indigo-500"
                >
                    <switch::Thumb class="block h-5 w-5 rounded-full bg-white shadow-sm transition-transform data-[state=checked]:translate-x-5" />
                </switch::Root>
            </div>
            <div class="flex flex-col gap-1">
                <span class="text-xs font-medium text-zinc-500">"Material"</span>
                <select::Root
                    value={material_id}
                    on_value_change={on_material}
                    test_id="material-select"
                >
                    <select::Trigger
                        label="Material"
                        test_id="material-trigger"
                        class="flex w-full cursor-pointer items-center justify-between rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-sm shadow-sm outline-none focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25 dark:border-zinc-700 dark:bg-zinc-800 dark:focus:border-indigo-400 dark:focus:ring-indigo-400/30"
                    >
                        <select::Value
                            placeholder="Choose material"
                            class="text-zinc-900 dark:text-zinc-100"
                        />
                    </select::Trigger>
                    <select::Content
                        class="min-w-40 rounded-xl border border-zinc-200 bg-white p-1 shadow-lg text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                        test_id="material-content"
                    >
                        <For each={Material::ALL.to_vec()} key=|material| *material>
                            {material_option(*item)}
                        </For>
                    </select::Content>
                </select::Root>
            </div>
        </div>
    }
}

/// The name field: uncontrolled, adopts on Enter, and remounts on external
/// change via the key.
fn name_field(state: Rc<EditorState>, id: ObjectId, initial: String) -> impl View {
    let draft = signal(initial.clone());
    let on_text = move |text: String| draft.set(text);
    let on_submit = move || {
        let text = draft.get();
        state.finish_rename(id, &text);
    };
    view! {
        <text_input::TextInput
            default_value={initial}
            label="Object name"
            test_id="inspector-name"
            class="w-full rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-sm shadow-sm outline-none focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25 dark:border-zinc-700 dark:bg-zinc-800 dark:focus:border-indigo-400 dark:focus:ring-indigo-400/30"
            on:change={on_text}
            on:submit={on_submit}
        />
    }
}

/// An option of the material selection.
fn material_option(material: Material) -> impl View {
    view! {
        <select::Item
            value={material.id()}
            label={material.label()}
            test_id={format!("material-option-{}", material.id())}
            class="flex w-full cursor-pointer items-center rounded-lg px-2.5 py-1.5 text-sm outline-none data-[highlighted=true]:bg-indigo-50 data-[highlighted=true]:text-indigo-900 dark:data-[highlighted=true]:bg-indigo-500/15 dark:data-[highlighted=true]:text-indigo-100"
        >
            {material.label()}
        </select::Item>
    }
}

/// A transformation group with three axis rows.
fn transform_section(state: Rc<EditorState>, id: ObjectId, kind: Transform) -> impl View {
    view! {
        <div class="flex flex-col gap-2">
            <span class="text-xs font-semibold tracking-wide text-zinc-500">
                {kind.title()}
            </span>
            {axis_row(Rc::clone(&state), id, kind, Axis::X)}
            {axis_row(Rc::clone(&state), id, kind, Axis::Y)}
            {axis_row(state, id, kind, Axis::Z)}
        </div>
    }
}

/// An axis row: label, slider, and number field, both bound to the scene.
fn axis_row(state: Rc<EditorState>, id: ObjectId, kind: Transform, axis: Axis) -> impl View {
    let value = {
        let state = Rc::clone(&state);
        memo(move || {
            state
                .scene
                .get()
                .object(id)
                .map(|object| kind.get(object, axis))
                .unwrap_or(0.0)
        })
    };
    let slider_value = memo(move || SliderValue::Single(f64::from(value.get())));
    let canonical = memo(move || format!("{}", value.get()));
    let field_state = Rc::clone(&state);
    let field_values = move || vec![canonical.get()];
    let label = format!("{} {}", kind.title(), axis.label());
    let on_slide = {
        let state = Rc::clone(&state);
        move |next: SliderValue| {
            state.with_scene_mut(|scene| kind.set(scene, id, axis, next.thumb(0) as f32));
        }
    };
    let row_id = format!("{}-{}-{}", kind.id(), id, axis.label());
    view! {
        <div class="flex items-center gap-2">
            <span class="w-4 shrink-0 text-xs text-zinc-600 dark:text-zinc-400">
                {axis.label()}
            </span>
            <slider::Root
                value={slider_value}
                min={f64::from(kind.min())}
                max={f64::from(kind.max())}
                step={f64::from(kind.step())}
                on:change={on_slide}
                test_id={format!("slider-{row_id}")}
                class="h-5 min-w-0 flex-1"
            >
                <slider::Track
                    class="h-1.5 flex-1 rounded-full bg-zinc-300 dark:bg-zinc-700"
                    test_id={format!("track-{row_id}")}
                >
                    <slider::Range class="h-full rounded-full bg-indigo-500 dark:bg-indigo-400" />
                    <slider::Thumb
                        index={0}
                        label={label.clone()}
                        test_id={format!("thumb-{row_id}")}
                        class="h-4 w-4 rounded-full border-2 border-indigo-600 bg-white shadow-sm outline-none focus:ring-2 focus:ring-indigo-500/40 dark:border-indigo-400 dark:bg-zinc-100"
                    />
                </slider::Track>
            </slider::Root>
            <For each={field_values} key=|text| text.clone()>
                {number_field(Rc::clone(&field_state), id, kind, axis, label.clone(), item.clone())}
            </For>
        </div>
    }
}

/// The number field of an axis row: uncontrolled, adopts on Enter
/// and remounts on external value change via the key.
fn number_field(
    state: Rc<EditorState>,
    id: ObjectId,
    kind: Transform,
    axis: Axis,
    label: String,
    initial: String,
) -> impl View {
    let draft = signal(initial.clone());
    let on_text = move |text: String| draft.set(text);
    let on_submit = move || {
        if let Ok(parsed) = draft.get().trim().parse::<f32>() {
            state.with_scene_mut(|scene| kind.set(scene, id, axis, parsed));
        }
    };
    let row_id = format!("{}-{}-{}", kind.id(), id, axis.label());
    view! {
        <text_input::TextInput
            default_value={initial}
            label={label}
            test_id={format!("input-{row_id}")}
            class="w-20 shrink-0 rounded-lg border border-zinc-200 bg-white px-2 py-1 text-right font-mono text-xs shadow-sm outline-none focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25 dark:border-zinc-700 dark:bg-zinc-800 dark:focus:border-indigo-400 dark:focus:ring-indigo-400/30"
            on:change={on_text}
            on:submit={on_submit}
        />
    }
}
