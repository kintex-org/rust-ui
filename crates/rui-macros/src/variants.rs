//! Expansion for the `variants!` macro.

use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use quote::quote;
use syn::LitStr;

use crate::Diagnostics;
use crate::classgen::checked_class_source;
use crate::theme::{RUI3004_VARIANTS_SYNTAX, theme_dependency_tokens};

fn error(span: Span, message: impl AsRef<str>) -> syn::Error {
    syn::Error::new(
        span,
        format!("{RUI3004_VARIANTS_SYNTAX}: {}", message.as_ref()),
    )
}

fn to_pascal_case(input: &str) -> String {
    let mut out = String::new();
    let mut next_upper = true;
    for ch in input.chars() {
        if ch == '_' || ch == '-' {
            next_upper = true;
        } else if next_upper {
            out.extend(ch.to_uppercase());
            next_upper = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        out.push_str("Variant");
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn to_upper_snake(input: &str) -> String {
    input
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// Returns the identifier name without a raw-ident prefix, so names derived
/// from it (PascalCase variants, const names) stay valid identifiers. The raw
/// identifier itself is kept wherever a field or parameter is named.
fn ident_name(ident: &Ident) -> String {
    let name = ident.to_string();
    match name.strip_prefix("r#") {
        Some(stripped) => String::from(stripped),
        None => name,
    }
}

struct VariantEntry {
    ident: Ident,
    pascal: String,
    span: Span,
    lit: LitStr,
}

struct Axis {
    ident: Ident,
    span: Span,
    entries: Vec<VariantEntry>,
}

struct StyleDef {
    name: Ident,
    span: Span,
    base: Option<LitStr>,
    axes: Vec<Axis>,
}

fn parse_string_literal(cursor: &mut Vec<TokenTree>, span: Span) -> Result<LitStr, syn::Error> {
    let Some(token) = cursor.first().cloned() else {
        return Err(error(span, "expected a class string literal"));
    };
    *cursor = cursor[1..].to_vec();
    syn::parse2::<LitStr>(TokenStream::from(token.clone())).map_err(|_| {
        error(
            token.span(),
            "expected a class string literal in double quotes",
        )
    })
}

fn eat_comma(tokens: &mut Vec<TokenTree>) {
    if let Some(TokenTree::Punct(punct)) = tokens.first()
        && punct.as_char() == ','
    {
        *tokens = tokens[1..].to_vec();
    }
}

fn parse_entry_name(tokens: &mut Vec<TokenTree>) -> Result<(Ident, Span), syn::Error> {
    let Some(token) = tokens.first().cloned() else {
        return Err(error(Span::call_site(), "expected a variant or axis name"));
    };
    match token {
        TokenTree::Ident(ident) => {
            *tokens = tokens[1..].to_vec();
            Ok((ident.clone(), ident.span()))
        }
        other => Err(error(
            other.span(),
            format!("expected an identifier, found `{other}`"),
        )),
    }
}

fn parse_entries(tokens: TokenStream, outer_span: Span) -> Result<Vec<VariantEntry>, syn::Error> {
    let mut tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut entries = Vec::new();
    while !tokens.is_empty() {
        eat_comma(&mut tokens);
        if tokens.is_empty() {
            break;
        }
        let (ident, span) = parse_entry_name(&mut tokens)?;
        match tokens.first().cloned() {
            Some(TokenTree::Punct(punct)) if punct.as_char() == ':' => {
                tokens.remove(0);
            }
            _ => {
                return Err(error(
                    ident.span(),
                    format!("expected `:` after variant `{ident}`"),
                ));
            }
        }
        let lit = parse_string_literal(&mut tokens, span)?;
        let pascal = to_pascal_case(&ident_name(&ident));
        entries.push(VariantEntry {
            ident,
            pascal,
            span,
            lit,
        });
        eat_comma(&mut tokens);
    }
    if entries.is_empty() {
        return Err(error(outer_span, "variant axis needs at least one entry"));
    }
    Ok(entries)
}

fn parse_style(
    tokens: &mut Vec<TokenTree>,
    name: Ident,
    span: Span,
) -> Result<StyleDef, syn::Error> {
    let group = match tokens.first().cloned() {
        Some(TokenTree::Group(group)) if group.delimiter() == proc_macro2::Delimiter::Brace => {
            tokens.remove(0);
            group
        }
        _ => {
            return Err(error(
                name.span(),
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
        let (key, key_span) = parse_entry_name(&mut body)?;
        match body.first().cloned() {
            Some(TokenTree::Punct(punct)) if punct.as_char() == ':' => {
                body.remove(0);
            }
            _ => {
                return Err(error(key_span, format!("expected `:` after `{key}`")));
            }
        }
        let key_name = key.to_string();
        if key_name == "base" {
            if base.is_some() {
                return Err(error(key_span, "duplicate `base` entry"));
            }
            base = Some(parse_string_literal(&mut body, key_span)?);
        } else {
            let axis_group = match body.first().cloned() {
                Some(TokenTree::Group(group))
                    if group.delimiter() == proc_macro2::Delimiter::Brace =>
                {
                    body.remove(0);
                    group
                }
                Some(other) => {
                    return Err(error(
                        other.span(),
                        format!("axis `{key}` expects a block of `name: \"...\"` entries"),
                    ));
                }
                None => {
                    return Err(error(key_span, format!("missing entries for axis `{key}`")));
                }
            };
            let entries = parse_entries(axis_group.stream(), axis_group.span())?;
            axes.push(Axis {
                ident: key,
                span: key_span,
                entries,
            });
        }
        eat_comma(&mut body);
    }
    if base.is_none() && axes.is_empty() {
        return Err(error(
            span,
            "style definition needs `base` or at least one axis",
        ));
    }
    Ok(StyleDef {
        name,
        span,
        base,
        axes,
    })
}

fn parse_styles(input: TokenStream) -> Result<Vec<StyleDef>, syn::Error> {
    let mut tokens: Vec<TokenTree> = input.into_iter().collect();
    let mut styles = Vec::new();
    while !tokens.is_empty() {
        let Some(TokenTree::Ident(name)) = tokens.first().cloned() else {
            return Err(error(tokens[0].span(), "expected a style type name"));
        };
        tokens.remove(0);
        let span = name.span();
        styles.push(parse_style(&mut tokens, name, span)?);
    }
    if styles.is_empty() {
        return Err(error(
            Span::call_site(),
            "variants! needs at least one style definition",
        ));
    }
    Ok(styles)
}

fn expand_style(style: &StyleDef, diagnostics: &mut Diagnostics) -> TokenStream {
    let name = &style.name;
    let type_upper = to_upper_snake(&ident_name(name));
    let base_const = Ident::new(&format!("__RUI_VARIANTS_{type_upper}_BASE"), style.span);
    let base_tokens = match &style.base {
        Some(lit) => match checked_class_source(&lit.value(), lit.span()) {
            Ok(tokens) => tokens,
            Err(error) => {
                diagnostics.push(error);
                quote!(::rui::__rt::style::Class::EMPTY)
            }
        },
        None => quote!(::rui::__rt::style::Class::EMPTY),
    };

    let mut consts = vec![quote!(const #base_const: ::rui::__rt::style::Class = #base_tokens;)];
    let mut enum_items = TokenStream::new();
    let mut struct_fields = TokenStream::new();
    let mut default_fields = TokenStream::new();
    let mut axis_params = Vec::new();
    let mut new_args = Vec::new();
    let mut class_steps = TokenStream::new();
    let mut field_names = Vec::new();

    for axis in &style.axes {
        let axis_name = &axis.ident;
        let axis_pascal = to_pascal_case(&ident_name(axis_name));
        let enum_ident = Ident::new(&axis_pascal, axis.span);
        let axis_upper = to_upper_snake(&ident_name(axis_name));
        let mut variants = Vec::new();
        let mut default_variant = None;
        let mut match_arms = TokenStream::new();

        for (index, entry) in axis.entries.iter().enumerate() {
            let const_ident = Ident::new(
                &format!(
                    "__RUI_VARIANTS_{type_upper}_{axis_upper}_{}",
                    to_upper_snake(&ident_name(&entry.ident))
                ),
                entry.span,
            );
            let class_tokens = match checked_class_source(&entry.lit.value(), entry.lit.span()) {
                Ok(tokens) => tokens,
                Err(error) => {
                    diagnostics.push(error);
                    quote!(::rui::__rt::style::Class::EMPTY)
                }
            };
            consts.push(quote!(
                const #const_ident: ::rui::__rt::style::Class = #class_tokens;
            ));
            let variant_ident = Ident::new(&to_pascal_case(&ident_name(&entry.ident)), entry.span);
            let variant_doc = format!("The `{}` variant.", entry.ident);
            variants.push(quote!(
                #[doc = #variant_doc]
                #variant_ident
            ));
            if index == 0 {
                default_variant = Some(variant_ident.clone());
            }
            match_arms.extend(quote!(
                #enum_ident::#variant_ident => #const_ident,
            ));
            let _ = &entry.pascal;
        }
        let enum_doc = format!("Values for the `{axis_name}` axis of `{name}`.");
        let default_variant = default_variant.expect("axis has entries");
        enum_items.extend(quote! {
            #[doc = #enum_doc]
            #[derive(::core::clone::Clone, ::core::marker::Copy, ::core::fmt::Debug, ::core::cmp::PartialEq, ::core::cmp::Eq)]
            pub enum #enum_ident {
                #(#variants),*
            }

            impl ::core::default::Default for #enum_ident {
                fn default() -> Self {
                    Self::#default_variant
                }
            }
        });

        let field_doc = format!("The `{axis_name}` selection.");
        struct_fields.extend(quote!(
            #[doc = #field_doc]
            pub #axis_name: #enum_ident,
        ));
        default_fields.extend(quote!(#axis_name: ::core::default::Default::default(),));
        axis_params.push(quote!(#axis_name: #enum_ident));
        new_args.push(quote!(#axis_name));
        field_names.push(quote!(#axis_name));
        class_steps.extend(quote! {
            .merge(match #axis_name {
                #match_arms
            })
        });
    }

    let struct_doc = format!("Typed class variants for `{name}`.");
    let axis_count = axis_params.len();
    let axis_params = if axis_params.is_empty() {
        quote!()
    } else {
        quote!(#(#axis_params),*)
    };
    let class_method_body = if axis_count == 0 {
        quote!(Self::new())
    } else {
        quote!(Self::new(#(self.#new_args),*))
    };

    quote! {
        #(#consts)*
        #enum_items
        #[doc = #struct_doc]
        #[derive(::core::clone::Clone, ::core::marker::Copy, ::core::fmt::Debug, ::core::cmp::PartialEq)]
        pub struct #name {
            #struct_fields
        }

        impl ::core::default::Default for #name {
            fn default() -> Self {
                Self {
                    #default_fields
                }
            }
        }

        impl #name {
            #[doc = "Creates the merged class from the selected variants."]
            pub fn new(#axis_params) -> ::rui::__rt::style::Class {
                #base_const #class_steps
            }

            #[doc = "Returns the selected class for this variant combination."]
            pub fn class(self) -> ::rui::__rt::style::Class {
                #class_method_body
            }

            #[doc = "Appends caller classes, which win on conflicting declarations."]
            pub fn merge(
                self,
                class: ::rui::__rt::style::Class,
            ) -> ::rui::__rt::style::Class {
                self.class().merge(class)
            }
        }
    }
}

pub fn expand(input: TokenStream) -> Result<TokenStream, syn::Error> {
    let styles = parse_styles(input)?;
    let mut diagnostics = Diagnostics::default();
    let mut items = TokenStream::new();
    for style in &styles {
        items.extend(expand_style(style, &mut diagnostics));
    }
    if let Some(error) = diagnostics.into_error() {
        return Err(error);
    }
    let theme_dependency = theme_dependency_tokens();
    Ok(quote! {
        #theme_dependency
        #items
    })
}
