//! Flicker tests for unfinished streaming constructs.

use rui_markdown::{Block, Inline, MarkdownStream, TopBlock};

fn inline_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(text) | Inline::Code(text) => out.push_str(text),
            Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Strikethrough(inner) => {
                out.push_str(&inline_text(inner))
            }
            Inline::Link { text, .. } => out.push_str(&inline_text(text)),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
        }
    }
    out
}

fn block_text(block: &Block) -> String {
    match block {
        Block::Heading { inlines, .. } | Block::Paragraph { inlines } => inline_text(inlines),
        Block::Quote { blocks } => blocks.iter().map(block_text).collect::<Vec<_>>().join("\n"),
        Block::List(list) => list
            .items
            .iter()
            .flat_map(|item| item.blocks.iter().map(block_text))
            .collect::<Vec<_>>()
            .join("\n"),
        Block::CodeBlock { text, .. } => text.clone(),
        Block::Table(table) => table
            .rows
            .iter()
            .flatten()
            .map(|cell| inline_text(cell))
            .collect::<Vec<_>>()
            .join(" "),
        Block::ThematicBreak => String::new(),
    }
}

fn visible(blocks: &[TopBlock]) -> String {
    blocks
        .iter()
        .map(|block| block_text(&block.block))
        .collect::<Vec<_>>()
        .join("\n")
}

fn step_chars(source: &str) -> Vec<Vec<TopBlock>> {
    let mut stream = MarkdownStream::new();
    let mut steps = Vec::new();
    for (index, ch) in source.char_indices() {
        let end = index + ch.len_utf8();
        stream.append(&source[index..end]);
        steps.push(stream.blocks().to_vec());
    }
    steps
}

fn assert_no_marker(marker: char) {
    for source in ["**bold**", "*italic*", "~~strike~~", "`code`"] {
        for blocks in step_chars(source) {
            let text = visible(&blocks);
            assert!(
                !text.contains(marker),
                "{source:?} leaked {marker:?} in {text:?}"
            );
            assert!(blocks.len() <= 1);
            for block in &blocks {
                assert!(matches!(block.block, Block::Paragraph { .. }));
            }
        }
    }
}

#[test]
fn emphasis_markers_never_flicker() {
    assert_no_marker('*');
    assert_no_marker('~');
    assert_no_marker('`');

    let steps = step_chars("**bold**");
    let expected = ["", "", "b", "bo", "bol", "bold", "bold", "bold"];
    for (step, blocks) in steps.iter().enumerate() {
        assert_eq!(visible(blocks), expected[step], "step {step}");
    }

    let steps = step_chars("*italic*");
    let expected = ["", "i", "it", "ita", "ital", "itali", "italic", "italic"];
    for (step, blocks) in steps.iter().enumerate() {
        assert_eq!(visible(blocks), expected[step], "step {step}");
    }

    let steps = step_chars("~~strike~~");
    let expected = [
        "", "", "s", "st", "str", "stri", "strik", "strike", "strike", "strike",
    ];
    for (step, blocks) in steps.iter().enumerate() {
        assert_eq!(visible(blocks), expected[step], "step {step}");
    }

    let steps = step_chars("`code`");
    let expected = ["", "c", "co", "cod", "code", "code"];
    for (step, blocks) in steps.iter().enumerate() {
        assert_eq!(visible(blocks), expected[step], "step {step}");
    }
}

#[test]
fn link_markers_never_flicker() {
    let steps = step_chars("[text](https://example.com)");
    let expected = ["", "t", "te", "tex", "text"];
    for (step, blocks) in steps.iter().enumerate() {
        let text = visible(blocks);
        assert!(!text.contains(['[', ']', '(', ')']), "{text:?}");
        let want = if step < expected.len() {
            expected[step]
        } else {
            "text"
        };
        assert_eq!(text, want, "step {step}");
    }
    let last = steps.last().unwrap();
    assert!(matches!(
        &last[0].block,
        Block::Paragraph { inlines }
            if matches!(
                inlines.as_slice(),
                [Inline::Link { target, .. }] if target == "https://example.com"
            )
    ));
}

#[test]
fn table_delimiter_does_not_flash_as_another_block() {
    let source = "| a | b |\n| --- | --- |\n";
    let mut seen_table = false;
    for (index, ch) in source.char_indices() {
        let mut stream = MarkdownStream::new();
        stream.append(&source[..index + ch.len_utf8()]);
        let blocks = stream.blocks();
        assert!(blocks.len() <= 1, "prefix {:?}", &source[..=index]);
        if let Some(block) = blocks.first() {
            match &block.block {
                Block::Paragraph { .. } | Block::Table(_) => {}
                other => panic!(
                    "unexpected block {other:?} at prefix {:?}",
                    &source[..=index]
                ),
            }
            if matches!(block.block, Block::Table(_)) {
                seen_table = true;
            } else {
                let text = block_text(&block.block);
                assert!(
                    !text.contains(['-', ':']),
                    "partial delimiter flashed: {text:?}"
                );
            }
        }
    }
    assert!(seen_table);
    let mut stream = MarkdownStream::new();
    stream.set_source(source);
    stream.finish();
    let Block::Table(table) = &stream.blocks()[0].block else {
        panic!("expected table");
    };
    assert_eq!(table.alignments.len(), 2);
    assert_eq!(table.head.len(), 2);
}

#[test]
fn partial_fence_does_not_flash_as_paragraph() {
    let source = "```rust\ncode\n```";
    for (index, ch) in source.char_indices() {
        let mut stream = MarkdownStream::new();
        stream.append(&source[..index + ch.len_utf8()]);
        let blocks = stream.blocks();
        let prefix = &source[..=index];
        assert!(blocks.len() <= 1, "prefix {prefix:?}");
        if let Some(block) = blocks.first() {
            assert!(
                matches!(block.block, Block::CodeBlock { .. }),
                "unexpected block {:?} at prefix {prefix:?}",
                block.block
            );
            assert!(!block_text(&block.block).contains('`'));
        }
    }
    let mut stream = MarkdownStream::new();
    stream.set_source(source);
    stream.finish();
    let Block::CodeBlock { language, text } = &stream.blocks()[0].block else {
        panic!("expected code block");
    };
    assert_eq!(language.as_deref(), Some("rust"));
    assert_eq!(text, "code\n");
}

#[test]
fn finish_turns_repair_off() {
    let sources = [
        "**bold",
        "*italic",
        "~~strike",
        "`code",
        "[text](url",
        "``",
        "| a |\n| -",
        "<!-- unfinished",
        "- item\n  continuation",
    ];
    for source in sources {
        let mut stream = MarkdownStream::new();
        stream.append(source);
        stream.finish();
        let mut full = MarkdownStream::new();
        full.set_source(source);
        full.finish();
        let actual: Vec<_> = stream
            .blocks()
            .iter()
            .map(|block| (block.block.clone(), block.source_range.clone()))
            .collect();
        let expected: Vec<_> = full
            .blocks()
            .iter()
            .map(|block| (block.block.clone(), block.source_range.clone()))
            .collect();
        assert_eq!(actual, expected, "source {source:?}");
    }
}
