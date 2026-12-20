#![allow(dead_code)]

use rui_code::{Highlighter, Language, Token, TokenKind, highlight};

pub fn assert_invariants(source: &str, tokens: &[Token]) {
    let mut pos = 0;
    for token in tokens {
        assert_eq!(
            token.range.start, pos,
            "gap or overlap at {pos} in {source:?}: {tokens:?}"
        );
        assert!(
            token.range.start < token.range.end,
            "empty token in {source:?}: {tokens:?}"
        );
        assert!(
            source.is_char_boundary(token.range.start),
            "start not on char boundary in {source:?}: {tokens:?}"
        );
        assert!(
            source.is_char_boundary(token.range.end),
            "end not on char boundary in {source:?}: {tokens:?}"
        );
        pos = token.range.end;
    }
    assert_eq!(pos, source.len(), "source not covered: {source:?}");
}

pub fn pairs<'a>(source: &'a str, tokens: &[Token]) -> Vec<(TokenKind, &'a str)> {
    tokens
        .iter()
        .map(|token| (token.kind, &source[token.range.clone()]))
        .collect()
}

pub fn assert_tokens(source: &str, language: Language, expected: &[(TokenKind, &str)]) {
    let tokens = highlight(source, Some(language));
    assert_invariants(source, &tokens);
    let actual = pairs(source, &tokens);
    assert_eq!(actual, expected, "source: {source:?}");
}

pub fn collect_highlighter(highlighter: &Highlighter) -> Vec<Token> {
    let mut tokens = Vec::new();
    for line in 0..highlighter.line_count() {
        tokens.extend_from_slice(highlighter.tokens_of_line(line));
    }
    tokens
}

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() as usize) % n
        }
    }
}

pub fn all_languages() -> Vec<Language> {
    vec![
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
    ]
}
