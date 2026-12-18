//! Syntax parser for the `view!` macro.
//!
//! This crate owns the token-level parser so that both the procedural macro
//! and tooling outside the compiler can share the same syntax rules.

use proc_macro2::{Delimiter, Ident, Span, TokenStream, TokenTree};
use quote::quote;
use syn::parse::{ParseStream, Parser as _};
use syn::{Expr, Lit, LitStr, Path};

/// Error code for syntax errors in `view!`.
///
/// # Example
///
/// ```
/// assert_eq!(rui_template::RUI3001_VIEW_SYNTAX, "RUI3001");
/// ```
pub const RUI3001_VIEW_SYNTAX: &str = "RUI3001";

fn error(span: Span, code: &str, message: impl AsRef<str>) -> syn::Error {
    syn::Error::new(span, format!("{code}: {}", message.as_ref()))
}

struct Cursor {
    tokens: Vec<TokenTree>,
    pos: usize,
}

impl Cursor {
    fn new(tokens: TokenStream) -> Self {
        Self {
            tokens: tokens.into_iter().collect(),
            pos: 0,
        }
    }

    fn from_vec(tokens: Vec<TokenTree>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&TokenTree> {
        self.tokens.get(self.pos)
    }

    fn peek_n(&self, offset: usize) -> Option<&TokenTree> {
        self.tokens.get(self.pos + offset)
    }

    fn bump(&mut self) -> Option<TokenTree> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn is_empty(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn rest(&self) -> TokenStream {
        self.tokens[self.pos..].iter().cloned().collect()
    }

    fn span(&self) -> Span {
        self.peek()
            .map(TokenTree::span)
            .unwrap_or_else(Span::call_site)
    }

    fn peek_punct(&self, ch: char) -> bool {
        matches!(self.peek(), Some(TokenTree::Punct(punct)) if punct.as_char() == ch)
    }

    fn eat_punct(&mut self, ch: char) -> bool {
        if self.peek_punct(ch) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, ch: char, code: &str, what: &str) -> Result<Span, syn::Error> {
        let span = self.span();
        if self.eat_punct(ch) {
            Ok(span)
        } else {
            Err(error(span, code, format!("expected `{ch}` {what}")))
        }
    }

    fn parse_ident(&mut self, code: &str, what: &str) -> Result<(Ident, Span), syn::Error> {
        let span = self.span();
        match self.bump() {
            Some(TokenTree::Ident(ident)) => Ok((ident.clone(), ident.span())),
            Some(other) => Err(error(
                other.span(),
                code,
                format!("expected {what}, found `{}`", token_to_name(&other)),
            )),
            None => Err(error(span, code, format!("expected {what}"))),
        }
    }
}

fn token_to_name(token: &TokenTree) -> String {
    match token {
        TokenTree::Ident(ident) => ident.to_string(),
        TokenTree::Punct(punct) => punct.as_char().to_string(),
        TokenTree::Literal(literal) => literal.to_string(),
        TokenTree::Group(group) => match group.delimiter() {
            Delimiter::Parenthesis => "(...)".to_string(),
            Delimiter::Brace => "{...}".to_string(),
            Delimiter::Bracket => "[...]".to_string(),
            Delimiter::None => group.stream().to_string(),
        },
    }
}

fn delim_open(delimiter: Delimiter) -> &'static str {
    match delimiter {
        Delimiter::Parenthesis => "(",
        Delimiter::Brace => "{",
        Delimiter::Bracket => "[",
        Delimiter::None => "",
    }
}

fn delim_close(delimiter: Delimiter) -> &'static str {
    match delimiter {
        Delimiter::Parenthesis => ")",
        Delimiter::Brace => "}",
        Delimiter::Bracket => "]",
        Delimiter::None => "",
    }
}

fn token_name_concat(token: &TokenTree, out: &mut String) {
    match token {
        TokenTree::Ident(ident) => out.push_str(&ident.to_string()),
        TokenTree::Punct(punct) => out.push(punct.as_char()),
        TokenTree::Literal(literal) => out.push_str(&literal.to_string()),
        TokenTree::Group(group) => {
            out.push_str(delim_open(group.delimiter()));
            let stream = group.stream();
            let tokens: Vec<TokenTree> = stream.into_iter().collect();
            for (index, token) in tokens.iter().enumerate() {
                if index > 0 {
                    let needs_space = matches!(token, TokenTree::Ident(_))
                        || matches!(tokens.get(index - 1), Some(TokenTree::Ident(_)));
                    if needs_space {
                        out.push(' ');
                    }
                }
                token_name_concat(token, out);
            }
            out.push_str(delim_close(group.delimiter()));
        }
    }
}

fn attr_name_from_token(token: &TokenTree) -> String {
    let mut out = String::new();
    token_name_concat(token, &mut out);
    out
}

fn is_name_punct(ch: char) -> bool {
    matches!(ch, '-' | ':' | '/' | '.' | '_')
}

fn parse_expr_rest(input: ParseStream<'_>) -> syn::Result<(Expr, TokenStream)> {
    let expr: Expr = input.parse()?;
    let rest: TokenStream = input.parse()?;
    Ok((expr, rest))
}

fn parse_expr_until_end(cursor: &mut Cursor, code: &str, what: &str) -> Result<Expr, syn::Error> {
    let span = cursor.span();
    let stream = cursor.rest();
    if stream.is_empty() {
        return Err(error(span, code, format!("expected {what}")));
    }
    let (expr, rest) = parse_expr_rest
        .parse2(stream)
        .map_err(|err| error(err.span(), code, format!("expected {what}: {err}")))?;
    cursor.tokens.truncate(cursor.pos);
    cursor
        .tokens
        .extend(rest.into_iter().collect::<Vec<TokenTree>>());
    Ok(expr)
}

/// A parsed attribute of an element or component tag.
///
/// # Example
///
/// ```
/// use rui_template::{Node, parse_view};
/// let view = parse_view(quote::quote!(<div class="flex" />)).expect("valid view");
/// let Node::Element(element) = view else { panic!("element") };
/// assert_eq!(element.attributes[0].name, "class");
/// ```
#[derive(Clone)]
pub struct Attribute {
    /// Attribute name including namespaces such as `class:` or `on:`.
    pub name: String,
    /// Span of the attribute name.
    pub name_span: Span,
    /// Span of the class name after `class:`.
    pub class_span: Option<Span>,
    /// Optional attribute value expression.
    pub value: Option<Expr>,
    /// Span of the attribute value.
    pub value_span: Span,
}

/// A node in a `view!` template.
///
/// # Example
///
/// ```
/// use rui_template::{Node, parse_view};
/// let view = parse_view(quote::quote!("hello")).expect("valid view");
/// assert!(matches!(view, Node::Text(_)));
/// ```
#[allow(clippy::large_enum_variant)]
pub enum Node {
    /// An element or component tag.
    Element(ElementNode),
    /// A fragment `<>…</>` with its children.
    Fragment {
        /// Children of the fragment.
        children: Vec<Node>,
    },
    /// A `<For>` control element.
    For(ForNode),
    /// A `<Show>` control element.
    Show(ShowNode),
    /// A static string literal child.
    Text(LitStr),
    /// An expression child or attribute value block.
    Expr(Expr),
}

/// A parsed element or component tag.
///
/// # Example
///
/// ```
/// use rui_template::{Node, parse_view, TagPath};
/// let view = parse_view(quote::quote!(<div class="flex" />)).expect("valid view");
/// let Node::Element(element) = view else { panic!("element") };
/// assert!(matches!(element.path, TagPath::Intrinsic { .. }));
/// ```
pub struct ElementNode {
    /// Intrinsic tag or component path.
    pub path: TagPath,
    /// Parsed attributes in source order.
    pub attributes: Vec<Attribute>,
    /// Parsed children in source order.
    pub children: Vec<Node>,
    /// Span of the tag name; used for `SourceLocation`.
    pub span: Span,
}

/// The tag name of an element or component.
///
/// # Example
///
/// ```
/// use rui_template::{Node, parse_view, TagPath};
/// let view = parse_view(quote::quote!(<Button />)).expect("valid view");
/// let Node::Element(element) = view else { panic!("element") };
/// let TagPath::Component { name, .. } = element.path else { panic!("component") };
/// assert_eq!(name, "Button");
/// ```
pub enum TagPath {
    /// An intrinsic tag such as `div`, `text`, `img`, or `svg`.
    Intrinsic {
        /// Intrinsic tag name.
        name: String,
    },
    /// A component path such as `dialog::Root`.
    Component {
        /// Resolved Rust path of the component.
        path: Path,
        /// Joined path segments such as `dialog::Root`.
        name: String,
        /// Span of the tag name.
        span: Span,
    },
}

/// A parsed `<For each=…>…</For>` control element.
///
/// # Example
///
/// ```
/// use rui_template::{Node, parse_view};
/// let view = parse_view(quote::quote!(<For each=items><div /></For>)).expect("valid view");
/// assert!(matches!(view, Node::For(_)));
/// ```
pub struct ForNode {
    /// Expression iterated by the loop.
    pub each: Expr,
    /// Optional key expression.
    pub key: Option<Expr>,
    /// Child template nodes when no closure is used.
    pub children: Vec<Node>,
    /// Optional children closure expression.
    pub children_closure: Option<Expr>,
    /// Span of the `For` tag.
    pub span: Span,
}

/// A parsed `<Show when=…>…</Show>` control element.
///
/// # Example
///
/// ```
/// use rui_template::{Node, parse_view};
/// let view = parse_view(quote::quote!(<Show when=open><div /></Show>)).expect("valid view");
/// assert!(matches!(view, Node::Show(_)));
/// ```
pub struct ShowNode {
    /// Condition expression.
    pub when: Expr,
    /// Optional fallback expression.
    pub fallback: Option<Expr>,
    /// Children shown when the condition holds.
    pub children: Vec<Node>,
}

/// Returns the string literal behind a literal, grouped, or parenthesized expression.
///
/// # Example
///
/// ```
/// use rui_template::expr_is_lit_str;
/// let expr: syn::Expr = syn::parse_quote!("flex");
/// assert_eq!(expr_is_lit_str(&expr).expect("literal").value(), "flex");
/// ```
pub fn expr_is_lit_str(expr: &Expr) -> Option<LitStr> {
    match expr {
        Expr::Lit(expr_lit) => match &expr_lit.lit {
            Lit::Str(lit) => Some(lit.clone()),
            _ => None,
        },
        Expr::Group(group) => expr_is_lit_str(&group.expr),
        Expr::Paren(paren) => expr_is_lit_str(&paren.expr),
        _ => None,
    }
}

fn parse_tag_end(cursor: &Cursor, code: &str) -> Result<(usize, bool), syn::Error> {
    let start = cursor.pos;
    let mut index = start;
    while index < cursor.tokens.len() {
        if let TokenTree::Punct(punct) = &cursor.tokens[index] {
            if punct.as_char() == '>' {
                return Ok((index, false));
            }
            if punct.as_char() == '/'
                && matches!(
                    cursor.tokens.get(index + 1),
                    Some(TokenTree::Punct(next)) if next.as_char() == '>'
                )
            {
                return Ok((index, true));
            }
        }
        index += 1;
    }
    Err(error(
        cursor.span(),
        code,
        "unterminated element tag; expected `>`",
    ))
}

fn parse_tag_name(cursor: &mut Cursor, code: &str) -> Result<(Vec<String>, Span), syn::Error> {
    let (first, span) = cursor.parse_ident(code, "a tag name")?;
    let mut segments = vec![first.to_string()];
    loop {
        if cursor.peek_punct(':')
            && matches!(
                cursor.peek_n(1),
                Some(TokenTree::Punct(next)) if next.as_char() == ':'
            )
        {
            cursor.bump();
            cursor.bump();
            let (segment, _) = cursor.parse_ident(code, "a tag path segment")?;
            segments.push(segment.to_string());
        } else if cursor.peek_punct('-') {
            // Custom element or hyphenated intrinsic tag.
            if segments.len() != 1 {
                return Err(error(
                    cursor.span(),
                    code,
                    "hyphenated path segments are not supported",
                ));
            }
            while cursor.peek_punct('-') {
                cursor.bump();
                match cursor.bump() {
                    Some(TokenTree::Ident(ident)) => segments[0].push_str(&ident.to_string()),
                    Some(TokenTree::Literal(literal)) => segments[0].push_str(&literal.to_string()),
                    Some(other) => {
                        return Err(error(
                            other.span(),
                            code,
                            "expected an identifier after `-` in tag name",
                        ));
                    }
                    None => {
                        return Err(error(span, code, "expected an identifier after `-`"));
                    }
                }
            }
        } else {
            break;
        }
    }
    Ok((segments, span))
}

enum TagHead {
    Intrinsic {
        name: String,
        span: Span,
    },
    Component {
        path: Path,
        name: String,
        span: Span,
    },
    Control(String, Span),
}

struct TagHeadWithSelf {
    head: TagHead,
    self_closing: bool,
}

fn parse_tag_head_simple(
    cursor: &mut Cursor,
    code: &str,
) -> Result<(TagHeadWithSelf, Vec<Attribute>), syn::Error> {
    let (end, self_closing) = parse_tag_end(cursor, code)?;
    let attr_tokens: Vec<TokenTree> = cursor.tokens[cursor.pos..end].to_vec();
    cursor.pos = if self_closing { end + 2 } else { end + 1 };
    let mut inner = Cursor::from_vec(attr_tokens);
    let (segments, span) = parse_tag_name(&mut inner, code)?;
    let attributes = parse_attributes_limited(&mut inner, code)?;
    if !inner.is_empty() {
        let token = inner.peek().expect("token");
        return Err(error(
            token.span(),
            code,
            format!("unexpected token `{}` in tag", token_to_name(token)),
        ));
    }
    let head = if segments.len() == 1 {
        let name = segments[0].clone();
        if name == "For" || name == "Show" {
            TagHead::Control(name, span)
        } else if name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            let ident = Ident::new(&name, span);
            let path: Path = syn::parse2(quote!(#ident))
                .map_err(|err| error(err.span(), code, "invalid component name"))?;
            TagHead::Component { path, name, span }
        } else {
            TagHead::Intrinsic { name, span }
        }
    } else {
        let mut stream = TokenStream::new();
        for (index, segment) in segments.iter().enumerate() {
            if index > 0 {
                stream.extend(quote!(::));
            }
            let ident = Ident::new(segment, span);
            stream.extend(quote!(#ident));
        }
        let path: Path =
            syn::parse2(stream).map_err(|err| error(err.span(), code, "invalid component path"))?;
        let name = segments.join("::");
        TagHead::Component { path, name, span }
    };
    Ok((TagHeadWithSelf { head, self_closing }, attributes))
}

fn parse_attributes_limited(cursor: &mut Cursor, code: &str) -> Result<Vec<Attribute>, syn::Error> {
    let mut attributes = Vec::new();
    while !cursor.is_empty() {
        let first = cursor.bump().expect("non-empty");
        let name_span = first.span();
        if matches!(
            first,
            TokenTree::Punct(_) | TokenTree::Group(_) | TokenTree::Literal(_)
        ) {
            return Err(error(
                name_span,
                code,
                format!(
                    "expected an attribute name, found `{}`",
                    token_to_name(&first)
                ),
            ));
        }
        let mut name = attr_name_from_token(&first);
        let mut class_span = None;
        loop {
            if class_span.is_none() && name == "class:" {
                class_span = cursor.peek().map(|token| token.span());
            }
            match cursor.peek() {
                Some(TokenTree::Punct(punct)) if is_name_punct(punct.as_char()) => {
                    let punct = cursor.bump().expect("peeked");
                    token_name_concat(&punct, &mut name);
                    if class_span.is_none() && name == "class:" {
                        class_span = cursor.peek().map(|token| token.span());
                    }
                    if let Some(TokenTree::Ident(_) | TokenTree::Literal(_) | TokenTree::Group(_)) =
                        cursor.peek()
                    {
                        let token = cursor.bump().expect("peeked");
                        token_name_concat(&token, &mut name);
                    }
                }
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
                    let group = cursor.bump().expect("peeked");
                    token_name_concat(&group, &mut name);
                }
                _ => break,
            }
        }
        if name.is_empty() || name == "=" {
            return Err(error(name_span, code, "missing attribute name"));
        }
        if cursor.eat_punct('=') {
            let value_span = cursor.span();
            let brace_group = match cursor.peek() {
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
                    match cursor.bump() {
                        Some(TokenTree::Group(group)) => Some(group),
                        _ => None,
                    }
                }
                _ => None,
            };
            let value =
                if let Some(group) = brace_group {
                    if group.stream().is_empty() {
                        return Err(error(
                            group.span(),
                            code,
                            format!("empty expression for attribute `{name}`"),
                        ));
                    }
                    Some(syn::parse2::<Expr>(group.stream()).map_err(|err| {
                        error(err.span(), code, format!("invalid expression: {err}"))
                    })?)
                } else {
                    Some(parse_expr_until_end(cursor, code, "an attribute value")?)
                };
            attributes.push(Attribute {
                name,
                name_span,
                class_span,
                value,
                value_span,
            });
        } else {
            attributes.push(Attribute {
                name,
                name_span,
                class_span,
                value: None,
                value_span: name_span,
            });
        }
    }
    Ok(attributes)
}

fn parse_children(
    cursor: &mut Cursor,
    expected_close: &str,
    code: &str,
) -> Result<Vec<Node>, syn::Error> {
    let mut children = Vec::new();
    loop {
        if cursor.is_empty() {
            return Err(error(
                Span::call_site(),
                code,
                format!("missing closing tag for `{expected_close}`"),
            ));
        }
        if cursor.peek_punct('<')
            && matches!(cursor.peek_n(1), Some(TokenTree::Punct(p)) if p.as_char() == '/')
        {
            cursor.bump();
            cursor.bump();
            if expected_close.is_empty() {
                cursor.expect_punct('>', code, "to close the fragment")?;
            } else {
                let (segments, span) = parse_tag_name(cursor, code)?;
                let close = segments.join("::");
                cursor.expect_punct('>', code, "to close the element")?;
                if close != expected_close {
                    return Err(error(
                        span,
                        code,
                        format!(
                            "closing tag `</{close}>` does not match `<{expected_close}>`; expected `</{expected_close}>`"
                        ),
                    ));
                }
            }
            break;
        }
        children.push(parse_node(cursor)?);
    }
    Ok(children)
}

fn parse_node(cursor: &mut Cursor) -> Result<Node, syn::Error> {
    let span = cursor.span();
    match cursor.peek() {
        Some(TokenTree::Punct(punct)) if punct.as_char() == '<' => {
            cursor.bump();
            if cursor.peek_punct('>') {
                cursor.bump();
                let children = parse_children(cursor, "", RUI3001_VIEW_SYNTAX)?;
                return Ok(Node::Fragment { children });
            }
            parse_element_after_lt(cursor)
        }
        Some(TokenTree::Literal(_)) => {
            let token = cursor.bump().expect("peeked");
            match syn::parse2::<LitStr>(TokenStream::from(token.clone())) {
                Ok(lit) => Ok(Node::Text(lit)),
                Err(_) => Err(error(
                    token.span(),
                    RUI3001_VIEW_SYNTAX,
                    format!(
                        "unexpected literal `{}` in view children; text nodes need string literals",
                        token_to_name(&token)
                    ),
                )),
            }
        }
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
            let group_span = group.span();
            let group = match cursor.bump() {
                Some(TokenTree::Group(group)) => group,
                _ => unreachable!(),
            };
            if group.stream().is_empty() {
                return Err(error(
                    group_span,
                    RUI3001_VIEW_SYNTAX,
                    "empty expression in view",
                ));
            }
            let expr = syn::parse2::<Expr>(group.stream()).map_err(|err| {
                error(
                    err.span(),
                    RUI3001_VIEW_SYNTAX,
                    format!("invalid expression: {err}"),
                )
            })?;
            let _ = group_span;
            Ok(Node::Expr(expr))
        }
        Some(other) => Err(error(
            other.span(),
            RUI3001_VIEW_SYNTAX,
            format!(
                "unexpected token `{}` in view; expected an element, fragment, string literal, or expression block",
                token_to_name(other)
            ),
        )),
        None => Err(error(span, RUI3001_VIEW_SYNTAX, "unexpected end of view")),
    }
}

fn parse_element_after_lt(cursor: &mut Cursor) -> Result<Node, syn::Error> {
    let code = RUI3001_VIEW_SYNTAX;
    let (head_self, attributes) = parse_tag_head_simple(cursor, code)?;
    match head_self.head {
        TagHead::Control(name, control_span) => {
            if name == "For" {
                parse_for(cursor, attributes, control_span, head_self.self_closing)
            } else {
                parse_show(cursor, attributes, control_span, head_self.self_closing)
            }
        }
        TagHead::Intrinsic {
            name,
            span: tag_span,
        } => {
            let children = if head_self.self_closing
                || (is_void_tag(&name) && !has_closing_tag(cursor, &name))
            {
                Vec::new()
            } else {
                parse_children(cursor, &name, code)?
            };
            Ok(Node::Element(ElementNode {
                path: TagPath::Intrinsic { name },
                attributes,
                children,
                span: tag_span,
            }))
        }
        TagHead::Component {
            path,
            name,
            span: tag_span,
        } => {
            let children = if head_self.self_closing {
                Vec::new()
            } else {
                parse_children(cursor, &name, code)?
            };
            Ok(Node::Element(ElementNode {
                path: TagPath::Component {
                    path,
                    name,
                    span: tag_span,
                },
                attributes,
                children,
                span: tag_span,
            }))
        }
    }
}

fn has_closing_tag(cursor: &Cursor, name: &str) -> bool {
    if !cursor.peek_punct('<') {
        return false;
    }
    if !matches!(cursor.peek_n(1), Some(TokenTree::Punct(p)) if p.as_char() == '/') {
        return false;
    }
    let mut index = cursor.pos + 2;
    let mut collected = String::new();
    while let Some(token) = cursor.tokens.get(index) {
        match token {
            TokenTree::Ident(ident) => collected.push_str(&ident.to_string()),
            TokenTree::Punct(punct) if punct.as_char() == ':' => collected.push(':'),
            TokenTree::Punct(punct) if punct.as_char() == '-' => collected.push('-'),
            TokenTree::Punct(punct) if punct.as_char() == '>' => {
                return collected == name;
            }
            _ => return false,
        }
        index += 1;
    }
    false
}

fn is_void_tag(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn parse_for(
    cursor: &mut Cursor,
    attributes: Vec<Attribute>,
    span: Span,
    self_closing: bool,
) -> Result<Node, syn::Error> {
    let children = if self_closing {
        Vec::new()
    } else {
        parse_children(cursor, "For", RUI3001_VIEW_SYNTAX)?
    };
    let mut each = None;
    let mut key = None;
    let mut children_closure = None;
    for attr in attributes {
        match attr.name.as_str() {
            "each" => {
                let Some(value) = attr.value else {
                    return Err(error(
                        attr.name_span,
                        RUI3001_VIEW_SYNTAX,
                        "`each` requires a value",
                    ));
                };
                each = Some(value);
            }
            "key" => {
                let Some(value) = attr.value else {
                    return Err(error(
                        attr.name_span,
                        RUI3001_VIEW_SYNTAX,
                        "`key` requires a value",
                    ));
                };
                key = Some(value);
            }
            "children" => {
                let Some(value) = attr.value else {
                    return Err(error(
                        attr.name_span,
                        RUI3001_VIEW_SYNTAX,
                        "`children` requires a value",
                    ));
                };
                children_closure = Some(value);
            }
            other => {
                return Err(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    format!(
                        "unknown `<For>` attribute `{other}`; expected `each`, `key`, or `children`"
                    ),
                ));
            }
        }
    }
    let Some(each) = each else {
        return Err(error(
            span,
            RUI3001_VIEW_SYNTAX,
            "`<For>` requires an `each` attribute",
        ));
    };
    if children_closure.is_none()
        && children.len() == 1
        && let Node::Expr(expr) = &children[0]
        && matches!(expr, Expr::Closure(_))
    {
        children_closure = Some(expr.clone());
    }
    Ok(Node::For(ForNode {
        each,
        key,
        children: if children_closure.is_some() {
            Vec::new()
        } else {
            children
        },
        children_closure,
        span,
    }))
}

fn parse_show(
    cursor: &mut Cursor,
    attributes: Vec<Attribute>,
    span: Span,
    self_closing: bool,
) -> Result<Node, syn::Error> {
    let children = if self_closing {
        Vec::new()
    } else {
        parse_children(cursor, "Show", RUI3001_VIEW_SYNTAX)?
    };
    let mut when = None;
    let mut fallback = None;
    for attr in attributes {
        match attr.name.as_str() {
            "when" => {
                let Some(value) = attr.value else {
                    return Err(error(
                        attr.name_span,
                        RUI3001_VIEW_SYNTAX,
                        "`when` requires a value",
                    ));
                };
                when = Some(value);
            }
            "fallback" => {
                let Some(value) = attr.value else {
                    return Err(error(
                        attr.name_span,
                        RUI3001_VIEW_SYNTAX,
                        "`fallback` requires a value",
                    ));
                };
                fallback = Some(value);
            }
            other => {
                return Err(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    format!("unknown `<Show>` attribute `{other}`; expected `when` or `fallback`"),
                ));
            }
        }
    }
    let Some(when) = when else {
        return Err(error(
            span,
            RUI3001_VIEW_SYNTAX,
            "`<Show>` requires a `when` attribute",
        ));
    };
    let _ = span;
    Ok(Node::Show(ShowNode {
        when,
        fallback,
        children,
    }))
}

/// Parses the token stream of a `view!` invocation.
///
/// The returned tree contains the token spans from the input stream; callers
/// can use them for code generation or source positions.
///
/// # Example
///
/// ```
/// use rui_template::{Node, parse_view};
/// let view = parse_view(quote::quote!(<div class="flex">"Hi"</div>)).expect("valid view");
/// assert!(matches!(view, Node::Element(_)));
/// ```
pub fn parse_view(input: TokenStream) -> Result<Node, syn::Error> {
    let mut cursor = Cursor::new(input);
    let node = parse_node(&mut cursor)?;
    if !cursor.is_empty() {
        let token = cursor.peek().expect("token");
        return Err(error(
            token.span(),
            RUI3001_VIEW_SYNTAX,
            format!(
                "unexpected trailing token `{}` after view root; use a fragment <>...</> for multiple roots",
                token_to_name(token)
            ),
        ));
    }
    Ok(node)
}
