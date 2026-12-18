#![cfg(feature = "source-scan")]

//! Tests against registry examples, truncated intermediate states, and performance.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use rui_template::{
    AttributeModel, DiffOutcome, ElementKind, MacroKind, Patch, TemplateNode, diff_source,
    scan_file,
};

fn registry_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../registry/items")
}

fn registry_files() -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(registry_dir()).expect("registry/items directory") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            files.push((name, path));
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    assert!(!files.is_empty(), "registry examples must exist");
    files
}

fn find_static_class(node: &TemplateNode) -> Option<(rui_template::SourcePosition, String)> {
    match node {
        TemplateNode::Element(element) => {
            if let Some(class) = element.attributes.iter().find_map(|attr| match attr {
                AttributeModel::StaticClass(value) => Some(value.clone()),
                _ => None,
            }) {
                return Some((element.location, class));
            }
            element.children.iter().find_map(find_static_class)
        }
        TemplateNode::Fragment { children } => children.iter().find_map(find_static_class),
        TemplateNode::For { children, .. } => children.iter().find_map(find_static_class),
        TemplateNode::Show { children, .. } => children.iter().find_map(find_static_class),
        TemplateNode::Text(_) | TemplateNode::Expr(_) => None,
    }
}

#[test]
fn registry_examples_scan_diff_and_patch_a_class_change() {
    let files = registry_files();
    assert!(files.len() >= 5, "expected all registry items: {files:?}");
    for (name, path) in files {
        let source = fs::read_to_string(&path).expect("read registry item");
        let file_name = format!("registry/items/{name}");
        let scan = scan_file(&file_name, &source).expect("registry item scans");
        assert_eq!(scan.file, file_name);
        assert!(!scan.macros.is_empty(), "{name} has no macros");
        assert!(
            scan.macros.iter().any(|site| site.kind == MacroKind::View),
            "{name} has no view! invocation"
        );

        assert_eq!(
            diff_source(&source, &source),
            DiffOutcome::Unchanged,
            "{name} compared with itself"
        );

        let formatted = format!(
            "// shifted header\n\n{}\n// trailing comment\n",
            source.replace("\r\n", "\n").replace('\n', "\r\n")
        );
        assert_eq!(
            diff_source(&source, &formatted),
            DiffOutcome::Unchanged,
            "{name} formatting/line shift/CRLF"
        );

        if let Some((location, old)) = scan
            .macros
            .iter()
            .find_map(|site| site.view.as_ref())
            .and_then(|view| find_static_class(&view.root))
        {
            let needle = format!("class=\"{old}\"");
            assert!(
                source.contains(&needle),
                "{name} class syntax not found: {needle}"
            );
            let replacement = format!("class=\"{old} p-1\"");
            let current = source.replacen(&needle, &replacement, 1);
            let patches = match diff_source(&source, &current) {
                DiffOutcome::Patches(patches) => patches,
                other => panic!("{name}: expected patches for class edit, got {other:?}"),
            };
            assert!(
                patches.iter().any(|patch| matches!(
                    patch,
                    Patch::Class { target, old: Some(old_value), new: Some(new_value) }
                        if *target == location
                            && old_value == &old
                            && new_value == &format!("{old} p-1")
                )),
                "{name}: class patch missing: {patches:?}"
            );
        } else {
            let (site, literal) = scan
                .macros
                .iter()
                .find_map(|site| {
                    let class = site.class.as_ref()?;
                    let literal = class.literals.first()?;
                    Some((site, literal))
                })
                .unwrap_or_else(|| panic!("{name} has no class or class literal to edit"));
            let needle = format!("\"{}\"", literal.value);
            assert!(
                source.contains(&needle),
                "{name} literal not found: {needle}"
            );
            let replacement = format!("\"{} p-1\"", literal.value);
            let current = source.replacen(&needle, &replacement, 1);
            let patches = match diff_source(&source, &current) {
                DiffOutcome::Patches(patches) => patches,
                other => panic!("{name}: expected patches for class text edit, got {other:?}"),
            };
            assert!(
                patches.iter().any(|patch| matches!(
                    patch,
                    Patch::ClassText { invocation, literal_index, key, old, new, .. }
                        if *invocation == site.location.position()
                            && *literal_index == literal.index
                            && key == &literal.key
                            && old == &literal.value
                            && new == &format!("{} p-1", literal.value)
                )),
                "{name}: class text patch missing: {patches:?}"
            );
        }
    }
}

#[test]
fn every_prefix_of_a_registry_example_and_a_unicode_crlf_sample_never_panics() {
    let button = fs::read_to_string(registry_dir().join("button.rs")).expect("button.rs");
    let sample = "fn app() {\r\n    /*ππ*/ view! { <div class=\"flex\">\"AπBπC\"</div> };\r\n    let _ = tw!(\"flex\");\r\n    const S: () = variants! { Style { base: \"flex\" } };\r\n}\r\n";
    for (name, source) in [
        ("registry/items/button.rs", button.as_str()),
        ("sample.rs", sample),
    ] {
        let mut ends: Vec<usize> = source.char_indices().map(|(index, _)| index).collect();
        ends.push(source.len());
        for end in ends {
            let prefix = &source[..end];
            let _ = scan_file(name, prefix);
            let _ = diff_source(source, prefix);
            let _ = diff_source(prefix, source);
        }
    }
}

fn large_source(rows: usize) -> String {
    let mut source = String::from(
        "use rui::prelude::*;\n\npub fn app() -> impl View {\n    view! {\n        <div class=\"flex flex-col gap-2\">\n",
    );
    for index in 0..rows {
        source.push_str(&format!(
            "            <div class=\"flex gap-2\" test_id=\"row-{index}\">\n                <span class=\"text-sm\">\"Row {index}\"</span>\n                <button class=\"rounded-md px-2 py-1\" label=\"Go {index}\">\"Go\"</button>\n            </div>\n"
        ));
    }
    source.push_str("        </div>\n    }\n}\n");
    source
}

#[test]
fn runtime_for_a_1000_line_file_is_reported_and_bounded() {
    let baseline = large_source(248);
    assert_eq!(baseline.lines().count(), 1000);
    let current = baseline.replacen("class=\"flex gap-2\"", "class=\"grid gap-2\"", 1);
    assert_ne!(baseline, current);
    let patches = match diff_source(&baseline, &current) {
        DiffOutcome::Patches(patches) => patches,
        other => panic!("expected one class patch, got {other:?}"),
    };
    assert_eq!(patches.len(), 1);
    assert!(matches!(patches[0], Patch::Class { .. }));

    let scan_iterations = 10;
    let scan_start = Instant::now();
    for _ in 0..scan_iterations {
        let scan = scan_file("large.rs", &baseline).expect("large scan");
        assert_eq!(scan.macros.len(), 1);
        let view = scan.macros[0].view.as_ref().expect("view");
        let TemplateNode::Element(root) = &view.root else {
            panic!("root element");
        };
        assert_eq!(root.kind, ElementKind::Intrinsic { name: "div".into() });
    }
    let scan_elapsed = scan_start.elapsed();

    let diff_iterations = 20;
    let diff_start = Instant::now();
    for _ in 0..diff_iterations {
        let outcome = diff_source(&baseline, &current);
        assert!(matches!(outcome, DiffOutcome::Patches(ref patches) if patches.len() == 1));
    }
    let diff_elapsed = diff_start.elapsed();

    let scan_average_ms = scan_elapsed.as_secs_f64() * 1000.0 / scan_iterations as f64;
    let diff_average_ms = diff_elapsed.as_secs_f64() * 1000.0 / diff_iterations as f64;
    eprintln!(
        "1000-line file (debug build): scan avg {scan_average_ms:.2} ms, diff_source avg {diff_average_ms:.2} ms"
    );
    // Generous sanity bound only: it catches pathological regressions (for
    // example a quadratic blowup) without flaking when the machine is under
    // load. The strict budget lives in the ignored test below.
    assert!(
        scan_average_ms < 10_000.0,
        "scan_file of a 1000-line file took {scan_average_ms:.2} ms on average"
    );
    assert!(
        diff_average_ms < 10_000.0,
        "diff_source of a 1000-line file took {diff_average_ms:.2} ms on average"
    );
}

/// Strict wall-clock budget for a 1000-line file. Ignored by default because
/// the bound flakes under load; run it explicitly on an idle machine with
/// `cargo test -p rui-template --test diff_examples -- --ignored`.
#[test]
#[ignore = "strict wall-clock budget, requires an idle machine"]
fn runtime_for_a_1000_line_file_stays_within_the_strict_budget() {
    let baseline = large_source(248);
    let current = baseline.replacen("class=\"flex gap-2\"", "class=\"grid gap-2\"", 1);

    let diff_iterations = 20;
    let diff_start = Instant::now();
    for _ in 0..diff_iterations {
        let outcome = diff_source(&baseline, &current);
        assert!(matches!(outcome, DiffOutcome::Patches(ref patches) if patches.len() == 1));
    }
    let diff_average_ms = diff_start.elapsed().as_secs_f64() * 1000.0 / diff_iterations as f64;
    eprintln!("1000-line file (debug build): diff_source avg {diff_average_ms:.2} ms");
    assert!(
        diff_average_ms < 500.0,
        "diff_source of a 1000-line file took {diff_average_ms:.2} ms on average"
    );
}
