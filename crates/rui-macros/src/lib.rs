//! Procedural macros for rust-ui: `view!`, `tw!`, `variants!`, `#[component]`,
//! `#[story]`, and `#[derive(Store)]`.
//!
//! Generated code always refers to runtime items through `::rui::__rt::…`.
//! Crates that use the macros without depending on the `rui` facade (for example
//! `rui-primitives`) alias the core crate at their crate root:
//!
//! ```ignore
//! extern crate rui_core as rui;
//! ```
//!
//! Class literals in `view!`, `tw!`, and `variants!` are parsed at compile time
//! against the consuming package's `theme.toml` (if present) or the built-in
//! default theme. The expansion includes an `include_bytes!` of the absolute
//! `theme.toml` path so that Cargo rebuilds when the theme changes.

mod classgen;
mod component;
mod store;
mod story;
mod theme;
mod variants;
mod view;

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::punctuated::Punctuated;
use syn::{LitStr, Token};

use crate::theme::{RUI3001_VIEW_SYNTAX, theme_dependency_tokens};

/// Accumulates multiple semantic diagnostics across one macro invocation.
#[derive(Default)]
pub(crate) struct Diagnostics {
    error: Option<syn::Error>,
}

impl Diagnostics {
    pub(crate) fn push(&mut self, error: syn::Error) {
        match &mut self.error {
            Some(existing) => existing.combine(error),
            None => self.error = Some(error),
        }
    }

    pub(crate) fn into_error(self) -> Option<syn::Error> {
        self.error
    }
}

fn error_item_tokens(error: syn::Error) -> TokenStream2 {
    let dependency = theme_dependency_tokens();
    let compile_error = error.to_compile_error();
    quote! {
        #dependency
        #compile_error
    }
}

fn error_expr_tokens(error: syn::Error) -> TokenStream2 {
    let dependency = theme_dependency_tokens();
    let compile_error = error.to_compile_error();
    quote! {
        {
            #dependency
            #compile_error
        }
    }
}

fn parse_class_args(input: TokenStream2) -> Result<TokenStream2, syn::Error> {
    let parser = Punctuated::<LitStr, Token![,]>::parse_terminated;
    let literals = syn::parse::Parser::parse2(parser, input).map_err(|_| {
        syn::Error::new(
            Span::call_site(),
            format!("{RUI3001_VIEW_SYNTAX}: tw! expects a string literal"),
        )
    })?;
    if literals.is_empty() {
        return Err(syn::Error::new(
            Span::call_site(),
            format!("{RUI3001_VIEW_SYNTAX}: tw! expects a class string literal"),
        ));
    }
    let mut parts = Vec::new();
    let mut segments = Vec::new();
    let mut offset = 0usize;
    for literal in &literals {
        let value = literal.value();
        let start = offset;
        let end = start + value.len();
        segments.push((start, end, literal.span()));
        offset = end + 1;
        parts.push(value);
    }
    let joined = parts.join(" ");
    classgen::checked_class_source_segments(&joined, &segments)
}

/// Expands a compile-time-checked class string into a `Class` expression.
///
/// The string literal is parsed against the project theme at compile time and
/// expands to a static `::rui::__rt::style::Class`. Unknown classes, missing
/// tokens, and invalid variants are compile errors with a `RUI1xxx` code and a
/// suggestion.
///
/// # Example
///
/// ```ignore
/// use rui::tw;
///
/// let class: rui::Class = tw!("flex items-center gap-2");
/// ```
///
/// The example is `ignore` because `rui-macros` does not depend on the `rui`
/// facade; it compiles in crates that depend on `rui`.
#[proc_macro]
pub fn tw(input: TokenStream) -> TokenStream {
    match parse_class_args(TokenStream2::from(input)) {
        Ok(tokens) => {
            let theme_dependency = theme_dependency_tokens();
            quote! {
                {
                    #theme_dependency
                    #tokens
                }
            }
            .into()
        }
        Err(error) => error_expr_tokens(error).into(),
    }
}

/// Builds a view from JSX-like syntax.
///
/// Supported syntax:
///
/// - intrinsic elements `<div>`, `<text>`, `<img src=... alt=...>`, `<svg>`
///   and HTML-like tags mapped to `div` with matching roles
/// - component paths such as `<dialog::Root open=x>` or `<Button>`; component
///   props are evaluated eagerly when the view is built while the component body
///   still runs only on mount
/// - attributes, boolean attributes such as `as_child` and `disabled`,
///   expression attributes `name={expr}`, event handlers `on:press=handler`
/// - `class="…"` and `class={expr}`, conditional classes
///   `class:bg-red-500=has_error`
/// - text literals, `{expression}` children, fragments `<>…</>`, closures
/// - control elements `<For each=items key=|item| item.id>…</For>` and
///   `<Show when=open fallback={…}>…</Show>`
///
/// Class literals are checked against `theme.toml` in `CARGO_MANIFEST_DIR`
/// (falling back to the default theme). Every element gets a
/// `SourceLocation`, and debug builds store a template descriptor keyed by
/// file, line, and column so hot reload can replace it later.
///
/// # Example
///
/// ```ignore
/// use rui::{view, View};
///
/// fn card() -> impl View {
///     view! {
///         <div class="flex flex-col gap-2 p-4 rounded-lg bg-background">
///             <span class="text-sm font-medium">"Title"</span>
///         </div>
///     }
/// }
/// ```
///
/// The example is `ignore` because `rui-macros` does not depend on the `rui`
/// facade; it compiles in crates that depend on `rui`.
#[proc_macro]
pub fn view(input: TokenStream) -> TokenStream {
    match view::expand(TokenStream2::from(input)) {
        Ok(tokens) => tokens.into(),
        Err(error) => error_expr_tokens(error).into(),
    }
}

/// Generates typed class variants from a compact DSL.
///
/// A style declaration has an optional `base` class list and named variant axes.
/// Each axis becomes a PascalCase enum with a `Default` implementation that
/// selects its first option. The generated style struct exposes `new`,
/// `class`, and `merge`; `merge` lets caller classes win.
///
/// ```ignore
/// use rui::variants;
///
/// variants! {
///     ButtonStyle {
///         base: "inline-flex items-center rounded-md text-sm font-medium",
///         variant: {
///             default: "bg-primary text-primary-foreground",
///             outline: "border border-input hover:bg-accent",
///         },
///         size: { sm: "h-8 px-3", md: "h-9 px-4", lg: "h-10 px-6" },
///     }
/// }
///
/// let class = ButtonStyle::new(Variant::Outline, Size::Md).merge(rui::tw!("w-full"));
/// ```
///
/// The example is `ignore` because `rui-macros` does not depend on the `rui`
/// facade; it compiles in crates that depend on `rui`.
#[proc_macro]
pub fn variants(input: TokenStream) -> TokenStream {
    match variants::expand(TokenStream2::from(input)) {
        Ok(tokens) => tokens.into(),
        Err(error) => error_item_tokens(error).into(),
    }
}

/// Marks a function as a rust-ui component.
///
/// The attribute generates a `<Name>Props` struct and a fluent builder:
///
/// - `name: Prop<T>` and `name: impl IntoProp<T>` bind a `Prop<T>` in the
///   body; setters accept values, signals, memos, props, and closures through
///   `IntoProp`
/// - `class: Prop<Class>` and `impl IntoProp<Class>` bind `Prop<Class>`; the
///   `class_if` condition is reactive for these props
/// - plain `name: T` and `class: Class` bind `T` or `Class`; their setters
///   accept only static values (`T`, and `&'static str` for `String`), and
///   passing a signal, memo, prop, or closure is a compile error pointing to
///   `Prop<T>`. `class_if` takes a plain `bool` condition for `class: Class`
/// - callbacks (`Callback`, `Callback<A>`, `impl IntoCallback<A>`) accept
///   closures through `IntoCallback` and default to a no-op
/// - `children: Children` defaults to empty children
/// - `#[prop(optional)]` uses `Default`, `#[prop(default = expr)]` sets an
///   explicit default, and `Option<T>` parameters default to `None` while
///   accepting `T`, optional callbacks, and `Option` values
///
/// Unknown props in `view!` fail to compile because the builder only exposes
/// setters for declared props. The body runs on mount inside
/// `::rui::__rt::component` in the component's own child owner.
///
/// ```ignore
/// use rui::{component, view, Callback, Class, View};
///
/// #[component]
/// pub fn Button(label: String, class: Class, on_press: Callback) -> impl View {
///     view! {
///         <button class={class} on:press=on_press>{label}</button>
///     }
/// }
/// ```
///
/// The example is `ignore` because `rui-macros` does not depend on the `rui`
/// facade; it compiles in crates that depend on `rui`.
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    match component::expand(TokenStream2::from(attr), TokenStream2::from(item)) {
        Ok(tokens) => tokens.into(),
        Err(error) => error_item_tokens(error).into(),
    }
}

/// Registers a function as a story that `cargo rui screenshot` can render headless.
///
/// The function is kept callable unchanged. The macro also emits a `#[used]`
/// story descriptor in a linker section on Linux, macOS, and Windows containing
/// the story name, a stable ID from file, line, and column, and a constructor
/// returning `::rui::__rt::AnyView`. No extra runtime crate is needed.
///
/// ```ignore
/// use rui::story;
///
/// #[story]
/// pub fn outline() -> impl rui::View {
///     rui::view! {
///         <Button>"Outline button"</Button>
///     }
/// }
/// ```
///
/// The example is `ignore` because `rui-macros` does not depend on the `rui`
/// facade; it compiles in crates that depend on `rui`.
#[proc_macro_attribute]
pub fn story(attr: TokenStream, item: TokenStream) -> TokenStream {
    match story::expand(TokenStream2::from(attr), TokenStream2::from(item)) {
        Ok(tokens) => tokens.into(),
        Err(error) => error_item_tokens(error).into(),
    }
}

/// Derives a reactive store with one named `Signal` per field.
///
/// For a struct `Counter` the derive keeps `Counter` unchanged and generates
/// `CounterStore` with the same visibility and generics, signal fields with the
/// original field visibility, a constructor taking the field values in
/// declaration order, accessors returning each signal, `From<Counter>`, and an
/// implementation of `::rui::__rt::reactive::Store` for inspect metadata.
/// Fields are created with `store_field` when `Debug` is available; annotate a
/// field with `#[store(opaque)]` to use `store_field_opaque` instead, or with
/// `#[store(nested)]` to embed another derived store and flatten its signals.
///
/// ```ignore
/// use rui::Store;
///
/// #[derive(Store)]
/// struct Counter {
///     count: i32,
///     label: String,
/// }
///
/// let store = CounterStore::new(0, String::from("clicks"));
/// store.count().set(1);
/// ```
///
/// The example is `ignore` because `rui-macros` does not depend on the `rui`
/// facade; it compiles in crates that depend on `rui`.
#[proc_macro_derive(Store, attributes(store))]
pub fn derive_store(input: TokenStream) -> TokenStream {
    let input = match syn::parse::<syn::DeriveInput>(input) {
        Ok(input) => input,
        Err(error) => return error.to_compile_error().into(),
    };
    match store::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error_item_tokens(error).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn class_generation_produces_static_decls() {
        let rendered = classgen::parse_and_render("flex p-4", &rui_style::Theme::default())
            .expect("valid class");
        assert!(rendered.contains("Class :: from_static"));
        assert!(rendered.contains("StyleDecl :: new"));
        assert!(rendered.contains("Display :: Flex"));
    }

    #[test]
    fn class_generation_reports_style_codes() {
        let error = classgen::parse_and_render("flx", &rui_style::Theme::default())
            .expect_err("unknown class");
        assert!(error.contains("RUI1001"));
        assert!(error.contains("flex"));
    }

    #[test]
    fn view_expansion_contains_builder_and_location() {
        let tokens = view::expand(quote! {
            <div class="flex p-4" data-state="open">"Hi"</div>
        })
        .expect("valid view");
        let rendered = tokens.to_string();
        assert!(rendered.contains("__rt :: view :: div"));
        assert!(rendered.contains("source_location"));
        assert!(rendered.contains("data-state"));
        assert!(rendered.contains("SourceLocation"));
        assert!(rendered.contains("__RUI_TEMPLATE"));
        assert!(!rendered.contains("class_if"));
    }

    #[test]
    fn view_rejects_unknown_event_with_suggestion() {
        let error = view::expand(quote! {
            <div on:pres=|_| {} />
        })
        .expect_err("unknown event");
        let message = error.to_string();
        assert!(message.contains("RUI3002"));
        assert!(message.contains("on:press"));
    }

    #[test]
    fn view_supports_components_control_flow_and_fragments() {
        let tokens = view::expand(quote! {
            <>
                <dialog::Root open=x>
                    <For each=items key=|item| item.id>
                        <div>{item}</div>
                    </For>
                    <Show when=open fallback={text("closed")}>
                        <Button as_child class="p-2" on:press=handler>"Open"</Button>
                    </Show>
                </dialog::Root>
            </>
        })
        .expect("valid view");
        let rendered = tokens.to_string();
        assert!(rendered.contains("Fragment"));
        assert!(rendered.contains("dialog :: RootProps :: builder"));
        assert!(rendered.contains("For :: new"));
        assert!(rendered.contains("Show :: new"));
        assert!(rendered.contains(". as_child (true)"));
        assert!(rendered.contains(". on_press (handler)"));
    }

    #[test]
    fn view_rejects_unknown_role_literal_with_code() {
        let error = view::expand(quote! {
            <button role="bogus">"x"</button>
        })
        .expect_err("unknown role");
        let message = error.to_string();
        assert!(message.contains("RUI3007"), "{message}");
        assert!(message.contains("bogus"), "{message}");
    }

    #[test]
    fn view_role_attribute_replaces_the_tag_role_with_a_fallback() {
        let dynamic = view::expand(quote! {
            <button role={dynamic}>"x"</button>
        })
        .expect("dynamic role");
        let rendered = dynamic.to_string();
        assert!(rendered.contains("role_fallback"), "{rendered}");
        assert!(rendered.contains("AccessRole :: Button"), "{rendered}");
        assert!(rendered.contains(". attr (\"role\""), "{rendered}");

        let literal = view::expand(quote! {
            <button role="link">"x"</button>
        })
        .expect("known role literal");
        let rendered = literal.to_string();
        assert!(rendered.contains("AccessRole :: Link"), "{rendered}");
        assert!(rendered.contains("role_fallback"), "{rendered}");

        let plain = view::expand(quote! {
            <button>"x"</button>
        })
        .expect("no role attribute");
        let rendered = plain.to_string();
        assert!(rendered.contains(". role ("), "{rendered}");
        assert!(!rendered.contains("role_fallback"), "{rendered}");
    }

    #[test]
    fn view_source_errors_have_codes() {
        let error = view::expand(quote!(<div>)).expect_err("unclosed");
        assert!(error.to_string().contains("RUI3001"));
        let error = view::expand(quote!(<div class="flex">"a"</span>)).expect_err("mismatch");
        let message = error.to_string();
        assert!(message.contains("RUI3001"));
        assert!(message.contains("</div>"));
    }

    #[test]
    fn variants_generates_enums_default_and_merge() {
        let tokens = variants::expand(quote! {
            ButtonStyle {
                base: "inline-flex items-center",
                variant: {
                    default: "bg-primary",
                    outline: "border border-input",
                },
                size: { sm: "h-8", md: "h-9" },
            }
        })
        .expect("valid variants");
        let rendered = tokens.to_string();
        assert!(rendered.contains("pub enum Variant"));
        assert!(rendered.contains("pub enum Size"));
        assert!(rendered.contains("Default :: default"));
        assert!(rendered.contains("pub fn new"));
        assert!(rendered.contains("pub fn merge"));
        assert!(rendered.contains("pub fn class"));
        assert!(rendered.contains("__RUI_VARIANTS_BUTTONSTYLE_BASE"));
    }

    #[test]
    fn variants_accepts_raw_identifier_axes() {
        let tokens = variants::expand(quote! {
            Badge {
                base: "inline-flex",
                r#type: {
                    small: "p-2",
                    large: "p-4",
                },
            }
        })
        .expect("raw identifier axis");
        let rendered = tokens.to_string();
        assert!(rendered.contains("pub enum Type"), "{rendered}");
        assert!(rendered.contains("pub r#type : Type"), "{rendered}");
        assert!(
            rendered.contains("__RUI_VARIANTS_BADGE_TYPE_SMALL"),
            "{rendered}"
        );
    }

    #[test]
    fn variants_rejects_bad_syntax_with_code() {
        let error = variants::expand(quote! {
            ButtonStyle { base "flex" }
        })
        .expect_err("missing colon");
        assert!(error.to_string().contains("RUI3004"));
    }

    #[test]
    fn tw_checks_class_and_emits_class_expression() {
        let tokens = parse_class_args(quote!("flex p-4")).expect("valid");
        let rendered = tokens.to_string();
        assert!(rendered.contains("Class :: from_static"));
        let error = parse_class_args(quote!("flexs")).expect_err("unknown class");
        let message = error.to_string();
        assert!(message.contains("RUI1001"));
        assert!(message.contains("flex"));
    }

    #[test]
    fn component_generates_props_builder_and_component_wrapper() {
        let item = quote! {
            pub fn Button(label: String, class: Class, on_press: Callback, children: Children) -> impl View {
                let _ = (label, class, on_press, children);
                div()
            }
        };
        let tokens = component::expand(TokenStream2::new(), item).expect("valid component");
        let rendered = tokens.to_string();
        assert!(rendered.contains("pub struct ButtonProps"));
        assert!(rendered.contains("pub struct ButtonPropsBuilder"));
        assert!(rendered.contains("pub fn builder"));
        assert!(rendered.contains("pub fn label"));
        assert!(rendered.contains("pub fn on_press"));
        assert!(rendered.contains("class_if"));
        assert!(rendered.contains("__rt :: component"));
    }

    #[test]
    fn component_rejects_non_functions() {
        let error = component::expand(
            TokenStream2::new(),
            quote!(
                struct Nope;
            ),
        )
        .expect_err("not a function");
        assert!(error.to_string().contains("RUI3005"));
    }

    #[test]
    fn story_keeps_function_and_registers_metadata() {
        let item = quote! {
            pub fn outline() -> impl View { div() }
        };
        let tokens = story::expand(TokenStream2::new(), item).expect("valid story");
        let rendered = tokens.to_string();
        assert!(rendered.contains("pub fn outline"));
        assert!(rendered.contains("__RuiStoryEntry"));
        assert!(rendered.contains("__RUI_STORY_OUTLINE"));
        assert!(rendered.contains("__rt :: AnyView :: new"));
    }

    #[test]
    fn store_derives_companion_with_signals() {
        let input: syn::DeriveInput = syn::parse_quote! {
            struct Counter {
                pub count: i32,
                pub label: String,
            }
        };
        let tokens = store::expand(input).expect("valid store");
        let rendered = tokens.to_string();
        assert!(rendered.contains("struct CounterStore"));
        assert!(rendered.contains("store_field"));
        assert!(rendered.contains("impl :: rui :: __rt :: reactive :: Store"));
        assert!(rendered.contains("pub count"));
        assert!(rendered.contains("pub fn count"));
        assert!(rendered.contains("From < Counter >"));
    }

    #[test]
    fn store_preserves_generics_and_visibility() {
        let input: syn::DeriveInput = syn::parse_quote! {
            pub struct Wrapper<T> {
                pub(crate) value: T,
                hidden: u8,
            }
        };
        let tokens = store::expand(input).expect("valid generic store");
        let rendered = tokens.to_string();
        assert!(rendered.contains("pub struct WrapperStore < T >"));
        assert!(rendered.contains("pub (crate) value"));
        assert!(rendered.contains("hidden :"));
        assert!(
            rendered
                .contains("impl < T > :: rui :: __rt :: reactive :: Store for WrapperStore < T >")
        );
    }

    #[test]
    fn store_supports_opaque_and_nested_fields() {
        let input: syn::DeriveInput = syn::parse_quote! {
            struct Form {
                #[store(opaque)]
                secret: Secret,
                #[store(nested)]
                inner: Inner,
            }
        };
        let tokens = store::expand(input).expect("valid store");
        let rendered = tokens.to_string();
        assert!(rendered.contains("store_field_opaque"));
        assert!(rendered.contains("InnerStore"));
    }

    #[test]
    fn literal_helpers_use_expected_escapes() {
        let literal = proc_macro2::Literal::string("flex p-4");
        assert!(literal.to_string().contains("flex p-4"));
    }

    #[test]
    fn view_and_story_ids_separate_line_and_column() {
        let view_tokens = view::expand(quote!(<div />))
            .expect("valid view")
            .to_string();
        assert!(
            view_tokens.contains("concat ! (file ! () , \":\" , line ! () , \":\" , column ! ())"),
            "template id tokens: {view_tokens}"
        );
        let story_tokens = story::expand(
            TokenStream2::new(),
            quote!(
                pub fn outline() -> impl View {
                    div()
                }
            ),
        )
        .expect("valid story")
        .to_string();
        assert!(
            story_tokens.contains("concat ! (file ! () , \":\" , line ! () , \":\" , column ! ())"),
            "story id tokens: {story_tokens}"
        );
    }

    #[test]
    fn linker_sections_use_valid_linux_and_grouped_windows_names() {
        let view_tokens = view::expand(quote!(<div />))
            .expect("valid view")
            .to_string();
        assert!(view_tokens.contains("link_section = \"rui_templates\""));
        assert!(view_tokens.contains("link_section = \"__DATA,__rui_templates\""));
        assert!(view_tokens.contains("link_section = \".rdata$rui_templates$m\""));
        assert!(!view_tokens.contains("\".rui_templates\""));

        let story_tokens = story::expand(
            TokenStream2::new(),
            quote!(
                pub fn outline() -> impl View {
                    div()
                }
            ),
        )
        .expect("valid story")
        .to_string();
        assert!(story_tokens.contains("link_section = \"rui_stories\""));
        assert!(story_tokens.contains("link_section = \"__DATA,__rui_stories\""));
        assert!(story_tokens.contains("link_section = \".rdata$rui_stories$m\""));
        assert!(!story_tokens.contains("\".rui_stories\""));
    }

    #[test]
    fn view_and_variants_collect_multiple_errors() {
        let error = view::expand(quote! {
            <>
                <div class="flx" />
                <span class="brak" on:pres=|_| {} />
            </>
        })
        .expect_err("invalid view");
        let combined = error
            .into_iter()
            .map(|item| item.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(combined.contains("unknown class `flx`"), "{combined}");
        assert!(combined.contains("unknown class `brak`"), "{combined}");
        assert!(combined.contains("unknown event `on:pres`"), "{combined}");

        let error = variants::expand(quote! {
            ButtonStyle {
                base: "flx",
                size: {
                    sm: "brak",
                    md: "h-9",
                },
            }
        })
        .expect_err("invalid variants");
        let combined = error
            .into_iter()
            .map(|item| item.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(combined.contains("unknown class `flx`"), "{combined}");
        assert!(combined.contains("unknown class `brak`"), "{combined}");
    }

    #[test]
    fn view_expands_component_props_eagerly() {
        let tokens = view::expand(quote!(<Button label=name />)).expect("valid view");
        let rendered = tokens.to_string();
        assert!(rendered.contains("let __rui_props"), "{rendered}");
        assert!(
            rendered.contains("move || { Button (__rui_props) }"),
            "{rendered}"
        );
    }
}
