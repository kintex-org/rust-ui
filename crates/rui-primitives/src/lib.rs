//! Headless, accessible primitives for rust-ui.
//!
//! Primitives supply behavior, state, and accessibility, but no visual styling.
//! Registry components copy into the app and depend on this crate. Every
//! primitive follows the same rules: composed parts (`Root`, `Trigger`, …),
//! state controlled from outside or uncontrolled, `data-*` attributes for
//! styling, `as_child` composition, WAI-ARIA roles and keyboard models, and
//! tests for both.
//!
//! # Macro path alias
//!
//! Macro expansions always emit paths under `::rui::__rt::…`. Since this crate
//! depends on `rui-core` instead of the `rui` facade, it aliases the core crate:
//!
//! ```rust
//! extern crate rui_core as rui;
//!
//! let _root = ::rui::__rt::view::div();
//! ```
//!
//! # Status
//!
//! Implemented: `pressable`, `checkbox`, `switch`, `radio_group`, `slider`,
//! `tabs`, `menu`, `context_menu`, `select`, `combobox`, the overlay primitives
//! `dialog`, `alert_dialog`, `popover`, `tooltip`, and `toast`, and the shared
//! `roving` navigation (M3), plus `collapsible`, `toggle`, `toggle_group`,
//! `field`, and `input_group`. The remaining modules are placeholders for later
//! milestones.

#[allow(unused_extern_crates)]
// kept for macro expansions in primitive modules; exercised by tests today
extern crate rui_core as rui;

// Internal helpers shared by the primitive modules (controllable state and
// the own-element/`as_child` part root). Not a primitive itself.
mod shared;

/// Pressable: role `button`, Enter and Space, base for everything clickable.
pub mod pressable;

/// Dialog: role `dialog`, Escape and held focus, modal with scroll lock.
pub mod dialog;

/// AlertDialog: role `alertdialog`, Escape and held focus, modal with scroll lock.
pub mod alert_dialog;

/// Popover: role `dialog` (non-modal), Escape, positioned at its anchor.
pub mod popover;

/// Tooltip: role `tooltip`, focus and Escape, shared delay for groups.
pub mod tooltip;

/// Menu: roles `menu` and `menuitem`, arrow keys, typeahead, and submenus.
pub mod menu;

/// ContextMenu: roles `menu` and `menuitem`, opened by right click or long press.
pub mod context_menu;

/// Select: roles `combobox` and `listbox`, arrow keys and typeahead, aligned to the selected item.
pub mod select;

/// Combobox: role `combobox`, typing filters, supports asynchronous results.
pub mod combobox;

/// Command: searchable list of actions with ranked filtering and keyboard navigation.
pub mod command;

/// Tabs: roles `tablist` and `tab`, arrow keys, manual or automatic activation.
pub mod tabs;

/// Checkbox: role `checkbox`, Space toggles, supports the mixed state.
pub mod checkbox;

/// Switch: role `switch`, Space toggles.
pub mod switch;

/// RadioGroup: role `radiogroup`, arrow keys move and select.
pub mod radio_group;

/// Slider: role `slider`, arrow keys plus Home and End, supports a two-thumb range.
pub mod slider;

/// ScrollArea: no role, custom scrollbars and platform-typical scrolling.
pub mod scroll_area;

/// Toast: roles `status` and `alert`, queue with automatic dismissal.
pub mod toast;

/// Collapsible: role `button` on the trigger, shows and hides a section.
pub mod collapsible;

/// Toggle: role `button` with a pressed state, Enter and Space toggle.
pub mod toggle;

/// ToggleGroup: role `group`, arrow keys move, single or multiple selection.
pub mod toggle_group;

/// Field: connects a control with its label, description, and error.
pub mod field;

/// InputGroup: role `group`, a text field with addons that focus it.
pub mod input_group;

/// TextInput: single-line text field with cursor, selection, undo, and IME.
pub mod text_input;

/// TextArea: multi-line text field with cursor, selection, undo, and IME.
pub mod text_area;

/// Shared editing core of the text field primitives.
mod text_field;

/// Dismissable layers: outside click and Escape dismissal.
pub mod dismissable;

/// Focus scope: trapping and restoring keyboard focus.
pub mod focus_scope;

/// Popper: anchored positioning for floating content.
pub mod popper;

/// Roving tabindex for composite widgets.
pub mod roving;

/// Virtual list: windowed rendering of long lists.
pub mod virtual_list;

#[cfg(test)]
mod tests {
    #[test]
    fn macro_paths_resolve_through_core_alias() {
        let _root = ::rui::__rt::view::div();
        let _text = ::rui::__rt::view::text("hello");
        let _label = ::rui::__rt::signal(0_u32);
    }
}
