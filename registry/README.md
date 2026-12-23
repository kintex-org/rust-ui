# Reference Registry

This folder contains the reference components and blocks that `cargo rui add`
copies into the project. The CLI generates its embedded copy from this folder
at build time (`cli/cargo-rui/build.rs`); a test compares the embedded table
with the on-disk index, item documents and files so they do not drift apart.
The GitHub releases
additionally contain a hostable registry directory built with
`cargo rui registry build` as `rust-ui-registry-<version>.tar.gz`.

## Contents (v0.1)

- **Components:** shadcn/ui-styled components such as Button, Badge, Card,
  Input, Select, Dialog, Toast and ScrollArea (`registry/index.json` lists
  every item). All components follow the shadcn/ui base design (zinc tokens in
  light and dark, fine borders, subtle shadows, focus rings and
  `cursor-pointer`) and build on the headless primitives; the overlay
  components bring their layers via the primitives' own overlay layer. Each
  file is copied into the project via `cargo rui add <name>`
  (`src/ui/<name>.rs`), so users can freely edit design, variants and
  behavior.
- **Blocks:** settings page (`settings-page`) with tabs (General,
  Notifications, Account), cards with title and description, labeled input
  fields including error text, switches with label and Save/Cancel at page
  level. The block pulls in Button, Card, Input, Switch and Tabs via
  `registry_dependencies`. The app shell (`app-shell`) composes Button,
  Dialog, DropdownMenu, Input, Select, Toast and Tooltip into an app layout
  with sidebar (workspace select, navigation), header (help tooltip, user
  menu), content area and a "New project" dialog whose creation triggers a
  toast; the state is held in signals.

## Format

Each component exists as a registry item modeled on shadcn
(`registry-item.json`): `name`, `type`, `description`, `version`, `crates`,
`features`, `registry_dependencies`, `files` (with `path`, `target`,
optional inline `content`), `tokens` (light/dark) and `categories`. The
binding schema lives
in `registry-item.schema.json`; `cargo rui registry build <dir>` validates
against it and produces a hostable registry directory with inline contents.

- `index.json` lists all items (`schema: 1`, entries with `name`, `type`,
  `description`, `version`, `categories`, `item`).
- Item names are kebab-case (`settings-page`); the file stems under `items/`
  match the item name as with all entries, while the `target` is the
  snake_case module path (`src/ui/settings_page.rs`), because the copied file
  becomes a Rust module.
- Component files are copied Rust source code; `cargo rui add` prepends a
  header comment with origin, version and SHA-256 and stores the original
  under `.rui/original/` in the project.
- `cargo rui init` creates `src/ui/mod.rs` next to `src/ui/`, and
  `cargo rui add` adds the missing `pub mod <name>;` line for each copied
  `.rs` file in the `mod.rs` of its directory (existing lines — including a
  private `mod <name>;` — remain untouched; if the file is missing, `add`
  starts from the init template). Copied components thus compile without
  manual module wiring; only including `mod ui;` in the crate root remains
  the project's task.
- `target` is relative to the component directory (`[ui] dir` from
  `rui.toml`); a leading `src/ui/` is stripped beforehand. Target paths must
  stay within the component directory and the project (also via symlinks,
  RUI0042); absolute paths, `..`, drive letters, backslashes and control
  characters are rejected.
- `crates` names Cargo dependencies as `name` or `name@version`. The version
  must be a strict version requirement (optional `^`/`~`/`=`/`>`/`>=`/`<`/`<=`,
  one to three numeric components, optional `-pre`/`+build`); anything else is
  rejected with RUI0005 so that no TOML syntax can be smuggled in. Only the
  fixed list of rui workspace crates is entered automatically (`rui`,
  `rui-core`, `rui-style`, `rui-macros`, `rui-layout`, `rui-text`,
  `rui-render`, `rui-platform`, `rui-primitives`, `rui-inspect`, `rui-test`);
  everything else fails with RUI0013 — a `rui-*` prefix alone is not
  sufficient because the crates are unpublished.
- `features` lists facade features the item needs. The allow-list is fixed in
  `cli/cargo-rui/src/project.rs` (`icons`, `code`, `code-all`, `markdown`); unknown
  features fail with RUI0013. `cargo rui add` enables missing features on the
  existing `rui` dependency in `Cargo.toml` for `rui = "x"`, inline tables
  and `[dependencies.rui]`, preserving everything else and never duplicating
  entries. When the dependency form cannot be edited safely (for example
  `workspace = true`), `Cargo.toml` is left untouched and the exact line to
  add is printed. `cargo rui registry build` validates the field and keeps it
  in the built item documents.
- Token names in `tokens` use only letters, digits, `-` and `_` (RUI0011) so
  they can be written unquoted in `theme.toml`. `cargo rui add` adds missing
  tokens both in `[color]` (light) and in `[color.dark]` (dark);
  `cargo rui init` provides the complete shadcn/ui zinc base palette
  including `secondary`, `secondary-foreground` and `accent-foreground`.
  Card and AppShell add `card`, `card-foreground` and `muted-foreground` when
  needed, Button, Badge and Input `destructive` (Button and Badge also
  `secondary`/`secondary-foreground`), Tabs `muted-foreground` and the
  settings-page block `destructive-text` — with the same values as
  `destructive`, so the error text can be adjusted separately. Code Block adds
  the 22 `code-*` token colors in light and dark. Dialog and
  AlertDialog bring `overlay` (darkening, no text token) and
  `muted-foreground`, Popover, DropdownMenu, ContextMenu, Select, Combobox and
  Command `popover`, `popover-foreground` and `muted-foreground`, Toast
  `popover`, `popover-foreground` and `muted-foreground`, Sheet `overlay` and
  `muted-foreground`, Table `muted-foreground`, Sidebar the eight `sidebar*`
  tokens (`sidebar`, `sidebar-foreground`, `sidebar-primary`,
  `sidebar-primary-foreground`, `sidebar-accent`,
  `sidebar-accent-foreground`, `sidebar-border`, `sidebar-ring`) in their zinc
  light and dark values; Tooltip and Resizable use the init tokens and bring
  no own tokens.
- **Contrast of the token pairs** (by WCAG relative luminance; measured in
  the fixture tests `registry_overlay_text_meets_contrast_in_light_and_dark`,
  `registry_command_text_meets_contrast_in_light_and_dark` and
  `registry_contrast_for_button_variants_tabs_and_placeholder`, which fail
  below 4.5:1; all foreground/background pairs from light and dark meet
  WCAG AA ≥ 4.5:1). `overlay` is a darkening without text
  (`oklch(0 0 0 / 0.5)` in both themes) and therefore is not subject to a
  text contrast check.
- **Origin of the classes:** the classes come from the shadcn/ui sources
  (new-york-v4) and are looked up there when changing a component.
  `cargo rui init` creates the radii of shadcn/ui for this (`[radius]`: 6, 8,
  10 and 14 px). Deviations:
  - Attribute variants are named here `data-[invalid=true]:`,
    `data-[disabled=true]:` and `data-[highlighted=true]:` instead of
    `aria-invalid:`, `data-[disabled]:` and `focus:`.
  - Selectors on children (`[&_svg]:…`, `has-[>svg]:…`) do not exist; icons
    carry their size themselves.
  - `ring-offset-*` colors and dashed borders are missing.
  - Select opens below the trigger (`position="popper"`), not over the
    selected entry, and closes without a fade-out.
  - The toast keeps a close button at the top right, stacks without
    overlapping, and disappears without animation. Its action buttons follow
    the stylesheet of Sonner, with the focus ring of the other components.
  - `DialogBody` has no counterpart among the shadcn/ui parts. It follows the
    "Scrollable Content" example (`-mx-4 overflow-y-auto px-4`), but takes the
    free window height instead of `max-h-[50vh]`, because viewport units do
    not exist, and shows a scrollbar thumb.
  - `motion-reduce:` disables transitions and animations everywhere.
  - Kbd uses `text-foreground/60` on `muted` in the light theme, because
    `muted-foreground` falls below 4.5:1 there. It does not adapt to a
    surrounding tooltip.
  - Progress has an indeterminate state of its own, a segment that travels
    along the track.
  - Alert takes its icon as a prop instead of an `svg` child.
  - Avatar does not clip its content, so the badge stays whole, and uses the
    text color of Kbd for the fallback. A load-state API does not exist:
    `AvatarImage` checks the file header and otherwise keeps the fallback.
    `AvatarGroupCount` has its own `size`.
  - Empty draws a solid line for `class="border"` instead of a dashed one and
    has no `text-balance`.
  - Collapsible opens and closes without a height animation, because the
    engine cannot animate the height, and its trigger has the focus ring of
    the other components.
  - Toggle has no invalid state.
  - Toggle Group takes `multiple` instead of `type`, always uses a list as
    value, and also joins the items of a vertical group.
  - Field sets the smaller gap around checkbox and radio groups through
    `compact`, because it cannot select its children. In a vertical field
    `SelectTrigger` needs `class="w-full"`, and in a horizontal one text fields
    need a width. Descriptions have no `text-balance` and no smaller distance
    as the next-to-last child.
  - In an Input Group a click on an addon also focuses a text area. A `Kbd` in
    an addon needs its radius and margin as a class.
  - Table has no CSS table layout: rows are grids on a shared `columns`
    template, so `Table` takes `columns` and `TableRow` adds `grid`. Child
    selectors for header/body/footer borders (`[&_tr]:border-b`,
    `[&_tr:last-child]:border-0`, `[&>tr]:last:border-b-0`), expanded-row
    highlighting (`has-aria-expanded:`) and checkbox cells
    (`[&:has([role=checkbox])]:pr-0`, `[&>[role=checkbox]]:translate-y-[2px]`)
    do not exist; the last body row keeps its bottom border unless it overrides
    it with `border-b-0`, `TableFooter` provides a context so its rows omit the
    bottom border (with several footer rows every footer row omits it), and
    `selected` drives the selected row state and publishes `aria-selected`
    only when it is provided. `align-middle` and `caption-bottom` are
    unavailable (header cells and rows use `items-center`, the table omits
    `caption-bottom`), the table uses `w-[max-content] min-w-full` so the
    overflow container measures the shared tracks, cells add `min-w-0 truncate`
    instead of widening, and `border-border` and
    `motion-reduce:transition-none` are explicit.
  - Resizable uses `data-[orientation=…]:` instead of `aria-[orientation=…]:`;
    the `after:` hit area becomes an absolute child, and the grip rotates from
    the orientation context instead of a child selector. `cursor-col-resize`
    and `data-[orientation=horizontal]:cursor-row-resize` are added, the grip
    adds `border-border`, and sizing, collapsing, keyboard and pointer behavior
    are implemented here with percentage sizes instead of
    `react-resizable-panels`; sizes survive window resize and are projected to
    finite non-negative values summing to 100. Enter toggles the adjacent
    collapsible panel, and the grip uses `rui::icons::GRIP_VERTICAL`
    (`icons` feature).
  - Sidebar takes the classes and parts from shadcn/ui `sidebar.tsx` in the
    eight `sidebar*` zinc tokens. The mobile sheet is omitted: there is no
    breakpoint hiding and no sheet fallback, so the desktop frame is always
    shown. Widths in pixels live in the provider context instead of
    `--sidebar-width` variables, and width transitions do not run. Because
    `group-data-*`, `peer-data-*`, `has-data-*`, `in-data-*`, `after:*`, child
    selectors, and `aria-disabled:` do not exist, the parts read open state,
    active state, menu-button size, and action presence through context and
    apply reactive classes; the rail line is an absolute child,
    `group-hover:` stands in for `peer-hover:`, text children are wrapped in a
    truncating span, and icons carry `size-4 shrink-0` themselves. `outline`
    uses `ring-1 ring-sidebar-border` with `hover:ring-sidebar-accent` instead
    of the `var(...)` shadow ring, and `tabular-nums` is omitted. Icon mode
    uses `hidden` for labels, badges, sub menus, group labels, actions, and the
    skeleton text instead of `-mt-8 opacity-0` or group selectors, so they leave
    the accessibility tree too; the skeleton icon keeps `shrink-0` at 16 px.
    The menu button text is only visually hidden (1 px absolute clip at opacity
    0), so the children text still names the button in icon mode when no
    `label` or `tooltip` is given; `label` wins, then the tooltip while
    collapsed, and the tooltip is gated to the collapsed state through context.
    `SidebarMenuAction` with `show_on_hover` reveals on `group-hover:`,
    `focus-visible:`, and `data-[state=open]:`, because `group-focus-within`
    does not exist. `SidebarTrigger` is a pressable with the ghost icon-button
    classes and an accessible label instead of a `sr-only` span.
    `SidebarContent` uses `min-h-full` instead of `min-h-svh`, the frame is
    positioned inside its root (not fixed to the viewport) so previews and
    embedded layouts clip it, and the right side mirrors with `order-last` and
    a right container. Offcanvas content is `display: none` when collapsed, so
    it takes no focus and is not exposed to accessibility. Nested groups
    compose the Collapsible item; with `resizable` on the sidebar, the frame
    draws the clamped width between `min_width` and `max_width`, and the rail
    is a focusable `separator` named "Resize sidebar" with its pixel width
    value, pointer capture, arrow keys, and Home/End. A plain click does not
    toggle in that mode so it can be focused without collapsing, and a drag
    never toggles. While an icon sidebar is collapsed the rail is a
    non-focusable toggle button instead of an adjustable separator. A drag ends
    on a mouse move without the primary button pressed; pointer cancel sends a
    Release to the captured target, while window focus loss sends neither a
    Release nor a Cancel, so the rail relies on the next move's button state.
    Cookie persistence is not part of the item. `SidebarProvider` registers the
    app-wide Cmd/Ctrl+B shortcut with `use_shortcut` and toggles through
    `use_sidebar().toggle()`.
    `SidebarMenuSkeleton` takes a deterministic `width` percentage (default 70)
    instead of a random width.
  - Sheet uses `bg-overlay` instead of `bg-black/50`, adds `max-h-full`,
    `overflow-hidden` and `text-foreground` to the panel (scrolling body and no
    document text color), adds `border-border` on side borders, and adds
    `motion-reduce:animate-none`/`transition-none`. The corner close omits
    `ring-offset-background` (unsupported), uses `focus-visible:` instead of
    `focus:`, keeps `outline-hidden`, adds the reduced-motion transition
    override and draws the X with `rui::icons::X` (`icons` feature).
    `SheetOverlay` is a separate part before `SheetContent` (shadcn mounts the
    portal and overlay inside the content), `SheetBody` has no shadcn
    counterpart (like `DialogBody`), and `SheetTrigger`/`SheetClose` use the
    ready-made outline button of `DialogTrigger`/`DialogClose` while shadcn
    leaves them unstyled.
  - AlertDialog lacks the small size and the media area, Tabs the line
    variant and the vertical orientation, Combobox chips, groups and the
    remove button.
  - Code Block has no new-york-v4 source; shadcn/ui has no code-block there.
    Its bordered muted panel, rounded corner, header and content spacing follow
    the docs code blocks and the existing items, and the copy/check feedback
    follows the base code block. Line numbers are a `select-none` gutter
    instead of CSS counters, diff rows keep the source `+`/`-` signs instead
    of replacing them with pseudo-element markers, and the `code-*` token
    colors are tuned here for 4.5:1 contrast on the muted background in both
    themes. The language list is selected through facade features
    (`code-rust`, `code-all`, ...), and the item requests `code-all` so adding
    it works without manual feature edits; the line model and worker live in
    `rui::code_view` so the copied file stays readable.
  - Window Controls has no shadcn/ui counterpart. It takes the base classes
    and `size-9` of the shadcn ghost icon button, adds explicit `active:`
    states and turns the close button destructive on hover, and follows
    `window_maximized()` for the maximize/restore icon and accessible label.
    It targets frameless Linux and Windows windows; on macOS the native
    traffic lights exist instead, and the item does not hide itself there.
  - The app shell's sidebar collapses without animation because the engine
    knows no width transitions; the Cmd/Ctrl+B shortcut uses `use_shortcut`,
    works without focus inside the shell, moves focus to the toggle when
    hiding a focused sidebar item, and is blocked while the modal new-project
    dialog is open.
  - Command's group heading receives its classes through `heading_class`
    instead of a child selector, and an item's optional `icon` carries its
    size and muted color itself; icons placed in the item children are not
    styled. `CommandDialog` takes its body through a `content` factory like
    the dialog item and applies the dialog-specific sizes through a context;
    the spacing between sibling groups (`… ~ [cmdk-group]:pt-0`) has no
    counterpart. It forwards the command settings (`value` and its callback,
    `highlighted_value` and its callback, `filter`, `filtering`, `loops`); an
    uncontrolled search starts again from its initial value after close and
    reopen, while a controlled value stays with the app. `sr-only` does not
    exist: the dialog header uses an absolute 1 px transparent box that stays
    in the accessibility tree and mounts inside the content, so it exists only
    while the dialog is open. `placeholder:text-muted-foreground` and
    `scroll-py-1` are omitted, and `border-b` gets `border-border`.
    `CommandLoading` has no shadcn/ui counterpart and follows `CommandEmpty`.
    `CommandShortcut` accepts an optional `Shortcut` alongside its children
    and registers no shortcut.
- Each component file is independently copyable, carries a short header
  comment, English rustdoc and at least one `#[story]` for the later headless
  preview. It uses only the facade `rui` and theme tokens; primitives come as
  `rui::primitives::…` from the same facade, which is why the reference
  components carry `crates: []` and `cargo rui add` does not enter additional
  crates (`crates` remains for items with further workspace crate needs).
  `class` is reactive (`Prop<Class>`) and is laid over the own classes via
  `merge`.
- Components without overlays: Button (Pressable, variants `default`,
  `secondary`, `outline`, `ghost`, `destructive`, `link`, sizes `md` as
  default and `xs`, `sm`, `lg`, `icon`, `icon_xs`, `icon_sm`, `icon_lg`,
  reactive `disabled`), Badge (variants `default`, `secondary`, `destructive`,
  `outline`, `ghost`, `link`), Card (with `CardHeader`, `CardTitle`,
  `CardDescription`, `CardContent`, `CardFooter` and explicit
  `border-border`), Label (with reactive `disabled`), Separator (`horizontal`
  and `vertical`), Input (TextInput with placeholder, bound value, `disabled`,
  `invalid` and accessible label; `overflow-hidden` clips long text and
  placeholders to the field like a native input while the focus ring stays
  outside the clip), Textarea (multi-line input field),
  Checkbox (tri-state with check/minus SVG), RadioGroup (exclusive options
  with dot indicator), Switch (`data-[state=…]:` incl. dark-mode thumb and
  `motion-reduce:`), Slider (single value and two-thumb range), Tabs (compact
  `w-fit` list, trigger, content with `data-[state=active]:`), ScrollArea
  (viewport with rounded scrollbar thumb), Table (shared grid columns,
  header/body/footer, selected rows, hover, horizontal scrolling, truncating
  cells), Resizable (panel group, panels, handle with grip, horizontal,
  vertical and nested groups, controlled sizes, min/max, collapsible panels,
  pointer capture, keyboard resizing and the `separator` role) and Sidebar
  (provider with controlled or uncontrolled `open` and width, left/right side,
  docked/floating/inset variants, offcanvas/icon/none collapsing, header,
  scrolling content, footer, input, separator, groups with label and action,
  menu with buttons/actions/badges/skeletons and sub menus, active and
  disabled items, nested collapsible groups, icon-only mode with collapsed
  tooltips, and an optional pixel-resizable rail with keyboard support and the
  `separator` role) and Window Controls (minimize, maximize/restore and close
  for frameless windows, with a customizable button subset and order,
  accessible names, a reactive maximize/restore label and destructive close
  hover).
- Display and feedback components:
  - Kbd (`Kbd` for one key, `KbdGroup` for a combination). Both accept an
    optional `Shortcut` and show its platform label (`Kbd`) or parts
    (`KbdGroup`) with the spoken label for accessibility; children-based use
    still works. They register no shortcut.
  - Spinner (rotating ring, role `status`, `label` defaults to "Loading").
    With reduced motion the ring stands still.
  - Skeleton (pulsing placeholder, hidden from accessibility).
  - Progress (reactive `value`, `max` and `indeterminate`, role `progressbar`
    with the numeric value, limited to `0..=max`).
  - Alert (variants `default` and `destructive`, `AlertTitle`,
    `AlertDescription`, `icon` with SVG markup, role `alert`).
  - Code Block (`CodeBlock` with reactive `source`, `language`, `title`,
    `line_numbers`, `copy` and `wrap`, a header with the language label and a
    copy button that changes to a check mark for 1.5 seconds, horizontal
    scrolling or wrapping, a `select-text` body with a `select-none` line
    number gutter, per-token colors through `code-*` tokens, diff row tints
    that keep the source signs, incremental line keys for streaming, and
    off-thread highlighting above 16 KiB). It needs the facade features
    `code`, `code-all` and `icons`; `cargo rui add` enables them, and
    `code-all` can be replaced with individual `code-<language>` features.
  - Markdown (reactive `source` rendered with `rui::markdown`; CommonMark
    headings, paragraphs, ordered/unordered and nested lists, task lists,
    quotes, tables with alignment, rules, fenced/indented code blocks,
    strong/emphasis/strikethrough/inline code, links, images, soft/hard breaks,
    bare `http(s)` autolinks and raw HTML as literal text). Needs the facade
    features `markdown`, `code`, `code-all` and `icons`; `cargo rui add`
    enables them, and `registry_dependencies` copies `code-block` and `table`.
    Code blocks are rendered with `CodeBlock` (reactive source and fence
    language; streaming a fence updates only changed lines) and tables use the
    table item with an equal-column grid and cell alignment. `streaming`
    defaults to true: appended `source` updates through `MarkdownStream` with
    unfinished-syntax repair, while `streaming=false` calls `finish()` for the
    canonical full parse; a non-prefix source resets the stream. Top-level
    blocks keep stable `BlockId` keys: unchanged blocks retain their wrapper,
    content nodes and cached text layouts, while a changed block remounts only
    its content node. The engine has
    no block-local layout or paint invalidation: a changed block marks its
    ancestors and the root, so the frame re-runs layout and rebuilds the scene
    for the document, and only the changed block is reshaped. Links never open
    anything; `MarkdownLink` has the `link` role, is tabbable, activates by
    click or Enter and calls `on_link` with the target exactly as written.
    Task checkboxes are controlled by the model and call
    `on_task_toggle((index, checked))` without changing state; the marker to
    current document index map is rebuilt on each parse and a stale checkbox
    node whose marker is gone is a safe no-op instead of reporting task 0.
    Images never load on their own: inline images show alt text (or target)
    unless the reactive `images` map supplies a path or inline SVG per target,
    in which case `MarkdownImage` draws it with the image view. Supplied images
    in paragraphs/list items, including inside strong, emphasis, strikethrough
    or link spans, render as block image segments; headings and table cells
    stay alt text because they are single rich-text containers. Nested lists
    receive the indentation class through recursive list rendering. Public parts
    `MarkdownHeading`, `MarkdownParagraph`, `MarkdownList`, `MarkdownQuote`,
    `MarkdownTable`, `MarkdownCodeBlock`, `MarkdownRule`, `MarkdownLink` and
    `MarkdownImage` each take a reactive `class`; headings carry the heading
    role and `aria-level` and lists the list role. It adds no own tokens.
  - Avatar (sizes `default`, `sm` and `lg`, `AvatarImage`, `AvatarFallback`,
    `AvatarBadge`, `AvatarGroup`, `AvatarGroupCount`).
  - Empty (`EmptyHeader`, `EmptyMedia` with the variants `default` and `icon`,
    `EmptyTitle`, `EmptyDescription`, `EmptyContent`).
  - Icon (a constant of `rui::icons` with reactive `size`, `stroke_width` and
    `label`). It needs the facade feature `icons`. Without a label it is
    hidden from accessibility, with one it has the role `image`.
  - Collapsible (`CollapsibleTrigger`, `CollapsibleContent`; `open`,
    `on_open_change` and `disabled`). Closed content stays mounted but takes no
    focus.
  - Toggle (variants `default` and `outline`, sizes `md` as default, `sm` and
    `lg`, reactive `pressed` and `disabled`).
  - Toggle Group (`ToggleGroupItem`; `multiple`, `orientation`, `spacing` in
    steps of 4 px, and `variant` and `size` of Toggle for all items).
  - Field (`FieldLabel`, `FieldTitle`, `FieldDescription`, `FieldError`,
    `FieldContent`, `FieldGroup`, `FieldSet`, `FieldLegend`, `FieldSeparator`;
    layouts `Vertical`, `Horizontal` and `Responsive`, which is a row from a
    `FieldGroup` width of 448 px). It connects Input, Textarea, Select,
    Combobox, Checkbox, Switch and RadioGroup with their label, description and
    error without ids and passes `invalid` and `disabled` on. It validates
    nothing. A `FieldLabel` around a `Field` is a selectable card.
  - Input Group (`InputGroupInput` or `InputGroupTextarea` with
    `InputGroupAddon` in four positions, `InputGroupButton` in the sizes `xs`,
    `sm`, `icon_xs` and `icon_sm`, `InputGroupText`). The frame shows the focus
    ring and the invalid state, and a click on an addon focuses the field.
- Overlay components: Dialog (Root, Trigger, Overlay, Content, Header, Title,
  Description, Body, Footer, Close; Body scrolls between a fixed header and
  footer; close cross in the corner, can be disabled via
  `show_close_button`; fading in and out via `animate-in`/`animate-out`;
  Content takes its content via a `content` factory because the primitive
  rebuilds the layers on every opening), Sheet (the Dialog primitive in four
  sides with header, scrolling body, footer, title, description, close and
  slide-in/out from the chosen edge), AlertDialog (confirmation modal with
  safe cancel focus), Popover (non-modal floating panel with 4 px distance),
  DropdownMenu (Trigger, Content, Item, CheckboxItem, RadioGroup/RadioItem
  with dot SVG, Label, Separator, Shortcut (optional `Shortcut` or children),
  variant `destructive`,
  Sub/SubTrigger with chevron SVG/SubContent; highlighting via
  `data-[highlighted=true]:`, checkmark as SVG with `currentColor` stroke),
  ContextMenu (right-click menu at the mouse pointer), Select (trigger with
  chevron-down SVG and value/placeholder, Content, Item with checkmark),
  Combobox (text field with chevron button, filtering list with selection
  checkmark and empty message), Command (search input with search icon,
  scrollable list, empty and loading messages, groups with headings, items
  with optional icon, keywords, shortcut, disabled and force_mount state,
  separator; custom filter, `filtering(false)` for asynchronous results,
  controlled search and highlight, `loops`; `CommandDialog` composes Dialog
  with a hidden title and description mounted inside the content while open,
  optional close button, the same search, highlight, filter, filtering and
  loops settings, focus into the search field and back to the trigger, Escape
  and controlled `open`),
  Tooltip (Provider, Root, Trigger, content
  factory with arrow; opens without delay unless `delay` is set) and Toast
  (Provider with queue, viewport with `item_class`, `close_class`,
  `action_class` and `cancel_class`; Alt+T focuses the notification region
  with `allow_in_modal(true)`; icons for info, success, warning, error and a
  spinner for loading, up to two action buttons, replacing by id). Trigger and
  Close render a ready-made shadcn button without `as_child` and directly
  adopt the first child element with `as_child`, so that e.g. an own button
  keeps a single focus stop.
- Blocks: the settings page (`settings-page`, type `block`) composes the five
  base components. Three tabs (General, Notifications, Account) with cards
  made of title and description, input fields with label and error text
  (`aria-invalid` on the field), switches with label and Save/Cancel at page
  level; the state (active tab, fields, switches, errors) is held in signals,
  Save checks the email address and Cancel restores the initial values. The
  app shell (`app-shell`, type `block`) pulls in Button, Dialog, DropdownMenu,
  Input, Select, Toast and Tooltip via `registry_dependencies`: sidebar with
  workspace select and navigation, header with toggle for the sidebar (also
  the app-wide Cmd+B or Ctrl+B shortcut), help tooltip on an icon button and
  user dropdown menu,
  content area with "New project" dialog (input and buttons), which triggers
  a toast on "Create"; the state (workspace, section, dialog, project name)
  is held in signals. The icon SVGs are own, minimal geometry.

## Adding an item

Adding a registry item touches only these files (the embedded table in
`cli/cargo-rui/src/registry/embedded.rs` is generated by `build.rs`, and the
CLI tests derive their "all items" lists from `index.json`):

1. `registry/items/<name>.json` and the source file(s) next to it under
   `registry/items/` (or inline `content` for a URL-style item).
2. `registry/index.json`: add the item entry (`name`, `type`, `description`,
   `version`, `categories`, `item`).
3. `fixtures/registry-fixture/src/lib.rs`: add one `registry_item!(...)` line so
   the fixture compiles the source verbatim; add fixture tests when the item
   needs behavior coverage.
4. `apps/showcase/src/items.rs`: add one `registry_item!(...)` line, and
   `apps/showcase/src/main.rs`: add the catalog page for the item.
5. `docs/content/3.components/<name>.md` (or `docs/content/4.blocks/<name>.md`)
   for the documentation site.

`registry/registry-item.schema.json` changes only when the item format changes,
not for each item; changing the facade feature allow-list also touches the
schema enum and `cli/cargo-rui/src/project.rs`.

## Dependencies Between Items

`registry_dependencies` resolves names recursively (depth max. 16 levels, max.
64 items per run, RUI0020; cycles fail with RUI0012):

- Items from the embedded registry or an `@namespace` may name bare names;
  they are resolved in the same index and stored fully qualified in the lock
  (`@acme/button`), so that `diff`/`update` reload the same source (RUI0021 on
  name collisions between sources).
- Items from a **direct URL or a direct path** must name fully qualified
  references (`@namespace/name`, `https://…` or a project-relative path); bare
  names are rejected with RUI0019 because there is no index against which
  they could be resolved.
- Items from a **remote source** — direct URL or `@namespace` whose
  `location` is an http(s) URL that does not point to loopback — may not name
  local paths or loopback addresses (RUI0019), so that registry content
  cannot tempt the CLI into local read accesses or services. References to
  other `@namespace`s configured in `rui.toml` remain allowed; local
  directory and loopback namespaces may continue to name local targets.
  Redirects from a non-loopback host to a loopback host are also rejected
  (RUI0009).

## Setting Up Registries

```toml
# rui.toml
[registries]
acme = "https://registry.example.com/index.json"  # https (http only on localhost)
local = "./third-party/registry"                  # path relative to the project
```

`cargo rui add @acme/card` resolves via the index; also working directly are
`cargo rui add https://…/card.json` (item with inline `content`) and
`cargo rui add ./path/card.json`.

## Status

M4 (cli-core): format, schema, embedding and all registry commands (`add`,
`diff`, `update`, `search`, `registry build`) implemented and secured with
tests in `cli/cargo-rui/tests/cli.rs`. The reference registry provides
shadcn/ui-styled components and blocks; `init` creates `src/ui/mod.rs`
and `add` wires the copied modules. The fixture `fixtures/registry-fixture`
compiles every registry item verbatim and checks mounting, basic interactions
(Dialog, AlertDialog, Popover, menu, ContextMenu, Select, Combobox, Command,
Checkbox, RadioGroup, Slider, Textarea, ScrollArea, Table, Resizable, Sheet,
Sidebar, Toast, Tooltip, Window Controls, Code Block, Markdown, app shell) as
well as the text contrasts in light and dark; a CLI integration test runs
`init` + `add` of every registry item in a fresh temp project and builds
offline.
