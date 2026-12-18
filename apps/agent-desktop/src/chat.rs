//! The chat view: messages with code blocks, auto-scroll, and the composer.

use rui::NodeRef;
use rui::prelude::*;
use rui::primitives::text_area::{TextArea, TextAreaProps};

use crate::icons::{self, icon};
use crate::state::{AppState, Author, Block, Message};
use crate::theme;
use crate::widgets::{IconButton, IconButtonProps};

/// Layout class of the message scroll area content.
const MESSAGES: Class = tw!("mx-auto flex w-full max-w-3xl flex-col gap-6 px-6 py-6");
/// Layout class of one message row.
const MESSAGE_ROW: Class = tw!("flex w-full");
/// Layout class of the label and content column of a message.
const MESSAGE_COLUMN: Class = tw!("flex min-w-0 flex-1 flex-col gap-1.5");
/// Layout class of a right-aligned (user) message row.
const ROW_USER: Class = tw!("items-end");
/// Corner of the user bubble that points at the author.
const CORNER_USER: Class = tw!("rounded-br-md");
/// Corner of the agent bubble that points at the author.
const CORNER_AGENT: Class = tw!("rounded-tl-md");
/// Layout class of a left-aligned (agent) message row.
const ROW_AGENT: Class = tw!("items-start");
/// Layout class of a message bubble.
const BUBBLE: Class =
    tw!("max-w-[85%] rounded-2xl px-4 py-2.5 text-sm leading-6 whitespace-pre-wrap");
/// Layout class of a code block.
const CODE_BLOCK: Class = tw!("w-full max-w-xl overflow-hidden rounded-xl border");
/// Layout class of the composer row.
const COMPOSER: Class = tw!("border-t px-6 py-4");

/// One chat message with its author label and content blocks.
///
/// The block structure is read once at mount; the text of a typing agent
/// reply is read reactively through [`AppState::block_text`].
#[component]
pub fn MessageView(state: AppState, message: Message) -> impl View {
    let dark = state.dark;
    let mine = message.author == Author::User;
    let bubble = if mine {
        theme::BUBBLE_USER
    } else {
        theme::BUBBLE_AGENT
    };
    let corner = if mine { CORNER_USER } else { CORNER_AGENT };
    let alignment = if mine { ROW_USER } else { ROW_AGENT };
    let mut content = div().class(tw!("flex min-w-0 flex-col gap-2").merge(alignment.clone()));
    for (index, block) in message.blocks.iter().enumerate() {
        let id = message.id;
        let bubble = bubble.clone();
        let corner = corner.clone();
        match block {
            Block::Text(_) => {
                let read = {
                    let state = state.clone();
                    move || state.block_text(id, index)
                };
                let class = move || {
                    BUBBLE
                        .clone()
                        .merge(corner.clone())
                        .merge(bubble.get(dark.get()))
                };
                content = content.child(div().class(class).child(text(read)));
            }
            Block::Code { lang, code } => {
                let border = move || CODE_BLOCK.clone().merge(theme::CODE_BORDER.get(dark.get()));
                content = content.child(
                    div()
                        .class(border)
                        .child(
                            div()
                                .class(tw!("px-3 py-1.5 font-mono text-xs").merge(theme::CODE_HEAD))
                                .child(text(lang.clone())),
                        )
                        .child(
                            div()
                                .class(
                                    tw!("whitespace-pre-wrap p-3 font-mono text-xs leading-5")
                                        .merge(theme::CODE_BODY),
                                )
                                .child(text(code.clone())),
                        ),
                );
            }
        }
    }
    let avatar = if mine {
        AnyView::new(div())
    } else {
        AnyView::new(view! {
            <div
                class={theme::AVATAR.merge(tw!("mr-3 mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-full"))}
            >
                {icon(icons::SPARK, tw!("h-4 w-4"))}
            </div>
        })
    };
    let justify = if mine {
        tw!("justify-end")
    } else {
        tw!("justify-start")
    };
    view! {
        <div
            class={MESSAGE_ROW.merge(justify)}
            test_id={format!("message-{}", message.id)}
        >
            {avatar}
            <div class={MESSAGE_COLUMN.merge(alignment)}>
                <span class={theme::MUTED.merged(dark, tw!("px-1 text-xs font-medium"))}>
                    {message.author.label()}
                </span>
                {content}
            </div>
        </div>
    }
}

/// The chat view for the selected thread: header, scrollable messages with
/// auto-scroll to the end, and the composer.
///
/// The composer is a `TextArea`; Ctrl+Enter (Cmd+Enter on macOS) submits via
/// `on_submit`, and the send button does the same. New messages scroll the
/// view to the bottom anchor while the auto-scroll switch is on.
#[component]
pub fn Chat(state: AppState) -> impl View {
    let dark = state.dark;
    let anchor = NodeRef::new();
    {
        let messages = state.current_messages;
        let auto_scroll = state.auto_scroll;
        let anchor = anchor.clone();
        effect(move || {
            let _ = messages.get();
            if auto_scroll.get() {
                anchor.scroll_into_view();
            }
        });
    }
    let list_state = state.clone();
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
    let project_name = {
        let state = state.clone();
        move || {
            let selected = state.selected_project.get();
            state
                .projects
                .get()
                .iter()
                .find(|project| project.id == selected)
                .map(|project| project.name.clone())
                .unwrap_or_default()
        }
    };
    let empty = {
        let state = state.clone();
        move || state.current_messages.get().is_empty()
    };
    let composer_class = theme::HEADER.merged(dark, COMPOSER);
    view! {
        <div
            class={theme::PANEL.merged(dark, tw!("flex h-full min-w-0 flex-1 flex-col"))}
            role="region"
            label="Chat"
            test_id="chat"
        >
            <div
                class={theme::HEADER.merged(dark, tw!("flex h-14 shrink-0 items-center justify-between gap-3 border-b px-6"))}
            >
                <span class="truncate text-sm font-semibold" test_id="thread-title">
                    {state.current_title}
                </span>
                <span class={theme::PILL.merged(dark, tw!("rounded-full px-2.5 py-0.5 text-xs font-medium"))}>
                    {project_name}
                </span>
            </div>
            <div
                class="min-h-0 flex-1 overflow-y-auto"
                role="region"
                label="Messages"
                test_id="message-scroll"
            >
                <div class={MESSAGES}>
                    <Show when={empty}>
                        <div class={theme::MUTED.merged(dark, tw!("flex flex-col items-center gap-3 py-16 text-center"))}>
                            {icon(icons::MESSAGE, tw!("h-8 w-8"))}
                            <p class="text-sm">"No messages yet – write the first one."</p>
                        </div>
                    </Show>
                    <For each={state.current_messages} key={|message: &Message| message.id}>
                        <MessageView state={list_state.clone()} message={item.clone()} />
                    </For>
                    <div node_ref={anchor} test_id="chat-anchor" class="h-px w-full" />
                </div>
            </div>
            <div class={composer_class}>
                <div class="mx-auto flex w-full max-w-3xl items-end gap-3">
                    <TextArea
                        test_id="composer"
                        label="Message"
                        placeholder="Write a message …"
                        value={state.draft}
                        on:change={on_change}
                        on:submit={on_submit}
                        class={theme::INPUT.merged(dark, tw!("min-h-16 flex-1 rounded-xl border px-4 py-3 text-sm"))}
                    />
                    <IconButton
                        state={state.clone()}
                        label="Send (Ctrl+Enter)"
                        test_id="send"
                        class={theme::PRIMARY_BUTTON.merged(dark, tw!("h-10 w-10 rounded-full"))}
                        on_press={on_send}
                    >
                        {icon(icons::SEND, tw!("h-4 w-4"))}
                    </IconButton>
                </div>
            </div>
        </div>
    }
}
