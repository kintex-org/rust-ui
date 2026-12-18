//! Expansion for the `#[story]` attribute.

use proc_macro2::{Literal, Span, TokenStream, TokenTree};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{ItemFn, LitStr};

use crate::theme::RUI3006_STORY_STORE_ERROR;

fn error(span: Span, message: impl AsRef<str>) -> syn::Error {
    syn::Error::new(
        span,
        format!("{RUI3006_STORY_STORE_ERROR}: {}", message.as_ref()),
    )
}

fn parse_story_name(attr: TokenStream, default: &str) -> Result<String, syn::Error> {
    if attr.is_empty() {
        return Ok(default.to_string());
    }
    let tokens: Vec<TokenTree> = attr.into_iter().collect();
    let mut index = 0;
    let mut collected: Option<String> = None;
    while index < tokens.len() {
        match &tokens[index] {
            TokenTree::Literal(_) => {
                let lit = syn::parse2::<LitStr>(TokenStream::from(tokens[index].clone())).map_err(
                    |_| error(tokens[index].span(), "story name must be a string literal"),
                )?;
                collected = Some(lit.value());
                index += 1;
            }
            TokenTree::Ident(ident) if ident == "name" => {
                index += 1;
                if let Some(TokenTree::Punct(punct)) = tokens.get(index)
                    && punct.as_char() == '='
                {
                    index += 1;
                }
                let Some(token) = tokens.get(index) else {
                    return Err(error(ident.span(), "expected a story name after `name =`"));
                };
                let lit = syn::parse2::<LitStr>(TokenStream::from(token.clone()))
                    .map_err(|_| error(token.span(), "story name must be a string literal"))?;
                collected = Some(lit.value());
                index += 1;
            }
            TokenTree::Punct(punct) if punct.as_char() == ',' => index += 1,
            other => {
                return Err(error(
                    other.span(),
                    "invalid #[story(...)] argument; expected a name string or `name = \"...\"`",
                ));
            }
        }
    }
    Ok(collected.unwrap_or_else(|| default.to_string()))
}

pub fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream, syn::Error> {
    let item: ItemFn = syn::parse2(item).map_err(|parse_error| {
        error(
            parse_error.span(),
            "#[story] can only be applied to a function",
        )
    })?;
    if !item.sig.inputs.is_empty() {
        return Err(error(
            item.sig.inputs.span(),
            "story functions cannot take arguments",
        ));
    }
    if !item.sig.generics.params.is_empty() || item.sig.generics.where_clause.is_some() {
        return Err(error(
            item.sig.generics.span(),
            "generic story functions are not supported",
        ));
    }
    if item.sig.asyncness.is_some()
        || !matches!(item.sig.safety, syn::Safety::Default)
        || item.sig.constness.is_some()
    {
        return Err(error(
            item.sig.span(),
            "story functions cannot be async, unsafe, or const",
        ));
    }
    let fn_name = item.sig.ident.clone();
    let story_name = parse_story_name(attr, &fn_name.to_string())?;
    let story_name_lit = Literal::string(&story_name);
    let build_fn = syn::Ident::new(&format!("__rui_story_build_{}", fn_name), fn_name.span());
    let static_suffix = fn_name
        .to_string()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    let story_static = syn::Ident::new(&format!("__RUI_STORY_{static_suffix}"), fn_name.span());
    let story_id = quote_spanned!(fn_name.span()=> concat!(file!(), ":", line!(), ":", column!()));

    Ok(quote! {
        #item

        const _: () = {
            #[repr(C)]
            struct __RuiStoryEntry {
                name: &'static str,
                id: &'static str,
                build: fn() -> ::rui::__rt::AnyView,
            }

            fn #build_fn() -> ::rui::__rt::AnyView {
                ::rui::__rt::AnyView::new(#fn_name())
            }

            #[used]
            #[cfg_attr(target_os = "linux", unsafe(link_section = "rui_stories"))]
            #[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__rui_stories"))]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".rdata$rui_stories$m"))]
            static #story_static: __RuiStoryEntry = __RuiStoryEntry {
                name: #story_name_lit,
                id: #story_id,
                build: #build_fn,
            };
        };
    })
}
