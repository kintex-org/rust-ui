//! The reference registry from `registry/`, embedded at compile time.
//!
//! `include_str!` paths are tracked by the compiler, so editing a file under
//! `registry/` rebuilds this crate. A test in `tests/cli.rs` compares the
//! embedded index with the on-disk `registry/` folder to catch drift.

/// One embedded file of a registry item.
pub(crate) struct EmbeddedFile {
    /// Path as referenced by the item document.
    pub(crate) path: &'static str,
    /// File content.
    pub(crate) content: &'static str,
}

/// One embedded registry item.
pub(crate) struct EmbeddedItem {
    /// Item document path as listed in the index.
    pub(crate) item_path: &'static str,
    /// Raw item document JSON.
    pub(crate) json: &'static str,
    /// Files the item document references by path.
    pub(crate) files: &'static [EmbeddedFile],
}

/// Raw `registry/index.json`.
pub(crate) const INDEX_JSON: &str = include_str!("../../../../registry/index.json");

/// Raw `registry/registry-item.schema.json`, copied by `registry build`.
pub(crate) const SCHEMA_JSON: &str = include_str!("../../../../registry/registry-item.schema.json");

/// All embedded items, in index order.
pub(crate) const ITEMS: &[EmbeddedItem] = &[
    EmbeddedItem {
        item_path: "items/button.json",
        json: include_str!("../../../../registry/items/button.json"),
        files: &[EmbeddedFile {
            path: "button.rs",
            content: include_str!("../../../../registry/items/button.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/badge.json",
        json: include_str!("../../../../registry/items/badge.json"),
        files: &[EmbeddedFile {
            path: "badge.rs",
            content: include_str!("../../../../registry/items/badge.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/card.json",
        json: include_str!("../../../../registry/items/card.json"),
        files: &[EmbeddedFile {
            path: "card.rs",
            content: include_str!("../../../../registry/items/card.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/label.json",
        json: include_str!("../../../../registry/items/label.json"),
        files: &[EmbeddedFile {
            path: "label.rs",
            content: include_str!("../../../../registry/items/label.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/separator.json",
        json: include_str!("../../../../registry/items/separator.json"),
        files: &[EmbeddedFile {
            path: "separator.rs",
            content: include_str!("../../../../registry/items/separator.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/input.json",
        json: include_str!("../../../../registry/items/input.json"),
        files: &[EmbeddedFile {
            path: "input.rs",
            content: include_str!("../../../../registry/items/input.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/textarea.json",
        json: include_str!("../../../../registry/items/textarea.json"),
        files: &[EmbeddedFile {
            path: "textarea.rs",
            content: include_str!("../../../../registry/items/textarea.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/checkbox.json",
        json: include_str!("../../../../registry/items/checkbox.json"),
        files: &[EmbeddedFile {
            path: "checkbox.rs",
            content: include_str!("../../../../registry/items/checkbox.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/radio-group.json",
        json: include_str!("../../../../registry/items/radio-group.json"),
        files: &[EmbeddedFile {
            path: "radio-group.rs",
            content: include_str!("../../../../registry/items/radio-group.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/switch.json",
        json: include_str!("../../../../registry/items/switch.json"),
        files: &[EmbeddedFile {
            path: "switch.rs",
            content: include_str!("../../../../registry/items/switch.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/slider.json",
        json: include_str!("../../../../registry/items/slider.json"),
        files: &[EmbeddedFile {
            path: "slider.rs",
            content: include_str!("../../../../registry/items/slider.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/tabs.json",
        json: include_str!("../../../../registry/items/tabs.json"),
        files: &[EmbeddedFile {
            path: "tabs.rs",
            content: include_str!("../../../../registry/items/tabs.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/scroll-area.json",
        json: include_str!("../../../../registry/items/scroll-area.json"),
        files: &[EmbeddedFile {
            path: "scroll-area.rs",
            content: include_str!("../../../../registry/items/scroll-area.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/settings-page.json",
        json: include_str!("../../../../registry/items/settings-page.json"),
        files: &[EmbeddedFile {
            path: "settings-page.rs",
            content: include_str!("../../../../registry/items/settings-page.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/dialog.json",
        json: include_str!("../../../../registry/items/dialog.json"),
        files: &[EmbeddedFile {
            path: "dialog.rs",
            content: include_str!("../../../../registry/items/dialog.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/alert-dialog.json",
        json: include_str!("../../../../registry/items/alert-dialog.json"),
        files: &[EmbeddedFile {
            path: "alert-dialog.rs",
            content: include_str!("../../../../registry/items/alert-dialog.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/popover.json",
        json: include_str!("../../../../registry/items/popover.json"),
        files: &[EmbeddedFile {
            path: "popover.rs",
            content: include_str!("../../../../registry/items/popover.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/dropdown-menu.json",
        json: include_str!("../../../../registry/items/dropdown-menu.json"),
        files: &[EmbeddedFile {
            path: "dropdown-menu.rs",
            content: include_str!("../../../../registry/items/dropdown-menu.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/context-menu.json",
        json: include_str!("../../../../registry/items/context-menu.json"),
        files: &[EmbeddedFile {
            path: "context-menu.rs",
            content: include_str!("../../../../registry/items/context-menu.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/select.json",
        json: include_str!("../../../../registry/items/select.json"),
        files: &[EmbeddedFile {
            path: "select.rs",
            content: include_str!("../../../../registry/items/select.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/combobox.json",
        json: include_str!("../../../../registry/items/combobox.json"),
        files: &[EmbeddedFile {
            path: "combobox.rs",
            content: include_str!("../../../../registry/items/combobox.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/tooltip.json",
        json: include_str!("../../../../registry/items/tooltip.json"),
        files: &[EmbeddedFile {
            path: "tooltip.rs",
            content: include_str!("../../../../registry/items/tooltip.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/toast.json",
        json: include_str!("../../../../registry/items/toast.json"),
        files: &[EmbeddedFile {
            path: "toast.rs",
            content: include_str!("../../../../registry/items/toast.rs"),
        }],
    },
    EmbeddedItem {
        item_path: "items/app-shell.json",
        json: include_str!("../../../../registry/items/app-shell.json"),
        files: &[EmbeddedFile {
            path: "app-shell.rs",
            content: include_str!("../../../../registry/items/app-shell.rs"),
        }],
    },
];

/// Finds an embedded item by its index path.
pub(crate) fn item(item_path: &str) -> Option<&'static EmbeddedItem> {
    ITEMS.iter().find(|item| item.item_path == item_path)
}
