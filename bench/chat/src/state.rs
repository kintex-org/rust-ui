//! Application state and UI-free logic of the streaming chat.
//!
//! All mutable state lives in signals bundled in [`AppState`]. The message
//! conversions and state transitions are plain functions and methods so they
//! can be unit-tested without a window or GPU.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rui::markdown::{Block as MarkdownBlock, Inline as MarkdownInline, MarkdownStream};
use rui::prelude::*;
use rui::primitives::virtual_list::VirtualListHandle;

/// Who wrote a chat message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    /// The local user.
    User,
    /// The answering agent.
    Agent,
}

impl Author {
    /// Returns the display name of the author.
    ///
    /// # Example
    ///
    /// ```rust
    /// use chat::Author;
    ///
    /// assert_eq!(Author::User.label(), "You");
    /// assert_eq!(Author::Agent.label(), "Agent");
    /// ```
    pub fn label(self) -> &'static str {
        match self {
            Self::User => "You",
            Self::Agent => "Agent",
        }
    }
}

/// One content block of a chat message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A plain text paragraph; may span multiple lines.
    Text(String),
    /// A code block rendered in a monospace font.
    Code {
        /// The language label shown above the code.
        lang: String,
        /// The code source.
        code: String,
    },
}

/// One chat message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Stable id, used as the list key.
    pub id: u64,
    /// Who wrote the message.
    pub author: Author,
    /// The content blocks in order.
    pub blocks: Vec<Block>,
}

/// The progress of the answer that is currently streaming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typing {
    /// The agent message being streamed.
    pub message_id: u64,
    /// How many characters of the first text block are visible.
    pub shown: usize,
    /// The total number of characters of the first text block.
    pub total: usize,
}

/// The seed messages of a new chat: a multi-line user message and an agent
/// reply with a code block.
fn seed_messages() -> Vec<Message> {
    vec![
        Message {
            id: 1,
            author: Author::User,
            blocks: vec![Block::Text(String::from(
                "How do I build a virtual list with 10,000 rows?\nPlease include an example.",
            ))],
        },
        Message {
            id: 2,
            author: Author::Agent,
            blocks: vec![
                Block::Text(String::from(
                    "Take `VirtualList` from `rui::primitives::virtual_list`.\nIt mounts only the visible rows plus overscan.",
                )),
                Block::Code {
                    lang: String::from("rust"),
                    code: String::from(
                        "let list = VirtualList::new(items, |item| item.id, |item, _| {\n    div().child(text(item.title.clone()))\n})\n.row_height(32.0);",
                    ),
                },
            ],
        },
    ]
}

/// Renders the blocks of a message as Markdown source.
///
/// Text blocks are kept as Markdown; code blocks become fenced code blocks
/// with their language label. The result feeds the registry Markdown item so
/// messages share one parser and renderer.
///
/// # Example
///
/// ```rust
/// use chat::{Block, message_markdown};
///
/// let source = message_markdown(&[Block::Text(String::from("Let's build:"))]);
/// assert_eq!(source, "Let's build:");
/// let code = message_markdown(&[Block::Code {
///     lang: String::from("rust"),
///     code: String::from("fn main() {}"),
/// }]);
/// assert_eq!(code, "```rust\nfn main() {}\n```");
/// ```
pub fn message_markdown(blocks: &[Block]) -> String {
    let mut source = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            source.push_str("\n\n");
        }
        match block {
            Block::Text(text) => source.push_str(text),
            Block::Code { lang, code } => {
                source.push_str("```");
                source.push_str(lang);
                source.push('\n');
                source.push_str(code);
                if !code.ends_with('\n') {
                    source.push('\n');
                }
                source.push_str("```");
            }
        }
    }
    source
}

fn markdown_inline_text(inlines: &[MarkdownInline], out: &mut String) {
    for inline in inlines {
        match inline {
            MarkdownInline::Text(text) | MarkdownInline::Code(text) => out.push_str(text),
            MarkdownInline::Strong(inner)
            | MarkdownInline::Emphasis(inner)
            | MarkdownInline::Strikethrough(inner) => markdown_inline_text(inner, out),
            MarkdownInline::Link { text, .. } => markdown_inline_text(text, out),
            MarkdownInline::Image { alt, target, .. } => {
                if alt.is_empty() {
                    out.push_str(target);
                } else {
                    out.push_str(alt);
                }
            }
            MarkdownInline::SoftBreak => out.push(' '),
            MarkdownInline::HardBreak => out.push('\n'),
        }
    }
}

fn markdown_block_text(block: &MarkdownBlock, out: &mut String) {
    match block {
        MarkdownBlock::Heading { inlines, .. } | MarkdownBlock::Paragraph { inlines } => {
            markdown_inline_text(inlines, out);
        }
        MarkdownBlock::List(list) => {
            for item in &list.items {
                let mut item_text = String::new();
                for child in &item.blocks {
                    if !item_text.is_empty() {
                        item_text.push('\n');
                    }
                    markdown_block_text(child, &mut item_text);
                }
                if !item_text.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&item_text);
                }
            }
        }
        MarkdownBlock::Quote { blocks } => {
            for child in blocks {
                if !out.is_empty() {
                    out.push('\n');
                }
                markdown_block_text(child, out);
            }
        }
        MarkdownBlock::CodeBlock { text, .. } => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(text);
        }
        MarkdownBlock::Table(table) => {
            for cell in &table.head {
                if !out.is_empty() {
                    out.push(' ');
                }
                markdown_inline_text(cell, out);
            }
            for row in &table.rows {
                for cell in row {
                    out.push('\n');
                    markdown_inline_text(cell, out);
                }
            }
        }
        MarkdownBlock::ThematicBreak => {}
    }
}

fn markdown_plain_text(source: &str, finished: bool) -> String {
    let mut stream = MarkdownStream::new();
    if finished {
        stream.set_source(source);
        stream.finish();
    } else {
        stream.append(source);
    }
    let mut out = String::new();
    for top in stream.blocks() {
        let mut block_text = String::new();
        markdown_block_text(&top.block, &mut block_text);
        if block_text.is_empty() {
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&block_text);
    }
    out
}

/// The answer appended after every message sent from the composer.
const REPLY: &str = "Noted. This chat is local: no network and no model.";

/// The bundled signals of the application.
///
/// Clone is cheap: every field is a `Copy` signal handle or an `Rc`.
/// The views read and write the state exclusively through this struct, which
/// keeps the logic testable without mounting any view.
#[derive(Clone)]
pub struct AppState {
    /// All messages in display order.
    pub messages: Signal<Vec<Message>>,
    /// The composer draft.
    pub draft: Signal<String>,
    /// The progress of the answer that is currently streaming.
    pub typing: Signal<Option<Typing>>,
    /// The handle of the virtualized message list, filled at mount.
    pub list_handle: Rc<RefCell<Option<VirtualListHandle>>>,
    /// The next free message id.
    next_message_id: Rc<Cell<u64>>,
}

impl AppState {
    /// Creates the state with the deterministic seed data.
    ///
    /// # Example
    ///
    /// ```rust
    /// use chat::AppState;
    ///
    /// let state = AppState::new();
    /// assert_eq!(state.messages.get_untracked().len(), 2);
    /// ```
    pub fn new() -> Self {
        Self {
            messages: signal(seed_messages()),
            draft: signal(String::new()),
            typing: signal(None),
            list_handle: Rc::new(RefCell::new(None)),
            next_message_id: Rc::new(Cell::new(3)),
        }
    }

    /// Returns the Markdown source of a message as displayed right now.
    ///
    /// Text and code blocks are converted with [`message_markdown`]. While the
    /// message is streaming, only the first `shown` characters are returned,
    /// so appended chunks grow the source by a prefix.
    ///
    /// # Example
    ///
    /// ```rust
    /// use chat::AppState;
    ///
    /// let state = AppState::new();
    /// assert!(state.message_markdown(2).contains("```rust"));
    /// ```
    pub fn message_markdown(&self, message_id: u64) -> String {
        let source = self.messages.with(|messages| {
            messages
                .iter()
                .find(|message| message.id == message_id)
                .map(|message| message_markdown(&message.blocks))
                .unwrap_or_default()
        });
        match self.typing.get() {
            Some(typing) if typing.message_id == message_id => {
                source.chars().take(typing.shown).collect()
            }
            _ => source,
        }
    }

    /// Returns the plain text of a message for non-mounted selection copies.
    ///
    /// The text is read reactively like [`AppState::message_markdown`]. While
    /// a message is streaming, the copy is derived from the displayed
    /// Markdown source prefix, so it neither runs ahead of the visible source
    /// nor contains Markdown markup.
    ///
    /// # Example
    ///
    /// ```rust
    /// use chat::AppState;
    ///
    /// let state = AppState::new();
    /// assert!(state.message_text(1).contains("virtual list"));
    /// ```
    pub fn message_text(&self, message_id: u64) -> String {
        let source = self.message_markdown(message_id);
        let finished = !self.is_streaming_message(message_id);
        markdown_plain_text(&source, finished)
    }

    /// Returns whether `message_id` is currently streaming.
    ///
    /// # Example
    ///
    /// ```rust
    /// use chat::AppState;
    ///
    /// let state = AppState::new();
    /// assert!(!state.is_streaming_message(1));
    /// ```
    pub fn is_streaming_message(&self, message_id: u64) -> bool {
        self.typing
            .get()
            .is_some_and(|typing| typing.message_id == message_id)
    }

    /// Replaces all messages, for example when installing a deterministic
    /// scenario, and advances the message id allocator past the loaded ids.
    ///
    /// # Example
    ///
    /// ```rust
    /// use chat::{AppState, Message};
    ///
    /// let state = AppState::new();
    /// state.replace_messages(Vec::<Message>::new());
    /// assert!(state.messages.get_untracked().is_empty());
    /// ```
    pub fn replace_messages(&self, messages: Vec<Message>) {
        let next = messages
            .iter()
            .map(|message| message.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(3);
        self.next_message_id.set(next);
        self.messages.set(messages);
    }

    /// Sends the composer draft as a user message, followed by a fixed agent
    /// answer. A still streaming answer is completed first. An empty draft
    /// sends nothing.
    ///
    /// # Example
    ///
    /// ```rust
    /// use chat::AppState;
    ///
    /// let state = AppState::new();
    /// state.draft.set(String::from("Hello"));
    /// state.send_message();
    /// assert_eq!(state.messages.get_untracked().len(), 4);
    /// assert_eq!(state.draft.get_untracked(), "");
    /// ```
    pub fn send_message(&self) {
        let text = self.draft.get_untracked().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.typing.set(None);
        let user_id = self.next_message_id.get();
        let agent_id = user_id + 1;
        self.next_message_id.set(agent_id + 1);
        self.messages.update(|messages| {
            messages.push(Message {
                id: user_id,
                author: Author::User,
                blocks: vec![Block::Text(text)],
            });
            messages.push(Message {
                id: agent_id,
                author: Author::Agent,
                blocks: vec![Block::Text(String::from(REPLY))],
            });
        });
        self.draft.set(String::new());
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_message_appends_user_and_agent_message() {
        let state = AppState::new();
        state.draft.set(String::from("  Hello Agent  "));
        state.send_message();
        let messages = state.messages.get_untracked();
        assert_eq!(messages.len(), 4, "two seed messages plus two new ones");
        assert_eq!(messages[2].author, Author::User);
        assert_eq!(messages[3].author, Author::Agent);
        assert_eq!((messages[2].id, messages[3].id), (3, 4));
        assert_eq!(
            messages[2].blocks,
            vec![Block::Text(String::from("Hello Agent"))],
            "the draft is trimmed"
        );
        assert_eq!(state.draft.get_untracked(), "");
        assert!(state.typing.get_untracked().is_none());
    }

    #[test]
    fn send_message_ignores_empty_draft() {
        let state = AppState::new();
        state.draft.set(String::from("   "));
        state.send_message();
        assert_eq!(state.messages.get_untracked().len(), 2);
    }

    #[test]
    fn streaming_plain_text_follows_the_displayed_source_prefix() {
        let state = AppState::new();
        let full = state.message_markdown(2);
        let code_start = full.find("let list").expect("seed code block");
        let shown = full[..code_start].chars().count();
        let total = full.chars().count();
        state.typing.set(Some(Typing {
            message_id: 2,
            shown,
            total,
        }));
        let displayed = state.message_markdown(2);
        assert!(
            !displayed.contains("let list"),
            "the code is not visible yet: {displayed:?}"
        );
        let copied = state.message_text(2);
        assert!(
            copied.contains("VirtualList"),
            "visible text is copied: {copied:?}"
        );
        assert!(
            !copied.contains("let list"),
            "copy must not include text beyond the displayed prefix: {copied:?}"
        );
        assert!(
            !copied.contains("```") && !copied.contains("rust"),
            "plain text has no fence or language markup: {copied:?}"
        );

        state.typing.set(None);
        let full_plain = state.message_text(2);
        assert!(full_plain.contains("let list = VirtualList::new"));
        assert!(full_plain.contains(".row_height(32.0);"));
        assert!(!full_plain.contains("```"));
    }
}
