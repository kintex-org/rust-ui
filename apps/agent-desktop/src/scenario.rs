//! Deterministic streaming-chat scenario shared by the demo, tests, and bench.
//!
//! The scenario builds 1,000 messages with stable ids and a final streamed
//! Markdown answer of at least 5,000 words for the long variant. Generation is
//! a pure function of a fixed seed, and the answer is split at explicit chunk
//! boundaries. [`ScenarioSession`] drives those chunks through the same
//! [`AppState`] and [`app_view`](crate::app_view) the demo uses: `append`
//! reveals the next chunk, `finish` completes the answer, and `reset` returns
//! to the empty streaming answer. No network, LLM, wall clock, or unseeded
//! randomness is involved.
//!
//! # Example
//!
//! ```rust
//! use agent_desktop::scenario::{Scenario, ScenarioSession};
//!
//! let session = ScenarioSession::new(Scenario::short());
//! assert_eq!(session.append(), Some(0));
//! assert!(!session.state.message_markdown(1_000).is_empty());
//! session.reset();
//! assert_eq!(session.state.message_markdown(1_000), "");
//! ```

use std::cell::Cell;
use std::rc::Rc;

use rui::prelude::*;
use rui::tree::TreeHandle;

use crate::state::{AppState, Author, Block, Message, Typing};

/// Number of messages in the scenario, including the streamed answer.
///
/// # Example
///
/// ```rust
/// assert_eq!(agent_desktop::scenario::MESSAGE_COUNT, 1_000);
/// ```
pub const MESSAGE_COUNT: usize = 1_000;
/// Stable id of the streamed Markdown answer message.
///
/// # Example
///
/// ```rust
/// use agent_desktop::scenario::MESSAGE_COUNT;
///
/// assert_eq!(agent_desktop::scenario::ANSWER_MESSAGE_ID, MESSAGE_COUNT as u64);
/// ```
pub const ANSWER_MESSAGE_ID: u64 = MESSAGE_COUNT as u64;
/// Fixed seed used for every generated scenario.
///
/// # Example
///
/// ```rust
/// let first = agent_desktop::scenario::Scenario::short();
/// let second = agent_desktop::scenario::Scenario::short();
/// assert_eq!(first.answer(), second.answer());
/// assert_ne!(agent_desktop::scenario::SCENARIO_SEED, 0);
/// ```
pub const SCENARIO_SEED: u64 = 0x5EED_C0DE_2026_1201;
/// Target word count of the short answer variant.
const SHORT_TARGET_WORDS: usize = 450;
/// Minimum word count of the long answer variant.
const LONG_TARGET_WORDS: usize = 5_200;
/// Approximate byte length of one streamed chunk before a word boundary.
const CHUNK_TARGET_BYTES: usize = 384;

const WORDS: &[&str] = &[
    "alpha", "bridge", "canvas", "delta", "ember", "forest", "grain", "harbor", "island", "jungle",
    "kernel", "ladder", "marble", "needle", "orchard", "pillar", "quartz", "river", "summit",
    "timber", "umbrella", "valley", "window", "xenon", "yonder", "zephyr", "anchor", "beacon",
    "compass", "drift", "engine", "falcon", "garden", "horizon", "inlet", "jacket", "kayak",
    "lantern", "meadow", "nectar", "onyx", "prairie", "quarry", "ridge", "saddle", "tundra",
    "upland", "vessel", "willow", "xylem", "yield", "zenith", "arena", "basin", "crest", "estuary",
    "fjord", "glade", "heath", "isle", "jetty", "knoll", "lagoon", "mesa",
];

/// Length variant of the streamed Markdown answer.
///
/// # Example
///
/// ```rust
/// use agent_desktop::scenario::{AnswerLength, Scenario};
///
/// let short = Scenario::new(AnswerLength::Short);
/// let long = Scenario::new(AnswerLength::Long);
/// assert!(long.answer_words() >= 5_000);
/// assert!(short.answer_words() < long.answer_words());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerLength {
    /// A short answer of a few hundred words with fenced code.
    Short,
    /// A long answer of at least 5,000 words with fenced code blocks.
    Long,
}

/// One deterministic chat scenario: the generated messages and answer chunks.
///
/// The scenario is pure data; painting and the reactive stream state live in
/// [`ScenarioSession`] and the chat view.
///
/// # Example
///
/// ```rust
/// use agent_desktop::scenario::{AnswerLength, MESSAGE_COUNT, Scenario};
///
/// let scenario = Scenario::new(AnswerLength::Short);
/// assert_eq!(scenario.message_count(), MESSAGE_COUNT);
/// assert!(!scenario.chunks().is_empty());
/// assert_eq!(scenario.chunks().concat(), scenario.answer());
/// ```
#[derive(Clone)]
pub struct Scenario {
    messages: Vec<Message>,
    answer: String,
    chunks: Vec<String>,
    chunk_chars: Vec<usize>,
    chunk_words: Vec<usize>,
    answer_words: usize,
    length: AnswerLength,
}

impl Scenario {
    /// Builds the scenario for the given answer length with the fixed seed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::scenario::{AnswerLength, Scenario};
    ///
    /// let short = Scenario::new(AnswerLength::Short);
    /// let long = Scenario::new(AnswerLength::Long);
    /// assert!(long.answer_words() >= 5_000);
    /// assert!(long.answer_words() > short.answer_words());
    /// ```
    pub fn new(length: AnswerLength) -> Self {
        let answer = generate_answer(length);
        let chunks = chunk_answer(&answer);
        assert!(
            chunks.iter().all(|chunk| !chunk.is_empty()),
            "chunking always makes progress"
        );
        let chunk_chars = chunks.iter().map(|chunk| chunk.chars().count()).collect();
        let chunk_words = chunks
            .iter()
            .map(|chunk| chunk.split_whitespace().count())
            .collect::<Vec<_>>();
        let answer_words = chunk_words.iter().sum();
        let mut messages = generate_history();
        messages.push(Message {
            id: ANSWER_MESSAGE_ID,
            thread_id: 1,
            author: Author::Agent,
            blocks: vec![Block::Text(answer.clone())],
        });
        Self {
            messages,
            answer,
            chunks,
            chunk_chars,
            chunk_words,
            answer_words,
            length,
        }
    }

    /// Builds the short answer variant.
    ///
    /// # Example
    ///
    /// ```rust
    /// let scenario = agent_desktop::scenario::Scenario::short();
    /// assert!(scenario.answer_words() > 100);
    /// ```
    pub fn short() -> Self {
        Self::new(AnswerLength::Short)
    }

    /// Builds the long answer variant with at least 5,000 words.
    ///
    /// # Example
    ///
    /// ```rust
    /// let scenario = agent_desktop::scenario::Scenario::long();
    /// assert!(scenario.answer_words() >= 5_000);
    /// ```
    pub fn long() -> Self {
        Self::new(AnswerLength::Long)
    }

    /// Returns the answer length variant.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::scenario::{AnswerLength, Scenario};
    ///
    /// assert_eq!(Scenario::short().length(), AnswerLength::Short);
    /// ```
    pub fn length(&self) -> AnswerLength {
        self.length
    }

    /// Returns the fixed generation seed.
    ///
    /// # Example
    ///
    /// ```rust
    /// assert_eq!(
    ///     agent_desktop::scenario::Scenario::short().seed(),
    ///     agent_desktop::scenario::SCENARIO_SEED
    /// );
    /// ```
    pub fn seed(&self) -> u64 {
        SCENARIO_SEED
    }

    /// Returns the full Markdown answer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::scenario::Scenario;
    ///
    /// let scenario = Scenario::short();
    /// assert!(scenario.answer().contains("```"));
    /// ```
    pub fn answer(&self) -> &str {
        &self.answer
    }

    /// Returns the explicit streamed chunk boundaries.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::scenario::Scenario;
    ///
    /// let scenario = Scenario::short();
    /// assert_eq!(scenario.chunks().concat(), scenario.answer());
    /// ```
    pub fn chunks(&self) -> &[String] {
        &self.chunks
    }

    /// Returns the number of streamed chunks.
    ///
    /// # Example
    ///
    /// ```rust
    /// assert!(agent_desktop::scenario::Scenario::short().chunk_count() >= 2);
    /// ```
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Returns the word count of the complete answer.
    ///
    /// # Example
    ///
    /// ```rust
    /// assert!(agent_desktop::scenario::Scenario::long().answer_words() >= 5_000);
    /// ```
    pub fn answer_words(&self) -> usize {
        self.answer_words
    }

    /// Returns the number of messages in the scenario.
    ///
    /// # Example
    ///
    /// ```rust
    /// assert_eq!(
    ///     agent_desktop::scenario::Scenario::long().message_count(),
    ///     agent_desktop::scenario::MESSAGE_COUNT
    /// );
    /// ```
    pub fn message_count(&self) -> usize {
        self.messages.len()
    }

    /// Returns a fresh copy of all scenario messages with stable ids.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::scenario::{ANSWER_MESSAGE_ID, Scenario};
    ///
    /// let scenario = Scenario::short();
    /// let messages = scenario.messages();
    /// assert_eq!(messages.last().unwrap().id, ANSWER_MESSAGE_ID);
    /// ```
    pub fn messages(&self) -> Vec<Message> {
        self.messages.clone()
    }

    /// Returns the number of characters in the complete answer.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::scenario::Scenario;
    ///
    /// let scenario = Scenario::short();
    /// assert_eq!(scenario.answer_chars(), scenario.answer().chars().count());
    /// ```
    pub fn answer_chars(&self) -> usize {
        self.answer.chars().count()
    }

    fn prefix_chars(&self, chunks: usize) -> usize {
        self.chunk_chars.iter().take(chunks).sum()
    }

    fn prefix_words(&self, chunks: usize) -> usize {
        self.chunk_words.iter().take(chunks).sum()
    }
}

/// Reactive driver of one [`Scenario`] over the shared chat state.
///
/// `append` reveals the next explicit chunk, `finish` completes the answer and
/// turns streaming off, and `reset` returns to the empty streaming answer.
/// The session uses the same [`AppState`] and `app_view` as the demo, so
/// tests, the demo timer, and the benchmark drive identical state.
///
/// # Example
///
/// ```rust
/// use agent_desktop::scenario::{Scenario, ScenarioSession};
///
/// let session = ScenarioSession::new(Scenario::short());
/// assert_eq!(session.state.messages.get_untracked().len(), 1_000);
/// assert_eq!(session.state.message_markdown(1_000), "");
/// assert_eq!(session.append(), Some(0));
/// assert!(!session.state.message_markdown(1_000).is_empty());
/// session.finish();
/// assert!(session.state.message_markdown(1_000).contains("```"));
/// session.reset();
/// assert_eq!(session.state.message_markdown(1_000), "");
/// ```
#[derive(Clone)]
pub struct ScenarioSession {
    scenario: Rc<Scenario>,
    /// The application state driven by this session.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// assert_eq!(session.state.messages.get_untracked().len(), 1_000);
    /// ```
    pub state: AppState,
    chunk_index: Rc<Cell<usize>>,
    shown_words: Rc<Cell<usize>>,
    generation: Rc<Cell<u64>>,
}

impl ScenarioSession {
    /// Creates a session in the reset state for `scenario`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use agent_desktop::scenario::{Scenario, ScenarioSession};
    ///
    /// let session = ScenarioSession::new(Scenario::long());
    /// assert_eq!(session.chunk_index(), 0);
    /// assert_eq!(session.shown_words(), 0);
    /// ```
    pub fn new(scenario: Scenario) -> Self {
        let session = Self {
            scenario: Rc::new(scenario),
            state: AppState::new(),
            chunk_index: Rc::new(Cell::new(0)),
            shown_words: Rc::new(Cell::new(0)),
            generation: Rc::new(Cell::new(0)),
        };
        session.reset();
        session
    }

    /// Creates a session for the long scenario.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::long();
    /// assert!(session.scenario().answer_words() >= 5_000);
    /// ```
    pub fn long() -> Self {
        Self::new(Scenario::long())
    }

    /// Creates a session for the short scenario.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// assert!(!session.scenario().chunks().is_empty());
    /// ```
    pub fn short() -> Self {
        Self::new(Scenario::short())
    }

    /// Returns the scenario data behind this session.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// assert_eq!(session.scenario().message_count(), 1_000);
    /// ```
    pub fn scenario(&self) -> &Scenario {
        &self.scenario
    }

    /// Returns how many chunks have been appended since the last reset.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// session.append();
    /// assert_eq!(session.chunk_index(), 1);
    /// ```
    pub fn chunk_index(&self) -> usize {
        self.chunk_index.get()
    }

    /// Returns how many answer words are currently visible.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// assert_eq!(session.shown_words(), 0);
    /// session.append();
    /// assert!(session.shown_words() > 0);
    /// ```
    pub fn shown_words(&self) -> usize {
        self.shown_words.get()
    }

    /// Returns whether the answer is still streaming.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// assert!(session.is_streaming());
    /// session.finish();
    /// assert!(!session.is_streaming());
    /// ```
    pub fn is_streaming(&self) -> bool {
        self.state.is_streaming_message(ANSWER_MESSAGE_ID)
    }

    /// Appends the next chunk and returns its index, or `None` at the end.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// assert_eq!(session.append(), Some(0));
    /// assert_eq!(session.chunk_index(), 1);
    /// ```
    pub fn append(&self) -> Option<usize> {
        let index = self.chunk_index.get();
        if index >= self.scenario.chunk_count() || !self.is_streaming() {
            return None;
        }
        let shown = self.scenario.prefix_chars(index + 1);
        let total = self.scenario.answer_chars();
        self.chunk_index.set(index + 1);
        self.shown_words.set(self.scenario.prefix_words(index + 1));
        self.state.typing.set(Some(Typing {
            message_id: ANSWER_MESSAGE_ID,
            shown,
            total,
        }));
        Some(index)
    }

    /// Completes the answer, showing all chunks and turning streaming off.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// session.finish();
    /// assert_eq!(session.shown_words(), session.scenario().answer_words());
    /// assert!(!session.is_streaming());
    /// ```
    pub fn finish(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        let total = self.scenario.answer_words();
        self.chunk_index.set(self.scenario.chunk_count());
        self.shown_words.set(total);
        self.state.typing.set(None);
    }

    /// Restores the initial state: the scenario messages and an empty
    /// streaming answer at chunk index zero.
    ///
    /// # Example
    ///
    /// ```rust
    /// let session = agent_desktop::scenario::ScenarioSession::short();
    /// session.append();
    /// session.reset();
    /// assert_eq!(session.chunk_index(), 0);
    /// assert_eq!(session.state.message_markdown(1_000), "");
    /// ```
    pub fn reset(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.state.selected_project.set(1);
        self.state.selected_thread.set(Some(1));
        self.state.draft.set(String::new());
        self.state.replace_messages(self.scenario.messages());
        let total = self.scenario.answer_chars();
        self.chunk_index.set(0);
        self.shown_words.set(0);
        self.state.typing.set(Some(Typing {
            message_id: ANSWER_MESSAGE_ID,
            shown: 0,
            total,
        }));
    }
}

fn next_u64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn pick_word(state: &mut u64) -> &'static str {
    WORDS[(next_u64(state) as usize) % WORDS.len()]
}

fn sentence(state: &mut u64, words: usize) -> String {
    let mut out = String::new();
    for index in 0..words {
        if index > 0 {
            out.push(' ');
        }
        if index == 2 {
            out.push_str("**");
            out.push_str(pick_word(state));
            out.push_str("**");
        } else if index == 6 {
            out.push('`');
            out.push_str(pick_word(state));
            out.push('`');
        } else {
            out.push_str(pick_word(state));
        }
    }
    out.push('.');
    out
}

fn generate_answer(length: AnswerLength) -> String {
    let target = match length {
        AnswerLength::Short => SHORT_TARGET_WORDS,
        AnswerLength::Long => LONG_TARGET_WORDS,
    };
    let mut rng = SCENARIO_SEED;
    let mut out = String::new();
    let mut words = 0usize;
    let mut section = 0usize;
    while words < target || section < 4 {
        section += 1;
        out.push_str(&format!(
            "## Section {section}: {}\n\n",
            pick_word(&mut rng)
        ));
        let heading_words = 3;
        let paragraph = sentence(&mut rng, 24);
        out.push_str(&paragraph);
        out.push(' ');
        let second = sentence(&mut rng, 22);
        out.push_str(&second);
        out.push_str("\n\n");
        words += heading_words
            + paragraph.split_whitespace().count()
            + second.split_whitespace().count();
        if section > 1 {
            out.push_str(&format!(
                "- {}\n- {}\n- {}\n\n",
                sentence(&mut rng, 5),
                sentence(&mut rng, 5),
                sentence(&mut rng, 5)
            ));
            words += 15;
        }
        if section.is_multiple_of(2) {
            let language = if section.is_multiple_of(4) {
                "rust"
            } else {
                "ts"
            };
            let code = if language == "rust" {
                format!(
                    "```rust\nfn section_{section}(value: usize) -> usize {{\n    let factor = {};\n    value * factor + {}\n}}\n```\n\n",
                    pick_word(&mut rng),
                    next_u64(&mut rng) % 97
                )
            } else {
                format!(
                    "```ts\nconst section{section} = (value: number) => value + {};\n```\n\n",
                    next_u64(&mut rng) % 97
                )
            };
            out.push_str(&code);
        }
    }
    out
}

fn chunk_answer(answer: &str) -> Vec<String> {
    let bytes = answer.as_bytes();
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < bytes.len() {
        let mut end = (start + CHUNK_TARGET_BYTES).min(bytes.len());
        if end < bytes.len() {
            while end < bytes.len() && !bytes[end].is_ascii_whitespace() {
                end += 1;
            }
            if end < bytes.len() {
                end += 1;
            }
        }
        chunks.push(answer[start..end].to_string());
        start = end;
    }
    chunks
}

fn generate_history() -> Vec<Message> {
    let mut rng = SCENARIO_SEED ^ 0xA5A5_A5A5_A5A5_A5A5;
    let mut messages = Vec::with_capacity(MESSAGE_COUNT - 1);
    for id in 1..ANSWER_MESSAGE_ID {
        let author = if id % 2 == 1 {
            Author::User
        } else {
            Author::Agent
        };
        let word = pick_word(&mut rng);
        let blocks = if author == Author::User {
            vec![Block::Text(format!(
                "Request {id}: explain the **{word}** case with a small example."
            ))]
        } else if id % 23 == 0 {
            vec![
                Block::Text(format!(
                    "Response {id}: `{}` keeps the **{word}** path stable.\n\n- Check the input\n- Verify the output",
                    pick_word(&mut rng)
                )),
                Block::Code {
                    lang: String::from("rust"),
                    code: format!("let value_{id} = {id}; // {word}"),
                },
            ]
        } else {
            vec![Block::Text(format!(
                "Response {id}: *{}* notes the **{word}** step.",
                pick_word(&mut rng)
            ))]
        };
        messages.push(Message {
            id,
            thread_id: 1,
            author,
            blocks,
        });
    }
    messages
}

/// Returns the installed chat state as a view exactly like the demo.
///
/// # Example
///
/// ```rust
/// use agent_desktop::scenario::{ScenarioSession, app_view};
/// use rui::UiTree;
///
/// let session = ScenarioSession::short();
/// let mut tree = UiTree::new();
/// let root = tree.mount_view(app_view(session));
/// assert!(tree.node(root).is_some());
/// ```
pub fn app_view(session: ScenarioSession) -> impl View + use<> {
    crate::app_view(session.state)
}

/// Schedules the demo's timer-driven streaming chunks on the tree clock.
///
/// Each timer tick appends the next chunk every 16 ms of virtual tree time;
/// the last chunk is followed by `finish`. Calling
/// [`ScenarioSession::reset`] or [`ScenarioSession::finish`] invalidates all
/// pending demo callbacks, so an old timer cannot append after a reset or
/// finish. Tests can instead call [`ScenarioSession::append`] directly with
/// explicit virtual time.
///
/// # Example
///
/// ```rust
/// use agent_desktop::scenario::{ScenarioSession, schedule_demo};
/// use rui::tree::TreeHandle;
///
/// fn start(session: &ScenarioSession, handle: &TreeHandle) {
///     schedule_demo(session, handle);
/// }
/// # let _ = start;
/// ```
pub fn schedule_demo(session: &ScenarioSession, handle: &TreeHandle) {
    schedule_next(session, handle, std::time::Duration::from_millis(16));
}

fn schedule_next(session: &ScenarioSession, handle: &TreeHandle, interval: std::time::Duration) {
    let generation = session.generation.get();
    let deadline = handle.now() + interval;
    let session = session.clone();
    let timer_handle = handle.clone();
    handle.clone().schedule_at(deadline, move || {
        if generation != session.generation.get() {
            return;
        }
        if session.append().is_none() {
            if generation == session.generation.get() {
                session.finish();
            }
            return;
        }
        if generation != session.generation.get() {
            return;
        }
        if session.chunk_index() < session.scenario().chunk_count() {
            schedule_next(&session, &timer_handle, interval);
        } else {
            let finish = session.clone();
            let finish_handle = timer_handle.clone();
            let deadline = timer_handle.now() + interval;
            finish_handle.schedule_at(deadline, move || {
                if generation == finish.generation.get() {
                    finish.finish();
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_has_stable_ids_and_long_answer() {
        let first = Scenario::long();
        let second = Scenario::long();
        assert_eq!(first.message_count(), MESSAGE_COUNT);
        assert_eq!(first.answer(), second.answer());
        assert_eq!(first.chunks(), second.chunks());
        assert_eq!(
            first.messages().iter().map(|m| m.id).collect::<Vec<_>>(),
            second.messages().iter().map(|m| m.id).collect::<Vec<_>>()
        );
        let ids = first
            .messages()
            .into_iter()
            .map(|m| m.id)
            .collect::<Vec<_>>();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), MESSAGE_COUNT);
        assert_eq!(*ids.last().unwrap(), ANSWER_MESSAGE_ID);
        assert!(first.answer_words() >= 5_000);
        assert!(first.answer().matches("```").count() >= 4);
        assert_eq!(first.chunks().concat(), first.answer());
        assert_eq!(first.answer_chars(), first.answer().chars().count());
    }

    #[test]
    fn short_answer_is_smaller_but_still_has_code() {
        let short = Scenario::short();
        let long = Scenario::long();
        assert!(short.answer_words() < long.answer_words());
        assert!(short.answer_words() > 100);
        assert!(short.answer().contains("```"));
        assert!(short.chunk_count() < long.chunk_count());
    }

    #[test]
    fn session_append_finish_reset_round_trip() {
        let session = ScenarioSession::short();
        assert_eq!(session.state.messages.get_untracked().len(), MESSAGE_COUNT);
        assert_eq!(session.chunk_index(), 0);
        assert_eq!(session.state.message_markdown(ANSWER_MESSAGE_ID), "");
        assert!(session.is_streaming());

        assert_eq!(session.append(), Some(0));
        assert_eq!(
            session.state.message_markdown(ANSWER_MESSAGE_ID),
            session.scenario().chunks()[0]
        );
        while session.append().is_some() {}
        assert_eq!(session.chunk_index(), session.scenario().chunk_count());
        assert_eq!(
            session.state.message_markdown(ANSWER_MESSAGE_ID),
            session.scenario().answer()
        );
        assert!(session.is_streaming());
        session.finish();
        assert!(!session.is_streaming());
        assert_eq!(session.shown_words(), session.scenario().answer_words());
        assert_eq!(session.append(), None);

        session.reset();
        assert_eq!(session.chunk_index(), 0);
        assert_eq!(session.shown_words(), 0);
        assert!(session.is_streaming());
        assert_eq!(session.state.message_markdown(ANSWER_MESSAGE_ID), "");
    }
}
