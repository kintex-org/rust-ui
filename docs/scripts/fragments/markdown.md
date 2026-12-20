## Features

`cargo rui add markdown` copies the component and its registry dependencies
`code-block` and `table`, and adds the facade features `markdown`, `code`,
`code-all` and `icons` to `Cargo.toml`. The parser and owned document model
live in `rui::markdown`; the copied component renders:
headings, paragraphs, ordered/unordered and nested lists, task lists, block
quotes, tables with column alignment, thematic breaks, fenced and indented
code blocks, strong/emphasis/strikethrough/inline code, links, images,
soft/hard breaks, bare `http(s)` autolinks and raw HTML as literal text.
Nesting in both blocks and inlines is capped at depth 32 by `rui::markdown`,
so deeply nested input cannot overflow the stack.

Fenced and indented code blocks are rendered with the `CodeBlock` item, so
they keep the syntax highlighting, copy button, line numbers and off-thread
worker of that item (including its `code-*` tokens). Tables use the `Table`
item with a shared equal-column grid template and alignment classes on header
and body cells. Text is selectable through `select-text`; dragging across
rendered blocks and copying gives readable text without Markdown markers.

## Streaming

`source` is a reactive `Prop<String>`. While `streaming` is true (the default)
the component keeps one `rui::markdown::MarkdownStream` and appends only the
new prefix; a source that is not a prefix resets with `set_source`. The stream
parser keeps finished blocks and reparses only the trailing open block, hides
unfinished syntax (open emphasis markers, half links, partial fences, unclosed
task markers or table delimiters) and keeps the displayed text stable. Set
`streaming` to false when the answer is complete: `finish()` turns repair off
and the result equals a full parse of the source.

Top-level blocks are keyed by `BlockId` with a revision, so an unchanged
block keeps its node while changed content is updated in place. Top-level code
blocks keep their `CodeBlock` node and receive a reactive source and language,
so their line list updates incrementally while a fence streams. The engine has
no block-local layout or paint invalidation: a changed block marks its
ancestors and the root dirty, the frame runs the layout engine and rebuilds the
scene for the document, but unchanged blocks keep their nodes and cached text
layouts and are not reshaped. The fixture test
`registry_markdown_streaming_reshapes_only_the_changed_block` checks that only
the changed paragraph is shaped after an append.

## Links, tasks and images

The component never opens a link, fetches a URL or toggles application state.
Links have the `link` role, are tabbable and activate with a click or Enter;
`on_link` receives the target exactly as written in the source (including
`javascript:` or missing schemes), and the target is exposed as the element's
`href` attribute for inspection. Task checkboxes are controlled by the parsed
model and call `on_task_toggle` with `(index, checked)`, where `index` is the
zero-based task index in document order and `checked` is the requested new
state. The application updates its source to reflect the change. The mapping
from a task marker to its current document index is rebuilt on every parse; a
stale checkbox node whose marker is no longer in the current model is a safe
no-op and never reports another task's index.

Images never load on their own: an inline image shows its alt text (or target
if the alt is empty) as muted placeholder text and never creates an image
request. An application can optionally supply a path or inline SVG per image
target through the reactive `images` map; only those supplied sources are drawn
with the existing image view. In paragraphs and list items, supplied images
inside strong, emphasis, strikethrough or link spans are rendered as block
image segments, splitting the surrounding text into its own rich-text
paragraph; images in headings and table cells remain alt text because those
parts are single rich-text containers. `MarkdownImage` is the public image part
that implements the supplied-source-or-alt fallback behavior.

## Parts

Every public part takes a reactive `class` merged over its base style so a
project can restyle that block type or use the part directly:

- `Markdown` — root document and reactive source, streaming flag, images map
  and callbacks.
- `MarkdownHeading` — heading with role `heading` and `aria-level`.
- `MarkdownParagraph` — rich-text paragraph.
- `MarkdownList` — list container with role `list` (`data-ordered` and
  `data-tight` expose the list shape); task list items use the checkbox
  primitive with role `checkbox`.
- `MarkdownQuote` — quoted block stack.
- `MarkdownTable` — `Table` wrapper taking the column count.
- `MarkdownCodeBlock` — `CodeBlock` wrapper with reactive source and language.
- `MarkdownRule` — thematic break with role `separator`.
- `MarkdownLink` — link with `link` role, keyboard activation and `on_link`.
- `MarkdownImage` — app-supplied image source or alt fallback.

The component adds no own theme tokens; it uses the existing semantic tokens
of the init template, the table item and the code block item. The `#[story]`
entries cover a representative document (`default`), every major block type
(`blocks`), application-owned link/task callbacks (`callbacks`) and chunked
append/finish/reset streaming (`streaming`).
