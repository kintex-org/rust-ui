//! Components from the registry, included verbatim. They refer to each other
//! through `super::`, so they are siblings here.

// The app uses a part of each component.
#![allow(dead_code, unused_imports)]

macro_rules! registry_item {
    ($module:ident, $file:literal) => {
        /// Included verbatim from the registry.
        pub(super) mod $module {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../registry/items/",
                $file
            ));
        }
    };
}

registry_item!(alert_dialog, "alert-dialog.rs");
registry_item!(button, "button.rs");
registry_item!(code_block, "code-block.rs");
registry_item!(collapsible, "collapsible.rs");
registry_item!(command, "command.rs");
registry_item!(context_menu, "context-menu.rs");
registry_item!(dialog, "dialog.rs");
registry_item!(empty, "empty.rs");
registry_item!(input, "input.rs");
registry_item!(kbd, "kbd.rs");
registry_item!(markdown, "markdown.rs");
registry_item!(popover, "popover.rs");
registry_item!(resizable, "resizable.rs");
registry_item!(separator, "separator.rs");
registry_item!(sidebar, "sidebar.rs");
registry_item!(skeleton, "skeleton.rs");
registry_item!(spinner, "spinner.rs");
registry_item!(table, "table.rs");
registry_item!(tabs, "tabs.rs");
registry_item!(toast, "toast.rs");
registry_item!(tooltip, "tooltip.rs");
