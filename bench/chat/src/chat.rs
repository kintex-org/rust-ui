//! The chat view: Markdown messages in a virtualized streaming list, and the
//! composer.

use rui::prelude::*;
use rui::primitives::text_area::{TextArea, TextAreaProps};
use rui::primitives::virtual_list::{RowHeightMode, RowState, VirtualList};

use crate::icons::{self, icon};
use crate::markdown::{Markdown, MarkdownProps};
use crate::state::{AppState, Author, Message};

/// Secondary, muted text.
const MUTED: Class = tw!("text-zinc-500 dark:text-zinc-400");
/// Header and composer surfaces and their borders.
const BAR: Class = tw!("border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-950");
/// The user message bubble.
const BUBBLE_USER: Class = tw!("bg-indigo-600 text-white dark:bg-indigo-500");
/// The agent message bubble.
const BUBBLE_AGENT: Class = tw!("bg-zinc-100 text-zinc-900 dark:bg-zinc-800/80 dark:text-zinc-100");
/// The agent avatar tile.
const AVATAR: Class = tw!("bg-linear-to-br from-indigo-500 to-violet-600 text-white shadow-sm");
/// The message field, with the accent as focus ring.
const INPUT: Class = tw!(
    "border-zinc-200 bg-white text-zinc-900 shadow-sm focus:border-indigo-500 focus:ring-2 focus:ring-indigo-500/25 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
);
/// The send button.
const SEND_BUTTON: Class = tw!(
    "flex h-10 w-10 items-center justify-center rounded-full bg-indigo-600 text-white shadow-sm hover:bg-indigo-500 active:bg-indigo-700 dark:bg-indigo-500"
);
/// Layout class of one message row inside the virtual list.
const MESSAGE_ROW: Class = tw!("mx-auto flex w-full max-w-3xl px-6 py-3");
/// Layout class of the label and content column of a message.
const MESSAGE_COLUMN: Class = tw!("flex min-w-0 flex-1 flex-col gap-1.5");
/// Layout class of a right-aligned (user) message row.
const ROW_USER: Class = tw!("items-end");
/// Layout class of a left-aligned (agent) message row.
const ROW_AGENT: Class = tw!("items-start");
/// Layout class of a message bubble.
const BUBBLE: Class = tw!("max-w-[85%] min-w-0 rounded-2xl px-4 py-2.5 text-sm leading-6");
/// Layout class of the composer row.
const COMPOSER: Class = tw!("border-t px-6 py-4");
/// Layout class of the status line above the composer.
const COMPOSER_STATUS: Class =
    tw!("mx-auto flex w-full max-w-3xl items-center justify-between gap-3 pb-2 text-xs");
/// Layout class of the jump-to-latest button.
const JUMP_BUTTON: Class = tw!(
    "rounded-full border border-zinc-200 bg-white px-3 py-1 text-xs font-medium text-zinc-700 shadow-sm hover:bg-zinc-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
);

/// One chat message rendered with the registry Markdown item.
///
/// The row reads its item from the reactive [`RowState`], so unchanged rows
/// keep their node ids while the last answer streams.
fn message_view(state: AppState, row: RowState<Message>) -> impl View {
    let item = row.item();
    let id = item.with_untracked(|message| message.id);
    let mine = item.with_untracked(|message| message.author == Author::User);
    let bubble = if mine { BUBBLE_USER } else { BUBBLE_AGENT };
    let alignment = if mine { ROW_USER } else { ROW_AGENT };
    let justify = if mine {
        tw!("justify-end")
    } else {
        tw!("justify-start")
    };
    let source = {
        let state = state.clone();
        move || state.message_markdown(id)
    };
    let streaming = {
        let state = state.clone();
        move || state.is_streaming_message(id)
    };
    let markdown_class = BUBBLE.merge(bubble).merge(tw!("w-fit max-w-full"));
    let on_link = move |_url: String| {};
    let on_task_toggle = move |_task: (usize, bool)| {};
    let avatar = if mine {
        AnyView::new(div())
    } else {
        AnyView::new(view! {
            <div
                class={AVATAR.merge(tw!("mr-3 mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-full"))}
            >
                {icon(icons::SPARK, tw!("h-4 w-4"))}
            </div>
        })
    };
    let author_label = move || item.get().author.label();
    view! {
        <div
            class={MESSAGE_ROW.merge(justify)}
            test_id={format!("message-{id}")}
        >
            {avatar}
            <div class={MESSAGE_COLUMN.merge(alignment)}>
                <span class={MUTED.merge(tw!("px-1 text-xs font-medium"))}>
                    {author_label}
                </span>
                <div class={markdown_class}>
                    <Markdown
                        source={source}
                        streaming={streaming}
                        on_link={on_link}
                        on_task_toggle={on_task_toggle}
                    />
                </div>
            </div>
        </div>
    }
}

/// Builds the jump-to-latest button fresh for the `Show` branch.
fn jump_button(state: AppState) -> impl View {
    let slot = state.list_handle;
    let jump = move |_cx: &mut EventCtx<'_>| {
        if let Some(handle) = slot.borrow().as_ref() {
            handle.scroll_to_end();
        }
    };
    view! {
        <button
            role="button"
            label="Jump to latest"
            test_id="jump-to-latest"
            class={JUMP_BUTTON}
            on:click={jump}
        >
            "Jump to latest"
        </button>
    }
}

/// The chat view: header, virtualized messages that follow the end while
/// streaming, follow/jump controls, and the composer.
///
/// The composer is a `TextArea`; Ctrl+Enter (Cmd+Enter on macOS) submits via
/// `on_submit`, and the send button does the same. The message list keeps the
/// end in view while the answer grows, releases following on an upward scroll,
/// and resumes through scrolling back or the "Jump to latest" action.
#[component]
pub fn Chat(state: AppState) -> impl View {
    let row_state = state.clone();
    let row = move |row: RowState<Message>| message_view(row_state.clone(), row);
    let copy_state = state.clone();
    let list = VirtualList::reactive(state.messages, |message: &Message| message.id, row)
        .row_height_mode(RowHeightMode::Measured { estimated: 96.0 })
        .overscan(3)
        .follow_end(true)
        .handle(state.list_handle.clone())
        .copy_text(move |message: &Message| copy_state.message_text(message.id))
        .label("Messages")
        .class(tw!("min-h-0 w-full flex-1 select-text"));

    let show_jump = {
        let slot = state.list_handle.clone();
        move || {
            slot.borrow()
                .as_ref()
                .is_some_and(|handle| !handle.at_end().get())
        }
    };
    let status_label = {
        let slot = state.list_handle.clone();
        move || {
            let (following, at_end) = slot
                .borrow()
                .as_ref()
                .map(|handle| (handle.following().get(), handle.at_end().get()))
                .unwrap_or((true, true));
            if following {
                String::from("Following end")
            } else if at_end {
                String::from("At end")
            } else {
                String::from("Paused above end")
            }
        }
    };
    let status_name = status_label.clone();
    let on_change = {
        let state = state.clone();
        move |text: String| state.draft.set(text)
    };
    let on_submit = {
        let state = state.clone();
        move || state.send_message()
    };
    let on_send = {
        let state = state.clone();
        move || state.send_message()
    };
    let empty = {
        let state = state.clone();
        move || state.messages.with(Vec::is_empty)
    };
    let jump_state = state.clone();
    view! {
        <div
            class="flex h-full min-w-0 flex-1 flex-col bg-white dark:bg-zinc-950"
            role="region"
            label="Chat"
            test_id="chat"
        >
            <div class={BAR.merge(tw!("flex h-14 shrink-0 items-center border-b px-6"))}>
                <span class="truncate text-sm font-semibold">"Streaming chat"</span>
            </div>
            <div class="flex min-h-0 flex-1 flex-col">
                <Show when={empty}>
                    <div class={MUTED.merge(tw!("flex flex-col items-center gap-3 py-16 text-center"))}>
                        {icon(icons::MESSAGE, tw!("h-8 w-8"))}
                        <p class="text-sm">"No messages yet – write the first one."</p>
                    </div>
                </Show>
                {list}
            </div>
            <div class={BAR.merge(COMPOSER)}>
                <div class={COMPOSER_STATUS}>
                    <span
                        role="status"
                        test_id="chat-follow-status"
                        label={status_name}
                        class={MUTED.merge(tw!("text-xs"))}
                    >
                        {status_label}
                    </span>
                    <Show when={show_jump}>
                        {jump_button(jump_state.clone())}
                    </Show>
                </div>
                <div class="mx-auto flex w-full max-w-3xl items-end gap-3">
                    <TextArea
                        test_id="composer"
                        label="Message"
                        placeholder="Write a message …"
                        value={state.draft}
                        on:change={on_change}
                        on:submit={on_submit}
                        class={INPUT.merge(tw!("min-h-16 flex-1 rounded-xl border px-4 py-3 text-sm"))}
                    />
                    <button
                        role="button"
                        label="Send (Ctrl+Enter)"
                        test_id="send"
                        class={SEND_BUTTON}
                        on:click={move |_cx: &mut EventCtx<'_>| on_send()}
                    >
                        {icon(icons::SEND, tw!("h-4 w-4"))}
                    </button>
                </div>
            </div>
        </div>
    }
}
