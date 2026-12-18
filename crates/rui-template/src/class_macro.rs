//! Parsing of class literals in `tw!` and `variants!` invocations.

use proc_macro2::{Delimiter, Ident, Span, TokenStream, TokenTree};
use syn::LitStr;
use syn::parse::Parser as _;
use syn::punctuated::Punctuated;

use crate::types::{ClassLiteral, ClassMacroKind, ClassMacroModel, SourcePosition, SyntaxError};

fn error(span: Span, invocation: SourcePosition, message: impl AsRef<str>) -> SyntaxError {
    SyntaxError {
        message: format!("RUI3004: {}", message.as_ref()),
        location: Some(crate::syntax::span_position_or(span, invocation)),
    }
}

/// Normalizes tokens while replacing string literals with a fixed placeholder.
pub(crate) fn literal_signature(tokens: TokenStream) -> String {
    let mut out = Vec::new();
    signature_tokens(&tokens.into_iter().collect::<Vec<_>>(), &mut out);
    out.join(" ")
}

fn signature_tokens(tokens: &[TokenTree], out: &mut Vec<String>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                out.push(open.to_string());
                signature_tokens(&group.stream().into_iter().collect::<Vec<_>>(), out);
                out.push(close.to_string());
            }
            TokenTree::Literal(literal) => {
                if syn::parse2::<LitStr>(TokenStream::from(token.clone())).is_ok() {
                    out.push("\"<str>\"".to_string());
                } else {
                    out.push(literal.to_string());
                }
            }
            TokenTree::Ident(ident) => out.push(ident.to_string()),
            TokenTree::Punct(punct) => out.push(punct.as_char().to_string()),
        }
    }
}

pub(crate) fn parse_tw(
    input: TokenStream,
    invocation: SourcePosition,
) -> Result<ClassMacroModel, SyntaxError> {
    let raw = input.clone();
    let parser = Punctuated::<LitStr, syn::Token![,]>::parse_terminated;
    let literals = parser.parse2(input).map_err(|_| SyntaxError {
        message: "RUI3001: tw! expects a string literal".to_string(),
        location: Some(invocation),
    })?;
    if literals.is_empty() {
        return Err(SyntaxError {
            message: "RUI3001: tw! expects a class string literal".to_string(),
            location: Some(invocation),
        });
    }
    let mut parsed = Vec::new();
    for (index, literal) in literals.iter().enumerate() {
        parsed.push(ClassLiteral {
            key: format!("arg{index}"),
            index: index as u32,
            location: crate::syntax::span_position_or(literal.span(), invocation),
            value: literal.value(),
        });
    }
    Ok(ClassMacroModel {
        kind: ClassMacroKind::Tw,
        invocation,
        literals: parsed,
        signature: literal_signature(raw),
    })
}

struct VariantEntry {
    ident: Ident,
    lit: LitStr,
}

struct Axis {
    ident: Ident,
    entries: Vec<VariantEntry>,
}

struct StyleDef {
    name: Ident,
    base: Option<(LitStr, Span)>,
    axes: Vec<Axis>,
}

fn parse_string_literal(
    cursor: &mut Vec<TokenTree>,
    span: Span,
    invocation: SourcePosition,
) -> Result<(LitStr, Span), SyntaxError> {
    let Some(token) = cursor.first().cloned() else {
        return Err(error(span, invocation, "expected a class string literal"));
    };
    *cursor = cursor[1..].to_vec();
    let token_span = token.span();
    syn::parse2::<LitStr>(TokenStream::from(token))
        .map_err(|_| SyntaxError {
            message: "RUI3004: expected a class string literal in double quotes".to_string(),
            location: Some(crate::syntax::span_position_or(token_span, invocation)),
        })
        .map(|lit| (lit, token_span))
}

fn eat_comma(tokens: &mut Vec<TokenTree>) {
    if let Some(TokenTree::Punct(punct)) = tokens.first()
        && punct.as_char() == ','
    {
        *tokens = tokens[1..].to_vec();
    }
}

fn parse_entry_name(
    tokens: &mut Vec<TokenTree>,
    invocation: SourcePosition,
) -> Result<(Ident, Span), SyntaxError> {
    let Some(token) = tokens.first().cloned() else {
        return Err(SyntaxError {
            message: "RUI3004: expected a variant or axis name".to_string(),
            location: Some(invocation),
        });
    };
    match token {
        TokenTree::Ident(ident) => {
            *tokens = tokens[1..].to_vec();
            let span = ident.span();
            Ok((ident, span))
        }
        other => Err(error(
            other.span(),
            invocation,
            format!("expected an identifier, found `{other}`"),
        )),
    }
}

fn parse_entries(
    tokens: TokenStream,
    outer_span: Span,
    invocation: SourcePosition,
) -> Result<Vec<VariantEntry>, SyntaxError> {
    let mut tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut entries = Vec::new();
    while !tokens.is_empty() {
        eat_comma(&mut tokens);
        if tokens.is_empty() {
            break;
        }
        let (ident, span) = parse_entry_name(&mut tokens, invocation)?;
        match tokens.first().cloned() {
            Some(TokenTree::Punct(punct)) if punct.as_char() == ':' => {
                tokens.remove(0);
            }
            _ => {
                return Err(error(
                    ident.span(),
                    invocation,
                    format!("expected `:` after variant `{ident}`"),
                ));
            }
        }
        let (lit, _) = parse_string_literal(&mut tokens, span, invocation)?;
        entries.push(VariantEntry { ident, lit });
        eat_comma(&mut tokens);
    }
    if entries.is_empty() {
        return Err(error(
            outer_span,
            invocation,
            "variant axis needs at least one entry",
        ));
    }
    Ok(entries)
}

fn parse_style(
    tokens: &mut Vec<TokenTree>,
    name: Ident,
    invocation: SourcePosition,
) -> Result<StyleDef, SyntaxError> {
    let group = match tokens.first().cloned() {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
            tokens.remove(0);
            group
        }
        _ => {
            return Err(error(
                name.span(),
                invocation,
                format!("expected `{{` after style type `{name}`"),
            ));
        }
    };
    let mut body: Vec<TokenTree> = group.stream().into_iter().collect();
    let mut base = None;
    let mut axes = Vec::new();
    while !body.is_empty() {
        eat_comma(&mut body);
        if body.is_empty() {
            break;
        }
        let (key, key_span) = parse_entry_name(&mut body, invocation)?;
        match body.first().cloned() {
            Some(TokenTree::Punct(punct)) if punct.as_char() == ':' => {
                body.remove(0);
            }
            _ => {
                return Err(error(
                    key_span,
                    invocation,
                    format!("expected `:` after `{key}`"),
                ));
            }
        }
        let key_name = key.to_string();
        if key_name == "base" {
            if base.is_some() {
                return Err(error(key_span, invocation, "duplicate `base` entry"));
            }
            base = Some(parse_string_literal(&mut body, key_span, invocation)?);
        } else {
            let axis_group = match body.first().cloned() {
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
                    body.remove(0);
                    group
                }
                Some(other) => {
                    return Err(error(
                        other.span(),
                        invocation,
                        format!("axis `{key}` expects a block of `name: \"...\"` entries"),
                    ));
                }
                None => {
                    return Err(error(
                        key_span,
                        invocation,
                        format!("missing entries for axis `{key}`"),
                    ));
                }
            };
            let entries = parse_entries(axis_group.stream(), axis_group.span(), invocation)?;
            axes.push(Axis {
                ident: key,
                entries,
            });
        }
        eat_comma(&mut body);
    }
    if base.is_none() && axes.is_empty() {
        return Err(error(
            name.span(),
            invocation,
            "style definition needs `base` or at least one axis",
        ));
    }
    Ok(StyleDef { name, base, axes })
}

fn parse_styles(
    input: TokenStream,
    invocation: SourcePosition,
) -> Result<Vec<StyleDef>, SyntaxError> {
    let mut tokens: Vec<TokenTree> = input.into_iter().collect();
    let mut styles = Vec::new();
    while !tokens.is_empty() {
        let Some(TokenTree::Ident(name)) = tokens.first().cloned() else {
            let first = tokens
                .first()
                .map(TokenTree::span)
                .unwrap_or_else(Span::call_site);
            return Err(error(first, invocation, "expected a style type name"));
        };
        tokens.remove(0);
        styles.push(parse_style(&mut tokens, name, invocation)?);
    }
    if styles.is_empty() {
        return Err(SyntaxError {
            message: "RUI3004: variants! needs at least one style definition".to_string(),
            location: Some(invocation),
        });
    }
    Ok(styles)
}

pub(crate) fn parse_variants(
    input: TokenStream,
    invocation: SourcePosition,
) -> Result<ClassMacroModel, SyntaxError> {
    let raw = input.clone();
    let styles = parse_styles(input, invocation)?;
    let mut literals = Vec::new();
    for style in styles {
        let style_name = style.name.to_string();
        if let Some((lit, lit_span)) = &style.base {
            literals.push(ClassLiteral {
                key: format!("{style_name}.base"),
                index: literals.len() as u32,
                location: crate::syntax::span_position_or(*lit_span, invocation),
                value: lit.value(),
            });
        }
        for axis in &style.axes {
            let axis_name = axis.ident.to_string();
            for entry in &axis.entries {
                literals.push(ClassLiteral {
                    key: format!("{style_name}.{axis_name}.{}", entry.ident),
                    index: literals.len() as u32,
                    location: crate::syntax::span_position_or(entry.lit.span(), invocation),
                    value: entry.lit.value(),
                });
            }
        }
    }
    Ok(ClassMacroModel {
        kind: ClassMacroKind::Variants,
        invocation,
        literals,
        signature: literal_signature(raw),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proc_macro2::TokenStream;

    fn tokens(text: &str) -> TokenStream {
        text.parse().expect("tokens")
    }

    #[test]
    fn parses_tw_literals_with_stable_keys_and_signature() {
        let model =
            parse_tw(tokens("\"flex p-4\", \"gap-2\""), SourcePosition::new(1, 1)).expect("tw");
        assert_eq!(model.kind, ClassMacroKind::Tw);
        assert_eq!(model.literals.len(), 2);
        assert_eq!(model.literals[0].key, "arg0");
        assert_eq!(model.literals[0].index, 0);
        assert_eq!(model.literals[0].value, "flex p-4");
        assert_eq!(model.literals[1].key, "arg1");
        assert_eq!(model.literals[1].value, "gap-2");
        let formatted = parse_tw(
            tokens("  \"flex p-4\" , /* c */ \"gap-2\" "),
            SourcePosition::new(1, 1),
        )
        .expect("tw");
        assert_eq!(model.signature, formatted.signature);
        let other = parse_tw(tokens("\"grid\""), SourcePosition::new(1, 1)).expect("tw");
        assert_ne!(model.signature, other.signature);
    }

    #[test]
    fn parses_variants_keys_in_source_order() {
        let input = tokens(
            "Style { base: \"flex\", size: { sm: \"h-8\", md: \"h-9\" }, tone: { muted: \"text-sm\" } }",
        );
        let model = parse_variants(input, SourcePosition::new(2, 5)).expect("variants");
        let keys: Vec<(u32, &str, &str)> = model
            .literals
            .iter()
            .map(|literal| (literal.index, literal.key.as_str(), literal.value.as_str()))
            .collect();
        assert_eq!(
            keys,
            vec![
                (0, "Style.base", "flex"),
                (1, "Style.size.sm", "h-8"),
                (2, "Style.size.md", "h-9"),
                (3, "Style.tone.muted", "text-sm"),
            ]
        );
    }

    #[test]
    fn reports_tw_and_variants_syntax_errors_with_codes() {
        let error = parse_tw(tokens("flex"), SourcePosition::new(3, 4)).expect_err("bad tw");
        assert!(error.message.contains("RUI3001"), "{}", error.message);
        assert_eq!(error.location, Some(SourcePosition::new(3, 4)));

        let error = parse_variants(tokens("Style { base \"flex\" }"), SourcePosition::new(5, 2))
            .expect_err("bad variants");
        assert!(error.message.contains("RUI3004"), "{}", error.message);
        assert!(error.message.contains("expected `:`"), "{}", error.message);

        let error = parse_variants(tokens("Style { size: flex }"), SourcePosition::new(5, 2))
            .expect_err("bad axis");
        assert!(
            error.message.contains("expects a block"),
            "{}",
            error.message
        );
    }
}
