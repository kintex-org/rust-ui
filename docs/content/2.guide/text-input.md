---
title: "Text input"
order: 6
---

# Text input

The primitives `TextInput` (single-line) and `TextArea` (multi-line) come
from `rui::primitives::text_input` or `rui::primitives::text_area`. They
provide cursor, selection, undo/redo with typing groups, clipboard, IME
(preedit with underline, commit, cancel) and platform-usual keyboard
commands. The fields render and edit via a `TextEditor` from the editor
factory of the tree; `App` and `HeadlessApp` install it automatically.
Without a factory (only with a bare `UiTree`) the field remains a static,
read-only representation of the value.

## Props

Both builders and `view!` tags support the same props:

- `value`: controlled value as `IntoProp<String>` (value, `Signal`,
  `Memo`, `Prop`, closure). External changes replace the editor content.
- `default_value`: initial value for uncontrolled use.
- `placeholder`: placeholder on an empty field.
- `disabled`, `readonly`: deactivated or focusable, but not editable.
- `max_length`: character limit on grapheme cluster boundaries.
- `on_change`: callback with the new text after every change.
- `on_submit`: callback; on `TextInput` Enter triggers it, on `TextArea`
  Ctrl+Enter (Cmd+Enter on macOS).
- `on_key`: sees every key before the field; `true` means handled and skips
  the field and its default.
- `on_paste`: sees pasted text, images, and files; `true` means handled.
- `handle`: a `TextFieldHandle` to read and edit the field from outside.
- `platform`: `TextPlatform` (`MacOs`, `Linux`, `Windows`, ...) for
  keyboard shortcuts; default is the target platform.
- `class`, `label`, `test_id`, `node_ref`.

Only `TextInput` additionally: `invalid` sets `aria-invalid` and
`data-invalid`; `password(true)` obscures the display (buffer and
`text`/`set_text` remain plain text, preedit is obscured as well).

Only `TextArea` additionally: `submit_on_enter(true)` makes Enter submit and
Shift+Enter insert the line break. The Enter that confirms an IME composition
never submits.

`TextArea` grows with the content, provided no class fixes the height;
with fixed height it scrolls to keep the caret visible. Up/Down move
between lines.

## Controlled or uncontrolled

For a controlled field you bind `value` to a signal and write back in the
`on:change` handler. For uncontrolled fields you set `default_value` and
read the value via `on_change`. An unchanged value does not trigger
`on_change`.

```rust
use rui::prelude::*;
use rui::primitives::text_area::{TextArea, TextAreaProps};
use rui::primitives::text_input::{TextInput, TextInputProps};

fn main() {
    let value = signal(String::new());
    let sink = value;
    let mut tree = UiTree::new();
    let root = tree.mount_view(view! {
        <div class="flex w-72 flex-col gap-3">
            <TextInput
                label="Email"
                placeholder="name@example.com"
                value={value}
                on:change={move |text: String| sink.set(text)}
                class="h-9 rounded-md border border-input bg-background px-3 text-sm text-foreground"
            />
            <TextArea
                label="Note"
                default_value={String::from("Line 1\nLine 2")}
                readonly={true}
                class="rounded-md border border-input bg-background p-2 text-sm text-foreground"
            />
        </div>
    });
    assert!(tree.node(root).is_some());
}
```

## Chat composers: keys, caret, and paste

A `TextFieldHandle` reads the text, the selection, and the caret position in
window coordinates, and edits the field the way typing does: with undo,
`max_length`, and `on_change`. Offsets are UTF-8 bytes. Reads inside an effect
or a reactive closure run again when the text or the caret changes, so a menu
can follow the caret.

```rust
use rui::prelude::*;
use rui::primitives::text_area::{PasteContent, TextArea, TextAreaProps, TextFieldHandle};

fn main() {
    let field = TextFieldHandle::new();
    let draft = signal(String::new());
    let attached = signal(0_usize);
    let area = TextArea(
        TextAreaProps::builder()
            .label("Message")
            .value(draft)
            .on_change(move |text: String| draft.set(text))
            .submit_on_enter(true)
            .on_submit(move || draft.set(String::new()))
            .handle(field.clone())
            .on_paste(move |content: &PasteContent| {
                let count = content.files.len() + usize::from(content.image.is_some());
                attached.update(|total| *total += count);
                count > 0
            })
            .build(),
    );
    let mut tree = UiTree::new();
    tree.mount_view(area);
    assert_eq!(field.selection().focus, 0);
}
```

When files are copied, `PasteContent::image` stays empty, because some systems
add a file icon as an image. The
[Textarea](/components/textarea) page has a composer with a slash menu that
uses `on_key`, `caret_rect`, and `replace_range`.

## Typing and checking in the headless app

For real input you need `App` or `HeadlessApp`. The role is
`AccessRole::TextInput` or `MultilineTextInput`; the current value is in
the `value` field of the element:

```rust,no_run
use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::test::{HeadlessApp, Query};

fn main() -> Result<(), rui::test::TestError> {
    let mut app = HeadlessApp::new(Size::new(320.0, 120.0), 1.0, view! {
        <TextInput
            test_id="email"
            label="Email"
            placeholder="name@example.com"
            class="h-9 w-64 rounded-md border border-input bg-background px-3 text-sm"
        />
    })?;
    app.click(Query::by_test_id("email"))?;
    app.type_text("ada@example.com")?;
    let field = app.query_one(&Query::by_test_id("email"))?;
    assert_eq!(field.value.as_deref(), Some("ada@example.com"));
    Ok(())
}
```

The example needs a wgpu adapter; in tests you skip it without adapter,
as described under [Testing](/guide/testing). Further details on the
primitives are in [primitives](/reference/primitives).
