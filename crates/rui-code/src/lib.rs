//! Incremental syntax highlighting for code views.
//!
//! The crate is self-contained: it has no dependencies and ships a small
//! hand-written lexer for each supported language. A theme maps [`TokenKind`]
//! values to colors; this crate only reports semantic ranges over the source.
//!
//! # Example
//!
//! ```rust
//! use rui_code::{Highlighter, TokenKind, highlight};
//!
//! let source = "fn main() {\n    let x = 1;\n}\n";
//! let tokens = highlight(source, Some(rui_code::Language::Rust));
//! assert!(!tokens.is_empty());
//! assert!(tokens.iter().all(|token| !token.range.is_empty()));
//!
//! let mut highlighter = Highlighter::new(Some(rui_code::Language::Rust));
//! highlighter.append("fn main() {\n");
//! assert_eq!(highlighter.line_count(), 2);
//! assert!(!highlighter.tokens_of_line(0).is_empty());
//! assert!(tokens.iter().any(|token| token.kind == TokenKind::Plain));
//! ```

mod languages;
mod lex;

use std::ops::Range;

/// A language with a built-in lexer.
///
/// Whether a language is available also depends on the crate feature of the
/// same name. [`Language::from_name`] returns `None` for a language whose
/// feature is disabled; passing the variant directly to [`highlight`] then
/// yields plain text.
///
/// # Example
///
/// ```rust
/// use rui_code::Language;
///
/// let language = Language::Rust;
/// assert_eq!(language.name(), "Rust");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    /// Rust.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Rust.name(), "Rust");
    /// ```
    Rust,
    /// TypeScript, including TSX.
    ///
    /// Angle brackets are read as a generic parameter list when they close on
    /// the same line and are followed by a parenthesized parameter list and
    /// `=>`; otherwise a leading `<Tag>` is treated as JSX. This keeps
    /// `<T>(x: T) => x` and `<T extends U>(x: T) => x` generic while real JSX
    /// such as `<Foo>(text)</Foo>` still works. A generic arrow whose `=>` is
    /// on a later line remains ambiguous and is read as JSX.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::TypeScript.name(), "TypeScript");
    /// ```
    TypeScript,
    /// JavaScript, including JSX.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::JavaScript.name(), "JavaScript");
    /// ```
    JavaScript,
    /// Python.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Python.name(), "Python");
    /// ```
    Python,
    /// JSON.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Json.name(), "JSON");
    /// ```
    Json,
    /// TOML.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Toml.name(), "TOML");
    /// ```
    Toml,
    /// YAML.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Yaml.name(), "YAML");
    /// ```
    Yaml,
    /// HTML.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Html.name(), "HTML");
    /// ```
    Html,
    /// CSS.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Css.name(), "CSS");
    /// ```
    Css,
    /// Bash and POSIX shell.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Bash.name(), "Bash");
    /// ```
    Bash,
    /// SQL.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Sql.name(), "SQL");
    /// ```
    Sql,
    /// Go.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Go.name(), "Go");
    /// ```
    Go,
    /// C.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::C.name(), "C");
    /// ```
    C,
    /// C++.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Cpp.name(), "C++");
    /// ```
    Cpp,
    /// Markdown.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Markdown.name(), "Markdown");
    /// ```
    Markdown,
    /// Unified diff.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    /// assert_eq!(Language::Diff.name(), "Diff");
    /// ```
    Diff,
}

impl Language {
    /// Maps a name, alias or file extension to a language.
    ///
    /// Matching ignores ASCII case and a leading dot. The call returns `None`
    /// for an unknown name and for a language whose Cargo feature is disabled.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    ///
    /// if let Some(language) = Language::from_name("RS") {
    ///     assert_eq!(language, Language::Rust);
    /// }
    /// let _ = Language::from_name(".ts");
    /// assert_eq!(Language::from_name("unknown-language"), None);
    /// ```
    pub fn from_name(name: &str) -> Option<Language> {
        let trimmed = name.trim();
        let trimmed = trimmed.strip_prefix('.').unwrap_or(trimmed);
        let lower = trimmed.to_ascii_lowercase();
        let language = match lower.as_str() {
            "rust" | "rs" => Language::Rust,
            "typescript" | "ts" | "tsx" | "mts" | "cts" => Language::TypeScript,
            "javascript" | "js" | "jsx" | "mjs" | "cjs" => Language::JavaScript,
            "python" | "py" | "pyi" | "python3" => Language::Python,
            "json" | "jsonl" => Language::Json,
            "toml" => Language::Toml,
            "yaml" | "yml" => Language::Yaml,
            "html" | "htm" | "xhtml" => Language::Html,
            "css" => Language::Css,
            "bash" | "sh" | "zsh" | "shell" | "ksh" => Language::Bash,
            "sql" | "postgres" | "postgresql" | "mysql" | "sqlite" => Language::Sql,
            "go" | "golang" => Language::Go,
            "c" | "h" => Language::C,
            "cpp" | "c++" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Language::Cpp,
            "markdown" | "md" | "mkd" => Language::Markdown,
            "diff" | "patch" => Language::Diff,
            _ => return None,
        };
        language.is_enabled().then_some(language)
    }

    /// Returns the display label of the language.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Language;
    ///
    /// assert_eq!(Language::Rust.name(), "Rust");
    /// assert_eq!(Language::Cpp.name(), "C++");
    /// ```
    pub fn name(self) -> &'static str {
        match self {
            Language::Rust => "Rust",
            Language::TypeScript => "TypeScript",
            Language::JavaScript => "JavaScript",
            Language::Python => "Python",
            Language::Json => "JSON",
            Language::Toml => "TOML",
            Language::Yaml => "YAML",
            Language::Html => "HTML",
            Language::Css => "CSS",
            Language::Bash => "Bash",
            Language::Sql => "SQL",
            Language::Go => "Go",
            Language::C => "C",
            Language::Cpp => "C++",
            Language::Markdown => "Markdown",
            Language::Diff => "Diff",
        }
    }

    fn is_enabled(self) -> bool {
        match self {
            Language::Rust => cfg!(feature = "rust"),
            Language::TypeScript => cfg!(feature = "typescript"),
            Language::JavaScript => cfg!(feature = "javascript"),
            Language::Python => cfg!(feature = "python"),
            Language::Json => cfg!(feature = "json"),
            Language::Toml => cfg!(feature = "toml"),
            Language::Yaml => cfg!(feature = "yaml"),
            Language::Html => cfg!(feature = "html"),
            Language::Css => cfg!(feature = "css"),
            Language::Bash => cfg!(feature = "bash"),
            Language::Sql => cfg!(feature = "sql"),
            Language::Go => cfg!(feature = "go"),
            Language::C => cfg!(feature = "c"),
            Language::Cpp => cfg!(feature = "cpp"),
            Language::Markdown => cfg!(feature = "markdown"),
            Language::Diff => cfg!(feature = "diff"),
        }
    }
}

/// The semantic kind of a [`Token`], without any color.
///
/// # Example
///
/// ```rust
/// use rui_code::TokenKind;
///
/// fn is_comment(kind: TokenKind) -> bool {
///     matches!(kind, TokenKind::Comment)
/// }
/// assert!(is_comment(TokenKind::Comment));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// Plain text, whitespace, and tokens without a better kind.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_eq!(TokenKind::Plain, TokenKind::Plain);
    /// ```
    Plain,
    /// A language keyword.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Keyword, TokenKind::Plain);
    /// ```
    Keyword,
    /// A type name or builtin type.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Type, TokenKind::Keyword);
    /// ```
    Type,
    /// A function, method, or command name.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Function, TokenKind::Type);
    /// ```
    Function,
    /// A string literal or heredoc body.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::String, TokenKind::Number);
    /// ```
    String,
    /// A numeric literal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Number, TokenKind::Constant);
    /// ```
    Number,
    /// A line or block comment.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Comment, TokenKind::String);
    /// ```
    Comment,
    /// An operator such as `+`, `=>`, or `|`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Operator, TokenKind::Punctuation);
    /// ```
    Operator,
    /// Punctuation such as brackets, braces, commas, and semicolons.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Punctuation, TokenKind::Operator);
    /// ```
    Punctuation,
    /// A property, field, key, or attribute lookup.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Property, TokenKind::Plain);
    /// ```
    Property,
    /// A language attribute, annotation, decorator, or preprocessor directive.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Attribute, TokenKind::Property);
    /// ```
    Attribute,
    /// A literal constant such as `true`, `null`, or an ALL_CAPS value.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Constant, TokenKind::Number);
    /// ```
    Constant,
    /// A markup tag name.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Tag, TokenKind::Attribute);
    /// ```
    Tag,
    /// A regular expression literal.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Regexp, TokenKind::String);
    /// ```
    Regexp,
    /// A Markdown heading.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Heading, TokenKind::Keyword);
    /// ```
    Heading,
    /// A link or link target.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Link, TokenKind::String);
    /// ```
    Link,
    /// Emphasized Markdown text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Emphasis, TokenKind::Heading);
    /// ```
    Emphasis,
    /// A Rust lifetime.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Lifetime, TokenKind::Constant);
    /// ```
    Lifetime,
    /// A variable or variable reference such as `$HOME`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Variable, TokenKind::Constant);
    /// ```
    Variable,
    /// An inserted line or hunk in a diff.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Inserted, TokenKind::Deleted);
    /// ```
    Inserted,
    /// A removed line or hunk in a diff.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Deleted, TokenKind::Inserted);
    /// ```
    Deleted,
    /// Metadata such as diff headers or hunk ranges.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::TokenKind;
    /// assert_ne!(TokenKind::Meta, TokenKind::Comment);
    /// ```
    Meta,
}

/// A highlighted range of bytes in the source.
///
/// # Example
///
/// ```rust
/// use rui_code::{Token, TokenKind};
///
/// let token = Token {
///     range: 0..3,
///     kind: TokenKind::Keyword,
/// };
/// assert_eq!(&"fn ".as_bytes()[token.range], b"fn ");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    /// Byte range into the source text.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::{Token, TokenKind};
    ///
    /// let token = Token { range: 1..4, kind: TokenKind::Plain };
    /// assert_eq!(token.range.len(), 3);
    /// ```
    pub range: Range<usize>,
    /// Semantic kind of the range.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::{Token, TokenKind};
    ///
    /// let token = Token { range: 0..1, kind: TokenKind::Number };
    /// assert_eq!(token.kind, TokenKind::Number);
    /// ```
    pub kind: TokenKind,
}

/// Highlights a complete source string.
///
/// Tokens are sorted, non-overlapping, non-empty, lie on UTF-8 character
/// boundaries, and cover the whole source. Passing `None` yields plain tokens.
///
/// # Example
///
/// ```rust
/// use rui_code::{Language, TokenKind, highlight};
///
/// let tokens = highlight("let x = 1;\n", Some(Language::Rust));
/// let source = "let x = 1;\n";
/// let mut end = 0;
/// for token in &tokens {
///     assert_eq!(token.range.start, end);
///     assert!(source.is_char_boundary(token.range.start));
///     assert!(source.is_char_boundary(token.range.end));
///     assert!(!token.range.is_empty());
///     end = token.range.end;
/// }
/// assert_eq!(end, source.len());
/// assert!(tokens.iter().any(|token| token.kind == TokenKind::Plain));
/// ```
pub fn highlight(source: &str, language: Option<Language>) -> Vec<Token> {
    let mut highlighter = Highlighter::new(language);
    highlighter.set_source(source);
    let mut tokens = Vec::new();
    for line in &highlighter.line_tokens {
        tokens.extend(line.iter().cloned());
    }
    tokens
}

/// An incremental highlighter that keeps the lexer state at every line start.
///
/// Appending text re-lexes only the last unfinished line and the appended
/// lines, so a caller can stream large blocks and inspect finished lines.
/// The type is [`Send`] and can be moved to another thread.
///
/// Nesting is capped at 256 levels. For JavaScript and TypeScript this bounds
/// template, template-expression, JSX element, JSX tag, and JSX attribute
/// string frames; openers beyond the cap are lexed in the current context
/// without adding state. For CSS it bounds the stack of open `{` blocks; blocks
/// beyond the cap are still paired with closing braces through an overflow
/// counter without adding stack entries. For Bash it bounds the queue of
/// pending heredoc delimiters; extra heredoc operators and delimiters are still
/// tokenized, but their bodies are not tracked as heredocs.
///
/// # Example
///
/// ```rust
/// use rui_code::{Highlighter, Language};
///
/// let mut highlighter = Highlighter::new(Some(Language::Rust));
/// highlighter.set_source("let x = 1;\n");
/// highlighter.append("let y = 2;\n");
/// assert_eq!(highlighter.line_count(), 3);
/// assert!(!highlighter.tokens_of_line(0).is_empty());
/// assert!(!highlighter.tokens_of_line(1).is_empty());
/// assert!(highlighter.tokens_of_line(2).is_empty());
/// ```
pub struct Highlighter {
    source: String,
    language: Option<Language>,
    line_starts: Vec<usize>,
    states: Vec<Box<dyn lex::LineLexer>>,
    line_tokens: Vec<Vec<Token>>,
    lexed_bytes: u64,
}

impl Highlighter {
    /// Creates a highlighter for a language, or plain text with `None`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::{Highlighter, Language};
    ///
    /// let highlighter = Highlighter::new(Some(Language::Rust));
    /// assert_eq!(highlighter.line_count(), 1);
    /// assert!(highlighter.tokens_of_line(0).is_empty());
    /// ```
    pub fn new(language: Option<Language>) -> Self {
        Self {
            source: String::new(),
            language,
            line_starts: vec![0],
            states: vec![lexer_for(language)],
            line_tokens: vec![Vec::new()],
            lexed_bytes: 0,
        }
    }

    /// Replaces the source and re-lexes it from the start.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::{Highlighter, Language};
    ///
    /// let mut highlighter = Highlighter::new(Some(Language::Rust));
    /// highlighter.set_source("a\nb\n");
    /// assert_eq!(highlighter.line_count(), 3);
    /// highlighter.set_source("a\n");
    /// assert_eq!(highlighter.line_count(), 2);
    /// ```
    pub fn set_source(&mut self, source: &str) {
        self.source.clear();
        self.source.push_str(source);
        self.line_starts.clear();
        self.line_starts.push(0);
        self.states.clear();
        self.states.push(lexer_for(self.language));
        self.line_tokens.clear();
        self.line_tokens.push(Vec::new());
        self.lexed_bytes = 0;
        for (index, _) in self.source.match_indices('\n') {
            self.line_starts.push(index + 1);
        }
        self.lex_from(0);
    }

    /// Appends text, keeping tokens of already finished lines.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::{Highlighter, Language};
    ///
    /// let mut highlighter = Highlighter::new(Some(Language::Rust));
    /// highlighter.append("let ");
    /// highlighter.append("x = 1;");
    /// assert_eq!(highlighter.line_count(), 1);
    /// assert!(!highlighter.tokens_of_line(0).is_empty());
    /// ```
    pub fn append(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let old_len = self.source.len();
        let last_line = self.line_starts.len() - 1;
        self.source.push_str(text);
        for (index, _) in text.match_indices('\n') {
            self.line_starts.push(old_len + index + 1);
        }
        self.line_tokens.truncate(last_line);
        self.states.truncate(last_line + 1);
        self.lex_from(last_line);
    }

    /// Returns the tokens of a zero-based line, including its line ending.
    ///
    /// The last line has no line ending. A line index outside the source
    /// yields an empty slice.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::{Highlighter, TokenKind};
    ///
    /// let mut highlighter = Highlighter::new(Some(rui_code::Language::Rust));
    /// highlighter.set_source("x\n");
    /// let tokens = highlighter.tokens_of_line(0);
    /// assert_eq!(tokens.first().map(|token| token.kind), Some(TokenKind::Plain));
    /// assert!(highlighter.tokens_of_line(9).is_empty());
    /// ```
    pub fn tokens_of_line(&self, line: usize) -> &[Token] {
        self.line_tokens.get(line).map_or(&[], Vec::as_slice)
    }

    /// Returns the number of lines; an empty source has one empty line.
    ///
    /// # Example
    ///
    /// ```rust
    /// use rui_code::Highlighter;
    ///
    /// let mut highlighter = Highlighter::new(None);
    /// assert_eq!(highlighter.line_count(), 1);
    /// highlighter.append("a\nb");
    /// assert_eq!(highlighter.line_count(), 2);
    /// ```
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    fn lex_from(&mut self, first_line: usize) {
        let last_line = self.line_starts.len() - 1;
        for index in first_line..=last_line {
            let start = self.line_starts[index];
            let end = if index < last_line {
                self.line_starts[index + 1]
            } else {
                self.source.len()
            };
            let line = &self.source[start..end];
            self.lexed_bytes = self.lexed_bytes.saturating_add(line.len() as u64);
            let mut working = self.states[index].box_clone();
            let mut tokens = Vec::new();
            working.lex_line(line, start, &mut tokens);
            if index < self.line_tokens.len() {
                self.line_tokens[index] = tokens;
            } else {
                self.line_tokens.push(tokens);
            }
            if index < last_line {
                if index + 1 < self.states.len() {
                    self.states[index + 1] = working;
                } else {
                    self.states.push(working);
                }
            }
        }
    }
}

fn lexer_for(language: Option<Language>) -> Box<dyn lex::LineLexer> {
    match language {
        #[cfg(feature = "rust")]
        Some(Language::Rust) => languages::rust::lexer(),
        #[cfg(feature = "typescript")]
        Some(Language::TypeScript) => languages::js::lexer(true),
        #[cfg(feature = "javascript")]
        Some(Language::JavaScript) => languages::js::lexer(false),
        #[cfg(feature = "python")]
        Some(Language::Python) => languages::python::lexer(),
        #[cfg(feature = "json")]
        Some(Language::Json) => languages::json::lexer(),
        #[cfg(feature = "toml")]
        Some(Language::Toml) => languages::toml::lexer(),
        #[cfg(feature = "yaml")]
        Some(Language::Yaml) => languages::yaml::lexer(),
        #[cfg(feature = "html")]
        Some(Language::Html) => languages::html::lexer(),
        #[cfg(feature = "css")]
        Some(Language::Css) => languages::css::lexer(),
        #[cfg(feature = "bash")]
        Some(Language::Bash) => languages::bash::lexer(),
        #[cfg(feature = "sql")]
        Some(Language::Sql) => languages::sql::lexer(),
        #[cfg(feature = "go")]
        Some(Language::Go) => languages::go::lexer(),
        #[cfg(feature = "c")]
        Some(Language::C) => languages::c::lexer(false),
        #[cfg(feature = "cpp")]
        Some(Language::Cpp) => languages::c::lexer(true),
        #[cfg(feature = "markdown")]
        Some(Language::Markdown) => languages::markdown::lexer(),
        #[cfg(feature = "diff")]
        Some(Language::Diff) => languages::diff::lexer(),
        _ => lex::boxed(languages::PlainState),
    }
}

#[cfg(test)]
mod tests {
    #![allow(dead_code)]
    use super::*;

    #[test]
    fn highlighter_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Highlighter>();
    }

    #[test]
    fn hostile_lines_have_linear_work() {
        let padding = |prefix: &str| {
            let mut line = prefix.repeat(200);
            line.push_str(&"x".repeat(100_000 - line.len()));
            line
        };
        let patterns: &[(Option<Language>, String)] = &[
            (Some(Language::Rust), padding("/*")),
            (Some(Language::TypeScript), padding("/[")),
            (Some(Language::TypeScript), padding("async (")),
            (Some(Language::TypeScript), padding("<T>(")),
            (Some(Language::JavaScript), padding("/[")),
            (Some(Language::JavaScript), padding("async (")),
            (Some(Language::Python), padding("\"\"")),
            (Some(Language::Json), padding("\"")),
            (Some(Language::Toml), padding("\"\"")),
            (Some(Language::Yaml), padding("- ")),
            (Some(Language::Html), padding("<div a=\"")),
            (Some(Language::Css), padding(".x{")),
            (Some(Language::Bash), padding("\"")),
            (Some(Language::Sql), padding("/*")),
            (Some(Language::Go), padding("`")),
            (Some(Language::C), padding("/*")),
            (Some(Language::Cpp), padding("/*")),
            (Some(Language::Markdown), padding("[")),
            (Some(Language::Diff), padding("+")),
            (None, padding("x")),
        ];
        for (language, source) in patterns {
            if language.is_some() && !language.unwrap().is_enabled() {
                continue;
            }
            lex::reset_work();
            let tokens = highlight(source, *language);
            assert_invariants_internal(source, &tokens);
            let work = lex::work_done();
            assert!(
                work <= source.len() as u64 * 80 + 10_000,
                "too much work for {language:?}: {work} steps for {} bytes",
                source.len()
            );
        }
    }

    fn assert_invariants_internal(source: &str, tokens: &[Token]) {
        let mut end = 0;
        for token in tokens {
            assert_eq!(token.range.start, end);
            assert!(token.range.start < token.range.end);
            assert!(source.is_char_boundary(token.range.start));
            assert!(source.is_char_boundary(token.range.end));
            end = token.range.end;
        }
        assert_eq!(end, source.len());
    }

    fn collect_highlighter_tokens(highlighter: &Highlighter) -> Vec<Token> {
        let mut tokens = Vec::new();
        for line in 0..highlighter.line_count() {
            tokens.extend_from_slice(highlighter.tokens_of_line(line));
        }
        tokens
    }

    fn highlight_bounded(source: &str, language: Language, limit: u64) -> Vec<Token> {
        lex::reset_work();
        lex::set_work_limit(limit);
        let tokens = highlight(source, Some(language));
        let work = lex::work_done();
        lex::clear_work_limit();
        assert_invariants_internal(source, &tokens);
        assert!(work <= limit, "{language:?} used {work} steps");
        tokens
    }

    #[cfg(feature = "html")]
    #[test]
    fn html_multiple_raw_elements_one_line() {
        let inputs = [
            "<script>a</script><script>b</script>",
            "<script>a</script><style>.x{}</style><script>b</script>",
        ];
        for source in inputs {
            let tokens = highlight_bounded(source, Language::Html, 200_000);
            assert!(tokens.iter().any(|token| {
                token.kind == TokenKind::Tag && &source[token.range.clone()] == "script"
            }));
        }
    }

    #[cfg(feature = "html")]
    #[test]
    fn html_raw_close_belongs_to_earlier_line() {
        let source = "<script>\nfoo\n</script><script>bar</script>";
        let tokens = highlight_bounded(source, Language::Html, 200_000);
        let mut script_tags = 0;
        for token in &tokens {
            if token.kind == TokenKind::Tag && &source[token.range.clone()] == "script" {
                script_tags += 1;
            }
        }
        assert_eq!(script_tags, 4, "two opens and two closes");
    }

    #[cfg(feature = "html")]
    #[test]
    fn html_raw_split_at_every_char_boundary() {
        let inputs = [
            "<script>a</script><script>b</script>",
            "<script>a</script><style>.x{}</style><script>b</script>",
            "<script>\nfoo\n</script><script>bar</script>",
        ];
        for source in inputs {
            let expected = highlight_bounded(source, Language::Html, 200_000);
            let mut boundaries: Vec<usize> = source.char_indices().map(|(i, _)| i).collect();
            boundaries.push(source.len());
            for split in boundaries {
                let mut highlighter = Highlighter::new(Some(Language::Html));
                lex::reset_work();
                lex::set_work_limit(200_000);
                highlighter.append(&source[..split]);
                highlighter.append(&source[split..]);
                let actual = collect_highlighter_tokens(&highlighter);
                lex::clear_work_limit();
                assert_invariants_internal(source, &actual);
                assert_eq!(actual, expected, "split at {split} in {source:?}");
            }
            let mut highlighter = Highlighter::new(Some(Language::Html));
            lex::reset_work();
            lex::set_work_limit(200_000);
            for ch in source.chars() {
                highlighter.append(&ch.to_string());
            }
            let actual = collect_highlighter_tokens(&highlighter);
            lex::clear_work_limit();
            assert_invariants_internal(source, &actual);
            assert_eq!(actual, expected, "one-character appends for {source:?}");
        }
    }

    #[cfg(feature = "css")]
    #[test]
    fn css_nesting_cap_is_bounded() {
        let source = "{\n".repeat(10_000);
        let limit = 4_000_000;
        let tokens = highlight_bounded(&source, Language::Css, limit);
        assert_invariants_internal(&source, &tokens);

        let balanced = format!(
            "{}{}{}",
            "{\n".repeat(300),
            "}\n".repeat(300),
            ".sentinel {}\n"
        );
        let tokens = highlight_bounded(&balanced, Language::Css, 2_000_000);
        let last_line_start = balanced.rfind(".sentinel").unwrap();
        let sentinel: Vec<_> = tokens
            .iter()
            .filter(|token| token.range.start >= last_line_start)
            .map(|token| (token.kind, &balanced[token.range.clone()]))
            .collect();
        assert_eq!(
            sentinel,
            vec![
                (TokenKind::Punctuation, "."),
                (TokenKind::Tag, "sentinel"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "{}"),
                (TokenKind::Plain, "\n"),
            ]
        );
    }

    fn delimiters(language: Language) -> &'static [&'static str] {
        match language {
            Language::Rust => &[
                "/*", "*/", "//", "\"", "r#\"", "\"#", "'a", "'", "let ", "fn ", "union ", "{",
                "}", "(", ")", ";", " ",
            ],
            Language::TypeScript | Language::JavaScript => &[
                "<div>",
                "</div>",
                "<Foo>",
                "</Foo>",
                "`",
                "${",
                "}/",
                "/[",
                "/a/g",
                "\"",
                "'",
                "//",
                "/*",
                "*/",
                "{",
                "}",
                "(",
                ")",
                "=>",
                "async (",
                "type ",
                "interface ",
                "from ",
                "of ",
                " ",
                ";",
            ],
            Language::Python => &[
                "\"\"\"", "'''", "\"", "'", "#", "def ", "class ", "match ", "case ", "type ", ":",
                "\\", "(", ")", " ", "\n",
            ],
            Language::Json => &[
                "\"", ":", "{", "}", "[", "]", ",", "true", "null", "\\", " ", "\n",
            ],
            Language::Toml => &[
                "\"\"\"", "'''", "\"", "'", "#", "[", "]", "=", ".", " ", "\\", "\n",
            ],
            Language::Yaml => &[
                ": ", "- ", "|", ">", "&a", "!t", "\"", "'", "{", "}", "[", "]", ",", " ", "#",
                "\n",
            ],
            Language::Html => &[
                "<script>",
                "</script>",
                "<style>",
                "</style>",
                "<!--",
                "-->",
                "<div>",
                "</div>",
                "\"",
                "'",
                ">",
                "&amp;",
                " ",
                "\n",
            ],
            Language::Css => &[
                "{", "}", ";", ":", "/*", "*/", "\"", "'", "@media ", ".a", "&:hover", "(", ")",
                " ", "\n",
            ],
            Language::Bash => &[
                "<<EOF", "<<-EOF", "<<<", "$((", "))", "((", "\"", "'", "$", "${", "}", "$(", "|",
                "&&", ";", "#", " ", "EOF", "\n",
            ],
            Language::Sql => &[
                "/*", "*/", "--", "'", "''", "\"", "`", "(", ")", ",", "SELECT ", " ", "\n",
            ],
            Language::Go => &[
                "`", "\"", "'", "/*", "*/", "//", "func ", "type ", "{", "}", "(", ")", " ", "\n",
            ],
            Language::C | Language::Cpp => &[
                "/*", "*/", "//", "\"", "'", "#include", "<", ">", "{", "}", "(", ")", "\\", " ",
                "\n",
            ],
            Language::Markdown => &[
                "```", "~~~", "`", "[", "](", ")", "*", "_", "__", "# ", ">", "- ", " ", "\n",
            ],
            Language::Diff => &["+", "-", "@@", "\\ ", "diff ", " ", "\n"],
        }
    }

    #[test]
    fn generated_inputs_always_progress() {
        let languages = [
            Language::Rust,
            Language::TypeScript,
            Language::JavaScript,
            Language::Python,
            Language::Json,
            Language::Toml,
            Language::Yaml,
            Language::Html,
            Language::Css,
            Language::Bash,
            Language::Sql,
            Language::Go,
            Language::C,
            Language::Cpp,
            Language::Markdown,
            Language::Diff,
        ];
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for language in languages {
            if !language.is_enabled() {
                continue;
            }
            let tokens = delimiters(language);
            let mut inputs = vec![tokens.concat()];
            if language == Language::Html {
                inputs.push("<script>a</script><script>b</script>".to_string());
                inputs.push("</script><script>".to_string());
            }
            for _ in 0..200 {
                let count = (next() % 16 + 1) as usize;
                let mut input = String::new();
                for _ in 0..count {
                    input.push_str(tokens[(next() as usize) % tokens.len()]);
                }
                inputs.push(input);
            }
            for input in inputs {
                if input.is_empty() {
                    continue;
                }
                let limit = 20_000 + input.len() as u64 * 1_000;
                lex::reset_work();
                lex::set_work_limit(limit);
                let result = highlight(&input, Some(language));
                let work = lex::work_done();
                lex::clear_work_limit();
                assert_invariants_internal(&input, &result);
                assert!(
                    work <= limit,
                    "{language:?} used {work} steps for {input:?}"
                );
            }
        }
    }

    #[test]
    fn append_only_lexes_from_the_last_line() {
        let mut highlighter = Highlighter::new(Some(Language::Rust));
        let mut source = String::new();
        for index in 0..400 {
            source.push_str(&format!("let value_{index} = {index};\n"));
        }
        highlighter.set_source(&source);
        assert_eq!(highlighter.lexed_bytes, source.len() as u64);

        let before = highlighter.lexed_bytes;
        let appended = "let x = 1;\nlet y = 2;\n";
        highlighter.append(appended);
        assert_eq!(
            highlighter.lexed_bytes - before,
            appended.len() as u64,
            "only the appended lines should be lexed"
        );

        let before = highlighter.lexed_bytes;
        highlighter.append("let z = 3;");
        assert_eq!(highlighter.lexed_bytes - before, "let z = 3;".len() as u64);
        let before = highlighter.lexed_bytes;
        highlighter.append(" let w = 4;");
        let delta = highlighter.lexed_bytes - before;
        assert_eq!(delta, "let z = 3; let w = 4;".len() as u64);
        assert!(delta < source.len() as u64);
    }
}
