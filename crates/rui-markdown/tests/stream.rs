//! Equivalence, flicker and nesting tests for the stream.

use rui_markdown::{Block, Inline, MarkdownStream};

fn full_parse(source: &str) -> Vec<(Block, std::ops::Range<usize>)> {
    let mut stream = MarkdownStream::new();
    stream.set_source(source);
    stream.finish();
    stream
        .blocks()
        .iter()
        .map(|block| (block.block.clone(), block.source_range.clone()))
        .collect()
}

fn streamed_parse(source: &str, chunks: &[&str]) -> Vec<(Block, std::ops::Range<usize>)> {
    let mut stream = MarkdownStream::new();
    let mut built = String::new();
    for chunk in chunks {
        built.push_str(chunk);
        stream.append(chunk);
        assert_eq!(stream.source(), built);
    }
    assert_eq!(built, source);
    stream.finish();
    stream
        .blocks()
        .iter()
        .map(|block| (block.block.clone(), block.source_range.clone()))
        .collect()
}

fn byte_chunks(source: &str, size: usize) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < source.len() {
        let mut end = (start + size).min(source.len());
        while end > start && !source.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            end = start + source[start..].chars().next().unwrap().len_utf8();
        }
        chunks.push(&source[start..end]);
        start = end;
    }
    chunks
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn random_chunks(source: &str, seed: u64) -> Vec<&str> {
    let mut rng = Lcg(seed);
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < source.len() {
        let size = 1 + (rng.next() % 16) as usize;
        let mut end = (start + size).min(source.len());
        while end > start && !source.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            end = start + source[start..].chars().next().unwrap().len_utf8();
        }
        chunks.push(&source[start..end]);
        start = end;
    }
    chunks
}

const DOCUMENTS: &[&str] = &[
    "# Heading\n\nParagraph with **strong**, *em*, ~~strike~~, `code` and [link](https://example.com \"title\").\n\n![alt](image.png) and https://bare.example/path.\n",
    "- one\n- two\n\n- loose one\n\n- loose two\n\n3. three\n4. four\n",
    "- [ ] todo\n- [x] done\n\n1. outer\n   - inner\n   - [x] checked inner\n",
    "> quote\n>\n> - item\n>   continued\n\n```rust\nfn main() {}\n```\n\n    indented\n",
    "| a | b | c |\n| :- | :-: | -: |\n| 1 | **2** | 3 |\n| 4 | 5 | `6` |\n",
    "Setext\n======\n\nSub\n---\n\n---\n\n***\n",
    "para\nlazy continuation\n\n- item\n  - nested\nlazy item\n",
    "- a\n- b\n\n- c\n",
    "[one][a] and [b] and [a]\n\nmiddle paragraph\n\ntail line\n\n[a]: https://a.test \"A\"\n[b]: https://b.test\n\nlast [a] and ![pic][img]\n\n[img]: img.png\n",
    "<div>raw block</div>\n\ninline <b>html</b> and <http://auto.test>\n\nGrüße **Welt** — 🚀\n",
    "before\n\n```rust\nfn unclosed() {\n    let x = 1;\n",
    "| h1 | h2 |\n| --- | --- |\n| a | b |\n\nafter table\n",
    "a\r\nb\r\n\r\n- x\r\n- y\r\n\r\n> q\r\n",
    "[ref]\n\n[ref]: /url\n",
    "text with a \\* literal and `a * b` code\n\n> lazy\nquote\n",
    "<!-- comment -->\n\n<span aria=\"x\">text</span>\n",
    "1. first\n\n   second paragraph\n\n   ```\n   code\n   ```\n\n2. last\n",
    "\n\n\n",
    "",
    "[x]: http://e.co\n    indented\n",
    "[x]: /u\n*",
];

#[test]
fn streamed_parse_equals_full_parse() {
    for (doc_index, document) in DOCUMENTS.iter().enumerate() {
        let expected = full_parse(document);
        for size in 1..=16 {
            let chunks = byte_chunks(document, size);
            let actual = streamed_parse(document, &chunks);
            assert_eq!(
                actual, expected,
                "document {doc_index} diverged at chunk size {size}"
            );
        }
        for seed in [1u64, 7, 42, 99] {
            let chunks = random_chunks(document, seed + doc_index as u64);
            let actual = streamed_parse(document, &chunks);
            assert_eq!(
                actual, expected,
                "document {doc_index} diverged with seed {seed}"
            );
        }
    }
}

#[test]
fn revisions_change_only_with_content() {
    let mut stream = MarkdownStream::new();
    let first = stream.append("# Title\n\nfirst paragraph");
    assert_eq!(first.added.len(), 2);
    let title_id = stream.blocks()[0].id;
    let paragraph_id = stream.blocks()[1].id;
    let title_revision = stream.blocks()[0].revision;
    let paragraph_revision = stream.blocks()[1].revision;

    let delta = stream.append(" continues");
    assert_eq!(stream.blocks()[0].id, title_id);
    assert_eq!(stream.blocks()[0].revision, title_revision);
    assert_eq!(stream.blocks()[1].id, paragraph_id);
    assert_eq!(stream.blocks()[1].revision, paragraph_revision + 1);
    assert_eq!(delta.changed, vec![paragraph_id]);
    assert!(delta.added.is_empty());
    assert!(delta.removed.is_empty());

    let delta = stream.append("\n\nsecond paragraph");
    assert_eq!(stream.blocks().len(), 3);
    assert_eq!(delta.added.len(), 1);
    assert_eq!(stream.blocks()[0].id, title_id);
    assert_eq!(stream.blocks()[1].id, paragraph_id);
}

#[test]
fn reference_definition_after_use_updates_frozen_block() {
    let mut stream = MarkdownStream::new();
    stream.append("[a][ref]\n\nsecond paragraph\n\nthird paragraph\n\n[ref]: https://one.test\n");
    let first_id = stream.blocks()[0].id;
    assert!(matches!(
        &stream.blocks()[0].block,
        Block::Paragraph { inlines }
            if matches!(inlines.as_slice(), [Inline::Link { target, .. }] if target == "https://one.test")
    ));
    let delta = stream.append("\nmore text\n");
    assert_eq!(stream.blocks()[0].id, first_id);
    assert!(delta.changed.is_empty());
}

#[test]
fn late_definition_change_repares_only_referencing_block() {
    let mut stream = MarkdownStream::new();
    stream.append("[a][foo]\n\nmiddle\n\nlast\n\n[foo]: /one");
    let first_id = stream.blocks()[0].id;
    let first_revision = stream.blocks()[0].revision;
    assert!(matches!(
        &stream.blocks()[0].block,
        Block::Paragraph { inlines }
            if matches!(inlines.as_slice(), [Inline::Link { target, .. }] if target == "/one")
    ));

    let delta = stream.append("two");
    assert_eq!(delta.changed, vec![first_id]);
    assert_eq!(stream.blocks()[0].revision, first_revision + 1);
    assert!(matches!(
        &stream.blocks()[0].block,
        Block::Paragraph { inlines }
            if matches!(inlines.as_slice(), [Inline::Link { target, .. }] if target == "/onetwo")
    ));
    assert_eq!(stream.blocks()[1].revision, 1);
}

#[test]
fn deep_nesting_returns_without_crash() {
    let quotes = format!("{}x\n", "> ".repeat(10_000));
    let mut stream = MarkdownStream::new();
    stream.append(&quotes);
    stream.finish();
    assert!(!stream.blocks().is_empty());
    drop(stream);

    let lists = format!("{}x\n", "- ".repeat(10_000));
    let mut stream = MarkdownStream::new();
    stream.append(&lists);
    stream.finish();
    assert!(!stream.blocks().is_empty());
    drop(stream);
}
