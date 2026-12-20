//! Regression tests from the streaming review.

use rui_markdown::{Block, Inline, MarkdownStream, TopBlock};

fn parse(source: &str) -> Vec<Block> {
    let mut stream = MarkdownStream::new();
    stream.append(source);
    stream.finish();
    stream
        .blocks()
        .iter()
        .map(|block| block.block.clone())
        .collect()
}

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
        Block::Quote { blocks } => blocks.iter().map(block_text).collect::<Vec<_>>().join(" "),
        Block::List(list) => list
            .items
            .iter()
            .flat_map(|item| item.blocks.iter().map(block_text))
            .collect::<Vec<_>>()
            .join(" "),
        Block::CodeBlock { text, .. } => text.clone(),
        Block::Table(table) => table
            .head
            .iter()
            .chain(table.rows.iter().flatten())
            .map(|cell| inline_text(cell))
            .filter(|text| !text.is_empty())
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
        .join(" ")
}

fn collect_links(blocks: &[Block], out: &mut Vec<(String, String)>) {
    fn collect_inlines(items: &[Inline], out: &mut Vec<(String, String)>) {
        for inline in items {
            match inline {
                Inline::Text(_) | Inline::Code(_) | Inline::SoftBreak | Inline::HardBreak => {}
                Inline::Strong(inner) | Inline::Emphasis(inner) | Inline::Strikethrough(inner) => {
                    collect_inlines(inner, out)
                }
                Inline::Link { text, target, .. } => {
                    out.push((inline_text(text), target.clone()));
                    collect_inlines(text, out);
                }
                Inline::Image { .. } => {}
            }
        }
    }
    for block in blocks {
        match block {
            Block::Heading { inlines, .. } | Block::Paragraph { inlines } => {
                collect_inlines(inlines, out)
            }
            Block::Quote { blocks } => collect_links(blocks, out),
            Block::List(list) => {
                for item in &list.items {
                    collect_links(&item.blocks, out);
                }
            }
            Block::Table(table) => {
                for cell in &table.head {
                    collect_inlines(cell, out);
                }
                for row in &table.rows {
                    for cell in row {
                        collect_inlines(cell, out);
                    }
                }
            }
            Block::CodeBlock { .. } | Block::ThematicBreak => {}
        }
    }
}

/// 1
#[test]
fn autolinks_survive_text_event_splits() {
    let url = "https://example.com/foo_bar_baz?a=1&b=2#c_d";
    let sources = [
        (format!("See {url} now"), url.to_string()),
        (format!("- item {url}\n"), url.to_string()),
        (format!("| col |\n| --- |\n| {url} |\n"), url.to_string()),
        (format!("**bold** {url} *em*"), url.to_string()),
        (
            "See https://example.com/foo?a=1&amp;b=2 now".to_string(),
            "https://example.com/foo?a=1&b=2".to_string(),
        ),
        (
            "See https://example.com/a\\_b now".to_string(),
            "https://example.com/a_b".to_string(),
        ),
        (
            "See https://example.com/foo[bar] now".to_string(),
            "https://example.com/foo[bar]".to_string(),
        ),
    ];
    for (source, expected) in sources {
        let blocks = parse(&source);
        let mut links = Vec::new();
        collect_links(&blocks, &mut links);
        assert_eq!(
            links
                .iter()
                .filter(|(_, target)| *target == expected)
                .count(),
            1,
            "missing full autolink in {source:?}: {links:?}"
        );
    }

    let explicit = parse(&format!("[{url}](https://other.test)"));
    let mut links = Vec::new();
    collect_links(&explicit, &mut links);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].1, "https://other.test");
}

/// 2
#[test]
fn repair_skips_code_blocks_inside_lists_and_quotes() {
    let list = "1. Run this:\n\n   ```rust\n   let x = *p + a[0";
    let mut stream = MarkdownStream::new();
    stream.append(list);
    let Block::List(items) = &stream.blocks()[0].block else {
        panic!("expected list");
    };
    assert_eq!(
        items.items[0].blocks[1],
        Block::CodeBlock {
            language: Some("rust".to_string()),
            text: "let x = *p + a[0".to_string(),
        }
    );

    let quote = "> ```\n> let x = *p + a[0";
    let mut stream = MarkdownStream::new();
    stream.append(quote);
    let Block::Quote { blocks } = &stream.blocks()[0].block else {
        panic!("expected quote");
    };
    assert_eq!(
        blocks[0],
        Block::CodeBlock {
            language: None,
            text: "let x = *p + a[0".to_string(),
        }
    );
}

/// 3
#[test]
fn repair_uses_only_the_last_inline_leaf() {
    let source = "- 5*3\n- next";
    let mut stream = MarkdownStream::new();
    stream.append(source);
    let Block::List(list) = &stream.blocks()[0].block else {
        panic!("expected list");
    };
    assert_eq!(block_text(&list.items[0].blocks[0]), "5*3");
    assert_eq!(block_text(&list.items[1].blocks[0]), "next");

    let table = "| a |\n| --- |\n| 5*3 |\n| next |";
    let mut stream = MarkdownStream::new();
    stream.append(table);
    assert_eq!(block_text(&stream.blocks()[0].block), "a 5*3 next");

    let quote = "> 5*3\n>\n> next";
    let mut stream = MarkdownStream::new();
    stream.append(quote);
    assert_eq!(block_text(&stream.blocks()[0].block), "5*3 next");
}

/// 4
#[test]
fn combined_runs_and_underscores() {
    for source in [
        "***bold italic*** more text",
        "**_bold_** and __also__ and _em_",
        "a ***x*** b",
        "__bold *nested*__",
    ] {
        let full = parse(source);
        let mut stream = MarkdownStream::new();
        stream.append(source);
        let streamed: Vec<_> = stream
            .blocks()
            .iter()
            .map(|block| block.block.clone())
            .collect();
        assert_eq!(streamed, full, "complete source {source:?}");
    }

    for source in ["***bold", "*italic", "**bold", "_italic", "__bold"] {
        let expected = source.trim_start_matches(['*', '_']);
        let mut stream = MarkdownStream::new();
        stream.append(source);
        let text = visible(stream.blocks());
        assert!(
            !text.contains(['*', '_']),
            "{source:?} leaked marker in {text:?}"
        );
        assert_eq!(text, expected, "{source:?}");
    }
}

/// 5
#[test]
fn partial_block_lines_after_paragraph_do_not_flash() {
    let prefix = "Here are the steps:\n";
    for suffix in ["-", "=", "1", "1.", "+", "*", "#"] {
        let source = format!("{prefix}{suffix}");
        let mut stream = MarkdownStream::new();
        stream.append(&source);
        assert_eq!(
            visible(stream.blocks()),
            "Here are the steps:",
            "source {source:?}"
        );
        assert!(
            !stream
                .blocks()
                .iter()
                .any(|block| matches!(block.block, Block::Heading { .. })),
            "setext flash for {source:?}: {:?}",
            stream.blocks()[0].block
        );
    }

    let full = "Here are the steps:\n- first";
    let mut stream = MarkdownStream::new();
    for (index, ch) in full.char_indices() {
        stream.append(&full[index..index + ch.len_utf8()]);
        assert!(
            !stream
                .blocks()
                .iter()
                .any(|block| matches!(block.block, Block::Heading { .. })),
            "heading flashed at prefix {:?}",
            &full[..index + ch.len_utf8()]
        );
    }

    let merged = "Here are the steps:\n#not a heading";
    let mut stream = MarkdownStream::new();
    stream.append("Here are the steps:\n#");
    stream.append("not a heading");
    stream.finish();
    let actual: Vec<_> = stream.blocks().iter().map(|b| b.block.clone()).collect();
    assert_eq!(actual, parse(merged));
}

/// 6
#[test]
fn incomplete_images_are_held_back() {
    let source = "![alt](https://exa";
    let mut stream = MarkdownStream::new();
    for (index, ch) in source.char_indices() {
        stream.append(&source[index..index + ch.len_utf8()]);
        let text = visible(stream.blocks());
        assert!(
            !text.contains('!'),
            "prefix left `!`: {:?}",
            &source[..=index]
        );
        assert!(!text.contains("]("), "prefix leaked target: {text:?}");
    }
    assert_eq!(visible(stream.blocks()), "");

    let mut stream = MarkdownStream::new();
    stream.append("![alt](https://example.com)");
    assert_eq!(visible(stream.blocks()), "alt");
}

/// 7
#[test]
fn table_header_is_held_back_until_decided() {
    let source = "| a | b |";
    let mut stream = MarkdownStream::new();
    for (index, ch) in source.char_indices() {
        stream.append(&source[index..index + ch.len_utf8()]);
        let text = visible(stream.blocks());
        assert!(!text.contains('|'), "table header flashed: {text:?}");
    }
    assert!(stream.blocks().is_empty());
    stream.finish();
    assert_eq!(visible(stream.blocks()), "| a | b |");

    let source = "Intro\n| a | b |";
    let mut stream = MarkdownStream::new();
    stream.append(source);
    assert_eq!(visible(stream.blocks()), "Intro");
    assert!(!visible(stream.blocks()).contains('|'));
    stream.finish();
    assert_eq!(visible(stream.blocks()), "Intro | a | b |");

    let table = "| a | b |\n| --- | --- |\n| 1 | 2 |";
    let blocks = parse(table);
    assert!(matches!(blocks[0], Block::Table(_)));
    let mut stream = MarkdownStream::new();
    stream.append("| a | b |\n| --- | --- |");
    assert!(matches!(
        stream.blocks().first().map(|block| &block.block),
        Some(Block::Table(_))
    ));
}

/// 11
#[test]
fn realistic_answer_never_flashes_markers_or_kinds() {
    let answer = "\
# Plan

Setext Title
---

Here are the steps:
- first item
- second item with **bold**, *italic*, ~~strike~~, _under_ and [a link](https://example.com/path).

1. Run this:

   ```rust
   let x = 1;
   ```

> A quote with a [quote link](https://example.com/late) and an image ![diagram](https://example.com/diagram.png).
>
> ```rust
> let y = 2;
> ```

| Name | Value |
| --- | --- |
| alpha | 42 |

See https://example.com/path and _another_ emphasis.

Inline code like `vec[0]`, `&[u8]`, `#[derive(Debug)]`, and `a_b * c !` stays literal.

Task:
- [ ] open item
- [x] done item

";
    let final_visible = {
        let mut stream = MarkdownStream::new();
        stream.append(answer);
        stream.finish();
        visible(stream.blocks())
    };

    let mut stream = MarkdownStream::new();
    let mut seen_kinds: std::collections::HashMap<u64, &'static str> =
        std::collections::HashMap::new();
    let mut allowed = Vec::new();
    for (index, ch) in answer.char_indices() {
        stream.append(&answer[index..index + ch.len_utf8()]);
        let text = visible(stream.blocks());
        assert!(
            final_visible.starts_with(&text),
            "prefix {:?} showed {text:?}, final {final_visible:?}",
            &answer[..index + ch.len_utf8()]
        );
        for block in stream.blocks() {
            let kind = kind_name(&block.block);
            if let Some(previous) = seen_kinds.insert(block.id.value(), kind)
                && previous != kind
            {
                allowed.push((previous, kind, &answer[..index + ch.len_utf8()]));
                seen_kinds.insert(block.id.value(), kind);
            }
        }
    }
    for (from, to, prefix) in &allowed {
        assert!(
            *from == "paragraph" && *to == "heading",
            "unexpected block kind change {from} -> {to} at prefix {prefix:?}"
        );
    }
    assert!(!final_visible.is_empty());
}

/// New review point 1: code spans are opaque to bracket and delimiter repair.
#[test]
fn inline_code_is_opaque_to_repair() {
    for source in [
        "use `vec[0]` here",
        "use `&[u8]` here",
        "use `#[derive(Debug)]` here",
    ] {
        let final_visible = {
            let mut stream = MarkdownStream::new();
            stream.append(source);
            stream.finish();
            visible(stream.blocks())
        };
        let mut stream = MarkdownStream::new();
        for (index, ch) in source.char_indices() {
            stream.append(&source[index..index + ch.len_utf8()]);
            let text = visible(stream.blocks());
            assert!(
                final_visible.starts_with(&text),
                "prefix {:?} of {source:?} showed {text:?}, final {final_visible:?}",
                &source[..index + ch.len_utf8()]
            );
        }
    }

    let closed = "the `[` key and more text";
    let mut stream = MarkdownStream::new();
    stream.append(closed);
    let expected = {
        let mut full = MarkdownStream::new();
        full.append(closed);
        full.finish();
        visible(full.blocks())
    };
    assert_eq!(visible(stream.blocks()), expected);

    let open = "`foo!";
    let mut stream = MarkdownStream::new();
    stream.append(open);
    assert_eq!(visible(stream.blocks()), "foo!");

    let in_link = "[`a[0]`](https://exa";
    let mut stream = MarkdownStream::new();
    stream.append(in_link);
    let text = visible(stream.blocks());
    assert_eq!(text, "a[0]");
    assert!(!text.contains("]("));
}

/// New review point 3: nested brackets and balanced destination parentheses.
#[test]
fn nested_and_parenthesised_links_hold_markers() {
    let nested = "[a [b] c](https://exa";
    let mut stream = MarkdownStream::new();
    stream.append(nested);
    let text = visible(stream.blocks());
    assert!(!text.contains("]("), "leaked link marker in {text:?}");
    assert_eq!(text, "a [b] c");

    let parens = "[a](https://x.test/y_(z)";
    let mut stream = MarkdownStream::new();
    stream.append(parens);
    let text = visible(stream.blocks());
    assert!(!text.contains("]("), "leaked link marker in {text:?}");
    assert_eq!(text, "a");

    let complete = "[a](https://x.test/y_(z))";
    let mut stream = MarkdownStream::new();
    stream.append(complete);
    assert_eq!(visible(stream.blocks()), "a");
}

/// New review point 4: only repair a leaf that is really at the end.
#[test]
fn repair_skips_finished_leaf_before_empty_row() {
    let list = "- a *b\n- ";
    let mut stream = MarkdownStream::new();
    stream.append(list);
    let Block::List(list) = &stream.blocks()[0].block else {
        panic!("expected list");
    };
    assert_eq!(block_text(&list.items[0].blocks[0]), "a *b");

    let quote = "> a *b\n>\n> ";
    let mut stream = MarkdownStream::new();
    stream.append(quote);
    assert_eq!(block_text(&stream.blocks()[0].block), "a *b");

    let table = "| a | b |\n| --- | --- |\n| *c | |";
    let mut stream = MarkdownStream::new();
    stream.append(table);
    assert_eq!(block_text(&stream.blocks()[0].block), "a b *c");
}

/// New review point 4: pipe lines show once the second line is not a delimiter.
#[test]
fn pipe_lines_show_when_second_line_is_not_a_delimiter() {
    let mut stream = MarkdownStream::new();
    stream.append("| foo\n| bar\n");
    assert_eq!(visible(stream.blocks()), "| foo | bar");

    stream.append("| baz\n");
    assert_eq!(visible(stream.blocks()), "| foo | bar | baz");
}

fn kind_name(block: &Block) -> &'static str {
    match block {
        Block::Heading { .. } => "heading",
        Block::Paragraph { .. } => "paragraph",
        Block::List(_) => "list",
        Block::Quote { .. } => "quote",
        Block::CodeBlock { .. } => "code",
        Block::Table(_) => "table",
        Block::ThematicBreak => "rule",
    }
}
