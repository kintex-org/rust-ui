//! Application state and UI-free logic for the agent-desktop reference app.
//!
//! All mutable state lives in signals bundled in [`AppState`]. The pure
//! parts (seed data, the deterministic stress-test list, the simulated agent
//! reply, and the state transitions) are plain functions and methods so they
//! can be unit-tested without a window or GPU.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rui::Memo;
use rui::events::TimerId;
use rui::markdown::{Block as MarkdownBlock, Inline as MarkdownInline, MarkdownStream};
use rui::prelude::*;
use rui::primitives::toast::{Queue, ToastData};
use rui::primitives::virtual_list::VirtualListHandle;
use rui::tree::TreeHandle;

/// Number of deterministically generated threads in the stress-test project.
pub const STRESS_THREAD_COUNT: usize = 10_000;

/// Id of the project that owns the generated stress-test threads.
pub const STRESS_PROJECT_ID: u64 = 4;

/// Who wrote a chat message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    /// The local user.
    User,
    /// The simulated agent.
    Agent,
}

impl Author {
    /// Returns the display name of the author.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::Author;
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
    /// The thread the message belongs to.
    pub thread_id: u64,
    /// Who wrote the message.
    pub author: Author,
    /// The content blocks in order.
    pub blocks: Vec<Block>,
}

/// One thread in a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// Stable id, used as the list key.
    pub id: u64,
    /// The project the thread belongs to.
    pub project_id: u64,
    /// The displayed title.
    pub title: String,
}

/// One project in the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// Stable id, used as the list key.
    pub id: u64,
    /// The displayed name.
    pub name: String,
}

/// One entry of the command palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// Stable id passed to [`AppState::execute_command`].
    pub id: &'static str,
    /// The label the combobox filters by.
    pub title: &'static str,
    /// A short description shown next to the label.
    pub hint: &'static str,
}

/// The commands offered by the command palette.
pub const COMMANDS: &[Command] = &[
    Command {
        id: "new-thread",
        title: "New thread",
        hint: "Creates a thread in the current project",
    },
    Command {
        id: "rename-thread",
        title: "Rename thread",
        hint: "Opens the rename dialog",
    },
    Command {
        id: "delete-thread",
        title: "Delete thread",
        hint: "Removes the selected thread",
    },
    Command {
        id: "toggle-theme",
        title: "Toggle theme",
        hint: "Switches between light and dark",
    },
    Command {
        id: "open-settings",
        title: "Open settings",
        hint: "Opens the settings dialog",
    },
    Command {
        id: "next-project",
        title: "Next project",
        hint: "Selects the next project in the list",
    },
];

/// How fast the simulated agent types its reply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tempo {
    /// One character every 60 ms.
    Slow,
    /// One character every 20 ms.
    #[default]
    Normal,
    /// One character every 5 ms.
    Fast,
}

impl Tempo {
    /// Returns the delay between two typed characters.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::Tempo;
    /// use std::time::Duration;
    ///
    /// assert_eq!(Tempo::Fast.char_interval(), Duration::from_millis(5));
    /// assert!(Tempo::Slow.char_interval() > Tempo::Normal.char_interval());
    /// ```
    pub fn char_interval(self) -> Duration {
        match self {
            Self::Slow => Duration::from_millis(60),
            Self::Normal => Duration::from_millis(20),
            Self::Fast => Duration::from_millis(5),
        }
    }

    /// Returns the select value for this tempo.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::Tempo;
    ///
    /// assert_eq!(Tempo::from_value(Tempo::Slow.value()), Tempo::Slow);
    /// ```
    pub fn value(self) -> &'static str {
        match self {
            Self::Slow => "slow",
            Self::Normal => "normal",
            Self::Fast => "fast",
        }
    }

    /// Returns the display label for this tempo.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::Tempo;
    ///
    /// assert_eq!(Tempo::Normal.label(), "Normal");
    /// ```
    pub fn label(self) -> &'static str {
        match self {
            Self::Slow => "Slow",
            Self::Normal => "Normal",
            Self::Fast => "Fast",
        }
    }

    /// Parses a select value back into a tempo; unknown values fall back to
    /// [`Tempo::Normal`].
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::Tempo;
    ///
    /// assert_eq!(Tempo::from_value("fast"), Tempo::Fast);
    /// assert_eq!(Tempo::from_value("bogus"), Tempo::Normal);
    /// ```
    pub fn from_value(value: &str) -> Self {
        match value {
            "slow" => Self::Slow,
            "fast" => Self::Fast,
            _ => Self::Normal,
        }
    }
}

/// All tempo options in display order.
pub const TEMPOS: &[Tempo] = &[Tempo::Slow, Tempo::Normal, Tempo::Fast];

/// The progress of the simulated agent reply that is currently typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typing {
    /// The agent message being typed.
    pub message_id: u64,
    /// How many characters of the first text block are visible.
    pub shown: usize,
    /// The total number of characters of the first text block.
    pub total: usize,
}

/// The state of the rename dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameState {
    /// The thread being renamed.
    pub thread_id: u64,
    /// The current draft title.
    pub draft: String,
}

/// The projects shown in the sidebar, in display order.
///
/// # Example
///
/// ```rust
/// use agent_desktop::default_projects;
///
/// let projects = default_projects();
/// assert_eq!(projects.len(), 4);
/// assert_eq!(projects[0].name, "rust-ui");
/// ```
pub fn default_projects() -> Vec<Project> {
    vec![
        Project {
            id: 1,
            name: String::from("rust-ui"),
        },
        Project {
            id: 2,
            name: String::from("engine"),
        },
        Project {
            id: 3,
            name: String::from("website"),
        },
        Project {
            id: STRESS_PROJECT_ID,
            name: String::from("Stress test"),
        },
    ]
}

/// The title of the generated stress-test thread `index` (0-based).
///
/// The generation is a pure function of the index, so the list is
/// deterministic across runs and platforms.
///
/// # Example
///
/// ```rust
/// use agent_desktop::stress_thread_title;
///
/// assert_eq!(stress_thread_title(0), "Thread 00001 (Stress test)");
/// assert_eq!(stress_thread_title(9_999), "Thread 10000 (Stress test)");
/// ```
pub fn stress_thread_title(index: usize) -> String {
    format!("Thread {:05} (Stress test)", index + 1)
}

/// The deterministically generated threads of the stress-test project.
///
/// # Example
///
/// ```rust
/// use agent_desktop::{STRESS_THREAD_COUNT, stress_threads};
///
/// let threads = stress_threads();
/// assert_eq!(threads.len(), STRESS_THREAD_COUNT);
/// assert_eq!(threads, stress_threads(), "generation is deterministic");
/// ```
pub fn stress_threads() -> Vec<Thread> {
    (0..STRESS_THREAD_COUNT)
        .map(|index| Thread {
            id: 10_000 + index as u64,
            project_id: STRESS_PROJECT_ID,
            title: stress_thread_title(index),
        })
        .collect()
}

/// The hand-written threads of the regular projects.
fn regular_threads() -> Vec<Thread> {
    let mut threads = Vec::new();
    let mut id = 1_u64;
    let projects: &[(u64, &[&str])] = &[
        (
            1,
            &["Renderer setup", "Snapshot tolerances", "Keyboard focus"],
        ),
        (2, &["Viewport camera", "Panel layout"]),
        (3, &["Landing page texts"]),
    ];
    for (project_id, titles) in projects {
        for &title in *titles {
            threads.push(Thread {
                id,
                project_id: *project_id,
                title: String::from(title),
            });
            id += 1;
        }
    }
    threads
}

/// All threads of all projects: the regular ones plus the generated
/// stress-test list.
///
/// # Example
///
/// ```rust
/// use agent_desktop::{STRESS_THREAD_COUNT, default_threads};
///
/// let threads = default_threads();
/// assert_eq!(threads.len(), 6 + STRESS_THREAD_COUNT);
/// ```
pub fn default_threads() -> Vec<Thread> {
    let mut threads = regular_threads();
    threads.extend(stress_threads());
    threads
}

/// The seed messages of the initially selected thread, including a
/// multi-line user message and an agent reply with a code block.
fn seed_messages() -> Vec<Message> {
    vec![
        Message {
            id: 1,
            thread_id: 1,
            author: Author::User,
            blocks: vec![Block::Text(String::from(
                "How do I build a virtual list with 10,000 rows?\nPlease include an example.",
            ))],
        },
        Message {
            id: 2,
            thread_id: 1,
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
/// use agent_desktop::{Block, message_markdown};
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

/// The deterministic reply of the simulated agent to a user message.
///
/// The reply is a pure function of the input text: the template is chosen by
/// the wrapping byte sum, so the same input always produces the same reply.
///
/// # Example
///
/// ```rust
/// use agent_desktop::agent_reply_text;
///
/// let reply = agent_reply_text("Hello");
/// assert!(!reply.is_empty());
/// assert_eq!(reply, agent_reply_text("Hello"), "reply is deterministic");
/// ```
pub fn agent_reply_text(user_text: &str) -> String {
    let sum = user_text
        .bytes()
        .fold(0_u32, |acc, byte| acc.wrapping_add(u32::from(byte)));
    let short: String = user_text.chars().take(40).collect();
    match sum % 3 {
        0 => format!(
            "Understood: \"{short}\".\nI have noted the request and will work on it in this thread."
        ),
        1 => format!(
            "Thanks for \"{short}\".\nI will check that against the current state and get back to you with a result."
        ),
        _ => format!(
            "Noted: \"{short}\".\nThis is a simulated reply – entirely without network and LLM."
        ),
    }
}

/// The bundled signals and timers of the application.
///
/// Clone is cheap: every field is a `Copy` signal handle or an `Rc`.
/// The views read and write the state exclusively through this struct, which
/// keeps the logic testable without mounting any view.
#[derive(Clone)]
pub struct AppState {
    /// All projects in display order.
    pub projects: Signal<Vec<Project>>,
    /// All threads of all projects.
    pub threads: Signal<Vec<Thread>>,
    /// All messages of all threads.
    pub messages: Signal<Vec<Message>>,
    /// The selected project id.
    pub selected_project: Signal<u64>,
    /// The selected thread id, if any.
    pub selected_thread: Signal<Option<u64>>,
    /// The composer draft.
    pub draft: Signal<String>,
    /// Whether the dark theme is active.
    pub dark: Signal<bool>,
    /// Whether new messages scroll the chat to the end.
    pub auto_scroll: Signal<bool>,
    /// Whether actions push toast notifications.
    pub toasts_enabled: Signal<bool>,
    /// How fast the simulated agent types.
    pub tempo: Signal<Tempo>,
    /// Whether the command palette is open.
    pub palette_open: Signal<bool>,
    /// The combobox query of the command palette.
    pub palette_query: Signal<String>,
    /// Whether the settings dialog is open.
    pub settings_open: Signal<bool>,
    /// The rename dialog state; `None` while closed.
    pub rename: Signal<Option<RenameState>>,
    /// The progress of the reply that is currently typing.
    pub typing: Signal<Option<Typing>>,
    /// The toast queue shared with the toast provider.
    pub queue: Queue,
    /// The threads of the selected project.
    pub current_threads: Memo<Vec<Thread>>,
    /// The messages of the selected thread.
    pub current_messages: Memo<Vec<Message>>,
    /// The title of the selected thread.
    pub current_title: Memo<String>,
    /// The tree handle captured at mount, used to schedule reply ticks.
    pub handle: Rc<RefCell<Option<TreeHandle>>>,
    /// The handle of the virtualized message list, filled at mount.
    pub list_handle: Rc<RefCell<Option<VirtualListHandle>>>,
    /// The pending reply tick timer, if any.
    timer: Rc<Cell<Option<TimerId>>>,
    /// The next free message id.
    next_message_id: Rc<Cell<u64>>,
    /// The next free thread id.
    next_thread_id: Rc<Cell<u64>>,
}

impl AppState {
    /// Creates the state with the deterministic seed data.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::AppState;
    ///
    /// let state = AppState::new();
    /// assert_eq!(state.projects.get().len(), 4);
    /// assert!(state.selected_thread.get().is_some());
    /// ```
    pub fn new() -> Self {
        let projects = signal(default_projects());
        let threads = signal(default_threads());
        let messages = signal(seed_messages());
        let selected_project = signal(1_u64);
        let selected_thread = signal(Some(1_u64));
        let current_threads = memo(move || {
            let project = selected_project.get();
            threads
                .get()
                .into_iter()
                .filter(|thread| thread.project_id == project)
                .collect::<Vec<_>>()
        });
        let current_messages = memo(move || {
            let Some(thread) = selected_thread.get() else {
                return Vec::new();
            };
            messages
                .get()
                .into_iter()
                .filter(|message| message.thread_id == thread)
                .collect::<Vec<_>>()
        });
        let current_title = memo(move || {
            let Some(thread) = selected_thread.get() else {
                return String::from("No thread selected");
            };
            threads
                .get()
                .iter()
                .find(|candidate| candidate.id == thread)
                .map(|candidate| candidate.title.clone())
                .unwrap_or_else(|| String::from("Unknown thread"))
        });
        Self {
            projects,
            threads,
            messages,
            selected_project,
            selected_thread,
            draft: signal(String::new()),
            dark: signal(false),
            auto_scroll: signal(true),
            toasts_enabled: signal(true),
            tempo: signal(Tempo::Normal),
            palette_open: signal(false),
            palette_query: signal(String::new()),
            settings_open: signal(false),
            rename: signal(None),
            typing: signal(None),
            queue: Queue::new(),
            current_threads,
            current_messages,
            current_title,
            handle: Rc::new(RefCell::new(None)),
            list_handle: Rc::new(RefCell::new(None)),
            timer: Rc::new(Cell::new(None)),
            next_message_id: Rc::new(Cell::new(3)),
            next_thread_id: Rc::new(Cell::new(7)),
        }
    }

    /// Returns the text of one block as it should be displayed right now.
    ///
    /// While the simulated agent types, the first text block of the typing
    /// message shows only the first `shown` characters.
    pub fn block_text(&self, message_id: u64, index: usize) -> String {
        let typing = self.typing.get();
        self.messages.with(|messages| {
            let Some(message) = messages.iter().find(|message| message.id == message_id) else {
                return String::new();
            };
            let Some(block) = message.blocks.get(index) else {
                return String::new();
            };
            match block {
                Block::Text(full) => match typing {
                    Some(typing) if typing.message_id == message_id && index == 0 => {
                        full.chars().take(typing.shown).collect()
                    }
                    _ => full.clone(),
                },
                Block::Code { code, .. } => code.clone(),
            }
        })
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
    /// use agent_desktop::AppState;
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
    /// use agent_desktop::AppState;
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
    /// use agent_desktop::AppState;
    ///
    /// let state = AppState::new();
    /// assert!(!state.is_streaming_message(1));
    /// ```
    pub fn is_streaming_message(&self, message_id: u64) -> bool {
        self.typing
            .get()
            .is_some_and(|typing| typing.message_id == message_id)
    }

    /// Returns the block structure of a message, read without tracking.
    ///
    /// The structure of a message never changes after creation; only the
    /// displayed text of a typing reply changes, which [`AppState::block_text`]
    /// reads reactively.
    pub fn message_blocks(&self, message_id: u64) -> Vec<Block> {
        self.messages.with_untracked(|messages| {
            messages
                .iter()
                .find(|message| message.id == message_id)
                .map(|message| message.blocks.clone())
                .unwrap_or_default()
        })
    }

    /// Replaces all messages, for example when installing a deterministic
    /// scenario, and advances the message id allocator past the loaded ids.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::{AppState, Message};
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

    /// Selects a project and the first of its threads.
    pub fn select_project(&self, project_id: u64) {
        self.selected_project.set(project_id);
        let first = self
            .threads
            .get_untracked()
            .iter()
            .find(|thread| thread.project_id == project_id)
            .map(|thread| thread.id);
        self.selected_thread.set(first);
    }

    /// Selects a thread.
    pub fn select_thread(&self, thread_id: u64) {
        self.selected_thread.set(Some(thread_id));
    }

    /// Selects the next project in display order, wrapping at the end.
    pub fn select_next_project(&self) {
        let projects = self.projects.get_untracked();
        let current = self.selected_project.get_untracked();
        let index = projects
            .iter()
            .position(|project| project.id == current)
            .map(|index| (index + 1) % projects.len())
            .unwrap_or(0);
        if let Some(project) = projects.get(index) {
            self.select_project(project.id);
        }
    }

    /// Sends the composer draft as a user message and starts the simulated
    /// agent reply, which types character by character on the tree clock.
    ///
    /// An empty draft or a missing thread selection sends nothing. A reply
    /// that is still typing is completed instantly before the new one starts.
    pub fn send_message(&self) {
        let text = self.draft.get_untracked().trim().to_string();
        let Some(thread_id) = self.selected_thread.get_untracked() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        self.finish_typing();
        let user_id = self.alloc_message_id();
        let agent_id = self.alloc_message_id();
        let reply = agent_reply_text(&text);
        let total = reply.chars().count();
        self.messages.update(|messages| {
            messages.push(Message {
                id: user_id,
                thread_id,
                author: Author::User,
                blocks: vec![Block::Text(text)],
            });
            messages.push(Message {
                id: agent_id,
                thread_id,
                author: Author::Agent,
                blocks: vec![Block::Text(reply)],
            });
        });
        self.draft.set(String::new());
        self.typing.set(Some(Typing {
            message_id: agent_id,
            shown: 0,
            total,
        }));
        self.schedule_tick();
    }

    /// Advances the simulated reply by one character.
    ///
    /// Returns `true` while more characters are pending, so the caller can
    /// schedule the next tick. Completes the reply and returns `false` when
    /// the last character was shown.
    pub fn tick_reply(&self) -> bool {
        let Some(typing) = self.typing.get_untracked() else {
            return false;
        };
        let shown = typing.shown + 1;
        if shown >= typing.total {
            self.typing.set(None);
            return false;
        }
        self.typing.set(Some(Typing { shown, ..typing }));
        true
    }

    /// Completes a pending reply instantly and cancels its timer.
    pub fn finish_typing(&self) {
        self.cancel_tick();
        self.typing.set(None);
    }

    /// Opens the rename dialog for a thread with its current title as draft.
    pub fn open_rename(&self, thread_id: u64) {
        let title = self
            .threads
            .get_untracked()
            .iter()
            .find(|thread| thread.id == thread_id)
            .map(|thread| thread.title.clone())
            .unwrap_or_default();
        self.rename.set(Some(RenameState {
            thread_id,
            draft: title,
        }));
    }

    /// Applies the rename draft, closes the dialog, and pushes a toast.
    pub fn confirm_rename(&self) {
        let Some(rename) = self.rename.get_untracked() else {
            return;
        };
        let title = rename.draft.trim().to_string();
        if !title.is_empty() {
            self.threads.update(|threads| {
                if let Some(thread) = threads.iter_mut().find(|t| t.id == rename.thread_id) {
                    thread.title = title;
                }
            });
            self.toast("Thread renamed");
        }
        self.rename.set(None);
    }

    /// Deletes a thread with its messages and pushes a toast.
    ///
    /// When the deleted thread was selected, the first remaining thread of
    /// the same project takes over the selection.
    pub fn delete_thread(&self, thread_id: u64) {
        let project_id = self
            .threads
            .get_untracked()
            .iter()
            .find(|thread| thread.id == thread_id)
            .map(|thread| thread.project_id);
        self.threads
            .update(|threads| threads.retain(|thread| thread.id != thread_id));
        self.messages
            .update(|messages| messages.retain(|message| message.thread_id != thread_id));
        if self.selected_thread.get_untracked() == Some(thread_id) {
            let next = self
                .threads
                .get_untracked()
                .iter()
                .find(|thread| Some(thread.project_id) == project_id)
                .map(|thread| thread.id);
            self.selected_thread.set(next);
        }
        if self.typing.get_untracked().is_some_and(|typing| {
            self.messages
                .get_untracked()
                .iter()
                .all(|message| message.id != typing.message_id)
        }) {
            self.finish_typing();
        }
        self.toast("Thread deleted");
    }

    /// Creates a thread in the selected project, selects it, and pushes a
    /// toast.
    pub fn create_thread(&self) {
        let project_id = self.selected_project.get_untracked();
        let id = self.alloc_thread_id();
        let count = self
            .threads
            .get_untracked()
            .iter()
            .filter(|thread| thread.project_id == project_id)
            .count();
        self.threads.update(|threads| {
            threads.push(Thread {
                id,
                project_id,
                title: format!("New thread {count}"),
            });
        });
        self.selected_thread.set(Some(id));
        self.toast("Thread created");
    }

    /// Runs a command palette entry by id.
    pub fn execute_command(&self, id: &str) {
        match id {
            "new-thread" => self.create_thread(),
            "rename-thread" => {
                if let Some(thread) = self.selected_thread.get_untracked() {
                    self.open_rename(thread);
                }
            }
            "delete-thread" => {
                if let Some(thread) = self.selected_thread.get_untracked() {
                    self.delete_thread(thread);
                }
            }
            "toggle-theme" => {
                self.dark.update(|dark| *dark = !*dark);
                let mode = if self.dark.get_untracked() {
                    "dark"
                } else {
                    "light"
                };
                self.toast(&format!("Theme: {mode}"));
            }
            "open-settings" => self.settings_open.set(true),
            "next-project" => self.select_next_project(),
            _ => {}
        }
    }

    /// Opens the command palette with an empty query.
    pub fn open_palette(&self) {
        self.palette_query.set(String::new());
        self.palette_open.set(true);
    }

    /// Toggles the command palette: closes it when open, opens it otherwise.
    pub fn toggle_palette(&self) {
        if self.palette_open.get_untracked() {
            self.palette_open.set(false);
        } else {
            self.open_palette();
        }
    }

    /// Pushes an info toast when toasts are enabled.
    pub fn toast(&self, title: &str) {
        if self.toasts_enabled.get_untracked() {
            self.queue.push(ToastData::info(title));
        }
    }

    /// Schedules the next reply tick on the tree clock.
    ///
    /// Does nothing before the view captured the tree handle at mount.
    pub fn schedule_tick(&self) {
        let Some(handle) = self.handle.borrow().clone() else {
            return;
        };
        let deadline = handle.now() + self.tempo.get_untracked().char_interval();
        let state = self.clone();
        let id = handle.schedule_at(deadline, move || {
            state.timer.set(None);
            if state.tick_reply() {
                state.schedule_tick();
            }
        });
        self.timer.set(Some(id));
    }

    /// Cancels the pending reply tick, if any.
    fn cancel_tick(&self) {
        if let Some(id) = self.timer.take()
            && let Some(handle) = self.handle.borrow().clone()
        {
            handle.cancel_timer(id);
        }
    }

    /// Allocates the next message id.
    fn alloc_message_id(&self) -> u64 {
        let id = self.next_message_id.get();
        self.next_message_id.set(id + 1);
        id
    }

    /// Allocates the next thread id.
    fn alloc_thread_id(&self) -> u64 {
        let id = self.next_thread_id.get();
        self.next_thread_id.set(id + 1);
        id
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
    fn stress_threads_are_deterministic_and_complete() {
        let first = stress_threads();
        let second = stress_threads();
        assert_eq!(first.len(), STRESS_THREAD_COUNT);
        assert_eq!(first, second);
        assert_eq!(first[0].title, "Thread 00001 (Stress test)");
        assert_eq!(
            first[STRESS_THREAD_COUNT - 1].title,
            "Thread 10000 (Stress test)"
        );
        let mut titles: Vec<_> = first.iter().map(|thread| thread.title.as_str()).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), STRESS_THREAD_COUNT, "titles are unique");
    }

    #[test]
    fn agent_reply_is_deterministic() {
        assert_eq!(agent_reply_text("Hello"), agent_reply_text("Hello"));
        assert_ne!(agent_reply_text("Hello"), agent_reply_text("World"));
        assert!(agent_reply_text("Hello").contains("Hello"));
    }

    #[test]
    fn tempo_values_round_trip() {
        for tempo in TEMPOS {
            assert_eq!(Tempo::from_value(tempo.value()), *tempo);
        }
        assert!(Tempo::Fast.char_interval() < Tempo::Normal.char_interval());
        assert!(Tempo::Normal.char_interval() < Tempo::Slow.char_interval());
    }

    #[test]
    fn command_ids_are_unique() {
        let mut ids: Vec<_> = COMMANDS.iter().map(|command| command.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
    }

    #[test]
    fn send_message_appends_user_and_agent_message() {
        let state = AppState::new();
        state.select_thread(1);
        state.draft.set(String::from("  Hello Agent  "));
        state.send_message();
        let messages = state.messages.get_untracked();
        assert_eq!(messages.len(), 4, "two seed messages plus two new ones");
        let agent = messages.last().unwrap();
        assert_eq!(agent.author, Author::Agent);
        assert_eq!(messages[messages.len() - 2].author, Author::User);
        assert_eq!(
            messages[messages.len() - 2].blocks,
            vec![Block::Text(String::from("Hello Agent"))],
            "the draft is trimmed"
        );
        assert_eq!(state.draft.get_untracked(), "");
        let typing = state.typing.get_untracked().expect("reply is typing");
        assert_eq!(typing.message_id, agent.id);
        assert_eq!(typing.shown, 0);
        assert!(typing.total > 0);
    }

    #[test]
    fn send_message_ignores_empty_draft() {
        let state = AppState::new();
        state.draft.set(String::from("   "));
        state.send_message();
        assert_eq!(state.messages.get_untracked().len(), 2);
        assert!(state.typing.get_untracked().is_none());
    }

    #[test]
    fn tick_reply_types_character_by_character() {
        let state = AppState::new();
        state.select_thread(1);
        state.draft.set(String::from("Hello"));
        state.send_message();
        let typing = state.typing.get_untracked().unwrap();
        let total = typing.total;
        let agent_id = typing.message_id;
        let mut ticks = 0;
        while state.tick_reply() {
            ticks += 1;
            assert!(ticks <= total, "ticks stop at the text length");
        }
        assert_eq!(ticks, total - 1, "one tick per character after the first");
        assert!(state.typing.get_untracked().is_none());
        let full = state.block_text(agent_id, 0);
        assert_eq!(full.chars().count(), total);
    }

    #[test]
    fn block_text_shows_only_the_typed_prefix() {
        let state = AppState::new();
        state.select_thread(1);
        state.draft.set(String::from("Hello"));
        state.send_message();
        let typing = state.typing.get_untracked().unwrap();
        state.typing.set(Some(Typing { shown: 5, ..typing }));
        let shown = state.block_text(typing.message_id, 0);
        assert_eq!(shown.chars().count(), 5);
        state.typing.set(None);
        let full = state.block_text(typing.message_id, 0);
        assert_eq!(full.chars().count(), typing.total);
    }

    #[test]
    fn select_project_picks_its_first_thread() {
        let state = AppState::new();
        state.select_project(STRESS_PROJECT_ID);
        assert_eq!(
            state.selected_thread.get_untracked(),
            Some(10_000),
            "the first generated thread"
        );
        assert_eq!(state.current_threads.get().len(), STRESS_THREAD_COUNT);
        state.select_project(2);
        assert_eq!(state.current_threads.get().len(), 2);
    }

    #[test]
    fn rename_thread_updates_the_title() {
        let state = AppState::new();
        state.open_rename(1);
        assert_eq!(
            state.rename.get_untracked().unwrap().draft,
            "Renderer setup"
        );
        state.rename.update(|rename| {
            if let Some(rename) = rename.as_mut() {
                rename.draft = String::from("New title");
            }
        });
        state.confirm_rename();
        assert!(state.rename.get_untracked().is_none());
        assert_eq!(
            state
                .threads
                .get_untracked()
                .iter()
                .find(|thread| thread.id == 1)
                .unwrap()
                .title,
            "New title"
        );
    }

    #[test]
    fn delete_thread_fixes_the_selection() {
        let state = AppState::new();
        state.select_thread(1);
        state.delete_thread(1);
        assert_eq!(
            state.selected_thread.get_untracked(),
            Some(2),
            "the next thread of the project is selected"
        );
        assert!(
            state
                .threads
                .get_untracked()
                .iter()
                .all(|thread| thread.id != 1)
        );
        assert!(
            state
                .messages
                .get_untracked()
                .iter()
                .all(|message| message.thread_id != 1)
        );
    }

    #[test]
    fn execute_command_creates_and_deletes_threads() {
        let state = AppState::new();
        let before = state.threads.get_untracked().len();
        state.execute_command("new-thread");
        assert_eq!(state.threads.get_untracked().len(), before + 1);
        let created = state.selected_thread.get_untracked().unwrap();
        state.execute_command("delete-thread");
        assert_eq!(state.threads.get_untracked().len(), before);
        assert_ne!(state.selected_thread.get_untracked(), Some(created));
    }

    #[test]
    fn execute_command_toggles_the_theme() {
        let state = AppState::new();
        assert!(!state.dark.get_untracked());
        state.execute_command("toggle-theme");
        assert!(state.dark.get_untracked());
        state.execute_command("toggle-theme");
        assert!(!state.dark.get_untracked());
    }

    #[test]
    fn toasts_respect_the_enabled_switch() {
        let state = AppState::new();
        state.toast("Visible");
        assert_eq!(state.queue.len(), 1);
        state.toasts_enabled.set(false);
        state.toast("Invisible");
        assert_eq!(state.queue.len(), 1);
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

    #[test]
    fn ordinary_composer_reply_keeps_its_typed_prefix() {
        let state = AppState::new();
        state.select_thread(1);
        state.draft.set(String::from("Hello"));
        state.send_message();
        let typing = state.typing.get_untracked().expect("reply is typing");
        let reply = agent_reply_text("Hello");
        for shown in [1, 3, 10] {
            state.typing.set(Some(Typing { shown, ..typing }));
            let prefix: String = reply.chars().take(shown).collect();
            assert_eq!(state.block_text(typing.message_id, 0), prefix);
            assert_eq!(state.message_markdown(typing.message_id), prefix);
            assert!(state.message_text(typing.message_id).chars().count() <= shown);
        }
    }
}
