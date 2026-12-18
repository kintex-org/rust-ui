//! Derive implementation for `#[derive(Store)]`.

use proc_macro2::{Literal, Span, TokenStream, TokenTree};
use quote::quote;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, GenericParam, Generics, Meta, Token, Type, WhereClause};

use crate::theme::RUI3006_STORY_STORE_ERROR;

fn error(span: Span, message: impl AsRef<str>) -> syn::Error {
    syn::Error::new(
        span,
        format!("{RUI3006_STORY_STORE_ERROR}: {}", message.as_ref()),
    )
}

#[derive(Clone, Copy)]
enum FieldKind {
    Debug,
    Opaque,
    Nested,
}

fn field_kind(attrs: &[syn::Attribute]) -> Result<FieldKind, syn::Error> {
    let mut kind = FieldKind::Debug;
    for attr in attrs {
        if !attr.path().is_ident("store") {
            continue;
        }
        match &attr.meta {
            Meta::List(_) => {
                let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                let items = attr.parse_args_with(parser).map_err(|err| {
                    error(
                        attr.span(),
                        format!("invalid #[store(...)] attribute: {err}"),
                    )
                })?;
                for item in items {
                    match item {
                        Meta::Path(path) if path.is_ident("opaque") => kind = FieldKind::Opaque,
                        Meta::Path(path) if path.is_ident("nested") => kind = FieldKind::Nested,
                        other => {
                            return Err(error(
                                other.span(),
                                "unknown #[store(...)] option; expected opaque or nested",
                            ));
                        }
                    }
                }
            }
            _ => {
                return Err(error(
                    attr.span(),
                    "use #[store(opaque)] or #[store(nested)]",
                ));
            }
        }
    }
    Ok(kind)
}

fn store_type_for(ty: &Type) -> Type {
    match ty {
        Type::Path(type_path) => {
            let mut path = type_path.clone();
            if let Some(last) = path.path.segments.last_mut() {
                let ident = last.ident.to_string();
                if !ident.ends_with("Store") {
                    let span = last.ident.span();
                    last.ident = syn::Ident::new(&format!("{ident}Store"), span);
                }
            }
            Type::Path(path)
        }
        other => other.clone(),
    }
}

fn type_ends_with_store(ty: &Type) -> bool {
    match ty {
        Type::Path(path) => path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident.to_string().ends_with("Store")),
        _ => false,
    }
}

fn generic_names(generics: &Generics) -> Vec<String> {
    generics
        .params
        .iter()
        .map(|param| match param {
            GenericParam::Type(param) => param.ident.to_string(),
            GenericParam::Lifetime(param) => param.lifetime.ident.to_string(),
            GenericParam::Const(param) => param.ident.to_string(),
        })
        .collect()
}

fn tokens_mention(tokens: TokenStream, names: &[String]) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => names.iter().any(|name| ident == name.as_str()),
        TokenTree::Group(group) => tokens_mention(group.stream(), names),
        _ => false,
    })
}

fn type_mentions_generic(ty: &Type, names: &[String]) -> bool {
    !names.is_empty() && tokens_mention(quote!(#ty), names)
}

fn merged_where_clause(original: Option<&WhereClause>, predicates: &[TokenStream]) -> TokenStream {
    if original.is_none() && predicates.is_empty() {
        return TokenStream::new();
    }
    let existing: Vec<TokenStream> = original
        .map(|clause| {
            clause
                .predicates
                .iter()
                .map(|predicate| quote!(#predicate))
                .collect()
        })
        .unwrap_or_default();
    quote!(where #(#existing,)* #(#predicates,)*)
}

struct FieldInfo {
    name: syn::Ident,
    name_string: String,
    ty: Type,
    kind: FieldKind,
    nested_store_ty: Option<Type>,
}

pub fn expand(input: DeriveInput) -> Result<TokenStream, syn::Error> {
    let Data::Struct(data) = &input.data else {
        return Err(error(
            input.span(),
            "#[derive(Store)] can only be applied to structs with named fields",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(error(
            data.fields.span(),
            "#[derive(Store)] needs a struct with named fields",
        ));
    };
    let name = &input.ident;
    let vis = &input.vis;
    let generics = &input.generics;
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let generic_params = &generics.params;
    let def_generics = if generic_params.is_empty() {
        TokenStream::new()
    } else {
        quote!(<#generic_params>)
    };
    let param_names = generic_names(generics);
    let store_name = syn::Ident::new(&format!("{name}Store"), name.span());
    let store_doc = format!("Reactive store generated for `{name}`.");

    let mut infos = Vec::new();
    for field in &fields.named {
        let Some(field_name) = field.ident.clone() else {
            return Err(error(field.span(), "store fields need names"));
        };
        let kind = field_kind(&field.attrs)?;
        let original_ty = field.ty.clone();
        let nested_store_ty = match kind {
            FieldKind::Nested => {
                if type_ends_with_store(&original_ty) {
                    Some(original_ty.clone())
                } else {
                    Some(store_type_for(&original_ty))
                }
            }
            _ => None,
        };
        infos.push(FieldInfo {
            name: field_name,
            name_string: field.ident.as_ref().expect("named field").to_string(),
            ty: original_ty,
            kind,
            nested_store_ty,
        });
    }

    let mut store_fields = TokenStream::new();
    let mut new_params = TokenStream::new();
    let mut new_inits = TokenStream::new();
    let mut accessors = TokenStream::new();
    let mut signal_lines = TokenStream::new();
    let mut from_fields = TokenStream::new();
    let mut method_predicates: Vec<TokenStream> = Vec::new();
    let mut store_predicates: Vec<TokenStream> = Vec::new();

    for (field, info) in fields.named.iter().zip(&infos) {
        let field_name = &info.name;
        let field_vis = &field.vis;
        let original_ty = &info.ty;
        let field_doc = format!("Signal for `{name}.{}`.", info.name_string);
        let accessor_doc = format!("Returns the signal for `{}`.", info.name_string);
        let name_literal = Literal::string(&format!("{name}.{}", info.name_string));
        let mentions_generic = type_mentions_generic(original_ty, &param_names);
        match info.kind {
            FieldKind::Debug => {
                if mentions_generic {
                    method_predicates.push(quote!(#original_ty: ::core::fmt::Debug + 'static));
                    store_predicates.push(quote!(#original_ty: 'static));
                }
                store_fields.extend(quote!(
                    #[doc = #field_doc]
                    #field_vis #field_name: ::rui::__rt::reactive::Signal<#original_ty>,
                ));
                new_params.extend(quote!(#field_name: #original_ty,));
                new_inits.extend(quote!(
                    #field_name: ::rui::__rt::reactive::store_field(#name_literal, #field_name),
                ));
                from_fields.extend(quote!(__rui_value.#field_name,));
                accessors.extend(quote!(
                    #[doc = #accessor_doc]
                    #field_vis fn #field_name(&self) -> ::rui::__rt::reactive::Signal<#original_ty> {
                        self.#field_name
                    }
                ));
                signal_lines.extend(quote!(
                    if let ::core::option::Option::Some(info) = self.#field_name.info() {
                        __rui_signals.push(info);
                    }
                ));
            }
            FieldKind::Opaque => {
                if mentions_generic {
                    method_predicates.push(quote!(#original_ty: 'static));
                    store_predicates.push(quote!(#original_ty: 'static));
                }
                store_fields.extend(quote!(
                    #[doc = #field_doc]
                    #field_vis #field_name: ::rui::__rt::reactive::Signal<#original_ty>,
                ));
                new_params.extend(quote!(#field_name: #original_ty,));
                new_inits.extend(quote!(
                    #field_name: ::rui::__rt::reactive::store_field_opaque(#name_literal, #field_name),
                ));
                from_fields.extend(quote!(__rui_value.#field_name,));
                accessors.extend(quote!(
                    #[doc = #accessor_doc]
                    #field_vis fn #field_name(&self) -> ::rui::__rt::reactive::Signal<#original_ty> {
                        self.#field_name
                    }
                ));
                signal_lines.extend(quote!(
                    if let ::core::option::Option::Some(info) = self.#field_name.info() {
                        __rui_signals.push(info);
                    }
                ));
            }
            FieldKind::Nested => {
                let nested_store_ty = info
                    .nested_store_ty
                    .clone()
                    .expect("nested store type for nested field");
                let already_store = type_ends_with_store(original_ty);
                if mentions_generic {
                    method_predicates.push(quote!(#original_ty: 'static));
                    method_predicates.push(quote!(#nested_store_ty: ::core::clone::Clone));
                    store_predicates.push(quote!(#original_ty: 'static));
                    store_predicates.push(quote!(#nested_store_ty: ::rui::__rt::reactive::Store));
                    if !already_store {
                        method_predicates
                            .push(quote!(#nested_store_ty: ::core::convert::From<#original_ty>));
                    }
                }
                store_fields.extend(quote!(
                    #[doc = #field_doc]
                    #field_vis #field_name: #nested_store_ty,
                ));
                new_params.extend(quote!(#field_name: #original_ty,));
                if already_store {
                    new_inits.extend(quote!(#field_name: #field_name,));
                } else {
                    new_inits.extend(quote!(
                        #field_name: <#nested_store_ty as ::core::convert::From<#original_ty>>::from(#field_name),
                    ));
                }
                from_fields.extend(quote!(__rui_value.#field_name,));
                accessors.extend(quote!(
                    #[doc = #accessor_doc]
                    #field_vis fn #field_name(&self) -> #nested_store_ty {
                        ::core::clone::Clone::clone(&self.#field_name)
                    }
                ));
                signal_lines.extend(quote!(
                    __rui_signals.extend(
                        <#nested_store_ty as ::rui::__rt::reactive::Store>::signals(&self.#field_name),
                    );
                ));
            }
        }
    }

    let build_doc = format!("Creates the store for `{name}`.");
    let from_doc = format!("Converts `{name}` into a reactive store.");
    let method_where = merged_where_clause(where_clause, &method_predicates);
    let store_where = merged_where_clause(where_clause, &store_predicates);
    let struct_where = merged_where_clause(where_clause, &[]);

    Ok(quote! {
        #[doc = #store_doc]
        #[derive(::core::clone::Clone)]
        #vis struct #store_name #def_generics #struct_where {
            #store_fields
        }

        impl #impl_generics #store_name #ty_generics #method_where {
            #[doc = #build_doc]
            #vis fn new(#new_params) -> Self {
                Self {
                    #new_inits
                }
            }

            #accessors
        }

        impl #impl_generics ::core::convert::From<#name #ty_generics> for #store_name #ty_generics #method_where {
            #[doc = #from_doc]
            fn from(__rui_value: #name #ty_generics) -> Self {
                Self::new(#from_fields)
            }
        }

        impl #impl_generics ::rui::__rt::reactive::Store for #store_name #ty_generics #store_where {
            fn signals(&self) -> ::std::vec::Vec<::rui::__rt::reactive::SignalInfo> {
                let mut __rui_signals = ::std::vec::Vec::new();
                #signal_lines
                __rui_signals
            }
        }
    })
}
