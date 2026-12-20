//! Incremental line model and worker for syntax-highlighted code views.
//!
//! The highlighter in [`crate::code`] reports byte ranges per line. This module
//! turns them into keyed [`CodeLine`] values for a view and moves large
//! highlight jobs to another thread. It is enabled by the `code` facade
//! feature; the registry item `code-block` uses it, and copied projects may
//! use it from their own views.
//!
//! Streaming updates that start with the previous source use
//! `Highlighter::append` and rebuild only the last line and the appended lines.
//! Sources longer than [`LARGE_SOURCE_THRESHOLD`] bytes are highlighted with
//! [`spawn_highlight`] on a worker thread: a view shows plain lines at once and
//! applies the highlighted lines when they arrive. Unchanged lines keep their
//! [`CodeLine::key`], so a keyed `For` view reuses their nodes.
//!
//! # Example
//!
//! ```rust
//! use rui::code::Language;
//! use rui::code_view::CodeModel;
//!
//! let mut model = CodeModel::new(Some(Language::Rust));
//! model.set_source("fn main() {\n");
//! let first = model.lines()[0].key();
//! let changed = model.append("    let x = 1;\n");
//! assert_eq!(changed, 1);
//! assert_eq!(model.lines().len(), 2);
//! assert_eq!(model.lines()[0].key(), first);
//! ```

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use rui_code::{Highlighter, Language, Token, TokenKind};

/// Source length in bytes from which highlighting runs on a worker thread.
///
/// Smaller sources are highlighted synchronously in the reactive effect so
/// updates stay immediate; larger sources show plain text first and replace it
/// when [`spawn_highlight`] delivers the highlighted lines. The value is
/// 16 KiB (16384 bytes).
///
/// # Example
///
/// ```rust
/// use rui::code_view::LARGE_SOURCE_THRESHOLD;
///
/// assert_eq!(LARGE_SOURCE_THRESHOLD, 16 * 1024);
/// ```
pub const LARGE_SOURCE_THRESHOLD: usize = 16 * 1024;

/// A highlighted byte range within one [`CodeLine`].
///
/// Ranges are byte offsets into [`CodeLine::text`] and never include the line
/// ending.
///
/// # Example
///
/// ```rust
/// use rui::code::TokenKind;
/// use rui::code_view::CodeSpan;
///
/// let span = CodeSpan { range: 0..3, kind: TokenKind::Plain };
/// assert_eq!(span.range.len(), 3);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CodeSpan {
    /// Byte range into the line text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::TokenKind;
    /// use rui::code_view::CodeSpan;
    ///
    /// let span = CodeSpan { range: 1..4, kind: TokenKind::Keyword };
    /// assert_eq!(span.range.start, 1);
    /// ```
    pub range: Range<usize>,
    /// Semantic token kind of the range.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::TokenKind;
    /// use rui::code_view::CodeSpan;
    ///
    /// let span = CodeSpan { range: 0..1, kind: TokenKind::Number };
    /// assert_eq!(span.kind, TokenKind::Number);
    /// ```
    pub kind: TokenKind,
}

/// One display line of a source, without its line ending.
///
/// `number` is one-based, `text` is the line content as displayed, `spans`
/// cover `text` in order, and `key` changes whenever the text or its spans
/// change. The key is a content hash, so the same line computed on another
/// thread or in plain mode has the same key when it is unchanged.
///
/// # Example
///
/// ```rust
/// use rui::code::Language;
/// use rui::code_view::CodeModel;
///
/// let mut model = CodeModel::new(Some(Language::Rust));
/// model.set_source("let x = 1;");
/// let line = &model.lines()[0];
/// assert_eq!(line.number, 1);
/// assert_eq!(line.text.as_ref(), "let x = 1;");
/// assert!(!line.spans.is_empty());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLine {
    /// One-based line number.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("\nsecond\n");
    /// assert_eq!(model.lines()[1].number, 2);
    /// ```
    pub number: usize,
    /// Line content without its `\n` or `\r\n` line ending.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("let x = 1;\r\n");
    /// assert_eq!(model.lines()[0].text.as_ref(), "let x = 1;");
    /// ```
    pub text: Arc<str>,
    /// Highlighted spans covering `text`, ordered by range.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("let x = 1;");
    /// assert!(!model.lines()[0].spans.is_empty());
    /// ```
    pub spans: Vec<CodeSpan>,
    /// Content key used to reuse unchanged line views.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("a\nb\n");
    /// let keys: Vec<u64> = model.lines().iter().map(|line| line.key).collect();
    /// assert_eq!(keys.len(), 2);
    /// ```
    pub key: u64,
}

impl CodeLine {
    /// Returns the keyed-list key of this line: its number and content key.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("a");
    /// let line = &model.lines()[0];
    /// assert_eq!(line.key(), (1, line.key));
    /// ```
    pub fn key(&self) -> (usize, u64) {
        (self.number, self.key)
    }
}

/// Incremental line model backed by [`Highlighter`].
///
/// The model keeps the source, the logical line starts and the highlighted
/// display lines. [`CodeModel::set_source`] detects an appended suffix and uses
/// `Highlighter::append`, rebuilding only the last previous line and the lines
/// after it; a replacement source starts over. [`CodeModel::append`] applies a
/// known chunk without comparing the whole prefix.
///
/// # Example
///
/// ```rust
/// use rui::code::Language;
/// use rui::code_view::CodeModel;
///
/// let mut model = CodeModel::new(Some(Language::Rust));
/// model.set_source("fn main() {\n");
/// assert_eq!(model.set_source("fn main() {\n}\n"), 1);
/// assert_eq!(model.lines().len(), 2);
/// ```
pub struct CodeModel {
    language: Option<Language>,
    highlighter: Highlighter,
    source: String,
    line_starts: Vec<usize>,
    lines: Vec<CodeLine>,
}

impl CodeModel {
    /// Creates an empty model for a language, or plain text with `None`.
    ///
    /// An empty source has one empty line numbered 1.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let model = CodeModel::new(Some(Language::Rust));
    /// assert_eq!(model.lines().len(), 1);
    /// assert_eq!(model.lines()[0].number, 1);
    /// ```
    pub fn new(language: Option<Language>) -> Self {
        Self {
            language,
            highlighter: Highlighter::new(language),
            source: String::new(),
            line_starts: vec![0],
            lines: vec![CodeLine {
                number: 1,
                text: Arc::from(""),
                spans: Vec::new(),
                key: line_key("", &[]),
            }],
        }
    }

    /// Returns the language, or `None` for plain text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let model = CodeModel::new(Some(Language::Rust));
    /// assert_eq!(model.language(), Some(Language::Rust));
    /// ```
    pub fn language(&self) -> Option<Language> {
        self.language
    }

    /// Replaces the language and clears the source.
    ///
    /// Assigning the same language keeps the state unchanged. After a change
    /// the next [`CodeModel::set_source`] lexes from the start.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("let x = 1;");
    /// model.set_language(Some(Language::Diff));
    /// assert_eq!(model.language(), Some(Language::Diff));
    /// assert!(model.source().is_empty());
    /// ```
    pub fn set_language(&mut self, language: Option<Language>) {
        if self.language == language {
            return;
        }
        *self = Self::new(language);
    }

    /// Returns the source currently held by the model.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(None);
    /// model.set_source("abc");
    /// assert_eq!(model.source(), "abc");
    /// ```
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Returns the display lines.
    ///
    /// A trailing line ending does not add a displayed line; an empty source
    /// still has one empty line.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(None);
    /// model.set_source("a\nb\n");
    /// assert_eq!(model.lines().len(), 2);
    /// model.set_source("a\nb");
    /// assert_eq!(model.lines().len(), 2);
    /// ```
    pub fn lines(&self) -> &[CodeLine] {
        &self.lines
    }

    /// Updates the source and returns how many line views changed.
    ///
    /// When `source` starts with the previous source, the appended suffix goes
    /// through `Highlighter::append` and only the last old line and the
    /// appended lines are rebuilt. Any other source starts over. The count is
    /// the number of lines whose text or spans differ from before, including
    /// new lines.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("let a = 1;\nlet b = 2;\n");
    /// let unchanged = model.lines()[0].key();
    /// assert_eq!(model.set_source("let a = 1;\nlet b = 2;\nlet c = 3;\n"), 1);
    /// assert_eq!(model.lines()[0].key(), unchanged);
    /// ```
    pub fn set_source(&mut self, source: &str) -> usize {
        if source == self.source {
            return 0;
        }
        if let Some(chunk) = source.strip_prefix(self.source.as_str()) {
            let chunk = chunk.to_string();
            return self.append_owned(&chunk);
        }
        self.reset_to(source)
    }

    /// Appends a chunk and returns how many line views changed.
    ///
    /// The chunk is treated as appended text without comparing the source
    /// prefix, so streaming callers that already know the delta do only work
    /// proportional to the chunk and the last line.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui::code::Language;
    /// use rui::code_view::CodeModel;
    ///
    /// let mut model = CodeModel::new(Some(Language::Rust));
    /// model.set_source("let a = 1;\n");
    /// assert_eq!(model.append("let b = 2;\n"), 1);
    /// assert_eq!(model.lines().len(), 2);
    /// ```
    pub fn append(&mut self, chunk: &str) -> usize {
        if chunk.is_empty() {
            return 0;
        }
        let chunk = chunk.to_string();
        self.append_owned(&chunk)
    }

    fn append_owned(&mut self, chunk: &str) -> usize {
        if chunk.is_empty() {
            return 0;
        }
        let old_len = self.source.len();
        let old_logical_last = self.line_starts.len() - 1;
        let old_suffix = if old_logical_last < self.lines.len() {
            self.lines.split_off(old_logical_last)
        } else {
            Vec::new()
        };
        self.source.push_str(chunk);
        for (index, _) in chunk.match_indices('\n') {
            self.line_starts.push(old_len + index + 1);
        }
        self.highlighter.append(chunk);
        let new_display_end = self.display_line_count();
        let mut changed = 0;
        let mut rebuilt = Vec::new();
        for logical in old_logical_last..new_display_end {
            let line = self.build_line(logical);
            let previous = old_suffix.get(logical - old_logical_last);
            match previous {
                Some(old) if old.text == line.text && old.spans == line.spans => {
                    rebuilt.push(old.clone());
                }
                _ => {
                    changed += 1;
                    rebuilt.push(line);
                }
            }
        }
        self.lines.extend(rebuilt);
        changed
    }

    fn reset_to(&mut self, source: &str) -> usize {
        self.source.clear();
        self.source.push_str(source);
        self.line_starts.clear();
        self.line_starts.push(0);
        for (index, _) in source.match_indices('\n') {
            self.line_starts.push(index + 1);
        }
        self.highlighter.set_source(source);
        let count = self.display_line_count();
        let lines: Vec<CodeLine> = (0..count).map(|index| self.build_line(index)).collect();
        let changed = lines.len();
        self.lines = lines;
        changed
    }

    fn display_line_count(&self) -> usize {
        let logical = self.line_starts.len();
        if self.source.is_empty() {
            1
        } else if self.source.ends_with('\n') {
            logical - 1
        } else {
            logical
        }
    }

    fn build_line(&self, logical: usize) -> CodeLine {
        let start = self.line_starts[logical];
        let has_newline = logical + 1 < self.line_starts.len();
        let end = if has_newline {
            self.line_starts[logical + 1]
        } else {
            self.source.len()
        };
        let mut content_end = end;
        if has_newline {
            if content_end > start && self.source.as_bytes()[content_end - 1] == b'\n' {
                content_end -= 1;
            }
            if content_end > start && self.source.as_bytes()[content_end - 1] == b'\r' {
                content_end -= 1;
            }
        }
        let text = &self.source[start..content_end];
        let mut spans = Vec::new();
        if content_end > start {
            for token in self.highlighter.tokens_of_line(logical) {
                push_span(&mut spans, token, start, content_end);
            }
            if spans.is_empty() {
                spans.push(CodeSpan {
                    range: 0..text.len(),
                    kind: TokenKind::Plain,
                });
            }
        }
        CodeLine {
            number: logical + 1,
            text: Arc::from(text),
            key: line_key(text, &spans),
            spans,
        }
    }
}

fn push_span(spans: &mut Vec<CodeSpan>, token: &Token, start: usize, content_end: usize) {
    let from = token.range.start.max(start);
    let to = token.range.end.min(content_end);
    if from < to {
        spans.push(CodeSpan {
            range: from - start..to - start,
            kind: token.kind,
        });
    }
}

fn line_key(text: &str, spans: &[CodeSpan]) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    spans.hash(&mut hasher);
    hasher.finish()
}

/// Highlights a source on a worker thread and delivers the lines to `done`.
///
/// The worker builds a [`CodeModel`] from `source` and calls `done` with its
/// lines on the worker thread. A view sends the lines back to its signal with
/// a [`SignalSender`](crate::reactive::SignalSender) or waits on a channel; the
/// returned lines keep the same [`CodeLine::key`] values as a synchronous
/// model for the same source and language.
///
/// # Example
///
/// ```rust
/// use rui::code::Language;
/// use rui::code_view::spawn_highlight;
/// use std::sync::mpsc;
///
/// let (sender, receiver) = mpsc::channel();
/// spawn_highlight(String::from("let x = 1;\n"), Some(Language::Rust), move |lines| {
///     let _ = sender.send(lines);
/// });
/// let lines = receiver.recv_timeout(std::time::Duration::from_secs(5)).expect("worker result");
/// assert_eq!(lines.len(), 1);
/// assert_eq!(lines[0].text.as_ref(), "let x = 1;");
/// ```
pub fn spawn_highlight(
    source: String,
    language: Option<Language>,
    done: impl FnOnce(Vec<CodeLine>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut model = CodeModel::new(language);
        model.set_source(&source);
        done(model.lines().to_vec());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rui_core::reactive::{Owner, SignalSender, run_ready_tasks, signal};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn model_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<CodeModel>();
        assert_send::<CodeLine>();
        assert_send::<CodeSpan>();
    }

    #[test]
    fn lines_keep_crlf_emoji_tabs_and_trailing_spaces_for_display() {
        let source = "let x = \"😀\";\r\n\tindent  \n\nend";
        let mut model = CodeModel::new(Some(Language::Rust));
        model.set_source(source);
        let texts: Vec<&str> = model
            .lines()
            .iter()
            .map(|line| line.text.as_ref())
            .collect();
        assert_eq!(texts, ["let x = \"😀\";", "\tindent  ", "", "end"]);
        assert_eq!(model.source(), source);
        assert!(model.lines().iter().all(|line| {
            line.spans
                .iter()
                .all(|span| span.range.end <= line.text.len())
        }));
    }

    #[test]
    fn empty_source_and_trailing_newline_have_one_line_views() {
        let mut model = CodeModel::new(Some(Language::Rust));
        model.set_source("");
        assert_eq!(model.lines().len(), 1);
        assert_eq!(model.lines()[0].text.as_ref(), "");
        model.set_source("a\n");
        assert_eq!(model.lines().len(), 1);
        assert_eq!(model.lines()[0].text.as_ref(), "a");
        model.set_source("a\n\n");
        assert_eq!(model.lines().len(), 2);
        assert_eq!(model.lines()[1].text.as_ref(), "");
    }

    #[test]
    fn append_rebuilds_only_changed_lines() {
        let mut model = CodeModel::new(Some(Language::Rust));
        let mut source = String::new();
        for index in 0..200 {
            source.push_str(&format!("let value_{index} = {index};\n"));
        }
        model.set_source(&source);
        assert_eq!(model.lines().len(), 200);
        let before = model.lines().to_vec();

        let changed = model.set_source(&format!("{source}let extra = 1;\n"));
        assert_eq!(changed, 1);
        assert_eq!(model.lines()[..200], before[..]);
        assert_eq!(model.lines().len(), 201);

        let changed = model.append("let last = 2;");
        assert_eq!(changed, 1);
        let last = model.lines().last().expect("last line");
        assert_eq!(last.text.as_ref(), "let last = 2;");
        assert_eq!(model.lines()[..200], before[..]);
    }

    #[test]
    fn append_to_the_last_line_only_changes_that_line() {
        let mut model = CodeModel::new(Some(Language::Rust));
        model.set_source("let a = 1;\nlet b = 2;\nlet c =");
        let before: Vec<(usize, u64)> = model.lines().iter().map(CodeLine::key).collect();
        let changed = model.append(" 3;\nlet d = 4;\n");
        assert_eq!(changed, 2);
        assert_eq!(model.lines()[0].key(), before[0]);
        assert_eq!(model.lines()[1].key(), before[1]);
        assert_eq!(model.lines()[2].text.as_ref(), "let c = 3;");
        assert_eq!(model.lines()[3].text.as_ref(), "let d = 4;");
    }

    #[test]
    fn replacement_source_starts_over_and_language_switch_relexes() {
        let mut model = CodeModel::new(Some(Language::Rust));
        model.set_source("let a = 1;\n");
        assert_eq!(model.set_source("diff --git\n"), 1);
        assert_eq!(model.lines()[0].text.as_ref(), "diff --git");
        model.set_language(Some(Language::Diff));
        assert!(model.source().is_empty());
        model.set_source("diff --git\n");
        assert_eq!(model.lines()[0].text.as_ref(), "diff --git");
        #[cfg(feature = "code-diff")]
        assert_eq!(model.lines()[0].spans[0].kind, TokenKind::Meta);
    }

    #[test]
    fn worker_runs_off_thread_and_returns_lines() {
        let main = std::thread::current().id();
        let (sender, receiver) = mpsc::channel();
        spawn_highlight(
            String::from("fn main() {}\n"),
            Some(Language::Rust),
            move |lines| {
                let worker = std::thread::current().id();
                let _ = sender.send((worker, lines));
            },
        );
        let (worker, lines) = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("worker finished");
        assert_ne!(worker, main);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text.as_ref(), "fn main() {}");
        assert!(!lines[0].spans.is_empty());
    }

    #[test]
    fn disposed_owner_discards_worker_results() {
        let owner = Owner::new();
        let (sender_signal, sender): (rui_core::reactive::Signal<u32>, SignalSender<u32>) = owner
            .with(|| {
                let value = signal(0_u32);
                (value, value.sender())
            });
        owner.dispose();
        let (done_sender, done_receiver) = mpsc::channel();
        spawn_highlight(
            String::from("let x = 1;\n"),
            Some(Language::Rust),
            move |lines| {
                sender.update(move |slot| {
                    *slot = lines.len() as u32;
                });
                let _ = done_sender.send(());
            },
        );
        done_receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("worker finished");
        run_ready_tasks();
        assert_eq!(sender_signal.try_with(|value| *value), None);
    }

    #[test]
    fn large_source_result_can_be_awaited_by_polling_without_sleep() {
        let owner = Owner::new();
        let result: rui_core::reactive::Signal<Option<Vec<CodeLine>>> = owner.with(|| signal(None));
        let sender = result.sender();
        let finished = std::sync::Arc::new(AtomicBool::new(false));
        let finished_worker = finished.clone();
        let mut source = String::new();
        for index in 0..1500 {
            source.push_str(&format!("let value_{index} = {index};\n"));
        }
        assert!(source.len() > LARGE_SOURCE_THRESHOLD);
        spawn_highlight(source, Some(Language::Rust), move |lines| {
            sender.update(move |slot| *slot = Some(lines));
            finished_worker.store(true, Ordering::SeqCst);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            run_ready_tasks();
            if result.with(|value| value.is_some()) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "worker timed out");
            std::thread::yield_now();
        }
        let lines = result.get().expect("highlighted lines");
        assert_eq!(lines.len(), 1500);
        assert!(finished.load(Ordering::SeqCst));
    }
}
