#![cfg(feature = "source-scan")]

//! Tests for every patch kind, rebuild reason, and addressing rule.

use rui_template::{
    AttributeModel, ChildAddress, ChildList, ClassMacroKind, DiffOutcome, ElementKind,
    ElementModel, MacroKind, ParentAnchor, Patch, RebuildReason, SourcePosition, StaticAttr,
    StaticAttrValue, StaticChildSpec, StaticElementSpec, TemplateNode, diff_source, scan_file,
};

fn patches(base: &str, current: &str) -> Vec<Patch> {
    match diff_source(base, current) {
        DiffOutcome::Patches(patches) => patches,
        other => panic!("expected patches, got {other:?}"),
    }
}

fn rebuild(base: &str, current: &str) -> (RebuildReason, Vec<Patch>) {
    match diff_source(base, current) {
        DiffOutcome::RebuildRequired { reason, patches } => (reason, patches),
        other => panic!("expected rebuild, got {other:?}"),
    }
}

fn first_view(source: &str) -> rui_template::ViewTemplate {
    scan_file("test.rs", source)
        .expect("scan")
        .macros
        .into_iter()
        .find(|site| site.kind == MacroKind::View)
        .and_then(|site| site.view)
        .expect("view")
}

fn root_element(template: &rui_template::ViewTemplate) -> ElementModel {
    match &template.root {
        TemplateNode::Element(element) => element.clone(),
        other => panic!("expected element root, got {other:?}"),
    }
}

fn root_location(source: &str) -> SourcePosition {
    root_element(&first_view(source)).location
}

fn node_location(source: &str, path: &[usize]) -> SourcePosition {
    let view = first_view(source);
    let mut node = &view.root;
    for index in path {
        node = match node {
            TemplateNode::Element(element) => &element.children[*index],
            TemplateNode::Fragment { children } => &children[*index],
            TemplateNode::For { children, .. } => &children[*index],
            TemplateNode::Show { children, .. } => &children[*index],
            other => panic!("cannot descend into {other:?}"),
        };
    }
    match node {
        TemplateNode::Element(element) => element.location,
        TemplateNode::Expr(expr) => expr.location,
        other => panic!("node has no element location: {other:?}"),
    }
}

#[test]
fn formatting_comments_line_shifts_and_crlf_are_unchanged() {
    let base = "fn app() {\n    view! {\n        <div class=\"flex\">\n            \"Hi\"\n        </div>\n    };\n}\n";
    let formatted = "// header\n\nfn app() {\n\n    view! {\n        /* inside */\n        <div\n            class = \"flex\"\n        >\n            \"Hi\"\n        </div>\n    };\n}\n";
    assert_eq!(diff_source(base, formatted), DiffOutcome::Unchanged);
    let crlf = formatted.replace('\n', "\r\n");
    assert_eq!(diff_source(base, &crlf), DiffOutcome::Unchanged);
    assert_eq!(diff_source(&crlf, base), DiffOutcome::Unchanged);
}

#[test]
fn undo_restores_the_original_state() {
    let base = "fn app() { view! { <div class=\"flex\">\"Hi\"</div> }; }";
    let edited = "fn app() { view! { <div class=\"grid\">\"Bye\"</div> }; }";
    let patches = patches(base, edited);
    assert_eq!(patches.len(), 2);
    // Compared against the build baseline, reverting produces no changes.
    let reverted = base.to_string();
    assert_eq!(diff_source(base, &reverted), DiffOutcome::Unchanged);
}

#[test]
fn class_literal_changed_added_and_removed_on_elements() {
    let base = "fn app() { view! { <div class=\"flex\" /> }; }";
    let target = root_location(base);
    let changed = patches(base, "fn app() { view! { <div class=\"grid\" /> }; }");
    assert_eq!(
        changed,
        vec![Patch::Class {
            target,
            old: Some("flex".into()),
            new: Some("grid".into()),
        }]
    );

    let added = patches(
        "fn app() { view! { <div /> }; }",
        "fn app() { view! { <div class=\"flex\" /> }; }",
    );
    assert_eq!(
        added,
        vec![Patch::Class {
            target: root_location("fn app() { view! { <div /> }; }"),
            old: None,
            new: Some("flex".into()),
        }]
    );

    let removed = patches(base, "fn app() { view! { <div /> }; }");
    assert_eq!(
        removed,
        vec![Patch::Class {
            target,
            old: Some("flex".into()),
            new: None,
        }]
    );
}

#[test]
fn class_literal_and_conditional_class_on_components() {
    let base =
        "fn app() { view! { <Button class=\"flex\" class:on=a label=\"A\">\"Go\"</Button> }; }";
    let target = root_location(base);
    let current = "fn app() { view! { <Button class=\"grid\" class:selected=a label=\"A\">\"Go\"</Button> }; }";
    let result = patches(base, current);
    assert_eq!(
        result,
        vec![
            Patch::Class {
                target,
                old: Some("flex".into()),
                new: Some("grid".into()),
            },
            Patch::ConditionalClass {
                target,
                condition: "a".into(),
                old: "on".into(),
                new: "selected".into(),
            },
        ]
    );

    let added = patches(
        "fn app() { view! { <Button>\"Go\"</Button> }; }",
        "fn app() { view! { <Button class=\"flex\">\"Go\"</Button> }; }",
    );
    assert_eq!(
        added,
        vec![Patch::Class {
            target: root_location("fn app() { view! { <Button>\"Go\"</Button> }; }"),
            old: None,
            new: Some("flex".into()),
        }]
    );
}

#[test]
fn component_props_other_than_class_require_rebuild_but_class_patch_survives() {
    let base = "fn app() { view! { <Button class=\"flex\" label=\"A\">\"Go\"</Button> }; }";
    let current = "fn app() { view! { <Button class=\"grid\" label=\"B\">\"Go\"</Button> }; }";
    let (reason, patches) = rebuild(base, current);
    assert!(
        reason.message.contains("component prop 'label' changed"),
        "{}",
        reason.message
    );
    assert_eq!(
        patches,
        vec![Patch::Class {
            target: root_location(base),
            old: Some("flex".into()),
            new: Some("grid".into()),
        }]
    );

    let (reason, patches) = rebuild(
        "fn app() { view! { <Button label=\"A\">\"Go\"</Button> }; }",
        "fn app() { view! { <Button>\"Go\"</Button> }; }",
    );
    assert!(
        reason.message.contains("component props added or removed"),
        "{}",
        reason.message
    );
    assert!(patches.is_empty());

    let (reason, _) = rebuild(
        "fn app() { view! { <Button on:press=on_a>\"Go\"</Button> }; }",
        "fn app() { view! { <Button on:press=on_b>\"Go\"</Button> }; }",
    );
    assert!(
        reason.message.contains("component event handler changed"),
        "{}",
        reason.message
    );
}

#[test]
fn conditional_class_renames_and_rebuild_cases() {
    let base = "fn app(a: bool, b: bool) { view! { <div class=\"flex\" class:active=a /> }; }";
    let target = root_location(base);
    let current = "fn app(a: bool, b: bool) { view! { <div class=\"flex\" class:selected=a /> }; }";
    assert_eq!(
        patches(base, current),
        vec![Patch::ConditionalClass {
            target,
            condition: "a".into(),
            old: "active".into(),
            new: "selected".into(),
        }]
    );

    let (reason, _) = rebuild(
        base,
        "fn app(a: bool, b: bool) { view! { <div class=\"flex\" class:selected=b /> }; }",
    );
    assert!(
        reason
            .message
            .contains("conditional class condition changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(a: bool) { view! { <div class:active=a /> }; }",
        "fn app(a: bool) { view! { <div class:active=a class:hover=a /> }; }",
    );
    assert!(
        reason
            .message
            .contains("conditional class entries added or removed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(a: bool) { view! { <div class:active=a class:hover=a /> }; }",
        "fn app(a: bool) { view! { <div class:hover=a class:active=a /> }; }",
    );
    assert!(
        reason
            .message
            .contains("duplicate conditional class entries changed"),
        "{}",
        reason.message
    );
}

#[test]
fn text_changes_are_addressed_by_parent_and_child_index() {
    let base = "fn app() { view! { <div><span>\"A\"</span>\"B\"</div> }; }";
    let target = root_location(base);
    let current = "fn app() { view! { <div><span>\"A\"</span>\"C\"</div> }; }";
    assert_eq!(
        patches(base, current),
        vec![Patch::Text {
            target: ChildAddress {
                parent: ChildList {
                    anchor: ParentAnchor::Element { baseline: target },
                    path: Vec::new(),
                },
                child_index: 1,
            },
            old: Some("B".into()),
            new: Some("C".into()),
        }]
    );

    let added = patches(
        "fn app() { view! { <div><span /></div> }; }",
        "fn app() { view! { <div><span />\"Hi\"</div> }; }",
    );
    assert_eq!(
        added,
        vec![Patch::Text {
            target: ChildAddress {
                parent: ChildList {
                    anchor: ParentAnchor::Element {
                        baseline: root_location("fn app() { view! { <div><span /></div> }; }"),
                    },
                    path: Vec::new(),
                },
                child_index: 1,
            },
            old: None,
            new: Some("Hi".into()),
        }]
    );

    let removed = patches(
        "fn app() { view! { <div><span />\"Hi\"</div> }; }",
        "fn app() { view! { <div><span /></div> }; }",
    );
    assert_eq!(
        removed,
        vec![Patch::Text {
            target: ChildAddress {
                parent: ChildList {
                    anchor: ParentAnchor::Element {
                        baseline: root_location(
                            "fn app() { view! { <div><span />\"Hi\"</div> }; }"
                        ),
                    },
                    path: Vec::new(),
                },
                child_index: 1,
            },
            old: Some("Hi".into()),
            new: None,
        }]
    );
}

#[test]
fn text_root_fragment_and_transparent_container_rules() {
    let root_base = "fn app() { view! { \"A\" }; }";
    let view_location = first_view(root_base).location;
    assert_eq!(
        patches(root_base, "fn app() { view! { \"B\" }; }"),
        vec![Patch::Text {
            target: ChildAddress {
                parent: ChildList {
                    anchor: ParentAnchor::Template {
                        baseline: view_location
                    },
                    path: Vec::new(),
                },
                child_index: 0,
            },
            old: Some("A".into()),
            new: Some("B".into()),
        }]
    );

    let fragment_base = "fn app() { view! { <>\"A\"<span />\"B\"</> }; }";
    let fragment_location = first_view(fragment_base).location;
    let fragment_patches = patches(
        fragment_base,
        "fn app() { view! { <>\"A2\"<span />\"B2\"</> }; }",
    );
    assert_eq!(fragment_patches.len(), 2);
    assert!(matches!(
        &fragment_patches[0],
        Patch::Text { target, .. } if target.parent.anchor == ParentAnchor::Template { baseline: fragment_location }
            && target.parent.path.is_empty() && target.child_index == 0
    ));
    assert!(matches!(
        &fragment_patches[1],
        Patch::Text { target, .. } if target.child_index == 2
    ));

    let nested_base = "fn app() { view! { <div><span /><>\"A\"</></div> }; }";
    let nested_patches = patches(
        nested_base,
        "fn app() { view! { <div><span /><>\"B\"</></div> }; }",
    );
    match &nested_patches[0] {
        Patch::Text { target, .. } => {
            assert_eq!(
                target.parent,
                ChildList {
                    anchor: ParentAnchor::Element {
                        baseline: root_location(nested_base)
                    },
                    path: vec![1],
                }
            );
            assert_eq!(target.child_index, 0);
        }
        other => panic!("unexpected patch: {other:?}"),
    }

    let for_base = "fn app(items: Vec<i32>) { view! { <For each=items>\"A\"</For> }; }";
    let for_location = first_view(for_base).location;
    let for_patches = patches(
        for_base,
        "fn app(items: Vec<i32>) { view! { <For each=items>\"B\"</For> }; }",
    );
    assertion_parent_anchor(
        &for_patches,
        ParentAnchor::Template {
            baseline: for_location,
        },
        &[0],
    );

    let show_base = "fn app(open: bool) { view! { <Show when=open>\"A\"</Show> }; }";
    let show_location = first_view(show_base).location;
    let show_patches = patches(
        show_base,
        "fn app(open: bool) { view! { <Show when=open>\"B\"</Show> }; }",
    );
    assertion_parent_anchor(
        &show_patches,
        ParentAnchor::Template {
            baseline: show_location,
        },
        &[0],
    );
}

fn assertion_parent_anchor(patches: &[Patch], anchor: ParentAnchor, path: &[u32]) {
    match &patches[0] {
        Patch::Text { target, .. } => {
            assert_eq!(target.parent.anchor, anchor);
            assert_eq!(target.parent.path, path);
            assert_eq!(target.child_index, 0);
        }
        other => panic!("unexpected patch: {other:?}"),
    }
}

#[test]
fn static_attributes_change_add_and_remove() {
    let base = "fn app() { view! { <div label=\"A\" data-x=1 disabled /> }; }";
    let target = root_location(base);
    let current = "fn app() { view! { <div label=\"B\" data-x=2 /> }; }";
    let result = patches(base, current);
    assert_eq!(
        result,
        vec![
            Patch::Attribute {
                target,
                name: "label".into(),
                old: Some(StaticAttrValue::String("A".into())),
                new: Some(StaticAttrValue::String("B".into())),
            },
            Patch::Attribute {
                target,
                name: "data-x".into(),
                old: Some(StaticAttrValue::Number("1".into())),
                new: Some(StaticAttrValue::Number("2".into())),
            },
            Patch::Attribute {
                target,
                name: "disabled".into(),
                old: Some(StaticAttrValue::Bool(true)),
                new: None,
            },
        ]
    );

    let added = patches(
        "fn app() { view! { <div /> }; }",
        "fn app() { view! { <div test-id=\"ok\" role=\"button\" label=\"Go\" /> }; }",
    );
    assert_eq!(
        added,
        vec![
            Patch::Attribute {
                target: root_location("fn app() { view! { <div /> }; }"),
                name: "test_id".into(),
                old: None,
                new: Some(StaticAttrValue::String("ok".into())),
            },
            Patch::Attribute {
                target: root_location("fn app() { view! { <div /> }; }"),
                name: "role".into(),
                old: None,
                new: Some(StaticAttrValue::String("button".into())),
            },
            Patch::Attribute {
                target: root_location("fn app() { view! { <div /> }; }"),
                name: "label".into(),
                old: None,
                new: Some(StaticAttrValue::String("Go".into())),
            },
        ]
    );
}

#[test]
fn dynamic_attributes_handlers_and_expressions_require_rebuild() {
    let (reason, _) = rebuild(
        "fn app(name: String) { view! { <div label=\"A\" /> }; }",
        "fn app(name: String) { view! { <div label={name} /> }; }",
    );
    assert!(
        reason.message.contains("attribute 'label' became dynamic"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(name: String) { view! { <div label={name} /> }; }",
        "fn app(name: String) { view! { <div label=\"A\" /> }; }",
    );
    assert!(
        reason.message.contains("attribute 'label' became static"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <button on:press=on_a /> }; }",
        "fn app() { view! { <button on:press=on_b /> }; }",
    );
    assert!(
        reason.message.contains("event handler changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <button /> }; }",
        "fn app() { view! { <button on:press=on_a /> }; }",
    );
    assert!(
        reason
            .message
            .contains("dynamic attributes or handlers added or removed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <div>{count}</div> }; }",
        "fn app() { view! { <div>{other}</div> }; }",
    );
    assert!(
        reason.message.contains("expression changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <div class={a} /> }; }",
        "fn app() { view! { <div class={b} /> }; }",
    );
    assert!(
        reason.message.contains("class expression changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <div role /> }; }",
        "fn app() { view! { <div role=\"button\" /> }; }",
    );
    assert!(
        reason
            .message
            .contains("attribute is missing a required value"),
        "{}",
        reason.message
    );
}

#[test]
fn static_subtrees_insert_remove_and_change_tag() {
    let base = "fn app() { view! { <div><span class=\"flex\">\"a\"</span></div> }; }";
    let target = root_location(base);
    let current = "fn app() { view! { <div><span class=\"flex\">\"a\"</span><b class=\"grid\" data-z=\"1\">\"b\"<em>\"c\"</em></b></div> }; }";
    let inserted = patches(base, current);
    assert_eq!(
        inserted,
        vec![Patch::InsertSubtree {
            parent: ChildList {
                anchor: ParentAnchor::Element { baseline: target },
                path: Vec::new(),
            },
            index: 1,
            subtree: StaticElementSpec {
                tag: "b".into(),
                class: Some("grid".into()),
                attributes: vec![StaticAttr {
                    name: "data-z".into(),
                    value: StaticAttrValue::String("1".into()),
                }],
                children: vec![
                    StaticChildSpec::Text("b".into()),
                    StaticChildSpec::Element(StaticElementSpec {
                        tag: "em".into(),
                        class: None,
                        attributes: Vec::new(),
                        children: vec![StaticChildSpec::Text("c".into())],
                    }),
                ],
            },
        }]
    );

    let removed = patches(current, base);
    assert_eq!(
        removed,
        vec![Patch::RemoveSubtree {
            target: ChildAddress {
                parent: ChildList {
                    anchor: ParentAnchor::Element {
                        baseline: root_location(current),
                    },
                    path: Vec::new(),
                },
                child_index: 1,
            },
            baseline: node_location(current, &[1]),
        }]
    );

    let tag_swap = patches(
        "fn app() { view! { <div><b>\"x\"</b></div> }; }",
        "fn app() { view! { <div><i>\"x\"</i></div> }; }",
    );
    assert_eq!(tag_swap.len(), 2);
    assert!(matches!(tag_swap[0], Patch::RemoveSubtree { .. }));
    assert!(matches!(&tag_swap[1], Patch::InsertSubtree { subtree, .. } if subtree.tag == "i"));
}

#[test]
fn modified_static_subtree_uses_value_patches_instead_of_replacement() {
    let base = "fn app() { view! { <div><span class=\"flex\" label=\"A\">\"old\"</span></div> }; }";
    let target = node_location(base, &[0]);
    let current =
        "fn app() { view! { <div><span class=\"grid\" label=\"B\">\"new\"</span></div> }; }";
    let result = patches(base, current);
    assert_eq!(
        result,
        vec![
            Patch::Class {
                target,
                old: Some("flex".into()),
                new: Some("grid".into()),
            },
            Patch::Attribute {
                target,
                name: "label".into(),
                old: Some(StaticAttrValue::String("A".into())),
                new: Some(StaticAttrValue::String("B".into())),
            },
            Patch::Text {
                target: ChildAddress {
                    parent: ChildList {
                        anchor: ParentAnchor::Element { baseline: target },
                        path: Vec::new(),
                    },
                    child_index: 0,
                },
                old: Some("old".into()),
                new: Some("new".into()),
            },
        ]
    );
}

#[test]
fn static_children_reorder_with_moves_including_across_text_and_anchors() {
    let base = "fn app() { view! { <div><b />\"t\"<i /></div> }; }";
    let outer = root_location(base);
    let i_location = node_location(base, &[2]);
    let moved = patches(base, "fn app() { view! { <div><i /><b />\"t\"</div> }; }");
    assert_eq!(
        moved,
        vec![Patch::MoveSubtree {
            parent: ChildList {
                anchor: ParentAnchor::Element { baseline: outer },
                path: Vec::new(),
            },
            baseline: i_location,
            from_index: 2,
            to_index: 0,
        }]
    );

    let across_base = "fn app(x: i32) { view! { <div><b />\"X\"{x}</div> }; }";
    let across_target = "fn app(x: i32) { view! { <div>\"X\"{x}<b /></div> }; }";
    let b_location = node_location(across_base, &[0]);
    let across = patches(across_base, across_target);
    assert_eq!(
        across,
        vec![
            Patch::MoveSubtree {
                parent: ChildList {
                    anchor: ParentAnchor::Element {
                        baseline: root_location(across_base)
                    },
                    path: Vec::new(),
                },
                baseline: b_location,
                from_index: 0,
                to_index: 1,
            },
            Patch::MoveSubtree {
                parent: ChildList {
                    anchor: ParentAnchor::Element {
                        baseline: root_location(across_base)
                    },
                    path: Vec::new(),
                },
                baseline: b_location,
                from_index: 1,
                to_index: 2,
            },
        ]
    );

    let nested_base = "fn app() { view! { <div><p><b /><i /></p></div> }; }";
    let p_location = node_location(nested_base, &[0]);
    let nested = patches(
        nested_base,
        "fn app() { view! { <div><p><i /><b /></p></div> }; }",
    );
    assert_eq!(
        nested,
        vec![Patch::MoveSubtree {
            parent: ChildList {
                anchor: ParentAnchor::Element {
                    baseline: p_location
                },
                path: Vec::new(),
            },
            baseline: node_location(nested_base, &[0, 1]),
            from_index: 1,
            to_index: 0,
        }]
    );
}

#[test]
fn adding_or_removing_dynamic_children_requires_rebuild() {
    let (reason, _) = rebuild(
        "fn app(open: bool) { view! { <div>{x}</div> }; }",
        "fn app(open: bool) { view! { <div>{x}<Component /></div> }; }",
    );
    assert!(
        reason
            .message
            .contains("dynamic elements, components, fragments, For/Show, or expressions"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <div><span /></div> }; }",
        "fn app() { view! { <div><span /><Component /></div> }; }",
    );
    assert!(
        reason
            .message
            .contains("dynamic elements, components, fragments, For/Show, or expressions"),
        "{}",
        reason.message
    );
}

#[test]
fn tw_and_variants_literal_changes_and_structure_changes() {
    let tw_base = "fn app() { let _ = tw!(\"flex p-4\", \"gap-2\"); }";
    let tw_invocation = scan_file("test.rs", tw_base).unwrap().macros[0]
        .location
        .position();
    let tw_patches = patches(
        tw_base,
        "fn app() { let _ = tw!(\"grid p-4\", \"gap-2\"); }",
    );
    assert_eq!(
        tw_patches,
        vec![Patch::ClassText {
            kind: ClassMacroKind::Tw,
            invocation: tw_invocation,
            literal_index: 0,
            key: "arg0".into(),
            old: "flex p-4".into(),
            new: "grid p-4".into(),
        }]
    );

    let (reason, _) = rebuild(
        tw_base,
        "fn app() { let _ = tw!(\"grid p-4\", \"gap-2\", \"m-1\"); }",
    );
    assert!(
        reason.message.contains("structure of tw! changed"),
        "{}",
        reason.message
    );
    assert_eq!(
        diff_source(
            tw_base,
            "fn app() { let _ = tw!( \"flex p-4\" /* c */, \"gap-2\" ); }"
        ),
        DiffOutcome::Unchanged
    );

    let variants_base =
        "const S: () = variants! { Style { base: \"flex\", size: { sm: \"h-8\", md: \"h-9\" } } };";
    let variants_invocation = scan_file("test.rs", variants_base).unwrap().macros[0]
        .location
        .position();
    let variants_current = "const S: () = variants! { Style { base: \"grid\", size: { sm: \"h-10\", md: \"h-9\" } } };";
    assert_eq!(
        patches(variants_base, variants_current),
        vec![
            Patch::ClassText {
                kind: ClassMacroKind::Variants,
                invocation: variants_invocation,
                literal_index: 0,
                key: "Style.base".into(),
                old: "flex".into(),
                new: "grid".into(),
            },
            Patch::ClassText {
                kind: ClassMacroKind::Variants,
                invocation: variants_invocation,
                literal_index: 1,
                key: "Style.size.sm".into(),
                old: "h-8".into(),
                new: "h-10".into(),
            },
        ]
    );

    let (reason, _) = rebuild(
        variants_base,
        "const S: () = variants! { Style { base: \"flex\", size: { sm: \"h-8\", md: \"h-9\", lg: \"h-10\" } } };",
    );
    assert!(
        reason.message.contains("structure of variants! changed"),
        "{}",
        reason.message
    );
}

#[test]
fn nested_class_macro_changes_patch_without_rebuilding_outer_template() {
    let base = "fn app() { view! { <div class={tw!(\"flex\")} /> }; }";
    let current = "fn app() { view! { <div class={tw!(\"grid\")} /> }; }";
    let tw_invocation = scan_file("test.rs", base)
        .unwrap()
        .macros
        .iter()
        .find(|site| site.kind == MacroKind::Tw)
        .unwrap()
        .location
        .position();
    assert_eq!(
        patches(base, current),
        vec![Patch::ClassText {
            kind: ClassMacroKind::Tw,
            invocation: tw_invocation,
            literal_index: 0,
            key: "arg0".into(),
            old: "flex".into(),
            new: "grid".into(),
        }]
    );
}

#[test]
fn nested_view_templates_diff_against_their_own_baseline_positions() {
    let base = "fn app() { view! { <div class=\"flex\">{view! { <span class=\"text-sm\">\"A\"</span> }}</div> }; }";
    let current = "fn app() { view! { <div class=\"flex\">{view! { <span class=\"text-lg\">\"A\"</span> }}</div> }; }";
    let span_location = {
        let scan = scan_file("test.rs", base).unwrap();
        let inner = scan
            .macros
            .iter()
            .filter(|site| site.kind == MacroKind::View)
            .nth(1)
            .expect("inner view");
        match &inner.view.as_ref().unwrap().root {
            TemplateNode::Element(element) => element.location,
            other => panic!("unexpected root: {other:?}"),
        }
    };
    assert_eq!(
        patches(base, current),
        vec![Patch::Class {
            target: span_location,
            old: Some("text-sm".into()),
            new: Some("text-lg".into()),
        }]
    );

    let fragment_base = "fn app() { view! { <div>{view! { <>\"A\"</> }}</div> }; }";
    let inner_location = {
        let scan = scan_file("test.rs", fragment_base).unwrap();
        scan.macros
            .iter()
            .filter(|site| site.kind == MacroKind::View)
            .nth(1)
            .unwrap()
            .location
            .position()
    };
    let fragment_patches = patches(
        fragment_base,
        "fn app() { view! { <div>{view! { <>\"B\"</> }}</div> }; }",
    );
    match &fragment_patches[0] {
        Patch::Text { target, old, new } => {
            assert_eq!(
                target.parent.anchor,
                ParentAnchor::Template {
                    baseline: inner_location
                }
            );
            assert_eq!(old.as_deref(), Some("A"));
            assert_eq!(new.as_deref(), Some("B"));
        }
        other => panic!("unexpected patch: {other:?}"),
    }
}

#[test]
fn code_outside_templates_and_template_sequence_changes_require_rebuild() {
    let base = "fn app() { let x = 1; view! { <div class=\"flex\" /> }; }";
    let current = "fn app() { let x = 2; view! { <div class=\"grid\" /> }; }";
    let (reason, patches) = rebuild(base, current);
    assert!(
        reason
            .message
            .contains("Rust code outside templates changed near token '2'"),
        "{}",
        reason.message
    );
    assert_eq!(reason.location, SourcePosition::new(1, 20));
    assert_eq!(
        patches,
        vec![Patch::Class {
            target: root_location(base),
            old: Some("flex".into()),
            new: Some("grid".into()),
        }]
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <div /> }; }",
        "fn app() { view! { <div /> }; view! { <span /> }; }",
    );
    assert!(
        reason
            .message
            .contains("the sequence of view!, tw!, or variants! invocations changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { \"a\" }; }",
        "fn app() { view! { <div /> }; }",
    );
    assert!(
        reason.message.contains("template root changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app() { view! { <div>{x}</div> }; }",
        "fn app() { view! { <section>{x}</section> }; }",
    );
    assert!(
        reason.message.contains("element or component tag changed"),
        "{}",
        reason.message
    );
}

#[test]
fn for_and_show_header_changes_require_rebuild() {
    let (reason, _) = rebuild(
        "fn app(items: Vec<i32>, other: Vec<i32>) { view! { <For each=items><div /></For> }; }",
        "fn app(items: Vec<i32>, other: Vec<i32>) { view! { <For each=other><div /></For> }; }",
    );
    assert!(
        reason.message.contains("For each expression changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(items: Vec<i32>) { view! { <For each=items><div /></For> }; }",
        "fn app(items: Vec<i32>) { view! { <For each=items key=|item| item.id><div /></For> }; }",
    );
    assert!(
        reason.message.contains("For key expression added"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(items: Vec<i32>) { view! { <For each=items key=|item| item.id><div /></For> }; }",
        "fn app(items: Vec<i32>) { view! { <For each=items><div /></For> }; }",
    );
    assert!(
        reason.message.contains("For key expression removed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(items: Vec<i32>) { view! { <For each=items children=|item| view! { <div /> } /> }; }",
        "fn app(items: Vec<i32>) { view! { <For each=items><div /></For> }; }",
    );
    assert!(
        reason.message.contains("For children closure removed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(open: bool, other: bool) { view! { <Show when=open><div /></Show> }; }",
        "fn app(open: bool, other: bool) { view! { <Show when=other><div /></Show> }; }",
    );
    assert!(
        reason.message.contains("Show when expression changed"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(open: bool) { view! { <Show when=open><div /></Show> }; }",
        "fn app(open: bool) { view! { <Show when=open fallback=\"x\"><div /></Show> }; }",
    );
    assert!(
        reason.message.contains("Show fallback added"),
        "{}",
        reason.message
    );

    let (reason, _) = rebuild(
        "fn app(open: bool) { view! { <Show when=open fallback=\"x\"><div /></Show> }; }",
        "fn app(open: bool) { view! { <Show when=open><div /></Show> }; }",
    );
    assert!(
        reason.message.contains("Show fallback removed"),
        "{}",
        reason.message
    );
}

#[test]
fn syntax_errors_yield_their_own_outcome() {
    let base = "fn app() { view! { <div /> }; }";
    let error = diff_source(base, "fn app() { view! { <div> }; }");
    match error {
        DiffOutcome::SyntaxError(error) => {
            assert!(error.message.contains("RUI3001"), "{}", error.message);
            assert!(error.location.is_some());
        }
        other => panic!("expected syntax error, got {other:?}"),
    }
    assert!(matches!(
        diff_source(base, "fn app( {"),
        DiffOutcome::SyntaxError(_)
    ));
    assert!(matches!(
        diff_source("fn app( {", base),
        DiffOutcome::SyntaxError(_)
    ));
    assert!(matches!(
        diff_source(base, "fn app() { let _ = tw!(flex); }"),
        DiffOutcome::SyntaxError(_)
    ));
    assert!(matches!(
        diff_source(base, "fn app() { let _ = variants! { S { base \"x\" } }; }"),
        DiffOutcome::SyntaxError(_)
    ));
}

#[test]
fn unicode_and_crlf_baseline_positions_stay_stable() {
    let base = "fn app() {\r\n    /*ππ*/ view! { <div class=\"flex\">\"AπBπC\"</div> };\r\n}\r\n";
    let current =
        "// comment\nfn app() {\n    /*ππ*/ view! { <div class=\"grid\">\"AπBπC\"</div> };\n}\n";
    let target = root_location(base);
    let line = base.split('\n').nth(1).unwrap();
    let byte = line.find("div class").unwrap();
    assert_eq!(
        target,
        SourcePosition::new(2, line[..byte].chars().count() as u32 + 1)
    );
    assert_eq!(
        patches(base, current),
        vec![Patch::Class {
            target,
            old: Some("flex".into()),
            new: Some("grid".into()),
        }]
    );

    let text_current =
        "fn app() {\r\n    /*ππ*/ view! { <div class=\"flex\">\"AπBπC!\"</div> };\r\n}\r\n";
    let text_patches = patches(base, text_current);
    assert!(
        matches!(&text_patches[0], Patch::Text { old: Some(old), new: Some(new), .. } if old == "AπBπC" && new == "AπBπC!")
    );
}

#[test]
fn model_attribute_variants_are_public_and_normalized() {
    let source = "fn app() { view! { <div test-id=\"x\" class:on=a /> }; }";
    let element = root_element(&first_view(source));
    assert_eq!(element.kind, ElementKind::Intrinsic { name: "div".into() });
    assert!(
        matches!(&element.attributes[0], AttributeModel::Static { name, .. } if name == "test_id")
    );
    let _ = (ElementKind::Component { name: "C".into() }, MacroKind::Tw);
}
