---
title: "Code Block"
description: "Syntax-highlighted code block with language label, copy button, line numbers, wrapping, diff rows, and off-thread highlighting for large or streaming sources"
name: "code-block"
module: "src/ui/code_block.rs"
group: "Components"
order: 18
categories: ["display"]
stories: ["default","line_numbers","languages","diff","streaming","unknown_language"]
---

::component-preview{name="code-block" story="default"}
```rust
// Code Block — reference registry component.
//
// Copied into projects by `cargo rui add code-block`; from then on the code
// belongs to the project. Needs the facade features `code`, `code-all` and
// `icons`; `cargo rui add` enables them. `code` alone brings the highlighter
// without languages: replace `code-all` with individual `code-<language>`
// features (for example `code-rust`, `code-typescript`, `code-markdown`) to
// ship only the lexers a project uses. Unknown or disabled language names fall
// back to plain text.
//
// Classes and spacing follow the shadcn/ui code block and the existing items:
// a rounded, bordered muted panel with a header, a copy button, optional line
// numbers, horizontal scrolling or wrapping, and tinted diff rows. shadcn/ui
// has no code-block in new-york-v4; the header, copy feedback and diff
// markers follow its docs code blocks and base code block. Differences:
// - Line numbers are a `select-none` gutter in the line row, not CSS counters.
// - Diff rows keep the `+`/`-` sign from the diff source and add a tinted row;
//   the sign carries the meaning without relying on color alone.
// - The header and Copy button follow the `Copy`/`Copied` accessible names
//   of shadcn/ui; icons come from `rui::icons` (`COPY` and `CHECK`).
// - `source`, `language`, `title`, `line_numbers`, `copy` and `wrap` are
//   reactive `Prop` props. `source` streaming appends only the changed lines;
//   large sources highlight on a worker through `rui::code_view`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rui::code::{Language, TokenKind};
use rui::code_view::{CodeLine, CodeModel, LARGE_SOURCE_THRESHOLD, spawn_highlight};
use rui::events::{EventCtx, InputEvent, Key, KeyState, NamedKey, TimerId};
use rui::prelude::*;
use rui::primitives::pressable::{Pressable, PressableProps};
use rui::reactive::effect;
use rui::view::Show;

const ROOT_CLASS: Class = tw!(
    "flex w-full min-w-0 flex-col overflow-hidden rounded-lg border border-border bg-muted text-foreground"
);
const HEADER_CLASS: Class =
    tw!("flex min-w-0 shrink-0 items-center justify-between gap-3 border-b border-border px-4 py-2.5");
const HEADER_TITLE_CLASS: Class =
    tw!("min-w-0 truncate font-mono text-xs font-medium text-foreground");
const HEADER_LANGUAGE_CLASS: Class = tw!("shrink-0 font-mono text-xs text-foreground/60");
const COPY_BUTTON_CLASS: Class = tw!(
    "inline-flex size-7 shrink-0 select-none items-center justify-center rounded-md text-foreground/70 transition-colors outline-none hover:bg-accent hover:text-accent-foreground focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 motion-reduce:transition-none"
);
const CONTENT_CLASS: Class = tw!("select-text min-h-0 min-w-0 overflow-x-auto py-3");
const LINES_SCROLL_CLASS: Class = tw!("flex w-[max-content] min-w-full flex-col");
const LINES_WRAP_CLASS: Class = tw!("flex min-w-0 w-full flex-col");
const LINE_CLASS: Class = tw!("flex min-h-6 w-full items-start gap-3 px-4 leading-relaxed");
const LINE_ADDED_CLASS: Class = tw!("bg-foreground/5");
const LINE_REMOVED_CLASS: Class = tw!("bg-code-deleted/10");
const LINE_NUMBER_CLASS: Class = tw!(
    "w-10 shrink-0 select-none text-right font-mono text-sm leading-relaxed text-foreground/60"
);
const LINE_TEXT_BASE: Class = tw!("font-mono text-sm leading-relaxed");
const LINE_TEXT_NOWRAP: Class = tw!("whitespace-pre");
const LINE_TEXT_WRAP: Class = tw!("min-w-0 flex-1 whitespace-pre-wrap");
const COPY_FEEDBACK: Duration = Duration::from_millis(1500);

/// Visual token class for one highlighter kind.
fn token_class(kind: TokenKind) -> Class {
    match kind {
        TokenKind::Plain => tw!("text-code-plain"),
        TokenKind::Keyword => tw!("text-code-keyword"),
        TokenKind::Type => tw!("text-code-type"),
        TokenKind::Function => tw!("text-code-function"),
        TokenKind::String => tw!("text-code-string"),
        TokenKind::Number => tw!("text-code-number"),
        TokenKind::Comment => tw!("text-code-comment"),
        TokenKind::Operator => tw!("text-code-operator"),
        TokenKind::Punctuation => tw!("text-code-punctuation"),
        TokenKind::Property => tw!("text-code-property"),
        TokenKind::Attribute => tw!("text-code-attribute"),
        TokenKind::Constant => tw!("text-code-constant"),
        TokenKind::Tag => tw!("text-code-tag"),
        TokenKind::Regexp => tw!("text-code-regexp"),
        TokenKind::Heading => tw!("text-code-heading"),
        TokenKind::Link => tw!("text-code-link"),
        TokenKind::Emphasis => tw!("text-code-emphasis"),
        TokenKind::Lifetime => tw!("text-code-lifetime"),
        TokenKind::Variable => tw!("text-code-variable"),
        TokenKind::Inserted => tw!("text-code-inserted"),
        TokenKind::Deleted => tw!("text-code-deleted"),
        TokenKind::Meta => tw!("text-code-meta"),
    }
}

/// Header label: the language display name, the raw unknown name, or
/// "Plain text" for an empty name.
fn language_label(name: &str) -> String {
    let trimmed = name.trim();
    if let Some(language) = Language::from_name(trimmed) {
        language.name().to_string()
    } else if trimmed.is_empty() {
        String::from("Plain text")
    } else {
        trimmed.to_string()
    }
}

fn line_row(line: CodeLine, line_numbers: Prop<bool>, wrap: Prop<bool>) -> impl View {
    let number = line.number;
    let diff = match line.spans.first().map(|span| span.kind) {
        Some(TokenKind::Inserted) => Some("added"),
        Some(TokenKind::Deleted) => Some("removed"),
        _ => None,
    };
    let row_class = match diff {
        Some("added") => LINE_CLASS.merge(LINE_ADDED_CLASS),
        Some("removed") => LINE_CLASS.merge(LINE_REMOVED_CLASS),
        _ => LINE_CLASS,
    };
    let text_class = {
        let wrap = wrap.clone();
        move || {
            let base = LINE_TEXT_BASE;
            if wrap.get() {
                base.merge(LINE_TEXT_WRAP)
            } else {
                base.merge(LINE_TEXT_NOWRAP)
            }
        }
    };
    let mut content = rich_text().class(text_class);
    for span in &line.spans {
        let piece = &line.text[span.range.clone()];
        if !piece.is_empty() {
            content = content.child(text(piece.to_string()).class(token_class(span.kind)));
        }
    }
    let number_view = Show::new(
        line_numbers,
        move || view! { <span class={LINE_NUMBER_CLASS}>{number.to_string()}</span> },
        || (),
    );
    let mut row = div().class(row_class).child(number_view).child(content);
    if let Some(diff) = diff {
        row = row.attr("data-diff", diff.to_string());
    }
    row
}

fn copy_now(
    cx: &mut EventCtx<'_>,
    source: &Prop<String>,
    copied: Signal<bool>,
    pending: &Rc<Cell<Option<TimerId>>>,
) {
    let text = source.with_untracked(Clone::clone);
    cx.clipboard().write(&text);
    if let Some(id) = pending.take() {
        cx.cancel_timer(id);
    }
    copied.set(true);
    let copied_timer = copied;
    let pending_timer = Rc::clone(pending);
    let id = cx.schedule_at(cx.now() + COPY_FEEDBACK, move || {
        pending_timer.set(None);
        copied_timer.try_set(false);
    });
    pending.set(Some(id));
}

fn copy_button(
    source: Prop<String>,
    copied: Signal<bool>,
    pending: Rc<Cell<Option<TimerId>>>,
) -> impl View {
    let label = move || {
        if copied.get() {
            String::from("Copied")
        } else {
            String::from("Copy")
        }
    };
    let copy_click = {
        let source = source.clone();
        let pending = Rc::clone(&pending);
        move |cx: &mut EventCtx<'_>| copy_now(cx, &source, copied, &pending)
    };
    let copy_key_down = {
        let source = source.clone();
        let pending = Rc::clone(&pending);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state == KeyState::Pressed
                && !key.repeat
                && matches!(key.key, Key::Named(NamedKey::Enter))
            {
                copy_now(cx, &source, copied, &pending);
            }
        }
    };
    let copy_key_up = {
        let source = source.clone();
        let pending = Rc::clone(&pending);
        move |cx: &mut EventCtx<'_>| {
            let InputEvent::Key(key) = cx.input() else {
                return;
            };
            if key.state == KeyState::Released && matches!(key.key, Key::Named(NamedKey::Space)) {
                copy_now(cx, &source, copied, &pending);
            }
        }
    };
    view! {
        <div
            class="flex shrink-0 items-center"
            on:click={copy_click}
            on:key-down={copy_key_down}
            on:key-up={copy_key_up}
        >
            <Pressable
                label={label}
                class={COPY_BUTTON_CLASS}
                test_id="code-block-copy"
            >
                <Show when={move || copied.get()}>
                    <svg
                        src={rui::icons::CHECK.svg()}
                        class="size-3.5 shrink-0"
                        aria-hidden="true"
                    />
                </Show>
                <Show when={move || !copied.get()}>
                    <svg
                        src={rui::icons::COPY.svg()}
                        class="size-3.5 shrink-0"
                        aria-hidden="true"
                    />
                </Show>
            </Pressable>
        </div>
    }
}

/// Highlight worker state for sources above [`LARGE_SOURCE_THRESHOLD`].
///
/// One worker runs at a time; a source that arrives while it runs waits in
/// `pending` and is highlighted once the worker finishes.
#[derive(Default)]
struct HighlightState {
    /// Source, language, and lines of the last applied highlight.
    highlighted: Option<(String, Option<Language>, Vec<CodeLine>)>,
    /// Source and language the running worker is highlighting.
    in_flight: Option<(String, Option<Language>)>,
    /// Newest source and language to highlight once the worker finishes.
    pending: Option<(String, Option<Language>)>,
}

/// Builds the display lines for a large source: the highlighted lines of the
/// unchanged prefix plus the plain lines for the rest. The last line of the
/// highlighted source stays plain when it is partial (no trailing newline),
/// because an append may have grown it. Shared by the source effect and the
/// worker result effect.
fn highlighted_prefix_lines(
    highlighted: Option<&(String, Option<Language>, Vec<CodeLine>)>,
    language: Option<Language>,
    source: &str,
    plain_lines: &[CodeLine],
) -> Vec<CodeLine> {
    let mut display = Vec::with_capacity(plain_lines.len());
    if let Some((highlighted_source, highlighted_language, highlighted_lines)) = highlighted
        && *highlighted_language == language
        && source.starts_with(highlighted_source.as_str())
    {
        let keep = if highlighted_source.ends_with('\n') {
            highlighted_lines.len()
        } else {
            highlighted_lines.len().saturating_sub(1)
        }
        .min(plain_lines.len());
        display.extend_from_slice(&highlighted_lines[..keep]);
    }
    display.extend_from_slice(&plain_lines[display.len()..]);
    display
}

/// A syntax-highlighted code block with a header, language label and copy
/// button.
///
/// `source` is reactive; appending text updates only the changed lines and
/// large sources are highlighted on a worker thread while the plain text is
/// shown at once. Unchanged `source` and `language` values do nothing, so a
/// parent update that leaves the block alone neither rebuilds the lines nor
/// starts a new highlight. While a large source grows, the highlighted lines
/// of the unchanged prefix keep their styles and one worker runs at a time: a
/// source that arrives during a highlight is highlighted once the worker
/// finishes, and a worker result that is already outdated but still covers an
/// unchanged prefix is shown as that prefix instead of being dropped.
/// Crossing the large-source threshold seeds the highlight from the last
/// small source, so the complete lines keep their styles in the next frame.
/// `language` is the name written after a Markdown fence (for
/// example `"rs"`, `"tsx"` or `"diff"`); unknown or disabled names fall back
/// to plain text and keep the raw name in the header. `title` adds a file name
/// or title to the header. `line_numbers` shows a selectable-excluded gutter,
/// `copy` shows the copy button (on by default) which copies the exact source,
/// and `wrap` wraps long lines instead of scrolling horizontally. `class` is
/// reactive and merges over the root style.
///
/// The copy button works by pointer, Enter and Space, changes to a check mark
/// for 1.5 seconds, and copies the original source including CRLF, tabs,
/// trailing spaces and no final newline, even while a large source is still
/// highlighting.
#[component]
pub fn CodeBlock(
    source: Prop<String>,
    #[prop(default)] language: Prop<String>,
    #[prop(default)] title: Prop<String>,
    #[prop(default)] line_numbers: Prop<bool>,
    #[prop(default = true)] copy: Prop<bool>,
    #[prop(default)] wrap: Prop<bool>,
    class: Prop<Class>,
) -> impl View {
    let lines = signal(Vec::<CodeLine>::new());
    let result = signal(None::<(String, Option<Language>, Vec<CodeLine>)>);
    let ready = signal(true);
    let copied = signal(false);
    let pending_copy = Rc::new(Cell::new(None::<TimerId>));
    let sync_model = Rc::new(RefCell::new(CodeModel::new(None)));
    let plain_model = Rc::new(RefCell::new(CodeModel::new(None)));
    let last = Rc::new(RefCell::new(None::<(String, String)>));
    let highlight = Rc::new(RefCell::new(HighlightState::default()));

    {
        let source_prop = source.clone();
        let language_prop = language.clone();
        let sync_model_for_effect = Rc::clone(&sync_model);
        let plain_model_for_effect = Rc::clone(&plain_model);
        let last_for_effect = Rc::clone(&last);
        let highlight_for_effect = Rc::clone(&highlight);
        let result_for_effect = result;
        effect(move || {
            let source_text = source_prop.get();
            let language_name = language_prop.get();
            // Unchanged source and language do nothing: no line rebuild, no
            // new highlight worker.
            let crossing = {
                let last = last_for_effect.borrow();
                if let Some((last_source, last_language)) = last.as_ref()
                    && *last_source == source_text
                    && *last_language == language_name
                {
                    return;
                }
                // Growing across the threshold seeds the highlight from the
                // sync model below, so the copy happens only at the crossing.
                last.as_ref().is_some_and(|(last_source, _)| {
                    last_source.len() <= LARGE_SOURCE_THRESHOLD
                        && source_text.len() > LARGE_SOURCE_THRESHOLD
                })
            };
            *last_for_effect.borrow_mut() = Some((source_text.clone(), language_name.clone()));
            let language = Language::from_name(&language_name);
            if source_text.len() > LARGE_SOURCE_THRESHOLD {
                if crossing {
                    // The sync model still holds the last small source with
                    // its highlighted lines; seed the highlight from it so the
                    // complete lines keep their styles in the next frame.
                    let sync = sync_model_for_effect.borrow();
                    highlight_for_effect.borrow_mut().highlighted = Some((
                        sync.source().to_string(),
                        sync.language(),
                        sync.lines().to_vec(),
                    ));
                }
                // The plain model appends incrementally; the highlighted
                // lines of an unchanged prefix keep their styles while the
                // worker runs.
                let display = {
                    let mut plain = plain_model_for_effect.borrow_mut();
                    plain.set_source(&source_text);
                    let state = highlight_for_effect.borrow();
                    highlighted_prefix_lines(
                        state.highlighted.as_ref(),
                        language,
                        &source_text,
                        plain.lines(),
                    )
                };
                lines.set(display);
                ready.set(false);
                // Single flight: one worker at a time. A source that arrives
                // while the worker runs is highlighted once it finishes.
                let mut state = highlight_for_effect.borrow_mut();
                if state.in_flight.is_some() {
                    state.pending = Some((source_text, language));
                } else {
                    state.in_flight = Some((source_text.clone(), language));
                    let sender = result_for_effect.sender();
                    let worker_source = source_text.clone();
                    spawn_highlight(source_text, language, move |highlighted| {
                        sender.update(move |slot| {
                            *slot = Some((worker_source, language, highlighted));
                        });
                    });
                }
            } else {
                let mut model = sync_model_for_effect.borrow_mut();
                if model.language() != language {
                    model.set_language(language);
                }
                model.set_source(&source_text);
                lines.set(model.lines().to_vec());
                drop(model);
                ready.set(true);
                let mut state = highlight_for_effect.borrow_mut();
                state.highlighted = None;
                state.pending = None;
            }
        });
    }
    {
        let last_for_result = Rc::clone(&last);
        let highlight_for_result = Rc::clone(&highlight);
        let plain_model_for_result = Rc::clone(&plain_model);
        let result_for_result = result;
        effect(move || {
            let Some((source_text, language, highlighted)) = result_for_result.get() else {
                return;
            };
            enum Action {
                Apply(Vec<CodeLine>),
                ShowPrefix(Vec<CodeLine>),
                Drop,
            }
            let (action, spawn) = {
                let mut state = highlight_for_result.borrow_mut();
                if state
                    .in_flight
                    .as_ref()
                    .is_some_and(|(flying_source, flying_language)| {
                        *flying_source == source_text && *flying_language == language
                    })
                {
                    state.in_flight = None;
                }
                let current = last_for_result.borrow().clone();
                let Some((current_source, current_language_name)) = current else {
                    return;
                };
                let current_language = Language::from_name(&current_language_name);
                if current_source == source_text && current_language == language {
                    state.pending = None;
                    state.highlighted =
                        Some((source_text.clone(), language, highlighted.clone()));
                    (Action::Apply(highlighted), None)
                } else {
                    // The worker finished on an outdated source. When it has
                    // the current language and the current source starts with
                    // its source, its lines still describe an unchanged
                    // prefix: store them (unless a longer highlight is
                    // already stored) and show them with the plain rest while
                    // the block stays not ready. Otherwise the result is
                    // dropped. Either way the pending source is highlighted
                    // now that the worker is free.
                    let spawn = state.pending.take();
                    if language == current_language
                        && current_source.starts_with(source_text.as_str())
                    {
                        let replace = state.highlighted.as_ref().is_none_or(
                            |(stored_source, _, _)| stored_source.len() < source_text.len(),
                        );
                        if replace {
                            state.highlighted =
                                Some((source_text.clone(), language, highlighted));
                        }
                        let mut plain = plain_model_for_result.borrow_mut();
                        plain.set_source(&current_source);
                        let display = highlighted_prefix_lines(
                            state.highlighted.as_ref(),
                            current_language,
                            &current_source,
                            plain.lines(),
                        );
                        (Action::ShowPrefix(display), spawn)
                    } else {
                        (Action::Drop, spawn)
                    }
                }
            };
            match action {
                Action::Apply(highlighted) => {
                    lines.set(highlighted);
                    ready.set(true);
                }
                Action::ShowPrefix(display) => {
                    lines.set(display);
                    ready.set(false);
                }
                Action::Drop => {}
            }
            if let Some((next_source, next_language)) = spawn {
                highlight_for_result.borrow_mut().in_flight =
                    Some((next_source.clone(), next_language));
                let sender = result_for_result.sender();
                let worker_source = next_source.clone();
                spawn_highlight(next_source, next_language, move |highlighted| {
                    sender.update(move |slot| {
                        *slot = Some((worker_source, next_language, highlighted));
                    });
                });
            }
        });
    }

    let merged_root = {
        let user = class;
        move || ROOT_CLASS.merge(user.get())
    };
    let title_visible = {
        let title = title.clone();
        move || !title.get().is_empty()
    };
    let title_show = {
        let title = title;
        Show::new(
            title_visible,
            move || {
                let title = title.clone();
                view! { <span class={HEADER_TITLE_CLASS}>{move || title.get()}</span> }
            },
            || (),
        )
    };
    let language_text = {
        let language = language;
        move || language_label(&language.get())
    };
    let lines_class = {
        let wrap = wrap.clone();
        move || {
            if wrap.get() {
                LINES_WRAP_CLASS
            } else {
                LINES_SCROLL_CLASS
            }
        }
    };
    let copy_show = {
        let source = source.clone();
        let pending = Rc::clone(&pending_copy);
        Show::new(
            copy,
            move || copy_button(source.clone(), copied, Rc::clone(&pending)),
            || (),
        )
    };
    let body = {
        let line_numbers = line_numbers;
        let wrap = wrap;
        view! {
            <For each={move || lines.get()} key={|line: &CodeLine| line.key()}>
                {line_row(item.clone(), line_numbers.clone(), wrap.clone())}
            </For>
        }
    };
    view! {
        <div class={merged_root} data-state={move || if ready.get() { "ready" } else { "pending" }}>
            <div class={HEADER_CLASS}>
                <div class="flex min-w-0 items-center gap-2">
                    {title_show}
                    <span class={HEADER_LANGUAGE_CLASS}>{language_text}</span>
                </div>
                {copy_show}
            </div>
            <div class={CONTENT_CLASS} data-code-block-content>
                <div class={lines_class}>
                    {body}
                </div>
            </div>
        </div>
    }
}

/// A Rust code block with a title and the copy button.
#[story]
pub fn default() -> impl View {
    let source = "fn main() {\n    let values = [1, 2, 3];\n    for value in values {\n        println!(\"{value}\");\n    }\n}";
    view! {
        <CodeBlock source={source} language="rs" title="src/main.rs" />
    }
}

/// A TypeScript block with line numbers and a URL string.
#[story]
pub fn line_numbers() -> impl View {
    let source = "const endpoint = \"https://rust-ui.dev/docs\";\nexport async function load() {\n  return fetch(endpoint).then((response) => response.json())\n}";
    view! {
        <CodeBlock
            source={source}
            language="tsx"
            title="src/load.tsx"
            line_numbers=true
        />
    }
}

/// Several languages in one column: Rust, TypeScript, Python, HTML, JSON and
/// a wrapped block with a very long line.
#[story]
pub fn languages() -> impl View {
    let rust = "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}";
    let ts = "type Result<T> = { ok: true; value: T } | { ok: false; error: string };\nconst parse = <T>(text: string): Result<T> => ({ ok: true, value: JSON.parse(text) as T });";
    let python = "def fib(n: int) -> int:\n    \"\"\"Return the n-th Fibonacci number.\"\"\"\n    return n if n < 2 else fib(n - 1) + fib(n - 2)";
    let html = "<section class=\"card\">\n  <!-- greeting -->\n  <h1>Hello, <em>world</em>!</h1>\n</section>";
    let json = "{\n  \"name\": \"rust-ui\",\n  \"version\": \"0.1.0\",\n  \"tags\": [\"rust\", \"ui\"]\n}";
    let long = "const message = \"A very long line that must wrap inside the code block instead of pushing the page sideways when wrapping is enabled.\";";
    view! {
        <div class="flex w-full max-w-xl flex-col gap-3">
            <CodeBlock source={rust} language="rs" line_numbers=true />
            <CodeBlock source={ts} language="tsx" />
            <CodeBlock source={python} language="py" line_numbers=true />
            <CodeBlock source={html} language="html" />
            <CodeBlock source={json} language="json" line_numbers=true />
            <CodeBlock source={long} language="ts" wrap=true />
        </div>
    }
}

/// A unified diff with context, removed and added lines, line numbers and a
/// title.
#[story]
pub fn diff() -> impl View {
    let patch = "diff --git a/src/greeting.tsx b/src/greeting.tsx\n--- a/src/greeting.tsx\n+++ b/src/greeting.tsx\n@@ -1,4 +1,5 @@\n export function Greeting({ name }: { name: string }) {\n-  return <p>Hello, {name}</p>\n+  return <p className=\"text-sm\">\n+    Hello, {name}!\n+  </p>\n }";
    view! {
        <div class="w-full max-w-xl">
            <CodeBlock
                source={patch}
                language="diff"
                title="src/greeting.tsx"
                line_numbers=true
            />
        </div>
    }
}

/// A streaming block with a button that appends lines to the reactive source.
#[story]
pub fn streaming() -> impl View {
    let source = signal(String::from("fn main() {\n"));
    let chunks = [
        "    let count = 0;\n",
        "    for line in std::io::stdin().lines() {\n",
        "        println!(\"{line:?}\");\n",
        "    }\n",
        "}\n",
    ];
    let next = signal(0_usize);
    let append = move || {
        let index = next.get();
        if let Some(chunk) = chunks.get(index) {
            source.update(|text| text.push_str(chunk));
            next.set(index + 1);
        }
    };
    view! {
        <div class="flex w-full max-w-xl flex-col gap-3">
            <CodeBlock
                source={source}
                language="rs"
                title="streaming.rs"
                line_numbers=true
            />
            <button class="rounded-md border border-border px-3 py-1 text-sm" on:click={move |_cx: &mut EventCtx<'_>| append()}>
                {move || if next.get() < chunks.len() { "Stream next line" } else { "Streamed" }}
            </button>
        </div>
    }
}

/// An unknown language name falls back to plain text with the raw label.
#[story]
pub fn unknown_language() -> impl View {
    let source = "graph TD\n  A[Start] --> B{Ready?}\n  B -->|yes| C[Ship it]\n  B -->|no| D[Wait]";
    view! {
        <div class="w-full max-w-xl">
            <CodeBlock source={source} language="mermaid" title="flow.mmd" />
        </div>
    }
}
```
::

## Installation

:cli-command{command="add code-block"}

## Features and languages

`cargo rui add code-block` adds the facade features `code`, `code-all` and
`icons` to `Cargo.toml`. The facade keeps `code` language-free so applications
can choose only the lexers they ship:

- `code` brings `rui::code` and `rui::code_view` without languages; every
  source is rendered as plain text.
- `code-rust`, `code-typescript`, `code-javascript`, `code-python`,
  `code-json`, `code-toml`, `code-yaml`, `code-html`, `code-css`, `code-bash`,
  `code-sql`, `code-go`, `code-c`, `code-cpp`, `code-markdown` and `code-diff`
  each enable one language.
- `code-all` enables every language. The item requests it so that a freshly
  added code block highlights every fence name a Markdown document can use
  without extra manual steps; replace `code-all` with individual features in
  `Cargo.toml` to trim the binary.

`language` accepts the name written after a Markdown fence, such as `"rs"`,
`"tsx"` or `"diff"`. Known names resolve through `rui::code::Language::from_name`
and display the language name (`Rust`, `TypeScript`, `Diff`) in the header.
Unknown or disabled names fall back to plain text and keep the raw name in the
header; an empty name shows `Plain text`.

The item brings the `code-plain`, `code-keyword`, `code-type`, `code-function`,
`code-string`, `code-number`, `code-comment`, `code-operator`,
`code-punctuation`, `code-property`, `code-attribute`, `code-constant`,
`code-tag`, `code-regexp`, `code-heading`, `code-link`, `code-emphasis`,
`code-lifetime`, `code-variable`, `code-inserted`, `code-deleted` and
`code-meta` tokens in light and dark. Every token color has at least 4.5:1
contrast on the block's `muted` background in both themes, checked by the
fixture test `registry_code_block_tokens_meet_contrast_in_light_and_dark`.
Diff rows keep the `+`/`-` sign from the source and add a tinted row, so the
meaning does not depend on color alone.

Streaming `source` values that start with the previous source use
`Highlighter::append` and rebuild only the changed lines. Sources longer than
16 KiB (`rui::code_view::LARGE_SOURCE_THRESHOLD`) show plain text at once and
are highlighted on a worker thread; outdated results are dropped and unmounting
while the worker runs is safe. The copy button copies the exact `source`
including CRLF, tabs, trailing spaces and a missing final newline, also while a
large source is still highlighting. `src/ui/code_block.rs` stays readable by
using the documented `rui::code_view` line model and worker from the facade.

## Ownership

Copies the component source to `src/ui/code_block.rs` and wires `pub mod` in `src/ui/mod.rs`.

## Stories

- `default` — `cargo rui screenshot code-block --story default`
- `line_numbers` — `cargo rui screenshot code-block --story line_numbers`
- `languages` — `cargo rui screenshot code-block --story languages`
- `diff` — `cargo rui screenshot code-block --story diff`
- `streaming` — `cargo rui screenshot code-block --story streaming`
- `unknown_language` — `cargo rui screenshot code-block --story unknown_language`
