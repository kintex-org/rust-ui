//! View construction, state and deterministic content generators for the
//! benchmark app, shared by the native binary and the headless tests so both
//! exercise exactly the same UI.
//!
//! The app is a small shell with a sidebar holding four screens (list, form,
//! dashboard, detail), a modal dialog and an animation overlay. All mutable
//! state lives in the signals of [`BenchState`]; the measurement modes in
//! `main.rs` drive those signals programmatically. The content generators
//! (detail text, dashboard cards, form spec, typing text) are deterministic
//! and mirrored 1:1 by the Tauri + React counterpart in `bench/tauri-react`.

use rui::prelude::*;
use rui::primitives::text_input::{TextInput, TextInputProps};
use rui::primitives::virtual_list::{RowHeightMode, VirtualList};
use rui::primitives::{checkbox, dialog, select, switch};
use rui::view::{AnyView, For, Show};

/// Number of rows in the list screen.
pub const ROW_COUNT: usize = 10_000;
/// Fixed row height in logical pixels.
pub const ROW_HEIGHT: f32 = 32.0;
/// Extra rows mounted above and below the visible window.
pub const OVERSCAN: usize = 3;
/// Number of cards on the dashboard screen.
pub const CARD_COUNT: usize = 200;
/// Number of boxes in the animation overlay.
pub const ANIM_BOX_COUNT: usize = 100;
/// Number of item rows in the modal dialog (51 elements in total).
pub const DIALOG_ROWS: usize = 15;
/// Number of controls on the form screen.
pub const FORM_CONTROL_COUNT: usize = 30;
/// Target word count of the detail text (the generator overshoots slightly).
pub const DETAIL_TARGET_WORDS: usize = 5_000;
/// The search string whose prefixes form the ten filter steps.
pub const FILTER_QUERY: &str = "row 123456";
/// The unit repeated for the typing text.
pub const TYPING_UNIT: &str = "the quick brown fox jumps over the lazy dog ";

/// The four screens of the shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Virtualized 10,000-row list with a filter input.
    List,
    /// Form with 30 controls.
    Form,
    /// Grid of 200 cards.
    Dashboard,
    /// Long rich text.
    Detail,
}

impl Screen {
    /// All screens in cycle order.
    pub const ALL: [Screen; 4] = [
        Screen::List,
        Screen::Form,
        Screen::Dashboard,
        Screen::Detail,
    ];

    /// The sidebar label of the screen.
    pub fn label(self) -> &'static str {
        match self {
            Screen::List => "List",
            Screen::Form => "Form",
            Screen::Dashboard => "Dashboard",
            Screen::Detail => "Detail",
        }
    }

    /// The JSON key of the screen in per-screen statistics.
    pub fn key(self) -> &'static str {
        match self {
            Screen::List => "list",
            Screen::Form => "form",
            Screen::Dashboard => "dashboard",
            Screen::Detail => "detail",
        }
    }
}

/// All mutable state of the app, bundled as signals so the measurement modes
/// can drive it programmatically.
#[derive(Clone)]
pub struct BenchState {
    /// The active screen.
    pub screen: Signal<Screen>,
    /// The filter query of the list screen.
    pub query: Signal<String>,
    /// Whether the modal dialog is open.
    pub dialog_open: Signal<bool>,
    /// The controlled value of the form's typing target input.
    pub type_value: Signal<String>,
    /// Whether the animation overlay is mounted.
    pub anim_overlay: Signal<bool>,
    /// The animation target state of the overlay boxes.
    pub anim_on: Signal<bool>,
}

impl BenchState {
    /// Creates the state with the given initial screen.
    pub fn new(screen: Screen) -> Self {
        Self {
            screen: signal(screen),
            query: signal(String::new()),
            dialog_open: signal(false),
            type_value: signal(String::new()),
            anim_overlay: signal(false),
            anim_on: signal(false),
        }
    }
}

/// One block of the detail text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A section heading.
    Heading(String),
    /// A paragraph of five sentences.
    Paragraph(String),
}

/// Advances the xorshift32 generator; mirrored 1:1 in the React counterpart.
fn next_u32(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

/// The word pool of the detail text generator; mirrored 1:1 in React.
pub const WORDS: [&str; 64] = [
    "alpha", "bridge", "canvas", "delta", "ember", "forest", "grain", "harbor", "island", "jungle",
    "kernel", "ladder", "marble", "needle", "orchard", "pillar", "quartz", "river", "summit",
    "timber", "umbrella", "valley", "window", "xenon", "yonder", "zephyr", "anchor", "beacon",
    "compass", "drift", "engine", "falcon", "garden", "horizon", "inlet", "jacket", "kayak",
    "lantern", "meadow", "nectar", "onyx", "prairie", "quarry", "ridge", "saddle", "tundra",
    "upland", "vessel", "willow", "xylem", "yield", "zenith", "arena", "basin", "crest", "estuary",
    "fjord", "glade", "heath", "isle", "jetty", "knoll", "lagoon", "mesa",
];

/// Capitalizes the first character of a word.
fn cap(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Generates the detail text: headings and paragraphs until at least
/// [`DETAIL_TARGET_WORDS`] words are reached. Deterministic; the React
/// counterpart runs the same algorithm with the same seed and word pool.
pub fn detail_blocks() -> Vec<Block> {
    let mut rng = 0x9E37_79B9u32;
    let mut blocks = Vec::new();
    let mut words = 0usize;
    let mut sentences: Vec<String> = Vec::new();
    let mut paragraphs_in_section = 0usize;
    while words < DETAIL_TARGET_WORDS {
        let count = 6 + (next_u32(&mut rng) % 7) as usize;
        let mut sentence = String::new();
        for index in 0..count {
            let word = WORDS[(next_u32(&mut rng) % 64) as usize];
            if index > 0 {
                sentence.push(' ');
            }
            if index == 0 {
                sentence.push_str(&cap(word));
            } else {
                sentence.push_str(word);
            }
        }
        sentence.push('.');
        words += count;
        sentences.push(sentence);
        if sentences.len() == 5 {
            blocks.push(Block::Paragraph(sentences.join(" ")));
            sentences.clear();
            paragraphs_in_section += 1;
            if paragraphs_in_section == 4 {
                let count = 2 + (next_u32(&mut rng) % 3) as usize;
                let mut heading = String::new();
                for index in 0..count {
                    let word = WORDS[(next_u32(&mut rng) % 64) as usize];
                    if index > 0 {
                        heading.push(' ');
                    }
                    heading.push_str(&cap(word));
                }
                blocks.push(Block::Heading(heading));
                words += count;
                paragraphs_in_section = 0;
            }
        }
    }
    if !sentences.is_empty() {
        blocks.push(Block::Paragraph(sentences.join(" ")));
    }
    blocks
}

/// Counts the whitespace-separated words of the detail text.
pub fn detail_word_count(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            Block::Heading(text) | Block::Paragraph(text) => text.split_whitespace().count(),
        })
        .sum()
}

/// The typing text: [`TYPING_UNIT`] repeated and cut to 500 characters.
pub fn typing_text() -> String {
    TYPING_UNIT.repeat(12).chars().take(500).collect()
}

/// The ten filter steps: the prefixes of [`FILTER_QUERY`].
pub fn filter_steps() -> Vec<String> {
    (1..=FILTER_QUERY.chars().count())
        .map(|len| FILTER_QUERY.chars().take(len).collect())
        .collect()
}

/// Returns the row indices whose label matches the query (case-insensitive
/// substring of `Row {i}`); an empty query matches all rows.
pub fn filter_rows(query: &str) -> Vec<usize> {
    let needle = query.to_lowercase();
    (0..ROW_COUNT)
        .filter(|index| {
            needle.is_empty() || format!("Row {index}").to_lowercase().contains(&needle)
        })
        .collect()
}

/// The progress percentage of a dashboard card; mirrored 1:1 in React.
pub fn card_percent(index: usize) -> usize {
    const PERCENTS: [usize; 5] = [25, 50, 75, 100, 33];
    PERCENTS[index % 5]
}

/// The width class of a card's progress bar; mirrored 1:1 in React.
pub fn bar_class(index: usize) -> Class {
    match index % 5 {
        0 => tw!("w-1/4"),
        1 => tw!("w-1/2"),
        2 => tw!("w-3/4"),
        3 => tw!("w-full"),
        _ => tw!("w-1/3"),
    }
}

/// The shape color class of a card; mirrored 1:1 in React.
pub fn shape_class(index: usize) -> Class {
    match index % 4 {
        0 => tw!("bg-zinc-900"),
        1 => tw!("bg-zinc-700"),
        2 => tw!("bg-zinc-500"),
        _ => tw!("bg-zinc-300"),
    }
}

/// The form control specs: kind and label, in order; mirrored 1:1 in React.
pub fn form_controls() -> Vec<(&'static str, &'static str)> {
    let mut controls = Vec::new();
    for label in [
        "Name",
        "Email",
        "Company",
        "Street",
        "City",
        "Zip",
        "Phone",
        "Website",
        "Job title",
        "Notes",
    ] {
        controls.push(("text", label));
    }
    for label in [
        "Newsletter",
        "Updates",
        "Beta access",
        "Terms",
        "Privacy",
        "Cookies",
    ] {
        controls.push(("checkbox", label));
    }
    for label in [
        "Dark mode",
        "Auto save",
        "Notifications",
        "Sounds",
        "Analytics",
        "Sync",
    ] {
        controls.push(("switch", label));
    }
    for label in ["Country", "Language", "Timezone", "Plan"] {
        controls.push(("select", label));
    }
    for label in ["Save", "Cancel", "Delete", "Help"] {
        controls.push(("button", label));
    }
    controls
}

/// The select options per form select; mirrored 1:1 in React.
pub fn select_options(kind: &str) -> Vec<&'static str> {
    match kind {
        "Country" => vec!["Germany", "Austria", "Switzerland"],
        "Language" => vec!["German", "English", "French"],
        "Timezone" => vec!["UTC+1", "UTC+2", "UTC-5"],
        _ => vec!["Free", "Pro", "Team"],
    }
}

const NAV: Class = tw!("block w-full px-4 py-2 text-left text-sm text-zinc-600");
const NAV_ACTIVE: Class =
    tw!("block w-full bg-zinc-200 px-4 py-2 text-left text-sm font-medium text-zinc-900");
const ROW: Class = tw!(
    "flex h-8 items-center justify-between border-b border-zinc-200 px-4 text-sm text-zinc-900"
);
const BADGE: Class = tw!("rounded bg-zinc-900 px-2 py-1 text-xs text-zinc-50");
const INPUT: Class = tw!("h-8 w-full rounded-md border border-zinc-200 px-2 text-sm text-zinc-900");
const LABEL: Class = tw!("w-40 text-sm text-zinc-600");
const BUTTON_PRIMARY: Class =
    tw!("h-8 rounded-md bg-zinc-900 px-3 text-sm font-medium text-zinc-50");
const BUTTON_SECONDARY: Class =
    tw!("h-8 rounded-md border border-zinc-200 bg-white px-3 text-sm font-medium text-zinc-900");
const SELECT_TRIGGER: Class =
    tw!("flex h-8 w-40 items-center rounded-md border border-zinc-200 px-2 text-sm text-zinc-900");
const SELECT_ITEM: Class = tw!("rounded-sm px-2 py-1 text-sm text-zinc-900");
const CHECKBOX: Class =
    tw!("flex h-4 w-4 items-center justify-center rounded-sm border border-zinc-300 bg-white");
const CHECKBOX_INDICATOR: Class = tw!("h-3 w-3 rounded-sm bg-zinc-900");
const SWITCH_TRACK: Class = tw!("flex h-4 w-8 items-center rounded-full bg-zinc-200 px-1");
const SWITCH_THUMB: Class = tw!("h-3 w-3 rounded-full bg-white");

/// Builds one list row: label left, badge right.
fn row_view(item: usize) -> impl View {
    div()
        .class(ROW)
        .attr("data-bench-row", format!("{item}"))
        .child(text(format!("Row {item}")))
        .child(div().class(BADGE).child(text(format!("#{item}"))))
}

/// The list screen: filter input above the virtualized list.
fn list_screen(state: BenchState) -> impl View {
    let query = state.query;
    let items = memo(move || filter_rows(&query.get()));
    let value = {
        let state = state.clone();
        move || state.query.get()
    };
    let on_query = {
        let state = state.clone();
        move |next: String| state.query.set(next)
    };
    let list = VirtualList::new(
        items,
        |item: &usize| *item,
        move |item: &usize, _| row_view(*item),
    )
    .row_height_mode(RowHeightMode::Fixed(ROW_HEIGHT))
    .overscan(OVERSCAN)
    .class(tw!("min-h-0 w-full flex-1"));
    view! {
        <div class="flex min-h-0 flex-1 flex-col">
            <div class="border-b border-zinc-200 p-2">
                <TextInput
                    test_id="list-search"
                    label="Filter rows"
                    placeholder="Filter rows"
                    value={value}
                    on:change={on_query}
                    class={INPUT}
                />
            </div>
            {list}
        </div>
    }
}

/// One labeled form row.
fn form_row(label: &str, control: impl View) -> impl View {
    div()
        .class(tw!("flex items-center gap-3"))
        .child(div().class(LABEL).child(text(label.to_string())))
        .child(control)
}

/// Builds one form control row by index; each mount constructs it fresh.
fn form_control(index: usize, state: BenchState) -> impl View {
    let (kind, label) = form_controls()[index];
    let test_id = format!("form-control-{index}");
    let control: AnyView = match kind {
        "text" if index == 0 => {
            let value = {
                let state = state.clone();
                move || state.type_value.get()
            };
            let on_change = {
                let state = state.clone();
                move |next: String| state.type_value.set(next)
            };
            AnyView::new(view! {
                <TextInput
                    test_id="form-typing"
                    label={label}
                    value={value}
                    on:change={on_change}
                    class={INPUT}
                />
            })
        }
        "text" => AnyView::new(view! {
            <TextInput
                test_id={test_id}
                label={label}
                default_value=""
                placeholder={label}
                class={INPUT}
            />
        }),
        "checkbox" => AnyView::new(view! {
            <checkbox::Root
                test_id={test_id}
                label={label}
                default_checked={if index.is_multiple_of(2) {
                    checkbox::CheckState::Checked
                } else {
                    checkbox::CheckState::Unchecked
                }}
                class={CHECKBOX}
            >
                <checkbox::Indicator class={CHECKBOX_INDICATOR} />
            </checkbox::Root>
        }),
        "switch" => AnyView::new(view! {
            <switch::Root
                test_id={test_id}
                label={label}
                default_checked={index.is_multiple_of(2)}
                class={SWITCH_TRACK}
            >
                <switch::Thumb class={SWITCH_THUMB} />
            </switch::Root>
        }),
        "select" => {
            let options = select_options(label);
            AnyView::new(view! {
                <select::Root value={options[0].to_string()}>
                    <select::Trigger test_id={test_id} label={label} class={SELECT_TRIGGER}>
                        <select::Value placeholder={label} />
                    </select::Trigger>
                    <select::Content class="rounded-md border border-zinc-200 bg-white p-1">
                        <For each={options} key={|option: &&str| *option}>
                            <select::Item
                                value={item.to_string()}
                                label={item.to_string()}
                                class={SELECT_ITEM}
                            />
                        </For>
                    </select::Content>
                </select::Root>
            })
        }
        _ => {
            let class = if index.is_multiple_of(2) {
                BUTTON_PRIMARY
            } else {
                BUTTON_SECONDARY
            };
            AnyView::new(view! {
                <button test_id={test_id} role="button" label={label} class={class}>
                    {label}
                </button>
            })
        }
    };
    form_row(label, control)
}

/// The form screen: 30 controls in a scrollable column. The first text input
/// is the controlled typing target of typing mode.
fn form_screen(state: BenchState) -> impl View {
    let items = move || (0..FORM_CONTROL_COUNT).collect::<Vec<usize>>();
    let build_state = state.clone();
    let list = For::new(
        items,
        |index: &usize| *index,
        move |index: &usize| AnyView::new(form_control(*index, build_state.clone())),
    );
    div()
        .class(tw!("min-h-0 flex-1 overflow-y-auto"))
        .child(div().class(tw!("flex flex-col gap-3 p-4")).child(list))
}

/// The dashboard screen: a grid of 200 cards with text, progress bar and shape.
fn dashboard_screen() -> impl View {
    let items = move || (0..CARD_COUNT).collect::<Vec<usize>>();
    let grid = For::new(
        items,
        |index: &usize| *index,
        |index: &usize| {
            let index = *index;
            let shape = tw!("h-8 w-8 rounded-md").merge(shape_class(index));
            let bar = tw!("h-2 rounded bg-zinc-900").merge(bar_class(index));
            view! {
                <div
                    test_id={format!("card-{index}")}
                    class="flex flex-col gap-2 rounded-lg border border-zinc-200 p-3"
                >
                    <div class="flex items-center gap-2">
                        <span class={shape} />
                        <span class="text-sm font-medium text-zinc-900">{format!("Card {index}")}</span>
                    </div>
                    <div class="h-2 w-full rounded bg-zinc-200">
                        <div class={bar} />
                    </div>
                    <span class="text-xs text-zinc-600">{format!("{}%", card_percent(index))}</span>
                </div>
            }
        },
    );
    div()
        .class(tw!("min-h-0 flex-1 overflow-y-auto"))
        .child(div().class(tw!("grid grid-cols-4 gap-3 p-4")).child(grid))
}

/// The detail screen: the generated long text in a scrollable article.
fn detail_screen() -> impl View {
    let blocks = detail_blocks();
    let len = blocks.len();
    let items = move || (0..len).collect::<Vec<usize>>();
    let article = For::new(
        items,
        |index: &usize| *index,
        move |index: &usize| {
            let index = *index;
            match &blocks[index] {
                Block::Heading(content) => AnyView::new(
                    div()
                        .class(tw!("pt-4 text-lg font-semibold text-zinc-900"))
                        .test_id(format!("detail-block-{index}"))
                        .child(text(content.clone())),
                ),
                Block::Paragraph(content) => AnyView::new(
                    div()
                        .class(tw!("text-sm text-zinc-900"))
                        .test_id(format!("detail-block-{index}"))
                        .child(text(content.clone())),
                ),
            }
        },
    );
    div().class(tw!("min-h-0 flex-1 overflow-y-auto")).child(
        div()
            .class(tw!("mx-auto flex max-w-2xl flex-col gap-3 p-6"))
            .child(article),
    )
}

/// Renders the active screen; remounts on every screen change.
fn screen_view(screen: Screen, state: BenchState) -> AnyView {
    match screen {
        Screen::List => AnyView::new(list_screen(state)),
        Screen::Form => AnyView::new(form_screen(state)),
        Screen::Dashboard => AnyView::new(dashboard_screen()),
        Screen::Detail => AnyView::new(detail_screen()),
    }
}

/// The modal dialog body: 51 elements (title, description, 15 rows with two
/// spans each, input, footer with two buttons).
fn dialog_body(state: BenchState) -> impl View {
    let rows = (0..DIALOG_ROWS).collect::<Vec<usize>>();
    let list = For::new(
        move || rows.clone(),
        |index: &usize| *index,
        |index: &usize| {
            let index = *index;
            view! {
                <div
                    test_id={format!("dlg-row-{index}")}
                    class="flex items-center justify-between text-sm text-zinc-900"
                >
                    <span>{format!("Item {index}")}</span>
                    <span class={BADGE}>{format!("#{index}")}</span>
                </div>
            }
        },
    );
    let on_close = {
        let state = state.clone();
        move |_cx: &mut EventCtx<'_>| state.dialog_open.set(false)
    };
    view! {
        <div
            test_id="dlg-panel"
            class="pointer-events-auto flex w-96 flex-col gap-2 rounded-lg border border-zinc-200 bg-white p-4"
        >
            <dialog::Title test_id="dlg-title" class="text-base font-semibold text-zinc-900">
                "Benchmark dialog"
            </dialog::Title>
            <p test_id="dlg-desc" class="text-sm text-zinc-600">
                "Modal with 51 elements for mount and unmount measurement."
            </p>
            {list}
            <TextInput
                test_id="dlg-input"
                label="Comment"
                placeholder="Comment"
                default_value=""
                class={INPUT}
            />
            <div class="flex justify-end gap-2">
                <button
                    test_id="dlg-cancel"
                    role="button"
                    label="Cancel"
                    class={BUTTON_SECONDARY}
                    on:click={on_close}
                >
                    "Cancel"
                </button>
                <button
                    test_id="dlg-ok"
                    role="button"
                    label="OK"
                    class={BUTTON_PRIMARY}
                    on:click={on_close}
                >
                    "OK"
                </button>
            </div>
        </div>
    }
}

/// The animation overlay: 100 boxes with an opacity/transform transition.
fn anim_grid(state: BenchState) -> impl View {
    let items = move || (0..ANIM_BOX_COUNT).collect::<Vec<usize>>();
    let grid = For::new(
        items,
        |index: &usize| *index,
        move |index: &usize| {
            let index = *index;
            let on = {
                let state = state.clone();
                move || state.anim_on.get()
            };
            let class = move || {
                let base = tw!(
                    "h-8 w-8 rounded-md bg-zinc-900 transition-[opacity,transform] duration-2000"
                );
                if on() {
                    base.merge(tw!("translate-x-4 opacity-100"))
                } else {
                    base.merge(tw!("translate-x-0 opacity-25"))
                }
            };
            div()
                .class(class)
                .attr("data-anim-box", format!("{index}"))
                .test_id(format!("anim-box-{index}"))
        },
    );
    div()
        .class(tw!(
            "fixed inset-0 flex items-center justify-center bg-white"
        ))
        .attr("data-anim-overlay", "true")
        .test_id("anim-overlay")
        .child(div().class(tw!("grid grid-cols-10 gap-2")).child(grid))
}

/// Builds the app shell around the given state: sidebar with four screens,
/// header, screen area, modal dialog and animation overlay.
pub fn app_view(state: BenchState) -> impl View {
    let nav_state = state.clone();
    let nav = For::new(
        move || Screen::ALL.to_vec(),
        |screen: &Screen| *screen as u8,
        move |screen: &Screen| {
            let target = *screen;
            let active = {
                let state = nav_state.clone();
                move || state.screen.get() == target
            };
            let class = move || {
                if active() {
                    NAV_ACTIVE.clone()
                } else {
                    NAV.clone()
                }
            };
            let on_click = {
                let state = nav_state.clone();
                move |_cx: &mut EventCtx<'_>| state.screen.set(target)
            };
            view! {
                <button
                    test_id={format!("nav-{}", target.key())}
                    role="button"
                    label={target.label()}
                    class={class}
                    on:click={on_click}
                >
                    {target.label()}
                </button>
            }
        },
    );
    let header_state = state.clone();
    let header_label = memo(move || header_state.screen.get().label().to_string());
    let area_state = state.clone();
    let area = For::new(
        move || vec![area_state.screen.get()],
        |screen: &Screen| *screen as u8,
        move |screen: &Screen| AnyView::new(screen_view(*screen, area_state.clone())),
    );
    let dialog_state = state.clone();
    let open = move || dialog_state.dialog_open.get();
    let on_open_change = {
        let state = state.clone();
        move |next: bool| state.dialog_open.set(next)
    };
    let body_state = state.clone();
    let anim_state = state.clone();
    let overlay = move || anim_state.anim_overlay.get();
    let grid_state = state.clone();
    view! {
        <div class="flex h-screen w-screen flex-col bg-white">
            <div class="flex min-h-0 flex-1">
                <div class="flex w-48 flex-col border-r border-zinc-200 bg-zinc-50">
                    <div class="px-4 py-3 text-sm font-semibold text-zinc-900">"rust-ui bench"</div>
                    {nav}
                </div>
                <div class="flex min-h-0 flex-1 flex-col">
                    <div class="flex items-center justify-between border-b border-zinc-200 px-4 py-2 text-sm font-medium text-zinc-900">
                        <span>{header_label}</span>
                        <span>"bench-rui"</span>
                    </div>
                    {area}
                </div>
            </div>
            <dialog::Root open={open} on_open_change={on_open_change}>
                <dialog::Overlay
                    test_id="dlg-overlay"
                    class="fixed inset-0 bg-zinc-900 opacity-40"
                />
                <dialog::Content
                    test_id="dlg-layer"
                    class="pointer-events-none fixed inset-0 flex items-center justify-center p-4"
                    content={move || dialog_body(body_state.clone())}
                />
            </dialog::Root>
            {Show::new(overlay, move || anim_grid(grid_state.clone()), || text(""))}
        </div>
    }
}
