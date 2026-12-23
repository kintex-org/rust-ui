//! The registry components the window copies, included as they are.
#![allow(dead_code, unused_imports)] // not every variant of an item is used

macro_rules! registry_item {
    ($module:ident, $file:literal) => {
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
registry_item!(button, "button.rs");
registry_item!(context_menu, "context-menu.rs");
registry_item!(empty, "empty.rs");
registry_item!(input, "input.rs");
registry_item!(input_group, "input-group.rs");
registry_item!(kbd, "kbd.rs");
registry_item!(resizable, "resizable.rs");
registry_item!(select, "select.rs");
registry_item!(sheet, "sheet.rs");
registry_item!(spinner, "spinner.rs");
registry_item!(textarea, "textarea.rs");
registry_item!(toast, "toast.rs");
registry_item!(toggle, "toggle.rs");
