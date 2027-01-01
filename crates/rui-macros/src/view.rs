//! Code generator for the `view!` macro.
//!
//! The token parser and syntax tree live in `rui-template`; this module turns
//! the parsed tree into builder calls, class checks, and diagnostics.

use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::{Expr, Lit, LitStr};

use rui_template::{Attribute, ElementNode, Node, TagPath, expr_is_lit_str, parse_view, tag_role};

use crate::Diagnostics;
use crate::classgen::checked_class_source;
use crate::theme::{
    RUI3001_VIEW_SYNTAX, RUI3002_UNKNOWN_EVENT, RUI3007_UNKNOWN_ROLE, theme_dependency_tokens,
};

fn error(span: Span, code: &str, message: impl AsRef<str>) -> syn::Error {
    syn::Error::new(span, format!("{code}: {}", message.as_ref()))
}

fn event_info(name: &str) -> Option<(&'static str, &'static str)> {
    let normalized = name.replace('-', "_");
    let info = match normalized.as_str() {
        "press" => ("Press", "press"),
        "release" => ("Release", "release"),
        "click" => ("Click", "click"),
        "double_click" | "doubleclick" | "dblclick" => ("DoubleClick", "double_click"),
        "pointer_enter" | "pointerenter" => ("PointerEnter", "pointer_enter"),
        "pointer_leave" | "pointerleave" => ("PointerLeave", "pointer_leave"),
        "move" => ("Move", "move"),
        "key_down" | "keydown" => ("KeyDown", "key_down"),
        "key_up" | "keyup" => ("KeyUp", "key_up"),
        "text_input" | "textinput" => ("TextInput", "text_input"),
        "input" => ("Input", "input"),
        "change" => ("Change", "change"),
        "submit" => ("Submit", "submit"),
        "focus" => ("Focus", "focus"),
        "blur" => ("Blur", "blur"),
        "scroll" => ("Scroll", "scroll"),
        "drag_start" | "dragstart" => ("DragStart", "drag_start"),
        "drag" => ("Drag", "drag"),
        "drag_end" | "dragend" => ("DragEnd", "drag_end"),
        "drop" => ("Drop", "drop"),
        "resize" => ("Resize", "resize"),
        _ => return None,
    };
    Some(info)
}

const EVENT_NAMES: &[&str] = &[
    "press",
    "release",
    "click",
    "double-click",
    "pointer-enter",
    "pointer-leave",
    "move",
    "key-down",
    "key-up",
    "text-input",
    "input",
    "change",
    "submit",
    "focus",
    "blur",
    "scroll",
    "drag-start",
    "drag",
    "drag-end",
    "drop",
    "resize",
];

fn nearest<'a>(input: &str, candidates: &'a [&'a str]) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for candidate in candidates {
        let distance = edit_distance(input, candidate);
        if best.is_none_or(|(current, _)| distance < current) {
            best = Some((distance, candidate));
        }
    }
    best.map(|(_, candidate)| candidate)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

fn event_ident(
    attr: &Attribute,
    diagnostics: &mut Diagnostics,
) -> Option<(&'static str, &'static str)> {
    let name = attr.name.strip_prefix("on:").unwrap_or(attr.name.as_str());
    match event_info(name) {
        Some(info) => Some(info),
        None => {
            let suggestion = nearest(name, EVENT_NAMES);
            let message = match suggestion {
                Some(suggestion) => {
                    format!("unknown event `on:{name}`; did you mean `on:{suggestion}`?")
                }
                None => format!(
                    "unknown event `on:{name}`; supported events are {}",
                    EVENT_NAMES.join(", ")
                ),
            };
            diagnostics.push(error(attr.name_span, RUI3002_UNKNOWN_EVENT, message));
            None
        }
    }
}

fn role_variant(name: &str) -> Option<&'static str> {
    let normalized = name.to_ascii_lowercase().replace(['_', ' '], "-");
    Some(match normalized.as_str() {
        "generic" => "Generic",
        "application" => "Application",
        "window" => "Window",
        "button" => "Button",
        "checkbox" => "Checkbox",
        "radio" => "Radio",
        "radiogroup" | "radio-group" => "RadioGroup",
        "switch" => "Switch",
        "slider" => "Slider",
        "textbox" | "text-input" => "TextInput",
        "textarea" | "multiline-text-input" | "multiline-textinput" => "MultilineTextInput",
        "link" => "Link",
        "image" | "img" => "Image",
        "heading" => "Heading",
        "list" => "List",
        "listitem" | "list-item" => "ListItem",
        "table" => "Table",
        "row" => "Row",
        "cell" => "Cell",
        "columnheader" | "column-header" => "ColumnHeader",
        "rowheader" | "row-header" => "RowHeader",
        "tree" => "Tree",
        "treeitem" | "tree-item" => "TreeItem",
        "menu" => "Menu",
        "menubar" | "menu-bar" => "MenuBar",
        "menuitem" | "menu-item" => "MenuItem",
        "menuitemcheckbox" | "menu-item-checkbox" => "MenuItemCheckbox",
        "menuitemradio" | "menu-item-radio" => "MenuItemRadio",
        "dialog" => "Dialog",
        "alertdialog" | "alert-dialog" => "AlertDialog",
        "tooltip" => "Tooltip",
        "tablist" | "tab-list" => "TabList",
        "tab" => "Tab",
        "tabpanel" | "tab-panel" => "TabPanel",
        "combobox" | "combo-box" => "ComboBox",
        "listbox" | "list-box" => "ListBox",
        "option" => "Option",
        "progressbar" | "progress-indicator" => "ProgressIndicator",
        "scrollbar" | "scroll-bar" => "ScrollBar",
        "separator" => "Separator",
        "splitter" => "Splitter",
        "group" => "Group",
        "region" => "Region",
        "status" => "Status",
        "alert" => "Alert",
        "document" => "Document",
        "paragraph" => "Paragraph",
        "statictext" | "static-text" => "StaticText",
        _ => return None,
    })
}

fn location_tokens(span: Span) -> TokenStream {
    quote_spanned!(span=> ::rui::__rt::SourceLocation::new(file!(), line!(), column!()))
}

fn attr_value_string(expr: &Expr) -> TokenStream {
    match expr {
        Expr::Lit(expr_lit) => match &expr_lit.lit {
            Lit::Int(int) => {
                let lit = LitStr::new(int.base10_digits(), int.span());
                quote!(#lit)
            }
            Lit::Float(float) => {
                let lit = LitStr::new(float.base10_digits(), float.span());
                quote!(#lit)
            }
            Lit::Char(ch) => {
                let lit = LitStr::new(&ch.value().to_string(), ch.span());
                quote!(#lit)
            }
            _ => quote!(#expr),
        },
        _ => quote!(#expr),
    }
}

fn checked_class_or_empty(source: &str, span: Span, diagnostics: &mut Diagnostics) -> TokenStream {
    match checked_class_source(source, span) {
        Ok(tokens) => tokens,
        Err(error) => {
            diagnostics.push(error);
            quote!(::rui::__rt::style::Class::EMPTY)
        }
    }
}

fn class_attr_value(expr: &Expr, span: Span, diagnostics: &mut Diagnostics) -> TokenStream {
    if let Some(lit) = expr_is_lit_str(expr) {
        checked_class_or_empty(&lit.value(), lit.span(), diagnostics)
    } else {
        let _ = span;
        quote!(#expr)
    }
}

fn role_attr_value(attr: &Attribute, expr: &Expr, diagnostics: &mut Diagnostics) -> TokenStream {
    if let Some(lit) = expr_is_lit_str(expr) {
        match role_variant(&lit.value()) {
            Some(variant) => {
                let variant = Ident::new(variant, attr.name_span);
                return quote!(.role(::rui::__rt::AccessRole::#variant));
            }
            None => {
                diagnostics.push(error(
                    lit.span(),
                    RUI3007_UNKNOWN_ROLE,
                    format!("unknown accessibility role `{}`", lit.value()),
                ));
                return TokenStream::new();
            }
        }
    }
    let name = LitStr::new("role", attr.name_span);
    let value = attr_value_string(expr);
    quote!(.attr(#name, #value))
}

fn snake_case(name: &str) -> String {
    name.replace(['-', ':'], "_")
}

fn patch_or_element_methods(
    attrs: &[Attribute],
    target: &str,
    children: &[Node],
    skip_as_child: bool,
    diagnostics: &mut Diagnostics,
) -> TokenStream {
    let mut methods = TokenStream::new();
    let mut child_nodes: Vec<TokenStream> = Vec::new();
    let _ = skip_as_child;
    for attr in attrs {
        let name = attr.name.as_str();
        if name == "class" {
            let Some(value) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    "`class` requires a value",
                ));
                continue;
            };
            let class = class_attr_value(value, attr.value_span, diagnostics);
            methods.extend(quote!(.class(#class)));
        } else if let Some(class_name) = name.strip_prefix("class:") {
            let Some(condition) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    format!("conditional class `class:{class_name}` requires a condition"),
                ));
                continue;
            };
            let class_span = attr.class_span.unwrap_or(attr.name_span);
            let class = checked_class_or_empty(class_name, class_span, diagnostics);
            methods.extend(quote!(.class_if(#condition, #class)));
        } else if name.starts_with("on:") {
            let Some((event, _)) = event_ident(attr, diagnostics) else {
                continue;
            };
            let Some(handler) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    format!("event `{name}` requires a handler"),
                ));
                continue;
            };
            let event_ident = Ident::new(event, attr.name_span);
            methods.extend(quote!(.on(::rui::__rt::events::Event::#event_ident, #handler)));
        } else if name == "as_child" {
            if let Some(value) = &attr.value {
                let bool_value =
                    matches!(value, Expr::Lit(l) if matches!(&l.lit, Lit::Bool(b) if b.value));
                if !bool_value {
                    diagnostics.push(error(
                        attr.name_span,
                        RUI3001_VIEW_SYNTAX,
                        "`as_child` is a boolean attribute",
                    ));
                }
            }
        } else if name == "role" {
            if let Some(value) = &attr.value {
                methods.extend(role_attr_value(attr, value, diagnostics));
            }
        } else if name == "label" {
            let Some(value) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    "`label` requires a value",
                ));
                continue;
            };
            methods.extend(quote!(.label(#value)));
        } else if name == "test_id" || name == "test-id" {
            let Some(value) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    "`test_id` requires a value",
                ));
                continue;
            };
            methods.extend(quote!(.test_id(#value)));
        } else if name == "layout_id" || name == "layout-id" {
            let Some(value) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    "`layout_id` requires a value",
                ));
                continue;
            };
            methods.extend(quote!(.layout_id(#value)));
        } else if name == "node_ref" || name == "node-ref" {
            let Some(value) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    "`node_ref` requires a value",
                ));
                continue;
            };
            methods.extend(quote!(.node_ref(#value)));
        } else if name == "style" {
            let Some(value) = &attr.value else {
                diagnostics.push(error(
                    attr.name_span,
                    RUI3001_VIEW_SYNTAX,
                    "`style` requires a value",
                ));
                continue;
            };
            if matches!(value, Expr::Closure(_)) {
                methods.extend(quote!(.style(#value)));
            } else {
                let attr_name = LitStr::new(name, attr.name_span);
                let value = attr_value_string(value);
                methods.extend(quote!(.attr(#attr_name, #value)));
            }
        } else {
            let attr_name = LitStr::new(name, attr.name_span);
            match &attr.value {
                Some(value) => {
                    let value = attr_value_string(value);
                    methods.extend(quote!(.attr(#attr_name, #value)));
                }
                None => methods.extend(quote!(.attr(#attr_name, true))),
            }
        }
    }
    for child in children {
        child_nodes.push(node_tokens(child, diagnostics));
    }
    if target == "element" {
        for child in child_nodes {
            methods.extend(quote!(.child(#child)));
        }
    }
    methods
}

fn children_builder(children: &[Node], diagnostics: &mut Diagnostics) -> TokenStream {
    let mut tokens = quote!(::rui::__rt::Children::new());
    for child in children {
        let child = node_tokens(child, diagnostics);
        tokens.extend(quote!(.child(#child)));
    }
    tokens
}

fn view_body(children: &[Node], diagnostics: &mut Diagnostics) -> TokenStream {
    match children.len() {
        0 => quote!(()),
        1 => node_tokens(&children[0], diagnostics),
        _ => children_builder(children, diagnostics),
    }
}

fn patched_view(
    attrs: &[Attribute],
    children: &[Node],
    span: Span,
    diagnostics: &mut Diagnostics,
) -> TokenStream {
    let child = if children.len() == 1 {
        node_tokens(&children[0], diagnostics)
    } else if children.is_empty() {
        diagnostics.push(error(
            span,
            RUI3001_VIEW_SYNTAX,
            "`as_child` requires a child element",
        ));
        quote!(())
    } else {
        children_builder(children, diagnostics)
    };
    let mut patch = quote!(::rui::__rt::ElementPatch::new());
    let mut methods = TokenStream::new();
    // Reuse the element attribute rendering, but only patch-compatible methods.
    let mut element_attrs = Vec::new();
    for attr in attrs {
        if attr.name == "as_child" {
            continue;
        }
        if attr.name == "style" {
            diagnostics.push(error(
                attr.name_span,
                RUI3001_VIEW_SYNTAX,
                "`style` is not supported together with `as_child`",
            ));
            continue;
        }
        element_attrs.push(attr.clone());
    }
    let element_methods = patch_or_element_methods(&element_attrs, "patch", &[], true, diagnostics);
    methods.extend(element_methods);
    let location = location_tokens(span);
    methods.extend(quote!(.source_location(#location)));
    patch = quote!(#patch #methods);
    quote!({
        struct __RuiAsChild<V>(V, ::rui::__rt::ElementPatch);
        impl<V: ::rui::__rt::View> ::rui::__rt::View for __RuiAsChild<V> {
            fn mount(
                self,
                cx: &mut ::rui::__rt::BuildCx<'_>,
            ) -> ::rui::__rt::NodeId {
                cx.mount_as_child(::rui::__rt::AnyView::new(self.0), self.1)
            }
        }
        __RuiAsChild(#child, #patch)
    })
}

fn element_tokens(element: &ElementNode, diagnostics: &mut Diagnostics) -> TokenStream {
    let loc = location_tokens(element.span);
    match &element.path {
        TagPath::Intrinsic { name, .. } => {
            let has_as_child = element
                .attributes
                .iter()
                .any(|attr| attr.name == "as_child");
            if has_as_child {
                return patched_view(
                    &element.attributes,
                    &element.children,
                    element.span,
                    diagnostics,
                );
            }
            match name.as_str() {
                "text" => {
                    let content = match element.children.as_slice() {
                        [] => quote!(""),
                        [Node::Text(lit)] => quote!(#lit),
                        [Node::Expr(expr)] => quote!(#expr),
                        _ => {
                            diagnostics.push(error(
                                element.span,
                                RUI3001_VIEW_SYNTAX,
                                "`<text>` expects exactly one text or expression child",
                            ));
                            quote!("")
                        }
                    };
                    let attrs = without(element, &["as_child"]);
                    let methods =
                        patch_or_element_methods(&attrs, "patch", &[], false, diagnostics);
                    quote!(::rui::__rt::view::text(#content) #methods .source_location(#loc))
                }
                "img" => {
                    let mut src = None;
                    let mut alt = None;
                    let mut rest = Vec::new();
                    for attr in &element.attributes {
                        match attr.name.as_str() {
                            "src" => {
                                src = attr.value.clone();
                            }
                            "alt" => {
                                alt = attr.value.clone();
                            }
                            _ => rest.push(attr.clone()),
                        }
                    }
                    if !element.children.is_empty() {
                        diagnostics.push(error(
                            element.span,
                            RUI3001_VIEW_SYNTAX,
                            "`<img>` does not accept children",
                        ));
                    }
                    let src = match src {
                        Some(src) => quote!(#src),
                        None => {
                            diagnostics.push(error(
                                element.span,
                                RUI3001_VIEW_SYNTAX,
                                "`<img>` requires a `src` attribute",
                            ));
                            quote!("")
                        }
                    };
                    let alt = match alt {
                        Some(alt) => quote!(#alt),
                        None => {
                            diagnostics.push(error(
                                element.span,
                                RUI3001_VIEW_SYNTAX,
                                "`<img>` requires an `alt` attribute",
                            ));
                            quote!("")
                        }
                    };
                    let methods = patch_or_element_methods(&rest, "patch", &[], false, diagnostics);
                    quote!(
                        ::rui::__rt::view::img(#src, #alt) #methods .source_location(#loc)
                    )
                }
                "svg" => {
                    let mut src = None;
                    let mut rest = Vec::new();
                    for attr in &element.attributes {
                        if attr.name == "src" || attr.name == "markup" {
                            src = attr.value.clone();
                        } else {
                            rest.push(attr.clone());
                        }
                    }
                    let markup = if let Some(src) = src {
                        quote!(#src)
                    } else {
                        match element.children.as_slice() {
                            [] => quote!(""),
                            [Node::Text(lit)] => quote!(#lit),
                            [Node::Expr(expr)] => quote!(#expr),
                            _ => {
                                diagnostics.push(error(
                                    element.span,
                                    RUI3001_VIEW_SYNTAX,
                                    "`<svg>` expects a single markup child or `src` attribute",
                                ));
                                quote!("")
                            }
                        }
                    };
                    let methods = patch_or_element_methods(&rest, "patch", &[], false, diagnostics);
                    quote!(
                        ::rui::__rt::view::svg(#markup) #methods .source_location(#loc)
                    )
                }
                _ => {
                    let methods = patch_or_element_methods(
                        &element.attributes,
                        "element",
                        &element.children,
                        false,
                        diagnostics,
                    );
                    let has_role_attr = element.attributes.iter().any(|attr| attr.name == "role");
                    let role = tag_role(name).map(|variant| {
                        let variant = Ident::new(variant, element.span);
                        if has_role_attr {
                            // The explicit role attribute wins; the tag role only
                            // applies when a dynamic value names no known role.
                            quote!(.role_fallback(::rui::__rt::AccessRole::#variant))
                        } else {
                            quote!(.role(::rui::__rt::AccessRole::#variant))
                        }
                    });
                    if name == "rich_text" {
                        quote!(
                            ::rui::__rt::view::rich_text() #role #methods .source_location(#loc)
                        )
                    } else {
                        quote!(
                            ::rui::__rt::view::div() #role #methods .source_location(#loc)
                        )
                    }
                }
            }
        }
        TagPath::Component { path, name, span } => {
            let mut setters = TokenStream::new();
            let props_ident = Ident::new("Props", *span);
            let mut props_path = path.clone();
            if let Some(last) = props_path.segments.last_mut() {
                let base = last.ident.to_string();
                last.ident = Ident::new(&format!("{base}Props"), last.ident.span());
            } else {
                let _ = props_ident;
            }
            let mut children_attr_seen = false;
            for attr in &element.attributes {
                let attr_name = attr.name.as_str();
                if attr_name == "as_child" {
                    match &attr.value {
                        Some(value) => setters.extend(quote!(.as_child(#value))),
                        None => setters.extend(quote!(.as_child(true))),
                    }
                } else if attr_name == "class" {
                    let Some(value) = &attr.value else {
                        diagnostics.push(error(
                            attr.name_span,
                            RUI3001_VIEW_SYNTAX,
                            "`class` requires a value",
                        ));
                        continue;
                    };
                    let class = class_attr_value(value, attr.value_span, diagnostics);
                    setters.extend(quote!(.class(#class)));
                } else if let Some(class_name) = attr_name.strip_prefix("class:") {
                    let Some(condition) = &attr.value else {
                        diagnostics.push(error(
                            attr.name_span,
                            RUI3001_VIEW_SYNTAX,
                            format!("conditional class `class:{class_name}` requires a condition"),
                        ));
                        continue;
                    };
                    let class_span = attr.class_span.unwrap_or(attr.name_span);
                    let class = checked_class_or_empty(class_name, class_span, diagnostics);
                    setters.extend(quote!(.class_if(#condition, #class)));
                } else if attr_name.starts_with("on:") {
                    let Some((_, prop_suffix)) = event_ident(attr, diagnostics) else {
                        continue;
                    };
                    let Some(handler) = &attr.value else {
                        diagnostics.push(error(
                            attr.name_span,
                            RUI3001_VIEW_SYNTAX,
                            format!("event `{attr_name}` requires a handler"),
                        ));
                        continue;
                    };
                    let method = Ident::new(&format!("on_{prop_suffix}"), attr.name_span);
                    setters.extend(quote!(.#method(#handler)));
                } else {
                    let method_name = snake_case(attr_name);
                    if method_name == "children" {
                        children_attr_seen = true;
                    }
                    let Some(method) = syn::parse_str::<Ident>(&method_name).ok() else {
                        diagnostics.push(error(
                            attr.name_span,
                            RUI3001_VIEW_SYNTAX,
                            format!("invalid component prop name `{attr_name}`"),
                        ));
                        continue;
                    };
                    match &attr.value {
                        Some(value) => setters.extend(quote!(.#method(#value))),
                        None => setters.extend(quote!(.#method(true))),
                    }
                }
            }
            let children = if element.children.is_empty() {
                None
            } else if children_attr_seen {
                diagnostics.push(error(
                    element.span,
                    RUI3001_VIEW_SYNTAX,
                    "children passed both as `children` attribute and as element body",
                ));
                None
            } else {
                Some(children_builder(&element.children, diagnostics))
            };
            let children_setter = match children {
                Some(children) => quote!(.children(#children)),
                None => TokenStream::new(),
            };
            let props_builder =
                quote_spanned!(*span=> #props_path::builder() #setters #children_setter .build());
            let call = quote_spanned!(*span=> #path(__rui_props));
            let location = location_tokens(*span);
            quote!({
                let __rui_props = #props_builder;
                ::rui::__rt::component_call(
                    #name,
                    #location,
                    move || { #call }
                )
            })
        }
    }
}

fn without(element: &ElementNode, names: &[&str]) -> Vec<Attribute> {
    element
        .attributes
        .iter()
        .filter(|attr| !names.contains(&attr.name.as_str()))
        .cloned()
        .collect()
}

fn node_tokens(node: &Node, diagnostics: &mut Diagnostics) -> TokenStream {
    match node {
        Node::Element(element) => element_tokens(element, diagnostics),
        Node::Fragment { children, .. } => {
            let children = children_builder(children, diagnostics);
            quote!(::rui::__rt::Fragment::new(#children))
        }
        Node::Text(lit) => quote!(::rui::__rt::view::text(#lit)),
        Node::Expr(expr) => quote!(#expr),
        Node::For(for_node) => {
            let each = &for_node.each;
            let key = match &for_node.key {
                Some(key) => quote!(#key),
                None => quote!(|item| ::core::clone::Clone::clone(item)),
            };
            let children = match &for_node.children_closure {
                Some(closure) => quote!(#closure),
                None => {
                    let item_ident = Ident::new("item", for_node.span);
                    let body = view_body(&for_node.children, diagnostics);
                    quote!(move |#item_ident| #body)
                }
            };
            quote!(
                ::rui::__rt::view::For::new(#each, #key, #children)
            )
        }
        Node::Show(show_node) => {
            let when = &show_node.when;
            let body = view_body(&show_node.children, diagnostics);
            let fallback = match &show_node.fallback {
                Some(fallback) => {
                    let fallback = if let Some(lit) = expr_is_lit_str(fallback) {
                        quote!(::rui::__rt::view::text(#lit))
                    } else {
                        quote!(#fallback)
                    };
                    quote!(move || #fallback)
                }
                None => quote!(move || ()),
            };
            quote!(
                ::rui::__rt::view::Show::new(#when, move || #body, #fallback)
            )
        }
    }
}

fn template_registration_tokens(source: &str) -> TokenStream {
    let description = Literal::string(source);
    quote! {
        #[cfg(debug_assertions)]
        const _: () = {
            #[repr(C)]
            struct __RuiTemplate {
                id: &'static str,
                description: &'static str,
            }
            #[used]
            #[cfg_attr(target_os = "linux", unsafe(link_section = "rui_templates"))]
            #[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__rui_templates"))]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".rdata$rui_templates$m"))]
            static __RUI_TEMPLATE: __RuiTemplate = __RuiTemplate {
                id: concat!(file!(), ":", line!(), ":", column!()),
                description: #description,
            };
        };
    }
}

/// Expands the `view!` token stream.
pub fn expand(input: TokenStream) -> Result<TokenStream, syn::Error> {
    let source = input.to_string();
    let node = parse_view(input)?;
    let mut diagnostics = Diagnostics::default();
    let body = node_tokens(&node, &mut diagnostics);
    if let Some(error) = diagnostics.into_error() {
        return Err(error);
    }
    let theme_dependency = theme_dependency_tokens();
    let template = template_registration_tokens(&source);
    Ok(quote! {
        {
            #theme_dependency
            #template
            #body
        }
    })
}
