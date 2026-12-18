//! Expansion for `#[component]`.

use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Attribute, Expr, FnArg, GenericArgument, ItemFn, Meta, Pat, PathArguments, Token, Type,
    Visibility,
};

use crate::theme::{RUI3005_COMPONENT_ERROR, theme_dependency_tokens};

fn component_error(span: Span, message: impl AsRef<str>) -> syn::Error {
    syn::Error::new(
        span,
        format!("{RUI3005_COMPONENT_ERROR}: {}", message.as_ref()),
    )
}

fn to_pascal_case(input: &str) -> String {
    let mut out = String::new();
    let mut capitalize_next = true;
    for ch in input.chars() {
        if ch == '_' || ch == '-' || ch == ' ' {
            capitalize_next = true;
        } else if capitalize_next {
            out.extend(ch.to_uppercase());
            capitalize_next = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        out.push_str("Component");
    }
    out
}

fn path_last_ident(ty: &Type) -> Option<&Ident> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|segment| &segment.ident),
        Type::Group(group) => path_last_ident(&group.elem),
        Type::Paren(paren) => path_last_ident(&paren.elem),
        _ => None,
    }
}

fn generic_type(ty: &Type) -> Option<Type> {
    let Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    args.args.iter().find_map(|arg| match arg {
        GenericArgument::Type(ty) => Some(ty.clone()),
        _ => None,
    })
}

fn generic_types_from_arguments(arguments: &PathArguments) -> Vec<Type> {
    let PathArguments::AngleBracketed(args) = arguments else {
        return Vec::new();
    };
    args.args
        .iter()
        .filter_map(|arg| match arg {
            GenericArgument::Type(ty) => Some(ty.clone()),
            _ => None,
        })
        .collect()
}

#[derive(Clone)]
enum PropKind {
    Reactive { ty: Type },
    ReactiveClass,
    Static { ty: Type },
    StaticClass,
    Callback { arg: Type },
    Children,
    OptionValue { inner: Type },
}

#[derive(Clone)]
enum PropDefault {
    Required,
    TypeDefault,
    Expr(Expr),
    Class,
    Callback,
    Children,
    Option,
}

struct PropSpec {
    name: Ident,
    name_string: String,
    kind: PropKind,
    default: PropDefault,
    fn_arity: Option<usize>,
}

fn parse_prop_attrs(attrs: &[Attribute]) -> Result<Option<(bool, Option<Expr>)>, syn::Error> {
    let mut optional = false;
    let mut default_expr = None;
    for attr in attrs {
        if !attr.path().is_ident("prop") {
            continue;
        }
        let span = attr.span();
        match &attr.meta {
            Meta::Path(_) => optional = true,
            Meta::List(_) => {
                let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                let items = attr.parse_args_with(parser).map_err(|error| {
                    component_error(span, format!("invalid #[prop(...)]: {error}"))
                })?;
                for item in items {
                    match item {
                        Meta::Path(path) if path.is_ident("optional") => optional = true,
                        Meta::Path(path) if path.is_ident("default") => {
                            default_expr = Some(Expr::Verbatim(TokenStream::new()));
                        }
                        Meta::Path(path) if path.is_ident("into") => {}
                        Meta::NameValue(name_value) if name_value.path.is_ident("default") => {
                            default_expr = Some(name_value.value);
                        }
                        other => {
                            return Err(component_error(
                                other.span(),
                                "unknown #[prop(...)] option; expected optional, default, default = ..., or into",
                            ));
                        }
                    }
                }
            }
            Meta::NameValue(_) => {
                return Err(component_error(
                    span,
                    "use #[prop(optional)] or #[prop(default = ...)] on component parameters",
                ));
            }
        }
    }
    if optional || default_expr.is_some() {
        Ok(Some((optional, default_expr)))
    } else {
        Ok(None)
    }
}

fn is_class_type(ty: &Type) -> bool {
    path_last_ident(ty).is_some_and(|ident| ident == "Class")
}

fn is_string_type(ty: &Type) -> bool {
    path_last_ident(ty).is_some_and(|ident| ident == "String")
}

fn infer_kind(name: &str, ty: &Type, span: Span) -> Result<PropKind, syn::Error> {
    if let Type::ImplTrait(impl_trait) = ty {
        for bound in &impl_trait.bounds {
            let syn::TypeParamBound::Trait(bound) = bound else {
                continue;
            };
            let Some(segment) = bound.path.segments.last() else {
                continue;
            };
            match segment.ident.to_string().as_str() {
                "IntoProp" => {
                    let Some(first) = generic_types_from_arguments(&segment.arguments)
                        .into_iter()
                        .next()
                    else {
                        return Err(component_error(
                            span,
                            "IntoProp parameters need a target type, for example impl IntoProp<String>",
                        ));
                    };
                    if is_class_type(&first) {
                        return Ok(PropKind::ReactiveClass);
                    }
                    return Ok(PropKind::Reactive { ty: first });
                }
                "IntoCallback" => {
                    let arg = generic_types_from_arguments(&segment.arguments)
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| syn::parse_quote!(()));
                    return Ok(PropKind::Callback { arg });
                }
                "Fn" | "FnMut" | "FnOnce" => {
                    let arg = match &segment.arguments {
                        PathArguments::Parenthesized(args) => args
                            .inputs
                            .first()
                            .map(|input| input.ty.clone())
                            .unwrap_or_else(|| syn::parse_quote!(())),
                        _ => syn::parse_quote!(()),
                    };
                    return Ok(PropKind::Callback { arg });
                }
                _ => {}
            }
        }
        return Err(component_error(
            span,
            format!(
                "unsupported impl Trait parameter type `{}`; use IntoProp, IntoCallback, or Fn",
                quote!(#ty)
            ),
        ));
    }

    if let Some(ident) = path_last_ident(ty) {
        match ident.to_string().as_str() {
            "Prop" => {
                let Some(inner) = generic_type(ty) else {
                    return Err(component_error(span, "Prop<T> needs a type argument"));
                };
                if is_class_type(&inner) {
                    return Ok(PropKind::ReactiveClass);
                }
                return Ok(PropKind::Reactive { ty: inner });
            }
            "Class" => return Ok(PropKind::StaticClass),
            "Callback" => {
                let arg = generic_type(ty).unwrap_or_else(|| syn::parse_quote!(()));
                return Ok(PropKind::Callback { arg });
            }
            "Children" => return Ok(PropKind::Children),
            "Option" => {
                let Some(inner) = generic_type(ty) else {
                    return Err(component_error(span, "Option<T> needs a type argument"));
                };
                return Ok(PropKind::OptionValue { inner });
            }
            _ => {}
        }
    }

    if name == "class" {
        return Ok(PropKind::StaticClass);
    }
    if name == "children" {
        return Ok(PropKind::Children);
    }
    Ok(PropKind::Static { ty: ty.clone() })
}

fn expr_is_empty(expr: &Expr) -> bool {
    matches!(expr, Expr::Verbatim(tokens) if tokens.is_empty())
}

fn fn_impl_arity(ty: &Type) -> Option<usize> {
    let Type::ImplTrait(impl_trait) = ty else {
        return None;
    };
    for bound in &impl_trait.bounds {
        let syn::TypeParamBound::Trait(bound) = bound else {
            continue;
        };
        let Some(segment) = bound.path.segments.last() else {
            continue;
        };
        if matches!(
            segment.ident.to_string().as_str(),
            "Fn" | "FnMut" | "FnOnce"
        ) && let PathArguments::Parenthesized(args) = &segment.arguments
        {
            return Some(args.inputs.len());
        }
    }
    None
}

fn parse_params(item: &ItemFn) -> Result<Vec<PropSpec>, syn::Error> {
    let mut props = Vec::new();
    for input in &item.sig.inputs {
        let FnArg::Typed(pat_type) = input else {
            return Err(component_error(
                input.span(),
                "component functions cannot take self",
            ));
        };
        let Pat::Ident(pat_ident) = &*pat_type.pat else {
            return Err(component_error(
                pat_type.pat.span(),
                "component parameters must be simple identifiers",
            ));
        };
        let name = pat_ident.ident.clone();
        let name_string = name.to_string();
        let fn_arity = fn_impl_arity(&pat_type.ty);
        let kind = infer_kind(&name_string, &pat_type.ty, pat_type.ty.span())?;
        let attr_override = parse_prop_attrs(&pat_type.attrs)?;
        let default = match &kind {
            PropKind::ReactiveClass | PropKind::StaticClass => match attr_override {
                Some((_, Some(expr))) if !expr_is_empty(&expr) => PropDefault::Expr(expr),
                _ => PropDefault::Class,
            },
            PropKind::Callback { .. } => match attr_override {
                Some((_, Some(expr))) if !expr_is_empty(&expr) => PropDefault::Expr(expr),
                _ => PropDefault::Callback,
            },
            PropKind::Children => match attr_override {
                Some((_, Some(expr))) if !expr_is_empty(&expr) => PropDefault::Expr(expr),
                _ => PropDefault::Children,
            },
            PropKind::OptionValue { .. } => PropDefault::Option,
            PropKind::Reactive { .. } | PropKind::Static { .. } => match attr_override {
                None => PropDefault::Required,
                Some((_, Some(expr))) if expr_is_empty(&expr) => PropDefault::TypeDefault,
                Some((_, Some(expr))) => PropDefault::Expr(expr),
                Some((true, None)) => PropDefault::TypeDefault,
                Some((false, None)) => PropDefault::Required,
            },
        };
        props.push(PropSpec {
            name,
            name_string,
            kind,
            default,
            fn_arity,
        });
    }
    Ok(props)
}

fn doc_attr(text: impl AsRef<str>) -> TokenStream {
    let text = text.as_ref();
    quote!(#[doc = #text])
}

fn builder_field_decl(prop: &PropSpec) -> TokenStream {
    let name = &prop.name;
    match &prop.kind {
        PropKind::Reactive { ty } => {
            quote!(#name: ::core::option::Option<::rui::__rt::Prop<#ty>>,)
        }
        PropKind::ReactiveClass => quote!(
            #name: ::core::option::Option<::rui::__rt::Prop<::rui::__rt::style::Class>>,
        ),
        PropKind::Static { ty } => quote!(#name: ::core::option::Option<#ty>,),
        PropKind::StaticClass => quote!(
            #name: ::core::option::Option<::rui::__rt::style::Class>,
        ),
        PropKind::Callback { arg } => {
            quote!(#name: ::core::option::Option<::rui::__rt::Callback<#arg>>,)
        }
        PropKind::Children => {
            quote!(#name: ::core::option::Option<::rui::__rt::Children>,)
        }
        PropKind::OptionValue { inner } => {
            quote!(#name: ::core::option::Option<#inner>,)
        }
    }
}

fn props_field_decl(prop: &PropSpec) -> TokenStream {
    let name = &prop.name;
    let doc = doc_attr(format!("The `{}` prop.", prop.name_string));
    match &prop.kind {
        PropKind::Reactive { ty } => quote!(#doc pub #name: ::rui::__rt::Prop<#ty>,),
        PropKind::ReactiveClass => quote!(
            #doc pub #name: ::rui::__rt::Prop<::rui::__rt::style::Class>,
        ),
        PropKind::Static { ty } => quote!(#doc pub #name: #ty,),
        PropKind::StaticClass => quote!(
            #doc pub #name: ::rui::__rt::style::Class,
        ),
        PropKind::Callback { arg } => quote!(#doc pub #name: ::rui::__rt::Callback<#arg>,),
        PropKind::Children => quote!(#doc pub #name: ::rui::__rt::Children,),
        PropKind::OptionValue { inner } => quote!(#doc pub #name: ::core::option::Option<#inner>,),
    }
}

fn builder_init(prop: &PropSpec) -> TokenStream {
    let name = &prop.name;
    quote!(#name: ::core::option::Option::None,)
}

struct RequiredMarker {
    prop_index: usize,
    param: Ident,
    missing: Ident,
    set: Ident,
    trait_ident: Ident,
    field: Ident,
    prop_name_string: String,
}

fn required_markers(props: &[PropSpec], component_name: &str, span: Span) -> Vec<RequiredMarker> {
    props
        .iter()
        .enumerate()
        .filter(|(_, prop)| {
            matches!(
                prop.kind,
                PropKind::Reactive { .. } | PropKind::Static { .. }
            ) && matches!(prop.default, PropDefault::Required)
        })
        .map(|(prop_index, prop)| RequiredMarker {
            prop_index,
            param: Ident::new(&format!("__Rui{component_name}Req{prop_index}"), span),
            missing: Ident::new(
                &format!("__Rui{component_name}Req{prop_index}Missing"),
                span,
            ),
            set: Ident::new(&format!("__Rui{component_name}Req{prop_index}Set"), span),
            trait_ident: Ident::new(
                &format!("__Rui{component_name}Req{prop_index}Required"),
                span,
            ),
            field: Ident::new(&format!("__rui_required_prop_{prop_index}"), span),
            prop_name_string: prop.name_string.clone(),
        })
        .collect()
}

fn static_prop_trait_ident(component_name: &str, prop_index: usize, span: Span) -> Ident {
    Ident::new(&format!("__Rui{component_name}Static{prop_index}"), span)
}

fn class_condition_trait_ident(component_name: &str, span: Span) -> Ident {
    Ident::new(&format!("__Rui{component_name}StaticClassCondition"), span)
}

fn option_prop_prefix(component_name: &str, prop_index: usize) -> String {
    format!("__Rui{component_name}Option{prop_index}")
}

fn marker_struct(vis: &Visibility, ident: &Ident, description: &str) -> TokenStream {
    let doc = doc_attr(description);
    quote! {
        #doc
        #[doc(hidden)]
        #[derive(::core::marker::Copy, ::core::clone::Clone)]
        #vis struct #ident;
    }
}

fn static_trait_decl(
    prop: &PropSpec,
    prop_index: usize,
    component_name: &str,
    vis: &Visibility,
    span: Span,
) -> TokenStream {
    let name_string = &prop.name_string;
    let trait_ident = static_prop_trait_ident(component_name, prop_index, span);
    let is_class = matches!(prop.kind, PropKind::StaticClass);
    let ty: Type = if is_class {
        syn::parse_quote!(::rui::__rt::style::Class)
    } else {
        match &prop.kind {
            PropKind::Static { ty } => ty.clone(),
            _ => return TokenStream::new(),
        }
    };
    let ty_display = if is_class {
        String::from("Class")
    } else {
        quote!(#ty).to_string()
    };
    let message = Literal::string(&format!(
        "RUI3005: prop `{name_string}` of component `{component_name}` only accepts a static `{ty_display}` value"
    ));
    let label = Literal::string(&format!(
        "expected a static `{ty_display}`; reactive values require `Prop<{ty_display}>`"
    ));
    let note = Literal::string(&format!(
        "declare the parameter as `Prop<{ty_display}>` or `impl IntoProp<{ty_display}>` to accept signals, memos, props, and closures"
    ));
    let trait_doc = doc_attr(format!(
        "Static value conversion for the `{name_string}` prop."
    ));
    let method_doc = doc_attr(format!(
        "Converts a static value for the `{name_string}` prop."
    ));
    let mut impls = Vec::new();
    if is_class {
        impls.push(quote! {
            impl #trait_ident for ::rui::__rt::style::Class {
                fn __rui_into_static(self) -> ::rui::__rt::style::Class {
                    self
                }
            }
        });
    } else {
        impls.push(quote! {
            impl #trait_ident for #ty {
                fn __rui_into_static(self) -> #ty {
                    self
                }
            }
        });
        if is_string_type(&ty) {
            impls.push(quote! {
                impl #trait_ident for &'static str {
                    fn __rui_into_static(self) -> #ty {
                        ::core::convert::From::from(self)
                    }
                }
            });
        }
    }
    quote! {
        #trait_doc
        #[doc(hidden)]
        #[diagnostic::on_unimplemented(message = #message, label = #label, note = #note)]
        #vis trait #trait_ident {
            #method_doc
            fn __rui_into_static(self) -> #ty;
        }
        #(#impls)*
    }
}

fn class_condition_trait_decl(component_name: &str, vis: &Visibility, span: Span) -> TokenStream {
    let trait_ident = class_condition_trait_ident(component_name, span);
    let message = Literal::string(&format!(
        "RUI3005: conditional class on component `{component_name}` requires a plain `bool` because `class` is `Class`"
    ));
    let label = Literal::string("reactive class condition; use `Prop<Class>`");
    let note = Literal::string(
        "declare the parameter as `class: Prop<Class>` so `class:*` conditions accept signals, memos, props, and closures",
    );
    let trait_doc = doc_attr(format!(
        "Static condition conversion for `class` on `{component_name}`."
    ));
    let method_doc = doc_attr("Converts a static conditional class condition.");
    quote! {
        #trait_doc
        #[doc(hidden)]
        #[diagnostic::on_unimplemented(message = #message, label = #label, note = #note)]
        #vis trait #trait_ident {
            #method_doc
            fn __rui_static_condition(self) -> bool;
        }
        impl #trait_ident for bool {
            fn __rui_static_condition(self) -> bool {
                self
            }
        }
    }
}

fn option_trait_decl(
    prop: &PropSpec,
    prop_index: usize,
    component_name: &str,
    vis: &Visibility,
    span: Span,
) -> TokenStream {
    let PropKind::OptionValue { inner } = &prop.kind else {
        return TokenStream::new();
    };
    let name_string = &prop.name_string;
    let prefix = option_prop_prefix(component_name, prop_index);
    let trait_ident = Ident::new(&format!("{prefix}Into"), span);
    let option_tag = Ident::new(&format!("{prefix}TagOption"), span);
    let value_tag = Ident::new(&format!("{prefix}TagValue"), span);
    let trait_doc = doc_attr(format!("Conversion for the optional `{name_string}` prop."));
    let method_doc = doc_attr(format!(
        "Converts a value for the optional `{name_string}` prop."
    ));
    let mut markers = vec![
        marker_struct(
            vis,
            &option_tag,
            &format!("Marker selecting an `Option` passthrough for `{name_string}`."),
        ),
        marker_struct(
            vis,
            &value_tag,
            &format!("Marker selecting a plain value for `{name_string}`."),
        ),
    ];
    let mut impls = vec![
        quote! {
            impl #trait_ident<#option_tag> for ::core::option::Option<#inner> {
                fn __rui_into_option(
                    self,
                ) -> ::core::option::Option<#inner> {
                    self
                }
            }
        },
        quote! {
            impl #trait_ident<#value_tag> for #inner {
                fn __rui_into_option(
                    self,
                ) -> ::core::option::Option<#inner> {
                    ::core::option::Option::Some(self)
                }
            }
        },
    ];
    if is_string_type(inner) {
        let str_tag = Ident::new(&format!("{prefix}TagStr"), span);
        markers.push(marker_struct(
            vis,
            &str_tag,
            &format!("Marker selecting a string literal for `{name_string}`."),
        ));
        impls.push(quote! {
            impl #trait_ident<#str_tag> for &'static str {
                fn __rui_into_option(
                    self,
                ) -> ::core::option::Option<#inner> {
                    ::core::option::Option::Some(::core::convert::From::from(self))
                }
            }
        });
    }
    let is_callback = path_last_ident(inner).is_some_and(|ident| ident == "Callback");
    if is_callback {
        let arg: Type = generic_type(inner).unwrap_or_else(|| syn::parse_quote!(()));
        let fn_arg_tag = Ident::new(&format!("{prefix}TagFnArg"), span);
        markers.push(marker_struct(
            vis,
            &fn_arg_tag,
            &format!("Marker selecting a callback closure for `{name_string}`."),
        ));
        impls.push(quote! {
            impl<__RuiFn> #trait_ident<#fn_arg_tag> for __RuiFn
            where
                __RuiFn: ::core::ops::Fn(#arg) + 'static,
            {
                fn __rui_into_option(
                    self,
                ) -> ::core::option::Option<#inner> {
                    ::core::option::Option::Some(
                        <::rui::__rt::Callback<#arg>>::new(self),
                    )
                }
            }
        });
        let unit_arg = matches!(&arg, Type::Tuple(tuple) if tuple.elems.is_empty());
        if unit_arg {
            let fn_zero_tag = Ident::new(&format!("{prefix}TagFnZero"), span);
            markers.push(marker_struct(
                vis,
                &fn_zero_tag,
                &format!("Marker selecting a zero-argument closure for `{name_string}`."),
            ));
            impls.push(quote! {
                impl<__RuiFn> #trait_ident<#fn_zero_tag> for __RuiFn
                where
                    __RuiFn: ::core::ops::Fn() + 'static,
                {
                    fn __rui_into_option(
                        self,
                    ) -> ::core::option::Option<#inner> {
                        ::core::option::Option::Some(
                            ::rui::__rt::Callback::from_fn(self),
                        )
                    }
                }
            });
        }
    }
    quote! {
        #(#markers)*
        #trait_doc
        #[doc(hidden)]
        #vis trait #trait_ident<__RuiOptionMarker> {
            #method_doc
            fn __rui_into_option(self) -> ::core::option::Option<#inner>;
        }
        #(#impls)*
    }
}

fn setter_methods(
    prop: &PropSpec,
    prop_index: usize,
    component_name: &str,
    vis: &Visibility,
    builder_name: &Ident,
    prop_field_names: &[Ident],
    markers: &[RequiredMarker],
) -> TokenStream {
    let name = &prop.name;
    let name_string = &prop.name_string;
    let required = markers
        .iter()
        .position(|marker| marker.prop_index == prop_index);
    match &prop.kind {
        PropKind::Reactive { ty } => {
            let doc = doc_attr(format!("Sets the `{name_string}` prop."));
            let convert = quote!(
                ::rui::__rt::IntoProp::<#ty, __RuiMarker>::into_prop(value)
            );
            if let Some(marker_index) = required {
                let args = markers.iter().enumerate().map(|(index, candidate)| {
                    if index == marker_index {
                        let set = &candidate.set;
                        quote!(#set)
                    } else {
                        let param = &candidate.param;
                        quote!(#param)
                    }
                });
                let prop_fields = prop_field_names.iter().enumerate().map(|(index, field)| {
                    if index == prop_index {
                        quote!(#field: ::core::option::Option::Some(#convert),)
                    } else {
                        quote!(#field: self.#field,)
                    }
                });
                let marker_fields = markers.iter().enumerate().map(|(index, candidate)| {
                    let field = &candidate.field;
                    if index == marker_index {
                        let set = &candidate.set;
                        quote!(#field: #set,)
                    } else {
                        quote!(#field: self.#field,)
                    }
                });
                return quote! {
                    #doc
                    #vis fn #name<__RuiMarker>(
                        self,
                        value: impl ::rui::__rt::IntoProp<#ty, __RuiMarker>,
                    ) -> #builder_name<#(#args),*> {
                        #builder_name {
                            #(#prop_fields)*
                            #(#marker_fields)*
                        }
                    }
                };
            }
            quote! {
                #doc
                #vis fn #name<__RuiMarker>(
                    mut self,
                    value: impl ::rui::__rt::IntoProp<#ty, __RuiMarker>,
                ) -> Self {
                    self.#name = ::core::option::Option::Some(#convert);
                    self
                }
            }
        }
        PropKind::ReactiveClass => {
            let doc = doc_attr(format!("Sets the `{name_string}` prop."));
            quote! {
                #doc
                #vis fn #name<__RuiMarker>(
                    mut self,
                    value: impl ::rui::__rt::IntoProp<::rui::__rt::style::Class, __RuiMarker>,
                ) -> Self {
                    self.#name = ::core::option::Option::Some(
                        ::rui::__rt::IntoProp::<::rui::__rt::style::Class, __RuiMarker>::into_prop(value),
                    );
                    self
                }
            }
        }
        PropKind::Static { .. } => {
            let doc = doc_attr(format!("Sets the `{name_string}` prop."));
            let trait_ident = static_prop_trait_ident(component_name, prop_index, name.span());
            let convert = quote!(
                <_ as #trait_ident>::__rui_into_static(value)
            );
            if let Some(marker_index) = required {
                let args = markers.iter().enumerate().map(|(index, candidate)| {
                    if index == marker_index {
                        let set = &candidate.set;
                        quote!(#set)
                    } else {
                        let param = &candidate.param;
                        quote!(#param)
                    }
                });
                let prop_fields = prop_field_names.iter().enumerate().map(|(index, field)| {
                    if index == prop_index {
                        quote!(#field: ::core::option::Option::Some(#convert),)
                    } else {
                        quote!(#field: self.#field,)
                    }
                });
                let marker_fields = markers.iter().enumerate().map(|(index, candidate)| {
                    let field = &candidate.field;
                    if index == marker_index {
                        let set = &candidate.set;
                        quote!(#field: #set,)
                    } else {
                        quote!(#field: self.#field,)
                    }
                });
                return quote! {
                    #doc
                    #vis fn #name(
                        self,
                        value: impl #trait_ident,
                    ) -> #builder_name<#(#args),*> {
                        #builder_name {
                            #(#prop_fields)*
                            #(#marker_fields)*
                        }
                    }
                };
            }
            quote! {
                #doc
                #vis fn #name(
                    mut self,
                    value: impl #trait_ident,
                ) -> Self {
                    self.#name = ::core::option::Option::Some(#convert);
                    self
                }
            }
        }
        PropKind::StaticClass => {
            let doc = doc_attr(format!("Sets the `{name_string}` prop."));
            let trait_ident = static_prop_trait_ident(component_name, prop_index, name.span());
            quote! {
                #doc
                #vis fn #name(
                    mut self,
                    value: impl #trait_ident,
                ) -> Self {
                    self.#name = ::core::option::Option::Some(
                        <_ as #trait_ident>::__rui_into_static(value),
                    );
                    self
                }
            }
        }
        PropKind::Callback { arg } => {
            let doc = doc_attr(format!("Sets the `{name_string}` callback."));
            quote! {
                #doc
                #vis fn #name<__RuiMarker>(
                    mut self,
                    value: impl ::rui::__rt::IntoCallback<#arg, __RuiMarker>,
                ) -> Self {
                    self.#name = ::core::option::Option::Some(
                        ::rui::__rt::IntoCallback::<#arg, __RuiMarker>::into_callback(value),
                    );
                    self
                }
            }
        }
        PropKind::Children => {
            let doc = doc_attr(format!("Sets the `{name_string}` children."));
            quote! {
                #doc
                #vis fn #name(mut self, value: ::rui::__rt::Children) -> Self {
                    self.#name = ::core::option::Option::Some(value);
                    self
                }
            }
        }
        PropKind::OptionValue { .. } => {
            let doc = doc_attr(format!("Sets the `{name_string}` prop."));
            let prefix = option_prop_prefix(component_name, prop_index);
            let trait_ident = Ident::new(&format!("{prefix}Into"), name.span());
            quote! {
                #doc
                #vis fn #name<__RuiOptionMarker>(
                    mut self,
                    value: impl #trait_ident<__RuiOptionMarker>,
                ) -> Self {
                    self.#name = <_ as #trait_ident<__RuiOptionMarker>>::__rui_into_option(value);
                    self
                }
            }
        }
    }
}

fn build_field(prop: &PropSpec, component_name: &str) -> TokenStream {
    let name = &prop.name;
    match &prop.kind {
        PropKind::Reactive { ty } => match &prop.default {
            PropDefault::Required => {
                let message = format!(
                    "RUI3005: missing required prop `{}` for component `{component_name}`",
                    prop.name_string
                );
                quote!(#name: self.#name.unwrap_or_else(|| ::core::panic!(#message)),)
            }
            PropDefault::TypeDefault => quote!(
                #name: self.#name.unwrap_or_else(|| {
                    ::rui::__rt::Prop::value(<#ty as ::core::default::Default>::default())
                }),
            ),
            PropDefault::Expr(expr) => quote!(
                #name: self.#name.unwrap_or_else(|| ::rui::__rt::Prop::value(#expr)),
            ),
            _ => quote!(
                #name: self.#name.unwrap_or_else(|| {
                    ::rui::__rt::Prop::value(<#ty as ::core::default::Default>::default())
                }),
            ),
        },
        PropKind::ReactiveClass => match &prop.default {
            PropDefault::Expr(expr) => quote!(
                #name: self.#name.unwrap_or_else(|| ::rui::__rt::Prop::value(#expr)),
            ),
            _ => quote!(
                #name: self.#name.unwrap_or_else(|| {
                    ::rui::__rt::Prop::value(::rui::__rt::style::Class::EMPTY)
                }),
            ),
        },
        PropKind::Static { ty } => match &prop.default {
            PropDefault::Required => {
                let message = format!(
                    "RUI3005: missing required prop `{}` for component `{component_name}`",
                    prop.name_string
                );
                quote!(#name: self.#name.unwrap_or_else(|| ::core::panic!(#message)),)
            }
            PropDefault::Expr(expr) => quote!(
                #name: self.#name.unwrap_or_else(|| #expr),
            ),
            _ => quote!(
                #name: self.#name.unwrap_or_else(|| {
                    <#ty as ::core::default::Default>::default()
                }),
            ),
        },
        PropKind::StaticClass => match &prop.default {
            PropDefault::Expr(expr) => quote!(
                #name: self.#name.unwrap_or_else(|| #expr),
            ),
            _ => quote!(
                #name: self.#name.unwrap_or_else(|| {
                    ::rui::__rt::style::Class::EMPTY
                }),
            ),
        },
        PropKind::Callback { arg } => match &prop.default {
            PropDefault::Expr(expr) => quote!(
                #name: self.#name.unwrap_or_else(|| #expr),
            ),
            _ => quote!(
                #name: self.#name.unwrap_or_else(|| {
                    ::rui::__rt::Callback::new(|_: #arg| {})
                }),
            ),
        },
        PropKind::Children => match &prop.default {
            PropDefault::Expr(expr) => quote!(
                #name: self.#name.unwrap_or_else(|| #expr),
            ),
            _ => quote!(
                #name: self.#name.unwrap_or_else(::rui::__rt::Children::new),
            ),
        },
        PropKind::OptionValue { .. } => quote!(#name: self.#name,),
    }
}

fn binding(prop: &PropSpec) -> TokenStream {
    let name = &prop.name;
    match &prop.kind {
        PropKind::Reactive { .. } | PropKind::ReactiveClass => {
            quote!(let #name = ::core::clone::Clone::clone(&props.#name);)
        }
        PropKind::Static { .. } | PropKind::StaticClass => {
            quote!(let #name = props.#name;)
        }
        PropKind::Callback { arg } => match prop.fn_arity {
            Some(0) => quote!(
                let #name = {
                    let __rui_callback = ::core::clone::Clone::clone(&props.#name);
                    move || __rui_callback.invoke()
                };
            ),
            Some(_) => quote!(
                let #name = {
                    let __rui_callback = ::core::clone::Clone::clone(&props.#name);
                    move |__rui_arg: #arg| {
                        __rui_callback.call(__rui_arg);
                    }
                };
            ),
            None => quote!(let #name = ::core::clone::Clone::clone(&props.#name);),
        },
        PropKind::Children => quote!(let #name = props.#name;),
        PropKind::OptionValue { .. } => quote!(let #name = props.#name;),
    }
}

pub fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream, syn::Error> {
    if !attr.is_empty() {
        return Err(component_error(
            attr.span(),
            "#[component] does not take arguments",
        ));
    }
    let item: ItemFn = syn::parse2(item).map_err(|error| {
        component_error(
            error.span(),
            "#[component] can only be applied to a function",
        )
    })?;
    if !item.sig.generics.params.is_empty() || item.sig.generics.where_clause.is_some() {
        return Err(component_error(
            item.sig.generics.span(),
            "generic component functions are not supported",
        ));
    }
    if !matches!(item.sig.safety, syn::Safety::Default)
        || item.sig.constness.is_some()
        || item.sig.asyncness.is_some()
    {
        return Err(component_error(
            item.sig.span(),
            "component functions cannot be unsafe, const, or async",
        ));
    }
    let props = parse_params(&item)?;
    let fn_name = item.sig.ident.clone();
    let component_name = to_pascal_case(&fn_name.to_string());
    let props_name = Ident::new(&format!("{component_name}Props"), fn_name.span());
    let builder_name = Ident::new(&format!("{component_name}PropsBuilder"), fn_name.span());
    let vis = item.vis.clone();
    let has_children = props
        .iter()
        .any(|prop| matches!(prop.kind, PropKind::Children));
    let has_class = props
        .iter()
        .any(|prop| matches!(prop.kind, PropKind::StaticClass | PropKind::ReactiveClass));
    let markers = required_markers(&props, &component_name, fn_name.span());
    let prop_field_names: Vec<Ident> = props.iter().map(|prop| prop.name.clone()).collect();
    let prop_fields: Vec<TokenStream> = props.iter().map(props_field_decl).collect();
    let builder_fields: Vec<TokenStream> = props.iter().map(builder_field_decl).collect();
    let builder_inits: Vec<TokenStream> = props.iter().map(builder_init).collect();
    let setters: Vec<TokenStream> = props
        .iter()
        .enumerate()
        .map(|(index, prop)| {
            setter_methods(
                prop,
                index,
                &component_name,
                &vis,
                &builder_name,
                &prop_field_names,
                &markers,
            )
        })
        .collect();
    let prop_traits: Vec<TokenStream> = props
        .iter()
        .enumerate()
        .map(|(index, prop)| {
            let static_tokens =
                static_trait_decl(prop, index, &component_name, &vis, fn_name.span());
            let option_tokens =
                option_trait_decl(prop, index, &component_name, &vis, fn_name.span());
            quote! {
                #static_tokens
                #option_tokens
            }
        })
        .collect();
    let build_fields: Vec<TokenStream> = props
        .iter()
        .map(|prop| build_field(prop, &component_name))
        .collect();
    let marker_params: Vec<&Ident> = markers.iter().map(|marker| &marker.param).collect();
    let marker_missing: Vec<&Ident> = markers.iter().map(|marker| &marker.missing).collect();
    let marker_traits: Vec<&Ident> = markers.iter().map(|marker| &marker.trait_ident).collect();
    let marker_field_decls: Vec<TokenStream> = markers
        .iter()
        .map(|marker| {
            let field = &marker.field;
            let param = &marker.param;
            quote!(#field: #param,)
        })
        .collect();
    let marker_field_inits: Vec<TokenStream> = markers
        .iter()
        .map(|marker| {
            let field = &marker.field;
            let missing = &marker.missing;
            quote!(#field: #missing,)
        })
        .collect();
    let marker_reads: Vec<TokenStream> = markers
        .iter()
        .map(|marker| {
            let field = &marker.field;
            quote!(let _ = &self.#field;)
        })
        .collect();
    let build_where = if marker_params.is_empty() {
        TokenStream::new()
    } else {
        quote!(where #(#marker_params: #marker_traits),*)
    };
    let builder_generics = if marker_params.is_empty() {
        TokenStream::new()
    } else {
        quote!(<#(#marker_params = #marker_missing),*>)
    };
    let builder_type = if marker_params.is_empty() {
        quote!(#builder_name)
    } else {
        quote!(#builder_name<#(#marker_params),*>)
    };
    let builder_return = if marker_missing.is_empty() {
        quote!(#builder_name)
    } else {
        quote!(#builder_name<#(#marker_missing),*>)
    };
    let builder_impl_generics = if marker_params.is_empty() {
        TokenStream::new()
    } else {
        quote!(<#(#marker_params),*>)
    };
    let marker_struct_decls: Vec<TokenStream> = markers
        .iter()
        .map(|marker| {
            let missing = &marker.missing;
            let set = &marker.set;
            let trait_ident = &marker.trait_ident;
            let missing_doc = doc_attr(format!(
                "Marker type for an unset required prop `{}`.",
                marker.prop_name_string
            ));
            let set_doc = doc_attr(format!(
                "Marker type for a set required prop `{}`.",
                marker.prop_name_string
            ));
            let trait_doc = doc_attr(format!(
                "Compile-time requirement for the `{}` prop.",
                marker.prop_name_string
            ));
            let message = proc_macro2::Literal::string(&format!(
                "RUI3005: missing required prop `{}` for component `{component_name}`",
                marker.prop_name_string
            ));
            let label = proc_macro2::Literal::string(&format!(
                "required prop `{}` was not set",
                marker.prop_name_string
            ));
            let note = proc_macro2::Literal::string(&format!(
                "call `.{}(..)` on `{}` before `.build()`",
                marker.prop_name_string, props_name
            ));
            quote! {
                #missing_doc
                #[doc(hidden)]
                #[derive(::core::marker::Copy, ::core::clone::Clone)]
                #vis struct #missing;
                #set_doc
                #[doc(hidden)]
                #[derive(::core::marker::Copy, ::core::clone::Clone)]
                #vis struct #set;
                #trait_doc
                #[doc(hidden)]
                #[diagnostic::on_unimplemented(message = #message, label = #label, note = #note)]
                #vis trait #trait_ident {}
                impl #trait_ident for #set {}
            }
        })
        .collect();
    let mut ordered_bindings: Vec<TokenStream> = Vec::new();
    let mut children_binding = None;
    for prop in &props {
        if matches!(prop.kind, PropKind::Children) {
            children_binding = Some(binding(prop));
        } else {
            ordered_bindings.push(binding(prop));
        }
    }
    if let Some(children) = children_binding {
        ordered_bindings.push(children);
    }

    let class_prop = if has_class {
        props
            .iter()
            .enumerate()
            .find(|(_, prop)| matches!(prop.kind, PropKind::StaticClass | PropKind::ReactiveClass))
            .map(|(index, prop)| (index, prop.name.clone(), prop.kind.clone()))
    } else {
        None
    };
    let (class_if, class_condition_decl) = match class_prop {
        Some((class_index, class_prop_name, PropKind::StaticClass)) => {
            let condition_trait = class_condition_trait_ident(&component_name, fn_name.span());
            let class_trait = static_prop_trait_ident(&component_name, class_index, fn_name.span());
            let condition_decl = class_condition_trait_decl(&component_name, &vis, fn_name.span());
            let doc = doc_attr("Adds a conditional class to the `class` prop.");
            let class_if = quote! {
                #doc
                #vis fn class_if(
                    mut self,
                    condition: impl #condition_trait,
                    class: impl #class_trait,
                ) -> Self {
                    let base = self.#class_prop_name
                        .take()
                        .unwrap_or_else(|| ::rui::__rt::style::Class::EMPTY);
                    let condition =
                        <_ as #condition_trait>::__rui_static_condition(condition);
                    let class = <_ as #class_trait>::__rui_into_static(class);
                    self.#class_prop_name = ::core::option::Option::Some(if condition {
                        base.merge(class)
                    } else {
                        base
                    });
                    self
                }
            };
            (class_if, condition_decl)
        }
        Some((_, class_prop_name, _)) => {
            let doc = doc_attr("Adds a conditional class to the `class` prop.");
            let class_if = quote! {
                #doc
                #vis fn class_if<__RuiConditionMarker, __RuiClassMarker>(
                    mut self,
                    condition: impl ::rui::__rt::IntoProp<bool, __RuiConditionMarker>,
                    class: impl ::rui::__rt::IntoProp<
                        ::rui::__rt::style::Class,
                        __RuiClassMarker,
                    >,
                ) -> Self {
                    let base = self.#class_prop_name.take().unwrap_or_else(|| {
                        ::rui::__rt::Prop::value(::rui::__rt::style::Class::EMPTY)
                    });
                    let condition =
                        ::rui::__rt::IntoProp::<bool, __RuiConditionMarker>::into_prop(condition);
                    let class = ::rui::__rt::IntoProp::<
                        ::rui::__rt::style::Class,
                        __RuiClassMarker,
                    >::into_prop(class);
                    self.#class_prop_name = ::core::option::Option::Some(::rui::__rt::Prop::closure(
                        move || {
                            let current = base.get();
                            let extra = if condition.get() {
                                class.get()
                            } else {
                                ::rui::__rt::style::Class::EMPTY
                            };
                            current.merge(extra)
                        },
                    ));
                    self
                }
            };
            (class_if, TokenStream::new())
        }
        None => (TokenStream::new(), TokenStream::new()),
    };

    let clone_derive = if has_children {
        TokenStream::new()
    } else {
        quote!(#[derive(Clone)])
    };
    let props_doc = doc_attr(format!("Props for the `{component_name}` component."));
    let builder_doc = doc_attr(format!("Builder for `{props_name}`."));
    let builder_fn_doc = doc_attr(format!("Starts building `{props_name}`."));
    let build_doc = doc_attr(format!("Builds the props for `{component_name}`."));
    let component_name_lit = proc_macro2::Literal::string(&component_name);
    let theme_dependency = theme_dependency_tokens();
    let attrs = &item.attrs;
    let output = &item.sig.output;
    let source_body = &item.block;
    let location = quote_spanned!(fn_name.span()=> ::rui::__rt::SourceLocation::new(file!(), line!(), column!()));

    Ok(quote! {
        #clone_derive
        #props_doc
        #vis struct #props_name {
            #(#prop_fields)*
        }

        #(#marker_struct_decls)*
        #(#prop_traits)*
        #class_condition_decl

        #builder_doc
        #vis struct #builder_name #builder_generics {
            #(#builder_fields)*
            #(#marker_field_decls)*
        }

        impl #props_name {
            #builder_fn_doc
            #vis fn builder() -> #builder_return {
                #builder_name {
                    #(#builder_inits)*
                    #(#marker_field_inits)*
                }
            }
        }

        impl #builder_impl_generics #builder_type {
            #(#setters)*
            #class_if
            #build_doc
            #vis fn build(self) -> #props_name
            #build_where
            {
                #(#marker_reads)*
                #props_name {
                    #(#build_fields)*
                }
            }
        }

        #(#attrs)*
        #[allow(non_snake_case)]
        #vis fn #fn_name(props: #props_name) #output {
            #theme_dependency
            ::rui::__rt::component_def(
                #component_name_lit,
                #location,
                move || {
                    #(#ordered_bindings)*
                    {
                        #source_body
                    }
                }
            )
        }
    })
}
