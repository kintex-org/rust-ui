//! Registry items, included from their sources as `cargo rui add` would copy
//! them.

#![allow(dead_code)]

macro_rules! registry_item {
    ($module:ident, $file:literal) => {
        /// Included verbatim from the registry.
        pub(crate) mod $module {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../registry/items/",
                $file
            ));
        }
    };
}

registry_item!(alert_dialog, "alert-dialog.rs");
registry_item!(checkbox, "checkbox.rs");
registry_item!(collapsible, "collapsible.rs");
registry_item!(command, "command.rs");
registry_item!(context_menu, "context-menu.rs");
registry_item!(dialog, "dialog.rs");
registry_item!(dropdown_menu, "dropdown-menu.rs");
registry_item!(empty, "empty.rs");
registry_item!(input, "input.rs");
registry_item!(kbd, "kbd.rs");
registry_item!(resizable, "resizable.rs");
registry_item!(separator, "separator.rs");
registry_item!(sidebar, "sidebar.rs");
registry_item!(skeleton, "skeleton.rs");
registry_item!(spinner, "spinner.rs");
registry_item!(textarea, "textarea.rs");
registry_item!(toast, "toast.rs");
registry_item!(tooltip, "tooltip.rs");
