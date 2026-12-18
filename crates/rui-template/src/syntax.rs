//! Token helpers that keep source spans and recognize macro invocations.

use proc_macro2::{Group, Span, TokenStream, TokenTree};

use crate::types::SourcePosition;

#[derive(Clone)]
pub(crate) struct MacroPath {
    pub(crate) leading_colon: bool,
    pub(crate) segments: Vec<(String, SourcePosition)>,
    pub(crate) path_start: SourcePosition,
    pub(crate) name_pos: SourcePosition,
    pub(crate) group: Group,
    pub(crate) next_index: usize,
}

impl MacroPath {
    pub(crate) fn path_text(&self) -> String {
        let joined = self
            .segments
            .iter()
            .map(|(segment, _)| segment.as_str())
            .collect::<Vec<_>>()
            .join("::");
        if self.leading_colon {
            format!("::{joined}")
        } else {
            joined
        }
    }

    pub(crate) fn last_name(&self) -> &str {
        self.segments
            .last()
            .map(|(segment, _)| segment.as_str())
            .unwrap_or("")
    }
}

/// Converts a span into a one-based line and character column.
pub(crate) fn position(span: Span) -> SourcePosition {
    let start = span.start();
    if start.line == 0 {
        SourcePosition::new(1, 1)
    } else {
        SourcePosition::new(start.line as u32, start.column as u32 + 1)
    }
}

/// Converts a span into a position, falling back when it has no source location.
pub(crate) fn span_position_or(span: Span, fallback: SourcePosition) -> SourcePosition {
    let start = span.start();
    if start.line == 0 {
        fallback
    } else {
        SourcePosition::new(start.line as u32, start.column as u32 + 1)
    }
}

/// Recognizes a Rust macro path followed by `!` and a delimited group.
pub(crate) fn parse_macro_path(tokens: &[TokenTree], index: usize) -> Option<MacroPath> {
    let mut cursor = index;
    let mut leading_colon = false;
    let first_pos = tokens.get(cursor).map(|token| position(token.span()));
    if matches!(tokens.get(cursor), Some(TokenTree::Punct(p)) if p.as_char() == ':')
        && matches!(tokens.get(cursor + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':')
        && matches!(tokens.get(cursor + 2), Some(TokenTree::Ident(_)))
    {
        leading_colon = true;
        cursor += 2;
    }
    let mut segments: Vec<(String, SourcePosition)> = Vec::new();
    loop {
        let Some(TokenTree::Ident(ident)) = tokens.get(cursor) else {
            return None;
        };
        segments.push((ident.to_string(), position(ident.span())));
        cursor += 1;
        if matches!(tokens.get(cursor), Some(TokenTree::Punct(p)) if p.as_char() == ':')
            && matches!(tokens.get(cursor + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':')
            && matches!(tokens.get(cursor + 2), Some(TokenTree::Ident(_)))
        {
            cursor += 2;
            continue;
        }
        break;
    }
    if segments.is_empty() {
        return None;
    }
    if !matches!(tokens.get(cursor), Some(TokenTree::Punct(p)) if p.as_char() == '!') {
        return None;
    }
    cursor += 1;
    let Some(TokenTree::Group(group)) = tokens.get(cursor) else {
        return None;
    };
    let path_start = first_pos?;
    let name_pos = segments.last()?.1;
    Some(MacroPath {
        leading_colon,
        segments,
        path_start,
        name_pos,
        group: group.clone(),
        next_index: cursor + 1,
    })
}

pub(crate) fn tokens_vec(stream: TokenStream) -> Vec<TokenTree> {
    stream.into_iter().collect()
}

pub(crate) fn delim_open(group: &Group) -> &'static str {
    match group.delimiter() {
        proc_macro2::Delimiter::Parenthesis => "(",
        proc_macro2::Delimiter::Brace => "{",
        proc_macro2::Delimiter::Bracket => "[",
        proc_macro2::Delimiter::None => "",
    }
}

pub(crate) fn delim_close(group: &Group) -> &'static str {
    match group.delimiter() {
        proc_macro2::Delimiter::Parenthesis => ")",
        proc_macro2::Delimiter::Brace => "}",
        proc_macro2::Delimiter::Bracket => "]",
        proc_macro2::Delimiter::None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<TokenTree> {
        text.parse::<TokenStream>()
            .expect("tokens")
            .into_iter()
            .collect()
    }

    #[test]
    fn recognizes_simple_and_qualified_macro_paths() {
        let simple = tokens("view! { <div /> }");
        let path = parse_macro_path(&simple, 0).expect("simple macro");
        assert!(!path.leading_colon);
        assert_eq!(path.path_text(), "view");
        assert_eq!(path.last_name(), "view");
        assert_eq!(path.next_index, simple.len());

        let qualified = tokens("crate::rui::tw!(\"flex\")");
        let path = parse_macro_path(&qualified, 0).expect("qualified macro");
        assert_eq!(path.path_text(), "crate::rui::tw");
        assert_eq!(path.last_name(), "tw");
        assert_eq!(path.next_index, qualified.len());

        let root = tokens("::rui::variants! { S { base: \"x\" } }");
        let path = parse_macro_path(&root, 0).expect("root path");
        assert!(path.leading_colon);
        assert_eq!(path.path_text(), "::rui::variants");
    }

    #[test]
    fn rejects_calls_without_bang_and_plain_paths() {
        assert!(parse_macro_path(&tokens("view(x)"), 0).is_none());
        assert!(parse_macro_path(&tokens("rui::view"), 0).is_none());
        assert!(parse_macro_path(&tokens("!"), 0).is_none());
        assert!(parse_macro_path(&tokens("[1, 2]"), 0).is_none());
    }

    #[test]
    fn converts_one_based_character_positions() {
        let stream: TokenStream = "let x = view! { };".parse().expect("tokens");
        let view = stream
            .into_iter()
            .find(|token| matches!(token, TokenTree::Ident(ident) if ident == "view"))
            .expect("view token");
        assert_eq!(position(view.span()), SourcePosition::new(1, 9));
        let fallback = SourcePosition::new(7, 9);
        assert_eq!(
            span_position_or(view.span(), fallback),
            SourcePosition::new(1, 9)
        );
    }
}
