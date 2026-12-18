//! Parsed, compiler-independent model of scanned templates and macros.

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned as _;
use syn::{Expr, Lit};

use crate::class_macro::{parse_tw, parse_variants};
use crate::parser::{Attribute, ElementNode, Node, TagPath, expr_is_lit_str, parse_view};
use crate::syntax::{
    MacroPath, delim_close, delim_open, parse_macro_path, position, span_position_or, tokens_vec,
};
use crate::types::{
    ClassMacroKind, ClassMacroModel, MacroKind, SourceLocation, SourcePosition, StaticAttr,
    StaticAttrValue, StaticChildSpec, StaticElementSpec, SyntaxError,
};

/// Parsed form of a `view!` invocation.
///
/// # Example
///
/// ```
/// use rui_template::scan_file;
/// let scan = scan_file("app.rs", "fn app() { let _ = view! { <div /> }; }").expect("scan");
/// let view = scan.macros[0].view.as_ref().expect("view");
/// assert_eq!(view.location.line, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewTemplate {
    /// One-based invocation position of the `view!` macro name.
    pub location: SourcePosition,
    /// Parsed root node of the template.
    pub root: TemplateNode,
}

/// A normalized node in a `view!` template.
///
/// # Example
///
/// ```
/// use rui_template::{TemplateNode, scan_file};
/// let scan = scan_file("app.rs", "fn app() { let _ = view! { \"Hi\" }; }").expect("scan");
/// let view = scan.macros[0].view.as_ref().expect("view");
/// assert!(matches!(view.root, TemplateNode::Text(_)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateNode {
    /// An intrinsic element or component tag.
    Element(ElementModel),
    /// A fragment with its children.
    Fragment {
        /// Children of the fragment.
        children: Vec<TemplateNode>,
    },
    /// A `<For>` control element.
    For {
        /// Header expressions of the loop.
        header: ForHeader,
        /// Template children when no children closure is used.
        children: Vec<TemplateNode>,
    },
    /// A `<Show>` control element.
    Show {
        /// Header expressions of the conditional.
        header: ShowHeader,
        /// Template children shown when the condition holds.
        children: Vec<TemplateNode>,
    },
    /// Static text content.
    Text(String),
    /// An expression child.
    Expr(DynamicExpr),
}

/// A parsed element or component tag in normalized form.
///
/// # Example
///
/// ```
/// use rui_template::{ElementKind, TemplateNode, scan_file};
/// let scan = scan_file("app.rs", "fn app() { let _ = view! { <div class=\"flex\" /> }; }").expect("scan");
/// let view = scan.macros[0].view.as_ref().expect("view");
/// let TemplateNode::Element(element) = &view.root else { panic!("element") };
/// assert_eq!(element.kind, ElementKind::Intrinsic { name: "div".into() });
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementModel {
    /// Baseline position of the tag name.
    pub location: SourcePosition,
    /// Intrinsic tag or component path.
    pub kind: ElementKind,
    /// Normalized attributes in source order.
    pub attributes: Vec<AttributeModel>,
    /// Normalized children in source order.
    pub children: Vec<TemplateNode>,
}

/// The tag kind of an element or component.
///
/// # Example
///
/// ```
/// use rui_template::ElementKind;
/// assert!(ElementKind::Intrinsic { name: "div".into() }.is_intrinsic());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElementKind {
    /// An intrinsic tag such as `div`.
    Intrinsic {
        /// Intrinsic tag name.
        name: String,
    },
    /// A component path such as `dialog::Root`.
    Component {
        /// Joined component path.
        name: String,
    },
}

impl ElementKind {
    /// Returns whether this tag is an intrinsic element.
    ///
    /// # Example
    ///
    /// ```
    /// use rui_template::ElementKind;
    /// let kind = ElementKind::Intrinsic { name: "div".into() };
    /// assert!(kind.is_intrinsic());
    /// ```
    pub fn is_intrinsic(&self) -> bool {
        matches!(self, Self::Intrinsic { .. })
    }
}

/// One normalized attribute of an element or component.
///
/// # Example
///
/// ```
/// use rui_template::{AttributeModel, TemplateNode, scan_file};
/// let scan = scan_file("app.rs", "fn app() { let _ = view! { <div class=\"flex\" /> }; }").expect("scan");
/// let view = scan.macros[0].view.as_ref().expect("view");
/// let TemplateNode::Element(element) = &view.root else { panic!("element") };
/// assert!(matches!(element.attributes[0], AttributeModel::StaticClass(_)));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttributeModel {
    /// Static `class="..."` literal.
    StaticClass(String),
    /// Dynamic `class={expr}`.
    DynamicClass(DynamicExpr),
    /// Conditional `class:name=condition`.
    ConditionalClass {
        /// Class name after `class:`.
        class_name: String,
        /// Condition expression.
        condition: DynamicExpr,
    },
    /// Event handler `on:*`.
    Handler {
        /// Attribute name including the `on:` prefix.
        name: String,
        /// Handler expression, if present.
        handler: Option<DynamicExpr>,
    },
    /// Static attribute with a literal value or bare boolean attribute.
    Static {
        /// Canonical attribute name.
        name: String,
        /// Static value.
        value: StaticAttrValue,
    },
    /// Dynamic attribute expression.
    Dynamic {
        /// Canonical attribute name.
        name: String,
        /// Value expression.
        value: DynamicExpr,
    },
    /// Structural `as_child` flag.
    AsChild {
        /// Optional value expression.
        value: Option<DynamicExpr>,
    },
    /// An attribute missing a required value.
    Invalid {
        /// Canonical attribute name.
        name: String,
    },
}

/// A normalized expression with nested class/template macros extracted.
///
/// The `source` string masks the bodies of nested `view!`, `tw!`, and
/// `variants!` invocations so that changes inside those macros are handled as
/// their own patches instead of forcing a rebuild of the enclosing expression.
///
/// # Example
///
/// ```
/// use rui_template::{AttributeModel, DynamicExpr};
/// let expr = DynamicExpr {
///     location: rui_template::SourcePosition::new(1, 1),
///     source: "value".into(),
///     nested_macros: Vec::new(),
/// };
/// assert_eq!(expr.source, "value");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicExpr {
    /// One-based position of the expression start.
    pub location: SourcePosition,
    /// Normalized token text with nested target macro bodies masked.
    pub source: String,
    /// Nested `view!`, `tw!`, and `variants!` invocations in source order.
    pub nested_macros: Vec<NestedMacro>,
}

/// A target macro invocation nested inside an expression.
///
/// # Example
///
/// ```
/// use rui_template::{NestedMacro, scan_file};
/// let scan = scan_file("app.rs", "fn app() { let _ = view! { <div class={tw!(\"flex\")} /> }; }").expect("scan");
/// assert_eq!(scan.macros.len(), 2);
/// match &scan.macros[1].class {
///     Some(class) => assert!(matches!(class.kind, rui_template::ClassMacroKind::Tw)),
///     None => panic!("class"),
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NestedMacro {
    /// A nested `view!` invocation.
    View(Box<ViewTemplate>),
    /// A nested `tw!` or `variants!` invocation.
    Class(ClassMacroModel),
}

/// Header expressions of a `<For>` control element.
///
/// # Example
///
/// ```
/// use rui_template::ForHeader;
/// fn uses(_: ForHeader) {}
/// uses; // example keeps the type name visible
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForHeader {
    /// The `each` expression.
    pub each: DynamicExpr,
    /// The optional `key` expression.
    pub key: Option<DynamicExpr>,
    /// The optional `children` closure expression.
    pub children_closure: Option<DynamicExpr>,
}

/// Header expressions of a `<Show>` control element.
///
/// # Example
///
/// ```
/// use rui_template::ShowHeader;
/// fn uses(_: ShowHeader) {}
/// uses; // example keeps the type name visible
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShowHeader {
    /// The `when` condition expression.
    pub when: DynamicExpr,
    /// The optional `fallback` expression.
    pub fallback: Option<DynamicExpr>,
}

/// One scanned macro invocation.
///
/// # Example
///
/// ```
/// use rui_template::{MacroKind, scan_file};
/// let scan = scan_file("app.rs", "const A: Class = tw!(\"flex\");").expect("scan");
/// assert_eq!(scan.macros[0].kind, MacroKind::Tw);
/// assert_eq!(scan.macros[0].location.file, "app.rs");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroSite {
    /// Macro kind.
    pub kind: MacroKind,
    /// Invocation location with the caller-provided file name.
    pub location: SourceLocation,
    /// Parsed template for `view!` invocations.
    pub view: Option<ViewTemplate>,
    /// Parsed class literals for `tw!` and `variants!` invocations.
    pub class: Option<ClassMacroModel>,
}

/// Result of scanning one source file.
///
/// # Example
///
/// ```
/// use rui_template::scan_file;
/// let scan = scan_file("app.rs", "fn app() { let _ = view! { <div /> }; }").expect("scan");
/// assert_eq!(scan.file, "app.rs");
/// assert_eq!(scan.macros.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileScan {
    /// Caller-provided file name.
    pub file: String,
    /// All macro invocations in source order, including nested ones.
    pub macros: Vec<MacroSite>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetKind {
    View,
    Tw,
    Variants,
}

fn target_kind(name: &str) -> Option<TargetKind> {
    match name {
        "view" => Some(TargetKind::View),
        "tw" => Some(TargetKind::Tw),
        "variants" => Some(TargetKind::Variants),
        _ => None,
    }
}

fn kind_tag(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::View => "view",
        TargetKind::Tw => "tw",
        TargetKind::Variants => "variants",
    }
}

#[derive(Clone)]
pub(crate) struct NormToken {
    pub(crate) text: String,
    pub(crate) pos: SourcePosition,
}

#[derive(Clone)]
pub(crate) struct RootMacro {
    pub(crate) path: String,
    pub(crate) model: NestedMacro,
}

pub(crate) struct ParsedSource {
    pub(crate) skeleton: Vec<NormToken>,
    pub(crate) roots: Vec<RootMacro>,
}

fn syn_error(error: syn::Error, fallback: SourcePosition) -> SyntaxError {
    SyntaxError {
        message: error.to_string(),
        location: Some(span_position_or(error.span(), fallback)),
    }
}

pub(crate) fn parse_source(source: &str) -> Result<ParsedSource, SyntaxError> {
    let tokens: TokenStream =
        source
            .parse()
            .map_err(|error: proc_macro2::LexError| SyntaxError {
                message: format!("Rust syntax error: {error}"),
                location: Some(span_position_or(error.span(), SourcePosition::new(1, 1))),
            })?;
    syn::parse2::<syn::File>(tokens.clone()).map_err(|error| SyntaxError {
        message: format!("Rust syntax error: {error}"),
        location: Some(span_position_or(error.span(), SourcePosition::new(1, 1))),
    })?;
    let mut skeleton = Vec::new();
    let mut roots = Vec::new();
    walk_outer(
        &tokens_vec(tokens),
        true,
        &mut skeleton,
        &mut roots,
        SourcePosition::new(1, 1),
    )?;
    Ok(ParsedSource { skeleton, roots })
}

fn is_macro_rules(tokens: &[TokenTree], index: usize) -> bool {
    matches!(tokens.get(index), Some(TokenTree::Ident(ident)) if ident == "macro_rules")
        && matches!(tokens.get(index + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!')
        && matches!(tokens.get(index + 2), Some(TokenTree::Ident(_)))
        && matches!(tokens.get(index + 3), Some(TokenTree::Group(_)))
}

fn walk_outer(
    tokens: &[TokenTree],
    allow_targets: bool,
    out: &mut Vec<NormToken>,
    roots: &mut Vec<RootMacro>,
    fallback: SourcePosition,
) -> Result<(), SyntaxError> {
    let mut index = 0;
    while index < tokens.len() {
        if allow_targets && is_macro_rules(tokens, index) {
            for offset in 0..2 {
                let token = &tokens[index + offset];
                out.push(NormToken {
                    text: token.to_string(),
                    pos: position(token.span()),
                });
            }
            let name = &tokens[index + 2];
            out.push(NormToken {
                text: name.to_string(),
                pos: position(name.span()),
            });
            if let TokenTree::Group(group) = &tokens[index + 3] {
                out.push(NormToken {
                    text: delim_open(group).to_string(),
                    pos: position(group.span()),
                });
                walk_outer(&tokens_vec(group.stream()), false, out, roots, fallback)?;
                out.push(NormToken {
                    text: delim_close(group).to_string(),
                    pos: position(group.span()),
                });
            }
            index += 4;
            continue;
        }
        if allow_targets
            && let Some(path) = parse_macro_path(tokens, index)
            && let Some(kind) = target_kind(path.last_name())
        {
            let model = build_macro_from_path(&path, fallback)?;
            let marker = format!("{}!<{}>", path.path_text(), kind_tag(kind));
            out.push(NormToken {
                text: marker,
                pos: path.path_start,
            });
            roots.push(RootMacro {
                path: path.path_text(),
                model,
            });
            index = path.next_index;
            continue;
        }
        match &tokens[index] {
            TokenTree::Group(group) => {
                out.push(NormToken {
                    text: delim_open(group).to_string(),
                    pos: position(group.span()),
                });
                walk_outer(
                    &tokens_vec(group.stream()),
                    allow_targets,
                    out,
                    roots,
                    fallback,
                )?;
                out.push(NormToken {
                    text: delim_close(group).to_string(),
                    pos: position(group.span()),
                });
            }
            TokenTree::Ident(_) | TokenTree::Literal(_) | TokenTree::Punct(_) => {
                let token = &tokens[index];
                out.push(NormToken {
                    text: token.to_string(),
                    pos: position(token.span()),
                });
            }
        }
        index += 1;
    }
    Ok(())
}

fn build_macro_from_path(
    path: &MacroPath,
    fallback: SourcePosition,
) -> Result<NestedMacro, SyntaxError> {
    let invocation = path.name_pos;
    let input = path.group.stream();
    match target_kind(path.last_name()) {
        Some(TargetKind::View) => {
            let node = parse_view(input).map_err(|error| syn_error(error, fallback))?;
            let template = build_view_template(node, invocation, fallback)?;
            Ok(NestedMacro::View(Box::new(template)))
        }
        Some(TargetKind::Tw) => Ok(NestedMacro::Class(parse_tw(input, invocation)?)),
        Some(TargetKind::Variants) => Ok(NestedMacro::Class(parse_variants(input, invocation)?)),
        None => Err(SyntaxError {
            message: "unknown macro kind".to_string(),
            location: Some(invocation),
        }),
    }
}

fn normalize_expression(
    tokens: TokenStream,
    fallback: SourcePosition,
) -> Result<(String, Vec<NestedMacro>), SyntaxError> {
    let mut parts = Vec::new();
    let mut nested = Vec::new();
    normalize_tokens(&tokens_vec(tokens), true, &mut parts, &mut nested, fallback)?;
    Ok((parts.join(" "), nested))
}

fn normalize_tokens(
    tokens: &[TokenTree],
    allow_targets: bool,
    out: &mut Vec<String>,
    nested: &mut Vec<NestedMacro>,
    fallback: SourcePosition,
) -> Result<(), SyntaxError> {
    let mut index = 0;
    while index < tokens.len() {
        if allow_targets
            && let Some(path) = parse_macro_path(tokens, index)
            && let Some(kind) = target_kind(path.last_name())
        {
            let model = build_macro_from_path(&path, fallback)?;
            out.push(format!("{}!<{}>", path.path_text(), kind_tag(kind)));
            nested.push(model);
            index = path.next_index;
            continue;
        }
        match &tokens[index] {
            TokenTree::Group(group) => {
                out.push(delim_open(group).to_string());
                normalize_tokens(
                    &tokens_vec(group.stream()),
                    allow_targets,
                    out,
                    nested,
                    fallback,
                )?;
                out.push(delim_close(group).to_string());
            }
            TokenTree::Ident(_) | TokenTree::Literal(_) | TokenTree::Punct(_) => {
                out.push(tokens[index].to_string());
            }
        }
        index += 1;
    }
    Ok(())
}

fn build_dynamic_expr(expr: &Expr, fallback: SourcePosition) -> Result<DynamicExpr, SyntaxError> {
    let location = span_position_or(expr.span(), fallback);
    let (source, nested_macros) = normalize_expression(expr.to_token_stream(), fallback)?;
    Ok(DynamicExpr {
        location,
        source,
        nested_macros,
    })
}

fn build_view_template(
    node: Node,
    location: SourcePosition,
    fallback: SourcePosition,
) -> Result<ViewTemplate, SyntaxError> {
    let root = build_template_node(node, fallback)?;
    Ok(ViewTemplate { location, root })
}

fn build_template_node(node: Node, fallback: SourcePosition) -> Result<TemplateNode, SyntaxError> {
    match node {
        Node::Element(element) => Ok(TemplateNode::Element(build_element(element)?)),
        Node::Fragment { children } => Ok(TemplateNode::Fragment {
            children: children
                .into_iter()
                .map(|child| build_template_node(child, fallback))
                .collect::<Result<Vec<_>, _>>()?,
        }),
        Node::Text(lit) => Ok(TemplateNode::Text(lit.value())),
        Node::Expr(expr) => Ok(TemplateNode::Expr(build_dynamic_expr(&expr, fallback)?)),
        Node::For(for_node) => {
            let header = ForHeader {
                each: build_dynamic_expr(&for_node.each, fallback)?,
                key: match &for_node.key {
                    Some(key) => Some(build_dynamic_expr(key, fallback)?),
                    None => None,
                },
                children_closure: match &for_node.children_closure {
                    Some(closure) => Some(build_dynamic_expr(closure, fallback)?),
                    None => None,
                },
            };
            let children = for_node
                .children
                .into_iter()
                .map(|child| build_template_node(child, fallback))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(TemplateNode::For { header, children })
        }
        Node::Show(show_node) => {
            let header = ShowHeader {
                when: build_dynamic_expr(&show_node.when, fallback)?,
                fallback: match &show_node.fallback {
                    Some(fallback_expr) => Some(build_dynamic_expr(fallback_expr, fallback)?),
                    None => None,
                },
            };
            let children = show_node
                .children
                .into_iter()
                .map(|child| build_template_node(child, fallback))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(TemplateNode::Show { header, children })
        }
    }
}

fn build_element(element: ElementNode) -> Result<ElementModel, SyntaxError> {
    let location = position(element.span);
    let kind = match element.path {
        TagPath::Intrinsic { name } => ElementKind::Intrinsic { name },
        TagPath::Component { name, .. } => ElementKind::Component { name },
    };
    let mut attributes = Vec::new();
    for attr in element.attributes {
        attributes.push(build_attribute(attr, location)?);
    }
    let mut children = Vec::new();
    for child in element.children {
        children.push(build_template_node(child, location)?);
    }
    Ok(ElementModel {
        location,
        kind,
        attributes,
        children,
    })
}

fn canonical_attr_name(name: &str) -> String {
    match name {
        "test-id" => "test_id".to_string(),
        "node-ref" => "node_ref".to_string(),
        other => other.to_string(),
    }
}

fn unwrap_expr(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(paren) => expr = &paren.expr,
            Expr::Group(group) => expr = &group.expr,
            _ => return expr,
        }
    }
}

fn static_literal_value(expr: &Expr) -> Option<StaticAttrValue> {
    let inner = unwrap_expr(expr);
    match inner {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(value) => Some(StaticAttrValue::String(value.value())),
            Lit::Int(value) => Some(StaticAttrValue::Number(value.base10_digits().to_string())),
            Lit::Float(value) => Some(StaticAttrValue::Number(value.base10_digits().to_string())),
            Lit::Bool(value) => Some(StaticAttrValue::Bool(value.value)),
            Lit::Char(value) => Some(StaticAttrValue::String(value.value().to_string())),
            _ => None,
        },
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => {
            match unwrap_expr(&unary.expr) {
                Expr::Lit(expr_lit) => match &expr_lit.lit {
                    Lit::Int(value) => Some(StaticAttrValue::Number(format!(
                        "-{}",
                        value.base10_digits()
                    ))),
                    Lit::Float(value) => Some(StaticAttrValue::Number(format!(
                        "-{}",
                        value.base10_digits()
                    ))),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
}

fn build_attribute(
    attr: Attribute,
    fallback: SourcePosition,
) -> Result<AttributeModel, SyntaxError> {
    let name = canonical_attr_name(&attr.name);
    if attr.name == "class" {
        let Some(value) = attr.value else {
            return Ok(AttributeModel::Invalid { name });
        };
        if let Some(lit) = expr_is_lit_str(&value) {
            return Ok(AttributeModel::StaticClass(lit.value()));
        }
        return Ok(AttributeModel::DynamicClass(build_dynamic_expr(
            &value, fallback,
        )?));
    }
    if let Some(class_name) = attr.name.strip_prefix("class:") {
        let Some(value) = attr.value else {
            return Ok(AttributeModel::Invalid {
                name: attr.name.clone(),
            });
        };
        return Ok(AttributeModel::ConditionalClass {
            class_name: class_name.to_string(),
            condition: build_dynamic_expr(&value, fallback)?,
        });
    }
    if attr.name.starts_with("on:") {
        let handler = match attr.value {
            Some(value) => Some(build_dynamic_expr(&value, fallback)?),
            None => None,
        };
        return Ok(AttributeModel::Handler {
            name: attr.name,
            handler,
        });
    }
    if attr.name == "as_child" {
        let value = match attr.value {
            Some(value) => Some(build_dynamic_expr(&value, fallback)?),
            None => None,
        };
        return Ok(AttributeModel::AsChild { value });
    }
    if attr.name == "style" || matches!(name.as_str(), "node_ref") {
        return match attr.value {
            Some(value) => Ok(AttributeModel::Dynamic {
                name,
                value: build_dynamic_expr(&value, fallback)?,
            }),
            None => Ok(AttributeModel::Invalid { name }),
        };
    }
    let requires_value = matches!(name.as_str(), "role" | "label" | "test_id");
    match attr.value {
        None if requires_value => Ok(AttributeModel::Invalid { name }),
        None => Ok(AttributeModel::Static {
            name,
            value: StaticAttrValue::Bool(true),
        }),
        Some(value) => {
            if let Some(static_value) = static_literal_value(&value) {
                Ok(AttributeModel::Static {
                    name,
                    value: static_value,
                })
            } else {
                Ok(AttributeModel::Dynamic {
                    name,
                    value: build_dynamic_expr(&value, fallback)?,
                })
            }
        }
    }
}

pub(crate) fn is_static_element(element: &ElementModel) -> bool {
    if !element.kind.is_intrinsic() {
        return false;
    }
    let mut class_count = 0usize;
    let mut static_names = Vec::new();
    for attr in &element.attributes {
        match attr {
            AttributeModel::StaticClass(_) => class_count += 1,
            AttributeModel::Static { name, .. } => {
                if static_names.contains(name) {
                    return false;
                }
                static_names.push(name.clone());
            }
            _ => return false,
        }
    }
    if class_count > 1 {
        return false;
    }
    element.children.iter().all(is_static_node)
}

fn is_static_node(node: &TemplateNode) -> bool {
    match node {
        TemplateNode::Element(element) => is_static_element(element),
        TemplateNode::Text(_) => true,
        _ => false,
    }
}

pub(crate) fn static_element_spec(element: &ElementModel) -> StaticElementSpec {
    let class = element.attributes.iter().find_map(|attr| match attr {
        AttributeModel::StaticClass(value) => Some(value.clone()),
        _ => None,
    });
    let mut attributes: Vec<StaticAttr> = element
        .attributes
        .iter()
        .filter_map(|attr| match attr {
            AttributeModel::Static { name, value } => Some(StaticAttr {
                name: name.clone(),
                value: value.clone(),
            }),
            _ => None,
        })
        .collect();
    attributes.sort_by(|left, right| left.name.cmp(&right.name));
    let children = element
        .children
        .iter()
        .filter_map(|child| match child {
            TemplateNode::Text(text) => Some(StaticChildSpec::Text(text.clone())),
            TemplateNode::Element(child) => {
                Some(StaticChildSpec::Element(static_element_spec(child)))
            }
            _ => None,
        })
        .collect();
    StaticElementSpec {
        tag: match &element.kind {
            ElementKind::Intrinsic { name } => name.clone(),
            ElementKind::Component { name } => name.clone(),
        },
        class,
        attributes,
        children,
    }
}

fn collect_sites(model: &NestedMacro, file: &str, out: &mut Vec<MacroSite>) {
    match model {
        NestedMacro::View(template) => {
            out.push(MacroSite {
                kind: MacroKind::View,
                location: SourceLocation::new(
                    file,
                    template.location.line,
                    template.location.column,
                ),
                view: Some((**template).clone()),
                class: None,
            });
            collect_node_sites(&template.root, file, out);
        }
        NestedMacro::Class(class) => {
            out.push(MacroSite {
                kind: match class.kind {
                    ClassMacroKind::Tw => MacroKind::Tw,
                    ClassMacroKind::Variants => MacroKind::Variants,
                },
                location: SourceLocation::new(file, class.invocation.line, class.invocation.column),
                view: None,
                class: Some(class.clone()),
            });
        }
    }
}

fn collect_dynamic_sites(expr: &DynamicExpr, file: &str, out: &mut Vec<MacroSite>) {
    for nested in &expr.nested_macros {
        collect_sites(nested, file, out);
    }
}

fn collect_node_sites(node: &TemplateNode, file: &str, out: &mut Vec<MacroSite>) {
    match node {
        TemplateNode::Element(element) => {
            for attr in &element.attributes {
                match attr {
                    AttributeModel::DynamicClass(expr)
                    | AttributeModel::ConditionalClass {
                        condition: expr, ..
                    }
                    | AttributeModel::Handler {
                        handler: Some(expr),
                        ..
                    }
                    | AttributeModel::Dynamic { value: expr, .. }
                    | AttributeModel::AsChild { value: Some(expr) } => {
                        collect_dynamic_sites(expr, file, out);
                    }
                    _ => {}
                }
            }
            for child in &element.children {
                collect_node_sites(child, file, out);
            }
        }
        TemplateNode::Fragment { children } => {
            for child in children {
                collect_node_sites(child, file, out);
            }
        }
        TemplateNode::For { header, children } => {
            collect_dynamic_sites(&header.each, file, out);
            if let Some(key) = &header.key {
                collect_dynamic_sites(key, file, out);
            }
            if let Some(closure) = &header.children_closure {
                collect_dynamic_sites(closure, file, out);
            }
            for child in children {
                collect_node_sites(child, file, out);
            }
        }
        TemplateNode::Show { header, children } => {
            collect_dynamic_sites(&header.when, file, out);
            if let Some(fallback) = &header.fallback {
                collect_dynamic_sites(fallback, file, out);
            }
            for child in children {
                collect_node_sites(child, file, out);
            }
        }
        TemplateNode::Text(_) => {}
        TemplateNode::Expr(expr) => collect_dynamic_sites(expr, file, out),
    }
}

pub(crate) fn flatten_scan(file: &str, parsed: &ParsedSource) -> FileScan {
    let mut sites = Vec::new();
    for root in &parsed.roots {
        collect_sites(&root.model, file, &mut sites);
    }
    sites.sort_by_key(|site| (site.location.line, site.location.column));
    FileScan {
        file: file.to_string(),
        macros: sites,
    }
}

pub(crate) fn macro_kind(model: &NestedMacro) -> MacroKind {
    match model {
        NestedMacro::View(_) => MacroKind::View,
        NestedMacro::Class(class) => match class.kind {
            ClassMacroKind::Tw => MacroKind::Tw,
            ClassMacroKind::Variants => MacroKind::Variants,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_view(source: &str) -> ViewTemplate {
        let parsed = parse_source(source).expect("parse");
        match &parsed.roots[0].model {
            NestedMacro::View(view) => (**view).clone(),
            other => panic!("expected view, got {other:?}"),
        }
    }

    #[test]
    fn static_spec_sorts_attributes_and_normalizes_names() {
        let view = first_view(
            "fn app() { view! { <div test-id=\"x\" label=\"L\" data-z=\"1\" class=\"flex\"><span>\"A\"</span></div> }; }",
        );
        let TemplateNode::Element(root) = &view.root else {
            panic!("element");
        };
        assert!(is_static_element(root));
        let spec = static_element_spec(root);
        assert_eq!(spec.tag, "div");
        assert_eq!(spec.class.as_deref(), Some("flex"));
        let names: Vec<&str> = spec
            .attributes
            .iter()
            .map(|attr| attr.name.as_str())
            .collect();
        assert_eq!(names, vec!["data-z", "label", "test_id"]);
        assert_eq!(spec.children.len(), 1);
    }

    #[test]
    fn static_definition_rejects_dynamic_parts_and_components() {
        for source in [
            "fn app() { view! { <div>{x}</div> }; }",
            "fn app() { view! { <div on:press=f /> }; }",
            "fn app() { view! { <div class={c} /> }; }",
            "fn app() { view! { <div as_child /> }; }",
            "fn app() { view! { <Component /> }; }",
            "fn app() { view! { <For each=items /> }; }",
        ] {
            let view = first_view(source);
            assert!(
                !is_static_node(&view.root),
                "source must not be static: {source}"
            );
        }
    }

    #[test]
    fn expression_normalization_masks_nested_macros_and_ignores_formatting() {
        let first =
            first_view("fn app() { view! { <div>{format!(\"{}\", tw!(\"flex\"))}</div> }; }");
        let second = first_view(
            "fn app() { view! { <div>{ format!( \"{}\" , tw!( \"flex\" ) ) }</div> }; }",
        );
        let (TemplateNode::Element(left), TemplateNode::Element(right)) =
            (&first.root, &second.root)
        else {
            panic!("elements");
        };
        let (TemplateNode::Expr(left_expr), TemplateNode::Expr(right_expr)) =
            (&left.children[0], &right.children[0])
        else {
            panic!("expressions");
        };
        assert_eq!(left_expr.source, right_expr.source);
        assert_eq!(left_expr.nested_macros.len(), 1);
        assert!(left_expr.source.contains("tw!<tw>"), "{}", left_expr.source);
        assert!(matches!(&left_expr.nested_macros[0], NestedMacro::Class(_)));
    }

    #[test]
    fn normalization_ignores_formatting_and_comments_in_skeleton() {
        let first = parse_source("fn app() { let x = 1; view! { <div /> }; }").expect("parse");
        let second = parse_source(
            "fn app() {\n    // comment\n    let x = 1;\n    view! {\n        <div />\n    };\n}",
        )
        .expect("parse");
        let first_tokens: Vec<&str> = first
            .skeleton
            .iter()
            .map(|token| token.text.as_str())
            .collect();
        let second_tokens: Vec<&str> = second
            .skeleton
            .iter()
            .map(|token| token.text.as_str())
            .collect();
        assert_eq!(first_tokens, second_tokens);
    }
}
