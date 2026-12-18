#![cfg(feature = "source-scan")]

//! Tests for scanning source files for template and class macro calls.

use rui_template::{
    AttributeModel, ClassMacroKind, DiffOutcome, ElementKind, MacroKind, Patch, SourcePosition,
    TemplateNode, diff_source, scan_file,
};

fn expected_position(source: &str, needle: &str) -> SourcePosition {
    for (line_index, line) in source.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(byte_index) = line.find(needle) {
            let column = line[..byte_index].chars().count() as u32 + 1;
            return SourcePosition::new(line_index as u32 + 1, column);
        }
    }
    panic!("needle {needle:?} not found");
}

#[test]
fn scan_finds_all_macro_kinds_and_qualified_calls() {
    let source = r#"
fn app() {
    let a = view! { <div class="flex" /> };
    let b = rui::view! { <span class="p-2" /> };
    let c = tw!("flex p-4");
    let d = ::rui::tw!("gap-2");
    const S: () = variants! {
        ButtonStyle {
            base: "flex",
            size: { sm: "h-8" },
        }
    };
}
"#;
    let scan = scan_file("src/app.rs", source).expect("scan");
    assert_eq!(scan.file, "src/app.rs");
    let kinds: Vec<MacroKind> = scan.macros.iter().map(|site| site.kind).collect();
    assert_eq!(
        kinds,
        vec![
            MacroKind::View,
            MacroKind::View,
            MacroKind::Tw,
            MacroKind::Tw,
            MacroKind::Variants,
        ]
    );
    assert_eq!(
        scan.macros[0].location.position(),
        expected_position(source, "view! { <div")
    );
    assert_eq!(
        scan.macros[1].location.position(),
        expected_position(source, "view! { <span")
    );
    assert_eq!(
        scan.macros[2].location.position(),
        expected_position(source, "tw!(\"flex p-4\"")
    );
    assert_eq!(
        scan.macros[3].location.position(),
        expected_position(source, "tw!(\"gap-2\"")
    );
    assert_eq!(
        scan.macros[4].location.position(),
        expected_position(source, "variants! {")
    );

    let first = scan.macros[0].view.as_ref().expect("view");
    let TemplateNode::Element(root) = &first.root else {
        panic!("root element");
    };
    assert_eq!(root.kind, ElementKind::Intrinsic { name: "div".into() });
    assert_eq!(
        root.location,
        expected_position(source, "div class=\"flex\"")
    );
    assert!(matches!(&root.attributes[0], AttributeModel::StaticClass(value) if value == "flex"));

    let classes = scan.macros[4].class.as_ref().expect("variants");
    assert_eq!(classes.kind, ClassMacroKind::Variants);
    let keys: Vec<(&str, &str)> = classes
        .literals
        .iter()
        .map(|literal| (literal.key.as_str(), literal.value.as_str()))
        .collect();
    assert_eq!(
        keys,
        vec![("ButtonStyle.base", "flex"), ("ButtonStyle.size.sm", "h-8")]
    );
}

#[test]
fn scan_uses_character_columns_with_umlauts_and_crlf() {
    let source = "fn app() {\r\n    /*πππ*/ let x = view! {\r\n        /*ñ*/ <div class=\"flex\">\"AπBπC\"</div>\r\n    };\r\n}\r\n";
    let scan = scan_file("src/umlaut.rs", source).expect("scan");
    assert_eq!(scan.macros.len(), 1);
    assert_eq!(
        scan.macros[0].location.position(),
        expected_position(source, "view! {")
    );
    let view = scan.macros[0].view.as_ref().expect("view");
    let TemplateNode::Element(root) = &view.root else {
        panic!("root element");
    };
    assert_eq!(
        root.location,
        expected_position(source, "div class=\"flex\"")
    );
    let line = source.split('\n').nth(2).expect("third line");
    let byte = line.find("div class").expect("div");
    let chars = line[..byte].chars().count() as u32;
    let bytes = byte as u32;
    assert!(
        chars < bytes,
        "the test source must contain multi-byte characters"
    );
    assert_eq!(root.location.column, chars + 1);
    assert_eq!(root.location.line, 3);
    let TemplateNode::Text(text) = &root.children[0] else {
        panic!("text");
    };
    assert_eq!(text, "AπBπC");
}

#[test]
fn scan_finds_nested_and_embedded_macros() {
    let source = r#"
use rui::prelude::*;

#[component]
pub fn Card() -> impl View {
    let handler = |_| {};
    let items = vec![1, 2];
    view! {
        <div class={tw!("flex gap-2")} on:press=handler>
            <For each={items} key=|item| *item>
                <Show when={true} fallback={view! { <span>"empty"</span> }}>
                    {view! { <Button label={format!("a")}>"Go"</Button> }}
                </Show>
            </For>
            {outer!(tw!("p-4"), variants! { Style { base: "m-1" } })}
            <>
                <span class={if true { tw!("text-sm") } else { tw!("text-xs") }} />
            </>
        </div>
    }
}
"#;
    let scan = scan_file("src/card.rs", source).expect("scan");
    let kinds: Vec<MacroKind> = scan.macros.iter().map(|site| site.kind).collect();
    let view_count = kinds
        .iter()
        .filter(|kind| **kind == MacroKind::View)
        .count();
    let tw_count = kinds.iter().filter(|kind| **kind == MacroKind::Tw).count();
    let variants_count = kinds
        .iter()
        .filter(|kind| **kind == MacroKind::Variants)
        .count();
    assert_eq!(view_count, 3, "{kinds:?}");
    assert_eq!(tw_count, 4, "{kinds:?}");
    assert_eq!(variants_count, 1, "{kinds:?}");
    assert_eq!(scan.macros[0].kind, MacroKind::View);
    assert_eq!(
        scan.macros[0].location.position(),
        expected_position(source, "view! {")
    );
    let positions: Vec<(u32, u32)> = scan
        .macros
        .iter()
        .map(|site| (site.location.line, site.location.column))
        .collect();
    let mut sorted = positions.clone();
    sorted.sort();
    assert_eq!(positions, sorted, "sites are in source order");
}

#[test]
fn scan_ignores_macro_names_in_strings_comments_and_macro_rules_definitions() {
    let source = r#"
// view! { <div /> }
const TEXT: &str = "view! { <div /> }";
macro_rules! helper {
    () => { view! { <div class="flex" /> } };
}
fn app() {
    let _ = helper!();
    /* tw!("p-4") */
}
"#;
    let scan = scan_file("src/comment.rs", source).expect("scan");
    assert!(
        scan.macros.is_empty(),
        "unexpected sites: {:?}",
        scan.macros
    );
}

#[test]
fn scan_reports_view_and_class_syntax_errors_without_panicking() {
    let error = scan_file(
        "src/broken.rs",
        "fn app() { view! { <div class=\"flex\"> }; }",
    )
    .expect_err("unclosed view");
    assert!(error.message.contains("RUI3001"), "{}", error.message);
    assert!(error.location.is_some());

    let error = scan_file("src/broken.rs", "fn app() { let _ = tw!(flex); }").expect_err("bad tw");
    assert!(error.message.contains("RUI3001"), "{}", error.message);

    let error = scan_file(
        "src/broken.rs",
        "fn app() { let _ = variants! { ButtonStyle { base \"flex\" } }; }",
    )
    .expect_err("bad variants");
    assert!(error.message.contains("RUI3004"), "{}", error.message);
    assert!(error.message.contains("expected `:`"), "{}", error.message);

    let error = scan_file("src/broken.rs", "fn app(\n").expect_err("rust syntax");
    assert!(error.message.contains("syntax"), "{}", error.message);
    assert!(error.location.is_some());
}

#[test]
fn scan_does_not_validate_class_names_or_expressions() {
    let source = r#"
fn app(name: String) {
    let _ = tw!("not-a-real-class flx");
    let _ = view! { <div class="also-not-a-class" label={name} on:unknown=|_| {} /> };
}
"#;
    let scan = scan_file("src/loose.rs", source).expect("scan without theme");
    assert_eq!(scan.macros.len(), 2);
}

#[test]
fn duplicate_templates_keep_distinct_positions_after_line_shifts() {
    let base = "fn a() { view! { <div class=\"flex\" /> } }\nfn b() { view! { <div class=\"flex\" /> } }\n";
    let base_scan = scan_file("src/dup.rs", base).expect("scan");
    assert_eq!(base_scan.macros.len(), 2);
    assert_ne!(base_scan.macros[0].location, base_scan.macros[1].location);
    assert_eq!(base_scan.macros[0].location.line, 1);
    assert_eq!(base_scan.macros[1].location.line, 2);

    let shifted = "\n\nfn a() { view! { <div class=\"flex\" /> } }\nfn b() { view! { <div class=\"flex\" /> } }\n";
    let shifted_scan = scan_file("src/dup.rs", shifted).expect("scan");
    assert_eq!(shifted_scan.macros.len(), 2);
    assert_eq!(shifted_scan.macros[0].location.line, 3);
    assert_eq!(shifted_scan.macros[1].location.line, 4);
    assert_eq!(
        shifted_scan.macros[0].location.column,
        base_scan.macros[0].location.column
    );
    assert_eq!(
        shifted_scan.macros[1].location.column,
        base_scan.macros[1].location.column
    );

    // A diff against the baseline addresses the first template, never the shifted copy.
    let edited = "\n\nfn a() { view! { <div class=\"grid\" /> } }\nfn b() { view! { <div class=\"flex\" /> } }\n";
    let outcome = diff_source(base, edited);
    match outcome {
        DiffOutcome::Patches(patches) => {
            assert_eq!(patches.len(), 1);
            match &patches[0] {
                Patch::Class { target, old, new } => {
                    let TemplateNode::Element(base_root) =
                        &base_scan.macros[0].view.as_ref().unwrap().root
                    else {
                        panic!("root")
                    };
                    assert_eq!(*target, base_root.location);
                    assert_eq!(old.as_deref(), Some("flex"));
                    assert_eq!(new.as_deref(), Some("grid"));
                }
                other => panic!("unexpected patch: {other:?}"),
            }
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[test]
fn scan_exposes_model_for_fragments_text_and_anchors() {
    let source = "fn app() { let _ = view! { <>\"a\"<div>\"b\"</div></> }; }";
    let scan = scan_file("src/anchor.rs", source).expect("scan");
    let view = scan.macros[0].view.as_ref().expect("view");
    let TemplateNode::Fragment { children } = &view.root else {
        panic!("fragment root");
    };
    assert!(matches!(children[0], TemplateNode::Text(_)));
    let _ = rui_template::ParentAnchor::Template {
        baseline: view.location,
    };
}

#[test]
fn model_pattern_matching_is_available_to_callers() {
    let source = "fn app() { let _ = view! { <div class=\"flex\">{x}</div> }; }";
    let scan = scan_file("src/model.rs", source).expect("scan");
    let view = scan.macros[0].view.as_ref().expect("view");
    let TemplateNode::Element(root) = &view.root else {
        panic!("element");
    };
    assert!(matches!(root.children[0], TemplateNode::Expr(_)));
}
