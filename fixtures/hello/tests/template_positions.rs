//! Compares real file!/line!/column! values from a view! expansion with scan_file.

use rui::prelude::*;
use rui_template::{MacroKind, TemplateNode, scan_file};

include!("fixtures/positions_crlf.rs");

fn collect_scan_locations(node: &TemplateNode, out: &mut Vec<(String, u32, u32)>) {
    match node {
        TemplateNode::Element(element) => {
            out.push((
                "FIXTURE".to_string(),
                element.location.line,
                element.location.column,
            ));
            for child in &element.children {
                collect_scan_locations(child, out);
            }
        }
        TemplateNode::Fragment { children } => {
            for child in children {
                collect_scan_locations(child, out);
            }
        }
        TemplateNode::For { children, .. } => {
            for child in children {
                collect_scan_locations(child, out);
            }
        }
        TemplateNode::Show { children, .. } => {
            for child in children {
                collect_scan_locations(child, out);
            }
        }
        TemplateNode::Text(_) | TemplateNode::Expr(_) => {}
    }
}

#[test]
fn real_view_expansion_locations_match_scan_positions() {
    let source = include_str!("fixtures/positions_crlf.rs");
    assert!(source.contains("\r\n"), "fixture keeps CRLF line endings");

    let mut tree = UiTree::new();
    let root = tree.mount_view(crlf_view());
    assert!(tree.node(root).is_some());

    let mut actual: Vec<(String, u32, u32)> = tree
        .nodes()
        .filter_map(|node| node.source_location())
        .map(|location| (location.file.to_string(), location.line, location.column))
        .collect();
    actual.sort();
    assert_eq!(
        actual.len(),
        2,
        "two elements carry source locations: {actual:?}"
    );
    let actual_file = actual[0].0.clone();
    assert_eq!(actual[1].0, actual_file);

    // The caller chooses the file name; it must match file!() in the expansion.
    let caller_file = "fixtures/hello/tests/fixtures/positions_crlf.rs".to_string();
    assert_eq!(
        actual_file, caller_file,
        "file!() inside include! matches the fixture path"
    );
    let scan = scan_file(&caller_file, source).expect("fixture scans");
    let view = scan
        .macros
        .iter()
        .find(|site| site.kind == MacroKind::View)
        .and_then(|site| site.view.as_ref())
        .expect("view macro");
    let mut expected = Vec::new();
    collect_scan_locations(&view.root, &mut expected);
    for entry in &mut expected {
        entry.0 = caller_file.clone();
    }
    expected.sort();
    assert_eq!(
        actual, expected,
        "expanded file!/line!/column! must match scan_file (fixture {caller_file})"
    );

    // Independently check the character columns of the multi-byte characters
    // before the tags.
    let lines: Vec<&str> = source.split('\n').collect();
    let div_line = lines[3].trim_end_matches('\r');
    let span_line = lines[4].trim_end_matches('\r');
    assert_eq!(
        actual[0],
        (
            caller_file.clone(),
            4,
            div_line[..div_line.find("div ").expect("div")]
                .chars()
                .count() as u32
                + 1
        )
    );
    assert_eq!(
        actual[1],
        (
            caller_file,
            5,
            span_line[..span_line.find("span ").expect("span")]
                .chars()
                .count() as u32
                + 1
        )
    );
}
