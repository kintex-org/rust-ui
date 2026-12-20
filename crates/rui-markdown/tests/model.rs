//! Source-to-model tables for every construct.

use rui_markdown::{Alignment, Block, Inline, ListItem, MarkdownStream, Table, TaskItem};

fn parse(source: &str) -> Vec<Block> {
    let mut stream = MarkdownStream::new();
    stream.set_source(source);
    stream.finish();
    stream
        .blocks()
        .iter()
        .map(|block| block.block.clone())
        .collect()
}

fn text(value: &str) -> Inline {
    Inline::Text(value.to_string())
}

fn paragraph(inlines: Vec<Inline>) -> Block {
    Block::Paragraph { inlines }
}

#[test]
fn headings_and_setext() {
    assert_eq!(
        parse("# One\n## Two\n###### Six\n"),
        vec![
            Block::Heading {
                level: 1,
                inlines: vec![text("One")],
            },
            Block::Heading {
                level: 2,
                inlines: vec![text("Two")],
            },
            Block::Heading {
                level: 6,
                inlines: vec![text("Six")],
            },
        ]
    );
    assert_eq!(
        parse("Title\n=====\n\nSub\n---\n"),
        vec![
            Block::Heading {
                level: 1,
                inlines: vec![text("Title")],
            },
            Block::Heading {
                level: 2,
                inlines: vec![text("Sub")],
            },
        ]
    );
}

#[test]
fn paragraphs_and_inlines() {
    assert_eq!(
        parse(
            "plain **strong** *em* ~~gone~~ `code` [link](https://example.com \"title\") ![alt](img.png \"pic\")"
        ),
        vec![paragraph(vec![
            text("plain "),
            Inline::Strong(vec![text("strong")]),
            text(" "),
            Inline::Emphasis(vec![text("em")]),
            text(" "),
            Inline::Strikethrough(vec![text("gone")]),
            text(" "),
            Inline::Code("code".to_string()),
            text(" "),
            Inline::Link {
                text: vec![text("link")],
                target: "https://example.com".to_string(),
                title: Some("title".to_string()),
            },
            text(" "),
            Inline::Image {
                alt: "alt".to_string(),
                target: "img.png".to_string(),
                title: Some("pic".to_string()),
            },
        ])]
    );
}

#[test]
fn breaks_and_autolinks() {
    assert_eq!(
        parse("a\nb  \nc\\\nd\n\nsee https://example.com/x, and http://a.test."),
        vec![
            paragraph(vec![
                text("a"),
                Inline::SoftBreak,
                text("b"),
                Inline::HardBreak,
                text("c"),
                Inline::HardBreak,
                text("d"),
            ]),
            paragraph(vec![
                text("see "),
                Inline::Link {
                    text: vec![text("https://example.com/x")],
                    target: "https://example.com/x".to_string(),
                    title: None,
                },
                text(", and "),
                Inline::Link {
                    text: vec![text("http://a.test")],
                    target: "http://a.test".to_string(),
                    title: None,
                },
                text("."),
            ]),
        ]
    );
}

#[test]
fn raw_html_is_plain_text() {
    assert_eq!(
        parse("<div>block</div>\n\ntext <b>bold?</b> end\n"),
        vec![
            paragraph(vec![text("<div>block</div>")]),
            paragraph(vec![text("text <b>bold?</b> end")]),
        ]
    );
}

#[test]
fn lists_tight_loose_and_start() {
    let tight = parse("- a\n- b\n");
    assert_eq!(
        tight,
        vec![Block::List(rui_markdown::List {
            ordered: false,
            start: 1,
            tight: true,
            items: vec![
                ListItem {
                    task: None,
                    blocks: vec![paragraph(vec![text("a")])],
                },
                ListItem {
                    task: None,
                    blocks: vec![paragraph(vec![text("b")])],
                },
            ],
        })]
    );
    let loose = parse("- a\n\n- b\n");
    assert_eq!(
        loose,
        vec![Block::List(rui_markdown::List {
            ordered: false,
            start: 1,
            tight: false,
            items: vec![
                ListItem {
                    task: None,
                    blocks: vec![paragraph(vec![text("a")])],
                },
                ListItem {
                    task: None,
                    blocks: vec![paragraph(vec![text("b")])],
                },
            ],
        })]
    );
    assert_eq!(
        parse("3. three\n4. four\n"),
        vec![Block::List(rui_markdown::List {
            ordered: true,
            start: 3,
            tight: true,
            items: vec![
                ListItem {
                    task: None,
                    blocks: vec![paragraph(vec![text("three")])],
                },
                ListItem {
                    task: None,
                    blocks: vec![paragraph(vec![text("four")])],
                },
            ],
        })]
    );
}

#[test]
fn task_list_markers_have_ranges() {
    let source = "- [ ] todo\n- [x] done\n";
    let blocks = parse(source);
    let Block::List(list) = &blocks[0] else {
        panic!("expected list");
    };
    assert_eq!(
        list.items[0].task,
        Some(TaskItem {
            checked: false,
            marker: 2..5,
        })
    );
    assert_eq!(
        list.items[1].task,
        Some(TaskItem {
            checked: true,
            marker: 13..16,
        })
    );
    assert_eq!(
        &source[list.items[0].task.as_ref().unwrap().marker.clone()],
        "[ ]"
    );
    assert_eq!(
        &source[list.items[1].task.as_ref().unwrap().marker.clone()],
        "[x]"
    );

    let mut stream = MarkdownStream::new();
    stream.set_source(source);
    stream.finish();
    let mut toggled = source.to_string();
    toggled.replace_range(2..5, "[x]");
    stream.set_source(&toggled);
    stream.finish();
    let Block::List(list) = &stream.blocks()[0].block else {
        panic!("expected list");
    };
    assert!(list.items[0].task.as_ref().unwrap().checked);
}

#[test]
fn quotes_code_and_breaks() {
    assert_eq!(
        parse("> quoted **text**\n>\n> - item\n"),
        vec![Block::Quote {
            blocks: vec![
                paragraph(vec![text("quoted "), Inline::Strong(vec![text("text")])]),
                Block::List(rui_markdown::List {
                    ordered: false,
                    start: 1,
                    tight: true,
                    items: vec![ListItem {
                        task: None,
                        blocks: vec![paragraph(vec![text("item")])],
                    }],
                }),
            ],
        }]
    );
    assert_eq!(
        parse("```rust\nlet x = 1;\n```\n\n    indented\n"),
        vec![
            Block::CodeBlock {
                language: Some("rust".to_string()),
                text: "let x = 1;\n".to_string(),
            },
            Block::CodeBlock {
                language: None,
                text: "indented\n".to_string(),
            },
        ]
    );
    assert_eq!(
        parse("---\n\n***\n"),
        vec![Block::ThematicBreak, Block::ThematicBreak]
    );
}

#[test]
fn tables_with_alignments() {
    assert_eq!(
        parse("| a | b | c |\n| :- | :-: | -: |\n| 1 | 2 | 3 |\n"),
        vec![Block::Table(Table {
            alignments: vec![Alignment::Left, Alignment::Center, Alignment::Right],
            head: vec![vec![text("a")], vec![text("b")], vec![text("c")]],
            rows: vec![vec![vec![text("1")], vec![text("2")], vec![text("3")]]],
        })]
    );
}

#[test]
fn reference_definitions_after_use() {
    assert_eq!(
        parse(
            "[text][ref] and [ref] and ![pic][img]\n\n[ref]: https://example.com \"T\"\n[img]: image.png\n"
        ),
        vec![paragraph(vec![
            Inline::Link {
                text: vec![text("text")],
                target: "https://example.com".to_string(),
                title: Some("T".to_string()),
            },
            text(" and "),
            Inline::Link {
                text: vec![text("ref")],
                target: "https://example.com".to_string(),
                title: Some("T".to_string()),
            },
            text(" and "),
            Inline::Image {
                alt: "pic".to_string(),
                target: "image.png".to_string(),
                title: None,
            },
        ])]
    );
}

#[test]
fn nested_structures_and_unicode() {
    assert_eq!(
        parse("- dash\n  - inner\n\n> quote\n>\n> 1. one\n"),
        vec![
            Block::List(rui_markdown::List {
                ordered: false,
                start: 1,
                tight: true,
                items: vec![ListItem {
                    task: None,
                    blocks: vec![
                        paragraph(vec![text("dash")]),
                        Block::List(rui_markdown::List {
                            ordered: false,
                            start: 1,
                            tight: true,
                            items: vec![ListItem {
                                task: None,
                                blocks: vec![paragraph(vec![text("inner")])],
                            }],
                        }),
                    ],
                }],
            }),
            Block::Quote {
                blocks: vec![
                    paragraph(vec![text("quote")]),
                    Block::List(rui_markdown::List {
                        ordered: true,
                        start: 1,
                        tight: true,
                        items: vec![ListItem {
                            task: None,
                            blocks: vec![paragraph(vec![text("one")])],
                        }],
                    }),
                ],
            },
        ]
    );
    assert_eq!(
        parse("Grüße **Welt** — 🚀\n"),
        vec![paragraph(vec![
            text("Grüße "),
            Inline::Strong(vec![text("Welt")]),
            text(" — 🚀"),
        ])]
    );
}
