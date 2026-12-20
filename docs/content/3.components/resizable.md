---
title: "Resizable"
description: "Resizable panel group with panels and draggable handles, controlled sizes, constraints, collapsible panels, and keyboard resizing"
name: "resizable"
module: "src/ui/resizable.rs"
group: "Layout"
order: 2
categories: ["layout"]
stories: ["default","nested_and_collapsible"]
---

::component-preview{name="resizable" story="default"}
```rust
// Resizable — reference registry component.
//
// Copied into projects by `cargo rui add resizable`; from then on the code
// belongs to the project. Classes follow the shadcn/ui resizable group,
// panel, and handle (with the lucide grip for `with_handle`). The behavior —
// panel sizes as percentages, controlled or uncontrolled sizes, pointer drag
// with pointer capture, arrow keys, Home/End, Enter to collapse, and the
// `separator` role with its value — lives in this file. Sizes are stored as
// fractions of the group and the panels grow with `flex-grow`, so they survive
// a window resize and are projected to finite, non-negative percentages summing
// to 100. Panel sizes are percentages of the group, `min_size`, `max_size` and
// `collapsed_size` are percentages as well. Differences from shadcn/ui:
// - `data-[orientation=...]:` replaces `aria-[orientation=...]:` because the
//   style engine has no attribute-condition variant on `aria-*`.
// - `after:*` pseudo elements and `[&[aria-orientation=horizontal]>div]` child
//   selectors do not exist: an absolute child supplies the 4 px hit area with
//   the same geometry, and the grip rotates from the orientation context.
// - `cursor-col-resize` and `data-[orientation=horizontal]:cursor-row-resize`
//   are added because the engine does not set a resize cursor itself.
// - The grip adds `border-border` because the engine has no default border
//   color.
// - Sizing, collapsing, keyboard and pointer behavior replace
//   `react-resizable-panels`; `class` is reactive on every part.

use std::cell::Cell;
use std::rc::Rc;

use rui::events::{InputEvent, KeyState, MouseButton, NamedKey};
use rui::prelude::*;
use rui::reactive::on_cleanup;
use rui::view::NodeRef;
use rui::{CursorStyle, Length, StyleDecl, StyleProp};

const GROUP_CLASS: Class = tw!("flex h-full w-full data-[orientation=vertical]:flex-col");
const HANDLE_CLASS: Class = tw!(
    "relative flex w-px items-center justify-center bg-border focus-visible:ring-1 focus-visible:ring-ring focus-visible:ring-offset-1 focus-visible:outline-hidden data-[orientation=horizontal]:h-px data-[orientation=horizontal]:w-full cursor-col-resize data-[orientation=horizontal]:cursor-row-resize"
);
const GRIP_CLASS: Class =
    tw!("z-10 flex h-4 w-3 items-center justify-center rounded-xs border border-border bg-border");

/// Orientation of a resizable panel group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// Panels sit side by side and the handle is vertical.
    #[default]
    Horizontal,
    /// Panels stack and the handle is horizontal.
    Vertical,
}

impl Orientation {
    /// The `data-orientation` value of the group.
    fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    /// The separator orientation value of a handle in this group.
    fn handle_str(self) -> &'static str {
        match self {
            Self::Horizontal => "vertical",
            Self::Vertical => "horizontal",
        }
    }
}

/// One registered panel.
#[derive(Clone)]
struct PanelEntry {
    slot: u64,
    node: NodeRef,
    default_size: Option<f64>,
    min_size: f64,
    max_size: f64,
    collapsible: bool,
    collapsed_size: f64,
}

/// A drag in progress on one handle.
#[derive(Clone)]
struct DragState {
    handle_slot: u64,
    left_index: usize,
    start_axis: f64,
    start_sizes: Vec<f64>,
    available: f64,
}

/// State shared by the parts of a panel group.
#[derive(Clone)]
struct GroupContext {
    orientation: Orientation,
    controlled: Option<Prop<Vec<f64>>>,
    internal: Signal<Vec<f64>>,
    on_change: rui::Callback<Vec<f64>>,
    panels: Signal<Vec<PanelEntry>>,
    next_slot: Rc<Cell<u64>>,
    drag: Signal<Option<DragState>>,
    restore: Signal<Vec<(u64, f64)>>,
}

/// Smallest finite non-negative size.
fn sanitize(value: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Lowest allowed size of a panel; a collapsible panel may reach its
/// collapsed size below `min_size`.
fn low_bound(panel: &PanelEntry) -> f64 {
    let min = sanitize(panel.min_size);
    if panel.collapsible {
        min.min(sanitize(panel.collapsed_size))
    } else {
        min
    }
}

/// Highest allowed size of a panel, never below its lower bound.
fn high_bound(panel: &PanelEntry) -> f64 {
    sanitize(panel.max_size).max(low_bound(panel))
}

/// Registered panels in mount order.
fn sorted_panels(context: &GroupContext) -> Vec<PanelEntry> {
    let mut panels = context.panels.get();
    panels.sort_by_key(|panel| panel.slot);
    panels
}

/// Projects raw sizes to finite, non-negative percentages summing to 100 that
/// respect every panel bound when the bounds allow it.
fn project(mut sizes: Vec<f64>, panels: &[PanelEntry]) -> Vec<f64> {
    let count = panels.len();
    if count == 0 {
        return Vec::new();
    }
    sizes.resize(count, 0.0);
    sizes.truncate(count);
    for size in &mut sizes {
        *size = sanitize(*size);
    }
    let sum: f64 = sizes.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        sizes = vec![100.0 / count as f64; count];
    } else {
        for size in &mut sizes {
            *size = *size * 100.0 / sum;
        }
    }
    for _ in 0..(count * 4 + 4) {
        for (index, panel) in panels.iter().enumerate() {
            let low = low_bound(panel);
            let high = high_bound(panel);
            sizes[index] = sizes[index].clamp(low, high);
        }
        let sum: f64 = sizes.iter().sum();
        let diff = 100.0 - sum;
        if !diff.is_finite() || diff.abs() < 1e-9 {
            break;
        }
        if diff > 0.0 {
            let slack: Vec<f64> = panels
                .iter()
                .enumerate()
                .map(|(index, panel)| (high_bound(panel) - sizes[index]).max(0.0))
                .collect();
            let total: f64 = slack.iter().sum();
            if total <= 1e-9 {
                break;
            }
            let add = diff.min(total);
            for (index, room) in slack.into_iter().enumerate() {
                if room > 0.0 {
                    sizes[index] += add * room / total;
                }
            }
        } else {
            let need = -diff;
            let slack: Vec<f64> = panels
                .iter()
                .enumerate()
                .map(|(index, panel)| (sizes[index] - low_bound(panel)).max(0.0))
                .collect();
            let total: f64 = slack.iter().sum();
            if total <= 1e-9 {
                break;
            }
            let remove = need.min(total);
            for (index, room) in slack.into_iter().enumerate() {
                if room > 0.0 {
                    sizes[index] -= remove * room / total;
                }
            }
        }
    }
    let sum: f64 = sizes.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        return vec![100.0 / count as f64; count];
    }
    for size in &mut sizes {
        *size = if size.is_finite() {
            (*size).max(0.0)
        } else {
            0.0
        };
        *size = *size * 100.0 / sum;
    }
    sizes
}

/// Sizes derived from the panels' `default_size` props, or equal shares.
fn default_sizes(panels: &[PanelEntry]) -> Vec<f64> {
    let count = panels.len();
    if count == 0 {
        return Vec::new();
    }
    let specified: Vec<Option<f64>> = panels
        .iter()
        .map(|panel| panel.default_size.map(sanitize))
        .collect();
    if specified.iter().all(Option::is_none) {
        return project(vec![100.0 / count as f64; count], panels);
    }
    let seen: f64 = specified.iter().flatten().sum();
    let missing = specified.iter().filter(|value| value.is_none()).count();
    let share = if missing > 0 {
        (100.0 - seen).max(0.0) / missing as f64
    } else {
        0.0
    };
    let raw: Vec<f64> = specified
        .into_iter()
        .map(|value| value.unwrap_or(share))
        .collect();
    project(raw, panels)
}

/// Current sizes, projected against the registered panels.
fn current_sizes(context: &GroupContext) -> Vec<f64> {
    let panels = sorted_panels(context);
    let raw = match &context.controlled {
        Some(sizes) => sizes.get(),
        None => context.internal.get(),
    };
    let raw = if raw.len() == panels.len() {
        raw
    } else {
        default_sizes(&panels)
    };
    project(raw, &panels)
}

/// Stores the default sizes after a panel registers or leaves.
fn sync_defaults(context: &GroupContext) {
    if context.controlled.is_some() {
        return;
    }
    let panels = sorted_panels(context);
    if context.internal.get_untracked().len() != panels.len() {
        context.internal.set(default_sizes(&panels));
    }
}

/// Formats a percentage with at most two decimals.
fn format_value(value: f64) -> String {
    let rounded = (sanitize(value) * 100.0).round() / 100.0;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    let text = format!("{rounded:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        String::from("0")
    } else {
        trimmed.to_string()
    }
}

fn same_sizes(left: &[f64], right: &[f64]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| (left - right).abs() < 1e-6)
}

/// Writes new sizes, notifying the callback and the uncontrolled state.
fn write_sizes(context: &GroupContext, next: Vec<f64>) {
    let panels = sorted_panels(context);
    let next = project(next, &panels);
    let current = current_sizes(context);
    if same_sizes(&current, &next) {
        return;
    }
    for (index, panel) in panels.iter().enumerate() {
        if !panel.collapsible {
            continue;
        }
        let collapsed = sanitize(panel.collapsed_size);
        let before = current.get(index).copied().unwrap_or(0.0);
        let after = next.get(index).copied().unwrap_or(0.0);
        if after > collapsed + 0.005 {
            remember_restore(context, panel.slot, after);
        } else if before > collapsed + 0.005 {
            remember_restore(context, panel.slot, before);
        }
    }
    context.on_change.call(next.clone());
    if context.controlled.is_none() {
        context.internal.set(next);
    }
}

/// Feasible range for the left size of the handle between `left` and
/// `left + 1`, plus the pair total.
fn pair_bounds(sizes: &[f64], panels: &[PanelEntry], left: usize) -> Option<(f64, f64, f64)> {
    let right = left + 1;
    if right >= panels.len() || right >= sizes.len() {
        return None;
    }
    let total = sanitize(sizes[left]) + sanitize(sizes[right]);
    let low_left = low_bound(&panels[left]);
    let high_left = high_bound(&panels[left]);
    let low_right = low_bound(&panels[right]);
    let high_right = high_bound(&panels[right]);
    let min_allowed = low_left.max(total - high_right);
    let max_allowed = high_left.min(total - low_right);
    if min_allowed > max_allowed {
        let middle = (total * 0.5).clamp(0.0, total);
        Some((middle, middle, total))
    } else {
        Some((min_allowed, max_allowed, total))
    }
}

/// Resizes the adjacent panels around `left` to `target_left`, preserving the
/// pair total and snapping collapsible panels to their collapsed size.
fn resize_pair(sizes: &[f64], panels: &[PanelEntry], left: usize, target_left: f64) -> Vec<f64> {
    let mut result = sizes.to_vec();
    let Some((min_allowed, max_allowed, total)) = pair_bounds(sizes, panels, left) else {
        return project(result, panels);
    };
    if result.len() != panels.len() {
        return project(result, panels);
    }
    let left_panel = &panels[left];
    let right_panel = &panels[left + 1];
    let mut desired = if target_left.is_finite() {
        target_left
    } else {
        sanitize(sizes[left])
    };
    if left_panel.collapsible && desired < sanitize(left_panel.min_size) {
        desired = sanitize(left_panel.collapsed_size).max(min_allowed);
    }
    let desired_right = total - desired;
    if right_panel.collapsible && desired_right < sanitize(right_panel.min_size) {
        desired = (total - sanitize(right_panel.collapsed_size)).clamp(min_allowed, max_allowed);
    }
    desired = desired.clamp(min_allowed, max_allowed);
    if !desired.is_finite() {
        return project(result, panels);
    }
    result[left] = desired;
    result[left + 1] = total - desired;
    project(result, panels)
}

/// The left panel index of a handle, when it sits between two panels.
fn handle_left_index(context: &GroupContext, slot: u64) -> Option<usize> {
    let panels = sorted_panels(context);
    let count = panels.iter().filter(|panel| panel.slot < slot).count();
    if count == 0 || count >= panels.len() {
        None
    } else {
        Some(count - 1)
    }
}

/// Value, minimum, and maximum of the handle before `slot`.
fn handle_value(context: &GroupContext, slot: u64) -> Option<(f64, f64, f64)> {
    let panels = sorted_panels(context);
    let left = handle_left_index(context, slot)?;
    let sizes = current_sizes(context);
    let (min, max, _) = pair_bounds(&sizes, &panels, left)?;
    Some((sizes[left], min, max))
}

/// Remembers the expanded size of a panel before collapsing it.
fn remember_restore(context: &GroupContext, slot: u64, value: f64) {
    context.restore.update(|entries| {
        entries.retain(|(entry_slot, _)| *entry_slot != slot);
        entries.push((slot, value));
    });
}

fn restore_value(context: &GroupContext, slot: u64) -> Option<f64> {
    context
        .restore
        .get()
        .into_iter()
        .find(|(entry_slot, _)| *entry_slot == slot)
        .map(|(_, value)| value)
}

/// Size to restore a collapsed panel to, falling back to a visible share of
/// the pair when neither a remembered nor a default size is usable.
fn restore_size(context: &GroupContext, panel: &PanelEntry, pair_total: f64) -> f64 {
    let collapsed = sanitize(panel.collapsed_size);
    let remembered = restore_value(context, panel.slot)
        .or_else(|| panel.default_size.map(sanitize));
    if let Some(value) = remembered
        && value > collapsed + 0.005
    {
        return value;
    }
    let visible = sanitize(panel.min_size).max(pair_total * 0.5);
    if visible > collapsed + 0.005 {
        visible
    } else {
        collapsed + 1.0
    }
}

/// Total extent of the panels along the group axis, in logical pixels.
fn available_axis(context: &GroupContext) -> f64 {
    let mut total = 0.0_f64;
    let mut found = false;
    for panel in sorted_panels(context) {
        if let Some(bounds) = panel.node.bounds() {
            let extent = match context.orientation {
                Orientation::Horizontal => bounds.size.width,
                Orientation::Vertical => bounds.size.height,
            };
            if extent > 0.0 {
                total += f64::from(extent);
                found = true;
            }
        }
    }
    if found { total } else { 0.0 }
}

fn pointer_axis(context: &GroupContext, position: Point) -> f64 {
    match context.orientation {
        Orientation::Horizontal => f64::from(position.x),
        Orientation::Vertical => f64::from(position.y),
    }
}

fn is_primary_pointer(cx: &EventCtx<'_>) -> bool {
    match cx.input() {
        InputEvent::Pointer(pointer) => {
            pointer.button.is_none() || matches!(pointer.button, Some(MouseButton::Left))
        }
        _ => true,
    }
}

fn panel_size_class(orientation: Orientation, size: f64) -> Class {
    let grow = sanitize(size) as f32;
    let mut decls = vec![
        StyleDecl::new(Condition::Always, StyleProp::FlexGrow(grow)),
        StyleDecl::new(Condition::Always, StyleProp::FlexShrink(1.0)),
        StyleDecl::new(Condition::Always, StyleProp::FlexBasis(Length::Px(0.0))),
    ];
    match orientation {
        Orientation::Horizontal => decls.push(StyleDecl::new(
            Condition::Always,
            StyleProp::MinWidth(Length::Px(0.0)),
        )),
        Orientation::Vertical => decls.push(StyleDecl::new(
            Condition::Always,
            StyleProp::MinHeight(Length::Px(0.0)),
        )),
    }
    Class {
        decls: decls.into(),
        source: "resizable-panel-size".into(),
        group: false,
    }
}

fn cursor_class(orientation: Orientation) -> Class {
    let cursor = match orientation {
        Orientation::Horizontal => CursorStyle::ResizeHorizontal,
        Orientation::Vertical => CursorStyle::ResizeVertical,
    };
    Class {
        decls: vec![StyleDecl::new(Condition::Always, StyleProp::Cursor(cursor))].into(),
        source: "resizable-handle-cursor".into(),
        group: false,
    }
}

/// A group of resizable panels.
///
/// Panels are laid out horizontally or vertically with [`ResizableHandle`]
/// between them. `sizes` holds the panel sizes as percentages summing to 100:
/// a reactive `sizes` (signal, memo, prop, or closure) controls the group; a
/// plain list sets the initial sizes of an uncontrolled group, and without it
/// the panels' `default_size` props (or equal shares) are used.
/// `on_sizes_change` fires with the next sizes on every user resize. `label`
/// names the group for assistive technology, and `class` is reactive.
#[component]
pub fn ResizablePanelGroup(
    #[prop(default)] orientation: Orientation,
    #[prop(default)] sizes: Prop<Vec<f64>>,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    on_sizes_change: rui::Callback<Vec<f64>>,
    children: rui::Children,
) -> impl View {
    let (controlled, initial) = match &sizes {
        Prop::Value(initial) => {
            let cleaned = initial.iter().map(|size| sanitize(*size)).collect();
            (None, cleaned)
        }
        _ => (Some(sizes.clone()), Vec::new()),
    };
    let context = GroupContext {
        orientation,
        controlled,
        internal: signal(initial),
        on_change: on_sizes_change,
        panels: signal(Vec::new()),
        next_slot: Rc::new(Cell::new(0)),
        drag: signal(None),
        restore: signal(Vec::new()),
    };
    provide_context(context);
    let merged = {
        let user = class;
        move || GROUP_CLASS.merge(user.get())
    };
    view! {
        <div
            class={merged}
            role="group"
            label={label}
            data-orientation={orientation.as_str()}
            aria-orientation={orientation.as_str()}
        >
            {children}
        </div>
    }
}

/// One panel of a [`ResizablePanelGroup`].
///
/// Sizes are percentages of the group. `default_size` seeds an uncontrolled
/// group; without it the panels share the space equally (or fill what other
/// panels leave). `min_size` and `max_size` bound the panel, and with
/// `collapsible` the panel may shrink to `collapsed_size` (0 by default) and
/// Enter on the adjacent handle toggles that state. `class` is reactive.
#[component]
pub fn ResizablePanel(
    #[prop(default)] default_size: Option<f64>,
    #[prop(default = 0.0)] min_size: f64,
    #[prop(default = 100.0)] max_size: f64,
    #[prop(default)] collapsible: bool,
    #[prop(default = 0.0)] collapsed_size: f64,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let context = use_context::<GroupContext>()
        .expect("ResizablePanel must be placed inside ResizablePanelGroup");
    let node = NodeRef::new();
    let slot = context.next_slot.get();
    context.next_slot.set(slot + 1);
    context.panels.update(|panels| {
        panels.push(PanelEntry {
            slot,
            node: node.clone(),
            default_size: default_size.map(sanitize),
            min_size,
            max_size,
            collapsible,
            collapsed_size,
        });
    });
    sync_defaults(&context);
    on_cleanup({
        let context = context.clone();
        move || {
            context
                .panels
                .update(|panels| panels.retain(|panel| panel.slot != slot));
            context
                .restore
                .update(|entries| entries.retain(|(entry_slot, _)| *entry_slot != slot));
            sync_defaults(&context);
        }
    });
    let merged = {
        let context = context.clone();
        let user = class;
        move || {
            let panels = sorted_panels(&context);
            let index = panels
                .iter()
                .position(|panel| panel.slot == slot)
                .unwrap_or(0);
            let sizes = current_sizes(&context);
            let size = sizes.get(index).copied().unwrap_or(0.0);
            panel_size_class(context.orientation, size).merge(user.get())
        }
    };
    view! {
        <div
            class={merged}
            node_ref={node}
            data-orientation={context.orientation.as_str()}
        >
            {children}
        </div>
    }
}

/// The draggable separator between two [`ResizablePanel`]s.
///
/// It has role `separator` and publishes the size of the panel before it as its
/// value, minimum, and maximum, rounded to at most two decimals. Dragging
/// captures the pointer and updates both adjacent panels; arrow keys move the
/// handle by 1% (Left/Right on horizontal groups, Up/Down on vertical groups,
/// plus the orthogonal pair for assistive technology),
/// Home/End reach the feasible ends, and Enter collapses or expands an
/// adjacent collapsible panel. `with_handle` shows the grip. `label` names the
/// splitter when it is not empty, and `class` is reactive.
#[component]
pub fn ResizableHandle(
    #[prop(default)] with_handle: bool,
    #[prop(default)] label: Prop<String>,
    class: Prop<Class>,
    children: rui::Children,
) -> impl View {
    let context = use_context::<GroupContext>()
        .expect("ResizableHandle must be placed inside ResizablePanelGroup");
    let slot = context.next_slot.get();
    context.next_slot.set(slot + 1);
    let orientation = context.orientation;
    let line_orientation = orientation.handle_str();
    let merged = {
        let user = class;
        move || {
            HANDLE_CLASS
                .merge(cursor_class(orientation))
                .merge(user.get())
        }
    };
    let hit_class = match orientation {
        Orientation::Horizontal => tw!("absolute inset-y-0 left-1/2 w-1 -translate-x-1/2"),
        Orientation::Vertical => tw!("absolute left-0 top-1/2 h-1 w-full -translate-y-1/2"),
    };
    let grip_class = match orientation {
        Orientation::Horizontal => GRIP_CLASS,
        Orientation::Vertical => GRIP_CLASS.merge(tw!("rotate-90")),
    };

    let aria_value = {
        let context = context.clone();
        move || handle_value(&context, slot).map(|(value, _, _)| format_value(value))
    };
    let aria_min = {
        let context = context.clone();
        move || handle_value(&context, slot).map(|(_, min, _)| format_value(min))
    };
    let aria_max = {
        let context = context.clone();
        move || handle_value(&context, slot).map(|(_, _, max)| format_value(max))
    };

    let mut handle = div()
        .role(AccessRole::Separator)
        .class(merged)
        .label(label)
        .attr("tabindex", "0")
        .attr("data-orientation", line_orientation)
        .attr("aria-orientation", line_orientation)
        .attr("aria-valuenow", aria_value)
        .attr("aria-valuemin", aria_min)
        .attr("aria-valuemax", aria_max)
        .child(view! { <div class={hit_class} /> })
        .on(Event::Press, {
            let context = context.clone();
            move |cx: &mut EventCtx<'_>| {
                if !is_primary_pointer(cx) {
                    return;
                }
                let Some(left_index) = handle_left_index(&context, slot) else {
                    return;
                };
                let Some(position) = cx.pointer_position() else {
                    return;
                };
                let available = available_axis(&context);
                if available <= 0.0 {
                    return;
                }
                let start_sizes = current_sizes(&context);
                if left_index + 1 >= start_sizes.len() {
                    return;
                }
                context.drag.set(Some(DragState {
                    handle_slot: slot,
                    left_index,
                    start_axis: pointer_axis(&context, position),
                    start_sizes,
                    available,
                }));
                cx.capture_pointer();
                cx.stop_propagation();
            }
        })
        .on(Event::Move, {
            let context = context.clone();
            move |cx: &mut EventCtx<'_>| {
                let Some(drag) = context.drag.get() else {
                    return;
                };
                if drag.handle_slot != slot {
                    return;
                }
                let Some(position) = cx.pointer_position() else {
                    return;
                };
                let panels = sorted_panels(&context);
                if panels.len() != drag.start_sizes.len() || drag.left_index + 1 >= panels.len() {
                    context.drag.set(None);
                    cx.release_pointer();
                    return;
                }
                let axis = pointer_axis(&context, position);
                let delta = (axis - drag.start_axis) / drag.available * 100.0;
                let target_left = drag.start_sizes[drag.left_index] + delta;
                let next = resize_pair(&drag.start_sizes, &panels, drag.left_index, target_left);
                write_sizes(&context, next);
                cx.stop_propagation();
            }
        })
        .on(Event::Release, {
            let context = context.clone();
            move |cx: &mut EventCtx<'_>| {
                if context
                    .drag
                    .get()
                    .is_some_and(|drag| drag.handle_slot == slot)
                {
                    context.drag.set(None);
                    cx.release_pointer();
                    cx.stop_propagation();
                }
            }
        })
        .on(Event::KeyDown, {
            let context = context.clone();
            move |cx: &mut EventCtx<'_>| {
                let InputEvent::Key(key) = cx.input() else {
                    return;
                };
                if key.state != KeyState::Pressed || cx.target() != cx.current_target() {
                    return;
                }
                let Some(left_index) = handle_left_index(&context, slot) else {
                    return;
                };
                let panels = sorted_panels(&context);
                let sizes = current_sizes(&context);
                let Some((min_allowed, max_allowed, total)) =
                    pair_bounds(&sizes, &panels, left_index)
                else {
                    return;
                };
                let step = 1.0;
                let left = sizes[left_index];
                let target_left = match &key.key {
                    Key::Named(NamedKey::ArrowLeft) => Some(left - step),
                    Key::Named(NamedKey::ArrowRight) => Some(left + step),
                    Key::Named(NamedKey::ArrowUp) => match orientation {
                        Orientation::Horizontal => Some(left + step),
                        Orientation::Vertical => Some(left - step),
                    },
                    Key::Named(NamedKey::ArrowDown) => match orientation {
                        Orientation::Horizontal => Some(left - step),
                        Orientation::Vertical => Some(left + step),
                    },
                    Key::Named(NamedKey::Home) => Some(min_allowed),
                    Key::Named(NamedKey::End) => Some(max_allowed),
                    Key::Named(NamedKey::Enter) => {
                        let left_panel = &panels[left_index];
                        let right_panel = &panels[left_index + 1];
                        let next = if left_panel.collapsible {
                            let collapsed = sanitize(left_panel.collapsed_size);
                            if sizes[left_index] <= collapsed + 0.005 {
                                let restore = restore_size(&context, left_panel, total);
                                Some(resize_pair(&sizes, &panels, left_index, restore))
                            } else {
                                Some(resize_pair(&sizes, &panels, left_index, collapsed))
                            }
                        } else if right_panel.collapsible {
                            let collapsed = sanitize(right_panel.collapsed_size);
                            if sizes[left_index + 1] <= collapsed + 0.005 {
                                let restore = restore_size(&context, right_panel, total);
                                Some(resize_pair(&sizes, &panels, left_index, total - restore))
                            } else {
                                Some(resize_pair(&sizes, &panels, left_index, total - collapsed))
                            }
                        } else {
                            None
                        };
                        if let Some(next) = next {
                            cx.prevent_default();
                            write_sizes(&context, next);
                            cx.stop_propagation();
                            return;
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(mut target_left) = target_left {
                    if target_left > left {
                        let left_panel = &panels[left_index];
                        if left_panel.collapsible
                            && left <= sanitize(left_panel.collapsed_size) + 0.005
                        {
                            target_left = target_left.max(sanitize(left_panel.min_size));
                        }
                    } else if target_left < left {
                        let right_panel = &panels[left_index + 1];
                        let right_size = sizes[left_index + 1];
                        if right_panel.collapsible
                            && right_size <= sanitize(right_panel.collapsed_size) + 0.005
                        {
                            target_left = target_left.min(total - sanitize(right_panel.min_size));
                        }
                    }
                    cx.prevent_default();
                    let next = resize_pair(&sizes, &panels, left_index, target_left);
                    write_sizes(&context, next);
                    cx.stop_propagation();
                }
            }
        })
        .on(Event::Change, {
            let context = context.clone();
            move |cx: &mut EventCtx<'_>| {
                let InputEvent::Access(access) = cx.input() else {
                    return;
                };
                let rui::AccessAction::SetNumericValue(target) = &access.action else {
                    return;
                };
                if cx.target() != cx.current_target() {
                    return;
                }
                let Some(left_index) = handle_left_index(&context, slot) else {
                    return;
                };
                let panels = sorted_panels(&context);
                let sizes = current_sizes(&context);
                let next = resize_pair(&sizes, &panels, left_index, *target);
                write_sizes(&context, next);
            }
        });
    if with_handle {
        handle = handle.child(view! {
            <div class={grip_class}>
                <svg src={rui::icons::GRIP_VERTICAL.svg()} class="size-2.5" />
            </div>
        });
    }
    handle.child(children)
}

/// A horizontal split layout with a grip on the handle.
#[story]
pub fn default() -> impl View {
    let sizes = signal(vec![35.0, 65.0]);
    view! {
        <div class="h-72 w-full overflow-hidden rounded-lg border border-border bg-background text-foreground">
            <ResizablePanelGroup
                label="Editor and preview"
                sizes={sizes}
                on_sizes_change={move |next: Vec<f64>| sizes.set(next)}
            >
                <ResizablePanel default_size=35.0 min_size=15.0>
                    <div class="flex h-full items-center justify-center bg-muted/30 text-sm">
                        {move || format!("Sidebar {:.0}%", sizes.get().first().copied().unwrap_or(0.0))}
                    </div>
                </ResizablePanel>
                <ResizableHandle with_handle=true label="Resize sidebar" />
                <ResizablePanel default_size=65.0 min_size=20.0>
                    <div class="flex h-full items-center justify-center p-4 text-sm">
                        "Preview"
                    </div>
                </ResizablePanel>
            </ResizablePanelGroup>
        </div>
    }
}

/// A vertical group next to a nested horizontal group, with a collapsible panel.
#[story]
pub fn nested_and_collapsible() -> impl View {
    let outer = signal(vec![30.0, 70.0]);
    view! {
        <div class="h-72 w-full overflow-hidden rounded-lg border border-border bg-background text-foreground">
            <ResizablePanelGroup
                orientation={Orientation::Vertical}
                sizes={outer}
                on_sizes_change={move |next: Vec<f64>| outer.set(next)}
            >
                <ResizablePanel default_size=30.0 min_size=12.0 collapsible=true>
                    <div class="flex h-full items-center justify-center bg-muted/30 text-sm">
                        {move || format!("Header {:.0}%", outer.get().first().copied().unwrap_or(0.0))}
                    </div>
                </ResizablePanel>
                <ResizableHandle label="Resize header" />
                <ResizablePanel default_size=70.0 min_size=25.0>
                    <ResizablePanelGroup label="Columns">
                        <ResizablePanel default_size=50.0 min_size=20.0>
                            <div class="flex h-full items-center justify-center text-sm">"Left"</div>
                        </ResizablePanel>
                        <ResizableHandle with_handle=true label="Resize columns" />
                        <ResizablePanel default_size=50.0 min_size=20.0>
                            <div class="flex h-full items-center justify-center text-sm">"Right"</div>
                        </ResizablePanel>
                    </ResizablePanelGroup>
                </ResizablePanel>
            </ResizablePanelGroup>
        </div>
    }
}
```
::

## Installation

:cli-command{command="add resizable"}

## Ownership

Copies the component source to `src/ui/resizable.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot resizable --story default`
- `nested_and_collapsible` — `cargo rui screenshot resizable --story nested_and_collapsible`
