//! Invariant, fuzzing, and incremental equivalence tests.
mod common;

use common::{Rng, all_languages, assert_invariants, collect_highlighter};
use rui_code::{Highlighter, highlight};

fn random_source(rng: &mut Rng, max_chars: usize) -> String {
    const ALPHABET: &[&str] = &[
        "a", "b", "x", "Z", "0", "1", "9", "_", " ", "\t", "\n", "\r", "\0", "\"", "'", "`", "/",
        "*", "\\", "(", ")", "{", "}", "[", "]", "<", ">", "=", "!", "$", "#", "-", "+", ":", ";",
        ",", ".", "?", "@", "%", "&", "|", "^", "~", "é", "😀", "中", "\\n", "\"\"\"", "'''", "/*",
        "*/", "//", "<!--", "-->", "${", "`", "<<EOF", "\nEOF",
    ];
    let mut source = String::new();
    let count = rng.below(max_chars + 1);
    for _ in 0..count {
        source.push_str(ALPHABET[rng.below(ALPHABET.len())]);
    }
    source
}

#[test]
fn random_sources_keep_invariants() {
    let mut rng = Rng::new(0x5eed_1234_abcd_9876);
    for _ in 0..40 {
        let source = random_source(&mut rng, 120);
        for language in all_languages() {
            let tokens = highlight(&source, Some(language));
            assert_invariants(&source, &tokens);
        }
        let tokens = highlight(&source, None);
        assert_invariants(&source, &tokens);
    }
}

#[test]
fn hostile_fixed_inputs_keep_invariants() {
    let sources = [
        "",
        "\n",
        "\r\n\r\n",
        "\0",
        "a\0b",
        "😀\r\n中\0é\n",
        "\"unterminated",
        "'unterminated",
        "`unterminated ${",
        "/* unterminated",
        "<!-- unterminated",
        "&#x1f600;",
        "\"\"\"triple\nstill",
        "'''triple\nstill",
        "cat <<EOF\nline without end",
        "```\ncode without end",
        "# comment\r\nkey = \"value\"\r\n",
        "función=valor; // é",
    ];
    for source in sources {
        for language in all_languages() {
            let tokens = highlight(source, Some(language));
            assert_invariants(source, &tokens);
        }
        let tokens = highlight(source, None);
        assert_invariants(source, &tokens);
    }
}

#[test]
fn long_line_keeps_invariants() {
    let source = "a".repeat(100_000);
    for language in all_languages() {
        let tokens = highlight(&source, Some(language));
        assert_invariants(&source, &tokens);
    }
}

#[test]
fn append_in_arbitrary_chunks_matches_highlight() {
    let mut rng = Rng::new(0x0bad_f00d_cafe_beef);
    for _ in 0..25 {
        let source = random_source(&mut rng, 200);
        for language in all_languages() {
            let expected = highlight(&source, Some(language));
            let mut highlighter = Highlighter::new(Some(language));
            let mut rest = source.as_str();
            while !rest.is_empty() {
                let mut take = rng.below(17) + 1;
                take = take.min(rest.len());
                while !rest.is_char_boundary(take) {
                    take += 1;
                }
                let (chunk, tail) = rest.split_at(take);
                highlighter.append(chunk);
                rest = tail;
            }
            let actual = collect_highlighter(&highlighter);
            assert_eq!(
                actual, expected,
                "mismatch for {language:?} source: {source:?}"
            );
        }
        let expected = highlight(&source, None);
        let mut highlighter = Highlighter::new(None);
        for chunk in source.chars() {
            highlighter.append(&chunk.to_string());
        }
        assert_eq!(collect_highlighter(&highlighter), expected);
    }
}

#[test]
fn seeded_hard_source_chunks_match_highlight() {
    let sources = [
        (
            "rust",
            "/* a /* b */ c */\nlet s = r##\"x \"# y\"##;\nlet l: &'a str = \"z\";\n",
        ),
        (
            "javascript",
            "const s = `a ${foo({ b: `c ${d}` })} e`;\nconst r = /a\\/b[c/]/gi; const q = a / b;\n",
        ),
        ("jsx", "const el = <div a=\"b\">{x}</div>;\n"),
        (
            "python",
            "s = \"\"\"one\ntwo\"\"\"\n@deco\ndef f(x):\n    return f'{x}'\n",
        ),
        ("bash", "cat <<'EOF'\nhello $x\nEOF\necho \"$HOME\"\n"),
        ("html", "<!-- a\nb --><div class=\"x\">a &amp; b</div>\n"),
        (
            "markdown",
            "# Head\n\n```rust\nfn main() {}\n```\n*em* [a](b)\n",
        ),
        ("toml", "title = \"\"\"long\nvalue\"\"\"\n[key]\na = 1\n"),
        ("yaml", "a: |\n  line\n  more\nb: \"quoted\nnext\"\n"),
    ];
    for (name, source) in sources {
        for language in all_languages() {
            let expected = highlight(source, Some(language));
            let mut highlighter = Highlighter::new(Some(language));
            let bytes = source.as_bytes();
            let mut i = 0;
            let mut step = 1;
            while i < source.len() {
                let mut j = (i + step).min(source.len());
                while j < source.len() && !source.is_char_boundary(j) {
                    j += 1;
                }
                let _ = &bytes[i..j];
                highlighter.append(&source[i..j]);
                i = j;
                step = (step * 3) % 13 + 1;
            }
            assert_eq!(
                collect_highlighter(&highlighter),
                expected,
                "mismatch for {name} as {language:?}"
            );
        }
    }
}
