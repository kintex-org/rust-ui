//! The diff view: a virtualized list of highlighted lines.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use rui::code::TokenKind;
use rui::events::{InputEvent, Key, KeyState, NamedKey};
use rui::icons;
use rui::prelude::*;
use rui::primitives::virtual_list::{ScrollAlign, VirtualList, VirtualListHandle};
use rui::tree::BuildCx;
use rui::tree::NodeId;
use rui::view::NodeRef;
use rui::{Length, StyleProp};

use super::button::{Button, ButtonProps, Size, Variant};
use super::common::{kind_mark, placeholder};
use super::diff_model::{DiffDoc, Row, RowKind};
use super::items::spinner::{Spinner, SpinnerProps};
use crate::AppState;
use crate::git::{ChangeKind, DiffBody, DiffTarget, HunkMode, LineKind};
use crate::state::DiffState;

const ROW_HEIGHT: f32 = 22.0;
/// Advance of one character of the 12 px monospace font.
const CHARACTER_WIDTH: f32 = 7.2;
/// Line numbers and sign in front of the code.
const GUTTER_WIDTH: f32 = 112.0;

/// The diff of the selected file of the changes view.
pub(crate) fn changes_diff(state: AppState, focus: NodeRef) -> impl View {
    let diff = state.ui.diff;
    move || match diff.get() {
        DiffState::Empty => AnyView::new(placeholder(
            icons::FILE_DIFF,
            "No file selected",
            "Choose a file on the left to see what changed.",
            None,
        )),
        DiffState::Loading => AnyView::new(loading()),
        DiffState::Failed(error) => AnyView::new(placeholder(
            icons::TRIANGLE_ALERT,
            "Could not read the diff",
            error,
            None,
        )),
        DiffState::Ready(doc) => AnyView::new(document(state.clone(), doc, true, focus.clone())),
    }
}

/// The diff of a file of a commit, which cannot be changed.
pub(crate) fn commit_diff(state: AppState) -> impl View {
    let diff = state.ui.commit_diff;
    let focus = NodeRef::new();
    move || match diff.get() {
        DiffState::Empty => AnyView::new(text("")),
        DiffState::Loading => AnyView::new(loading()),
        DiffState::Failed(error) => AnyView::new(placeholder(
            icons::TRIANGLE_ALERT,
            "Could not read the diff",
            error,
            None,
        )),
        DiffState::Ready(doc) => AnyView::new(document(state.clone(), doc, false, focus.clone())),
    }
}

fn loading() -> impl View {
    view! {
        <div class="flex h-full w-full items-center justify-center gap-2 text-sm text-muted-foreground" test_id="diff-loading">
            <Spinner/>
            "Reading the diff…"
        </div>
    }
}

fn notice(doc: &DiffDoc) -> Option<(rui::icons::Icon, &'static str, &'static str)> {
    let file = doc.target.file();
    Some(match &doc.diff.body {
        DiffBody::Binary => (
            icons::FILE_DIFF,
            "Binary file",
            "The content is not text, so there are no lines to compare.",
        ),
        DiffBody::TooLarge => (
            icons::FILE_DIFF,
            "Too large to show",
            "This diff is over 8 MB or 100,000 lines. The file can still be staged as a whole.",
        ),
        DiffBody::Conflict => (
            icons::TRIANGLE_ALERT,
            "Merge conflict",
            "Resolve the conflict in your editor, then stage the file.",
        ),
        DiffBody::Text(hunks) if hunks.is_empty() => (
            icons::FILE_DIFF,
            "No lines changed",
            match file.kind {
                ChangeKind::Renamed => "The file was renamed and its content is unchanged.",
                ChangeKind::Untracked | ChangeKind::Added => "The file is empty.",
                _ => "Only the mode or the metadata of the file changed.",
            },
        ),
        DiffBody::Text(_) => return None,
    })
}

struct Document {
    state: AppState,
    doc: Arc<DiffDoc>,
    interactive: bool,
    focus: NodeRef,
}

fn document(state: AppState, doc: Arc<DiffDoc>, interactive: bool, focus: NodeRef) -> Document {
    Document {
        state,
        doc,
        interactive,
        focus,
    }
}

impl View for Document {
    fn mount(self, cx: &mut BuildCx<'_>) -> NodeId {
        let Self {
            state,
            doc,
            interactive,
            focus,
        } = self;
        let tree = cx.handle();
        let list: Rc<RefCell<Option<VirtualListHandle>>> = Rc::default();
        // Staging a hunk reloads the diff; stay at the hunk that follows it.
        let hunk = if interactive {
            state.ui.hunk.get_untracked()
        } else {
            0
        };
        if let Some(row) = doc.hunk_rows.get(hunk).copied().filter(|_| hunk > 0) {
            let list = list.clone();
            tree.schedule_at(tree.now(), move || {
                if let Some(list) = list.borrow().as_ref() {
                    list.scroll_to_index(row, ScrollAlign::Start);
                }
            });
        }
        let header = header(state.clone(), &doc, interactive);
        let body = match notice(&doc) {
            Some((glyph, title, description)) => {
                AnyView::new(placeholder(glyph, title, description, None))
            }
            None => AnyView::new(lines(state.clone(), doc.clone(), interactive, list.clone())),
        };
        let on_key = keys(state, doc, interactive, list);
        view! {
            <div class="flex h-full w-full min-w-0 flex-col">
                {header}
                <div
                    class="flex min-h-0 w-full flex-1 flex-col outline-none border border-transparent focus-visible:border-ring"
                    node_ref={focus}
                    tabindex="0"
                    role="region"
                    label="Diff"
                    test_id="diff"
                    on:key-down={on_key}
                >
                    {body}
                </div>
            </div>
        }
        .mount(cx)
    }
}

fn keys(
    state: AppState,
    doc: Arc<DiffDoc>,
    interactive: bool,
    list: Rc<RefCell<Option<VirtualListHandle>>>,
) -> impl Fn(&mut EventCtx<'_>) + 'static {
    // The first row in view, as far as the keys moved it.
    let top = std::cell::Cell::new(0_usize);
    move |cx: &mut EventCtx<'_>| {
        let InputEvent::Key(event) = cx.input() else {
            return;
        };
        if event.state != KeyState::Pressed || event.modifiers.meta || event.modifiers.control {
            return;
        }
        let scroll = |row: usize| {
            let row = row.min(doc.rows.len().saturating_sub(1));
            top.set(row);
            if let Some(list) = list.borrow().as_ref() {
                list.scroll_to_index(row, ScrollAlign::Start);
            }
        };
        let jump = |step: isize| {
            let last = doc.hunk_rows.len().saturating_sub(1);
            let hunk = state
                .ui
                .hunk
                .get_untracked()
                .saturating_add_signed(step)
                .min(last);
            state.ui.hunk.set(hunk);
            if let Some(row) = doc.hunk_rows.get(hunk) {
                scroll(*row);
            }
        };
        let current = state.ui.hunk.get_untracked();
        let staged = matches!(doc.target, DiffTarget::Staged(_));
        match &event.key {
            Key::Named(NamedKey::ArrowDown) => scroll(top.get() + 3),
            Key::Named(NamedKey::ArrowUp) => scroll(top.get().saturating_sub(3)),
            Key::Named(NamedKey::PageDown) => scroll(top.get() + 25),
            Key::Named(NamedKey::PageUp) => scroll(top.get().saturating_sub(25)),
            Key::Named(NamedKey::Home) => scroll(0),
            Key::Named(NamedKey::End) => scroll(usize::MAX),
            Key::Character(key) if interactive && (key == "]" || key == "n") => jump(1),
            Key::Character(key) if interactive && (key == "[" || key == "p") => jump(-1),
            Key::Character(key) if interactive && key == "s" => {
                let mode = if staged {
                    HunkMode::Unstage
                } else {
                    HunkMode::Stage
                };
                state.hunk_action(current, mode);
            }
            Key::Character(key) if interactive && key == "d" => {
                state.hunk_action(current, HunkMode::Discard);
            }
            _ => return,
        }
        cx.prevent_default();
    }
}

fn header(state: AppState, doc: &DiffDoc, interactive: bool) -> impl View + use<> {
    let file = doc.target.file().clone();
    let path = match &file.orig {
        Some(orig) => format!("{} → {}", orig.display(), file.path.display()),
        None => file.path.display(),
    };
    let added = (doc.diff.added > 0).then(|| format!("+{}", doc.diff.added));
    let removed = (doc.diff.removed > 0).then(|| format!("−{}", doc.diff.removed));
    let actions = interactive.then(|| {
        let staged = matches!(doc.target, DiffTarget::Staged(_));
        let busy = state.ui.busy;
        let toggle = state.clone();
        let discard = (!staged && file.kind != ChangeKind::Conflicted).then(|| {
            let state = state.clone();
            let file = file.clone();
            view! {
                <Button
                    variant={Variant::Ghost}
                    size={Size::Xs}
                    test_id="discard-file"
                    disabled={move || busy.get().is_some()}
                    on_press={move |()| state.ask_discard(vec![file.clone()])}
                >
                    "Discard…"
                </Button>
            }
        });
        view! {
            <div class="flex shrink-0 items-center gap-1">
                {discard}
                <Button
                    variant={Variant::Outline}
                    size={Size::Xs}
                    test_id="toggle-file"
                    disabled={move || busy.get().is_some()}
                    on_press={move |()| toggle.toggle_selected()}
                >
                    {if staged { "Unstage file" } else { "Stage file" }}
                </Button>
            </div>
        }
    });
    view! {
        <div class="flex h-10 w-full shrink-0 items-center gap-2 border-b border-border px-3" test_id="diff-header">
            {kind_mark(file.kind)}
            <span class="min-w-0 truncate font-mono text-xs">{path}</span>
            <span class="shrink-0 font-mono text-xs text-added">{added.unwrap_or_default()}</span>
            <span class="shrink-0 font-mono text-xs text-removed">{removed.unwrap_or_default()}</span>
            <div class="min-w-0 flex-1"/>
            {actions}
        </div>
    }
}

fn lines(
    state: AppState,
    doc: Arc<DiffDoc>,
    interactive: bool,
    list: Rc<RefCell<Option<VirtualListHandle>>>,
) -> impl View {
    let width = GUTTER_WIDTH + CHARACTER_WIDTH * doc.columns as f32;
    let rows: Vec<(usize, Arc<Row>)> = doc.rows.iter().cloned().enumerate().collect();
    let row_doc = doc.clone();
    let virtual_list = VirtualList::new(
        rows,
        |(index, _): &(usize, Arc<Row>)| *index,
        move |(_, row): &(usize, Arc<Row>), _| match row.kind {
            RowKind::Hunk => AnyView::new(hunk_row(state.clone(), &row_doc, row, interactive)),
            RowKind::Line(kind) => AnyView::new(line_row(kind, row)),
        },
    )
    .row_height(ROW_HEIGHT)
    .overscan(8)
    .class(tw!("h-full w-full"))
    .label("Changed lines")
    .handle(list);
    view! {
        <div class="flex min-h-0 w-full flex-1 flex-col overflow-x-auto overflow-y-hidden">
            <div
                class="flex min-h-0 w-full flex-1 flex-col"
                style={move |style: rui::InlineStyle| style.prop(StyleProp::MinWidth(Length::Px(width)))}
            >
                {virtual_list}
            </div>
        </div>
    }
}

fn hunk_row(state: AppState, doc: &DiffDoc, row: &Row, interactive: bool) -> impl View + use<> {
    let index = row.hunk;
    let selected = state.ui.hunk;
    let class = move || {
        let base = tw!("flex h-[22px] w-full items-center gap-1 border-l-2 bg-hunk pl-1");
        if interactive && selected.get() == index {
            base.merge(tw!("border-primary"))
        } else {
            base.merge(tw!("border-transparent"))
        }
    };
    let actions = (interactive && doc.diff.partial).then(|| {
        let busy = state.ui.busy;
        let staged = matches!(doc.target, DiffTarget::Staged(_));
        let toggle = state.clone();
        let (label, mode) = if staged {
            ("Unstage hunk", HunkMode::Unstage)
        } else {
            ("Stage hunk", HunkMode::Stage)
        };
        let discard = (!staged).then(|| {
            let state = state.clone();
            view! {
                <Button
                    variant={Variant::Ghost}
                    size={Size::Xs}
                    class="h-[18px] px-1.5 text-[11px]"
                    label="Discard hunk"
                    test_id={format!("discard-hunk-{index}")}
                    disabled={move || busy.get().is_some()}
                    on_press={move |()| {
                        state.ui.hunk.set(index);
                        state.hunk_action(index, HunkMode::Discard);
                    }}
                >
                    "Discard"
                </Button>
            }
        });
        view! {
            <div class="flex shrink-0 items-center gap-1">
                <Button
                    variant={Variant::Outline}
                    size={Size::Xs}
                    class="h-[18px] px-1.5 text-[11px]"
                    test_id={format!("hunk-{index}")}
                    disabled={move || busy.get().is_some()}
                    on_press={move |()| {
                        toggle.ui.hunk.set(index);
                        toggle.hunk_action(index, mode);
                    }}
                >
                    {label}
                </Button>
                {discard}
            </div>
        }
    });
    let header = row.text.clone();
    view! {
        <div class={class}>
            {actions}
            <span class="whitespace-pre pl-2 font-mono text-[11px] text-muted-foreground">{header}</span>
        </div>
    }
}

fn line_row(kind: LineKind, row: &Row) -> impl View + use<> {
    let (line, gutter, sign) = match kind {
        LineKind::Added => (
            tw!("bg-added-line"),
            tw!("bg-added-gutter"),
            tw!("text-added"),
        ),
        LineKind::Removed => (
            tw!("bg-removed-line"),
            tw!("bg-removed-gutter"),
            tw!("text-removed"),
        ),
        LineKind::Context | LineKind::NoNewline => (Class::EMPTY, Class::EMPTY, Class::EMPTY),
    };
    let number = tw!("h-full w-12 shrink-0 pr-2 text-right leading-[22px] text-muted-foreground")
        .merge(gutter);
    let old = row.old_no.map(|n| n.to_string()).unwrap_or_default();
    let new = row.new_no.map(|n| n.to_string()).unwrap_or_default();
    let mut code = rich_text().class(if kind == LineKind::NoNewline {
        tw!("whitespace-pre italic text-muted-foreground")
    } else {
        tw!("whitespace-pre text-code-plain")
    });
    // Spans leave gaps only where there is nothing to color.
    let mut end = 0;
    for span in &row.spans {
        if let (Some(gap), Some(piece)) = (
            row.text.get(end..span.range.start),
            row.text.get(span.range.clone()),
        ) {
            if !gap.is_empty() {
                code = code.child(text(gap.to_string()));
            }
            code = code.child(text(piece.to_string()).class(token_class(span.kind)));
            end = span.range.end;
        }
    }
    if let Some(rest) = row.text.get(end..).filter(|rest| !rest.is_empty()) {
        code = code.child(text(rest.to_string()));
    }
    let mark = kind.sign().to_string();
    view! {
        <div class={tw!("flex h-[22px] w-full items-center font-mono text-xs").merge(line)}>
            <span class={number.clone()}>{old}</span>
            <span class={number}>{new}</span>
            <span class={tw!("w-4 shrink-0 text-center").merge(sign)}>{mark}</span>
            {code}
        </div>
    }
}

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
