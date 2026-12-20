//! Regression tests for lexer correctness and cost issues.
#![allow(dead_code)]
mod common;

#[allow(unused_imports)]
use common::{assert_invariants, pairs};
use rui_code::{Highlighter, Language, TokenKind, highlight};

fn last_line_pairs(source: &str, language: Language) -> Vec<(TokenKind, &str)> {
    let start = source.rfind('\n').map_or(0, |i| i + 1);
    let tokens = highlight(source, Some(language));
    assert_invariants(source, &tokens);
    let result: Vec<_> = tokens
        .iter()
        .filter(|token| token.range.start >= start)
        .map(|token| (token.kind, &source[token.range.clone()]))
        .collect();
    result
}

fn line_pairs(source: &str, language: Language, line: usize) -> Vec<(TokenKind, &str)> {
    let mut highlighter = Highlighter::new(Some(language));
    highlighter.set_source(source);
    let tokens = highlighter.tokens_of_line(line);
    let result: Vec<_> = tokens
        .iter()
        .map(|token| (token.kind, &source[token.range.clone()]))
        .collect();
    result
}

fn kinds_of(source: &str, language: Language, text: &str) -> Vec<TokenKind> {
    let tokens = highlight(source, Some(language));
    assert_invariants(source, &tokens);
    tokens
        .iter()
        .filter(|token| &source[token.range.clone()] == text)
        .map(|token| token.kind)
        .collect()
}

fn kind_at_byte(source: &str, language: Language, pos: usize) -> TokenKind {
    let tokens = highlight(source, Some(language));
    assert_invariants(source, &tokens);
    tokens
        .iter()
        .find(|token| token.range.start <= pos && pos < token.range.end)
        .map(|token| token.kind)
        .expect("no token at byte")
}

fn kind_nth(source: &str, language: Language, text: &str, nth: usize) -> TokenKind {
    let mut searched = 0;
    let mut found = 0;
    while let Some(rel) = source[searched..].find(text) {
        let offset = searched + rel;
        if found == nth {
            return kind_at_byte(source, language, offset);
        }
        found += 1;
        searched = offset + text.len();
    }
    panic!("occurrence {nth} of {text:?} not found");
}

fn kind_in(source: &str, language: Language, snippet: &str, word: &str) -> TokenKind {
    let start = source.find(snippet).expect("snippet not found");
    let word_rel = snippet.find(word).expect("word not in snippet");
    kind_at_byte(source, language, start + word_rel)
}

#[cfg(feature = "rust")]
#[test]
fn rust_multiline_string_keeps_state() {
    let source = "let q = \"SELECT *\n  FROM t\";\nlet b = b\"one\ntwo\";\nlet c = c\"three\nfour\";\nlet sentinel = 1;";
    assert_eq!(
        last_line_pairs(source, Language::Rust),
        vec![
            (TokenKind::Keyword, "let"),
            (TokenKind::Plain, " sentinel "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Rust, 0),
        vec![
            (TokenKind::Keyword, "let"),
            (TokenKind::Plain, " q "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::String, "\"SELECT *"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Rust, 1),
        vec![
            (TokenKind::String, "  FROM t\""),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        kinds_of(source, Language::Rust, "\"SELECT *"),
        vec![TokenKind::String]
    );
    assert_eq!(
        kinds_of(source, Language::Rust, "b\"one"),
        vec![TokenKind::String]
    );
    assert_eq!(
        kinds_of(source, Language::Rust, "c\"three"),
        vec![TokenKind::String]
    );
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_generics_are_not_jsx() {
    let sources = [
        "const id = <T,>(x: T) => x;\nconst sentinel = 1;",
        "<T>(x: T) => x;\nconst sentinel = 1;",
        "<T extends U>(x: T) => x;\nconst sentinel = 1;",
        "type F = <T>(x: T) => T;\nconst sentinel = 1;",
    ];
    for source in sources {
        assert_eq!(
            last_line_pairs(source, Language::TypeScript),
            vec![
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " sentinel "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1"),
                (TokenKind::Punctuation, ";"),
            ],
            "source: {source:?}"
        );
    }
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_jsx_still_works() {
    let source = "const el = <Foo>(text)</Foo>;\nconst sentinel = 1;";
    assert_eq!(
        kinds_of(source, Language::TypeScript, "Foo"),
        vec![TokenKind::Tag, TokenKind::Tag]
    );
    assert_eq!(
        last_line_pairs(source, Language::TypeScript),
        vec![
            (TokenKind::Keyword, "const"),
            (TokenKind::Plain, " sentinel "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
        ]
    );
}

#[cfg(feature = "bash")]
#[test]
fn bash_arithmetic_is_not_a_heredoc() {
    let source = "#!/bin/bash\necho $((1 << 2))\n(( x << 1 ))\nlet \"a=1<<2\"\necho sentinel";
    assert_eq!(
        last_line_pairs(source, Language::Bash),
        vec![
            (TokenKind::Function, "echo"),
            (TokenKind::Plain, " sentinel"),
        ]
    );
    assert_eq!(
        kinds_of(source, Language::Bash, "\"a=1<<2\""),
        vec![TokenKind::String]
    );
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_plain_scalar_apostrophe() {
    let source = "name: don't stop\nlast: value";
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "last"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Yaml, 0),
        vec![
            (TokenKind::Property, "name"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " don't stop\n"),
        ]
    );
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_angle_in_plain_scalar_is_not_block_header() {
    let source = "run: echo hi > out.txt\nlast: value";
    assert_eq!(
        line_pairs(source, Language::Yaml, 0),
        vec![
            (TokenKind::Property, "run"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " echo hi > out.txt\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "last"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_block_scalar_uses_key_column() {
    let source = "- run: |\n    npm ci\n  name: x\nlast: value";
    assert_eq!(
        line_pairs(source, Language::Yaml, 2),
        vec![
            (TokenKind::Plain, "  "),
            (TokenKind::Property, "name"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " x\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "last"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_quote_closes_at_line_start() {
    let source = "desc: \"line\n\"\nlast: value";
    assert_eq!(
        line_pairs(source, Language::Yaml, 1),
        vec![(TokenKind::String, "\""), (TokenKind::Plain, "\n"),]
    );
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "last"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );
}

#[cfg(feature = "html")]
#[test]
fn html_multiline_attribute_string() {
    let source = "<div class=\"a\n  b\">text</div>\n<p>last</p>";
    assert_eq!(
        line_pairs(source, Language::Html, 1),
        vec![
            (TokenKind::String, "  b\""),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "text"),
            (TokenKind::Punctuation, "</"),
            (TokenKind::Tag, "div"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, Language::Html),
        vec![
            (TokenKind::Punctuation, "<"),
            (TokenKind::Tag, "p"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "last"),
            (TokenKind::Punctuation, "</"),
            (TokenKind::Tag, "p"),
            (TokenKind::Punctuation, ">"),
        ]
    );
}

#[cfg(any(feature = "typescript", feature = "javascript"))]
#[test]
fn jsx_multiline_attribute_string() {
    let language = if cfg!(feature = "typescript") {
        Language::TypeScript
    } else {
        Language::JavaScript
    };
    let source = "const el = <div title=\"line\n  next\">text</div>;\nconst sentinel = 1;";
    assert_eq!(
        line_pairs(source, language, 1),
        vec![
            (TokenKind::String, "  next\""),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "text"),
            (TokenKind::Punctuation, "</"),
            (TokenKind::Tag, "div"),
            (TokenKind::Punctuation, ">;"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, language),
        vec![
            (TokenKind::Keyword, "const"),
            (TokenKind::Plain, " sentinel "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
        ]
    );
}

#[cfg(any(feature = "typescript", feature = "javascript"))]
#[test]
fn jsx_attribute_string_has_no_backslash_escape() {
    let language = if cfg!(feature = "typescript") {
        Language::TypeScript
    } else {
        Language::JavaScript
    };
    let source = "const el = <div title=\"a\\\" class=\"b\">x</div>;";
    assert_eq!(
        pairs(source, &highlight(source, Some(language))),
        vec![
            (TokenKind::Keyword, "const"),
            (TokenKind::Plain, " el "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "<"),
            (TokenKind::Tag, "div"),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "title"),
            (TokenKind::Operator, "="),
            (TokenKind::String, "\"a\\\""),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "class"),
            (TokenKind::Operator, "="),
            (TokenKind::String, "\"b\""),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "x"),
            (TokenKind::Punctuation, "</"),
            (TokenKind::Tag, "div"),
            (TokenKind::Punctuation, ">;"),
        ]
    );
}

#[cfg(feature = "html")]
#[test]
fn html_script_and_style_are_raw_text() {
    let source = "<script>\nconst x = i<n ? 1 : 2;\n</script>\n<style>\n.a { color: red; }\n</style>\n<p>last</p>";
    let script_line = line_pairs(source, Language::Html, 1);
    assert!(
        script_line.iter().all(|(kind, _)| *kind != TokenKind::Tag),
        "script content opened a tag: {script_line:?}"
    );
    if cfg!(any(feature = "javascript", feature = "typescript")) {
        assert_eq!(
            script_line,
            vec![
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " x "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " i"),
                (TokenKind::Operator, "<"),
                (TokenKind::Plain, "n "),
                (TokenKind::Punctuation, "?"),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "2"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, "\n"),
            ]
        );
    } else {
        assert_eq!(
            script_line,
            vec![(TokenKind::Plain, "const x = i<n ? 1 : 2;\n")]
        );
    }
    let style_line = line_pairs(source, Language::Html, 4);
    if cfg!(feature = "css") {
        assert!(
            style_line
                .iter()
                .any(|(kind, text)| *kind == TokenKind::Property && *text == "color"),
            "style content not highlighted: {style_line:?}"
        );
    } else {
        assert_eq!(style_line, vec![(TokenKind::Plain, ".a { color: red; }\n")]);
    }
    assert_eq!(
        last_line_pairs(source, Language::Html),
        vec![
            (TokenKind::Punctuation, "<"),
            (TokenKind::Tag, "p"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "last"),
            (TokenKind::Punctuation, "</"),
            (TokenKind::Tag, "p"),
            (TokenKind::Punctuation, ">"),
        ]
    );
}

#[cfg(feature = "javascript")]
#[test]
fn js_methods_and_object_keys_are_not_keywords() {
    let source = "map.get(key);\nmap.set(id, v);\nArray.from(x);\npromise.catch(f);\nobj.type;\nconst o = { type: \"button\", label: x };";
    assert_eq!(
        line_pairs(source, Language::JavaScript, 0),
        vec![
            (TokenKind::Plain, "map"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Function, "get"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Plain, "key"),
            (TokenKind::Punctuation, ");"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::JavaScript, 1),
        vec![
            (TokenKind::Plain, "map"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Function, "set"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Plain, "id"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " v"),
            (TokenKind::Punctuation, ");"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::JavaScript, 2),
        vec![
            (TokenKind::Type, "Array"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Function, "from"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Plain, "x"),
            (TokenKind::Punctuation, ");"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::JavaScript, 3),
        vec![
            (TokenKind::Plain, "promise"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Function, "catch"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Plain, "f"),
            (TokenKind::Punctuation, ");"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::JavaScript, 4),
        vec![
            (TokenKind::Plain, "obj"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "type"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        kinds_of(source, Language::JavaScript, "type"),
        vec![TokenKind::Property, TokenKind::Property]
    );
    assert_eq!(
        line_pairs(source, Language::JavaScript, 5),
        vec![
            (TokenKind::Keyword, "const"),
            (TokenKind::Plain, " o "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "type"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::String, "\"button\""),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "label"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " x "),
            (TokenKind::Punctuation, "};"),
        ]
    );
}

#[cfg(feature = "javascript")]
#[test]
fn js_contextual_words_only_in_position() {
    let source = "const get = 1;\nconst set = 2;\nconst of = 3;\nconst from = 4;\nconst async = 5;\nconst static = 6;\nasync function run() {}\nconst string = \"x\";\nconst number = 1;";
    for (line, word) in [
        (0, "get"),
        (1, "set"),
        (2, "of"),
        (3, "from"),
        (4, "async"),
        (5, "static"),
        (7, "string"),
        (8, "number"),
    ] {
        let line_text = source.split('\n').nth(line).unwrap();
        assert_eq!(
            kind_nth(line_text, Language::JavaScript, word, 0),
            TokenKind::Plain,
            "word {word} on line {line}"
        );
    }
    let async_line = source.split('\n').nth(6).unwrap();
    assert_eq!(
        kind_nth(async_line, Language::JavaScript, "async", 0),
        TokenKind::Keyword
    );
    assert_eq!(
        kind_nth(async_line, Language::JavaScript, "run", 0),
        TokenKind::Function
    );
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_contextual_words_and_properties() {
    let lines = [
        "obj.type;",
        "const o = { type: \"button\" };",
        "const type = 1;",
        "type F = <T>(x: T) => T;",
        "let s: string;",
        "function f() { return typeof s === 'string'; }",
    ];
    assert_eq!(
        kind_nth(lines[0], Language::TypeScript, "type", 0),
        TokenKind::Property
    );
    assert_eq!(
        kind_nth(lines[1], Language::TypeScript, "type", 0),
        TokenKind::Property
    );
    assert_eq!(
        kind_nth(lines[2], Language::TypeScript, "type", 0),
        TokenKind::Plain
    );
    assert_eq!(
        kind_nth(lines[3], Language::TypeScript, "type", 0),
        TokenKind::Keyword
    );
    assert_eq!(
        kind_nth(lines[4], Language::TypeScript, "string", 0),
        TokenKind::Type
    );
}

#[test]
fn expect_flags_clear_on_punctuation() {
    #[cfg(feature = "javascript")]
    {
        let source = "function (req, res) { return req; }";
        assert_eq!(
            kinds_of(source, Language::JavaScript, "req"),
            vec![TokenKind::Plain]
        );
    }
    #[cfg(feature = "rust")]
    {
        let source = "callback: fn(Foo);";
        assert_eq!(
            kinds_of(source, Language::Rust, "Foo"),
            vec![TokenKind::Type]
        );
    }
    #[cfg(feature = "c")]
    {
        let source = "enum { A, B };";
        assert_eq!(
            kinds_of(source, Language::C, "A"),
            vec![TokenKind::Constant]
        );
        assert_eq!(
            kinds_of(source, Language::C, "B"),
            vec![TokenKind::Constant]
        );
    }
    #[cfg(feature = "python")]
    {
        let source = "def (Foo): pass";
        assert_eq!(
            kinds_of(source, Language::Python, "Foo"),
            vec![TokenKind::Type]
        );
    }
    #[cfg(feature = "bash")]
    {
        let source = "function 123 foo";
        assert_eq!(kind_nth(source, Language::Bash, "foo", 0), TokenKind::Plain);
    }
}

#[cfg(feature = "rust")]
#[test]
fn rust_contextual_keywords_and_raw_identifiers() {
    let source = "a.union(&other);\na.await;\na.final;\nlet r#type = 1;\nlet union = 2;\nunion Point { x: i32 }";
    assert_eq!(
        line_pairs(source, Language::Rust, 0),
        vec![
            (TokenKind::Plain, "a"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Function, "union"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Operator, "&"),
            (TokenKind::Plain, "other"),
            (TokenKind::Punctuation, ");"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Rust, 1),
        vec![
            (TokenKind::Plain, "a"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Keyword, "await"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Rust, 2),
        vec![
            (TokenKind::Plain, "a"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "final"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Rust, 3),
        vec![
            (TokenKind::Keyword, "let"),
            (TokenKind::Plain, " r#type "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        kind_nth("let union = 2;", Language::Rust, "union", 0),
        TokenKind::Plain
    );
    assert_eq!(
        kind_nth("union Point { x: i32 }", Language::Rust, "union", 0),
        TokenKind::Keyword
    );
}

#[cfg(feature = "python")]
#[test]
fn python_soft_keywords() {
    assert_eq!(
        line_pairs("re.match(p, s)\n", Language::Python, 0),
        vec![
            (TokenKind::Plain, "re"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Function, "match"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Plain, "p"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " s"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs("type(x)\n", Language::Python, 0),
        vec![
            (TokenKind::Function, "type"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Plain, "x"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        kinds_of("match x:\n", Language::Python, "match"),
        vec![TokenKind::Keyword]
    );
    assert_eq!(
        kinds_of("case Point(x, y):\n", Language::Python, "case"),
        vec![TokenKind::Keyword]
    );
    assert_eq!(
        kinds_of("type Alias = int\n", Language::Python, "type"),
        vec![TokenKind::Keyword]
    );
}

#[cfg(feature = "bash")]
#[test]
fn bash_command_position_and_quoted_variables() {
    assert_eq!(
        line_pairs("npm install foo\n", Language::Bash, 0),
        vec![
            (TokenKind::Function, "npm"),
            (TokenKind::Plain, " install foo\n"),
        ]
    );
    assert_eq!(
        line_pairs("docker exec -it app sh\n", Language::Bash, 0),
        vec![
            (TokenKind::Function, "docker"),
            (TokenKind::Plain, " exec -it app sh\n"),
        ]
    );
    assert_eq!(
        line_pairs("git commit --set\n", Language::Bash, 0),
        vec![
            (TokenKind::Function, "git"),
            (TokenKind::Plain, " commit --set\n"),
        ]
    );
    assert_eq!(
        line_pairs("A=1 npm test\n", Language::Bash, 0),
        vec![
            (TokenKind::Variable, "A"),
            (TokenKind::Operator, "="),
            (TokenKind::Number, "1"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "npm"),
            (TokenKind::Plain, " test\n"),
        ]
    );
    let line = "\"hi $name ${HOME} $(date)\"\n";
    assert_eq!(
        line_pairs(line, Language::Bash, 0),
        vec![
            (TokenKind::String, "\"hi "),
            (TokenKind::Variable, "$name"),
            (TokenKind::String, " "),
            (TokenKind::Variable, "${HOME}"),
            (TokenKind::String, " "),
            (TokenKind::Variable, "$(date)"),
            (TokenKind::String, "\""),
            (TokenKind::Plain, "\n"),
        ]
    );
}

#[cfg(feature = "bash")]
#[test]
fn bash_first_word_after_operators_is_function() {
    let source = "echo hi | grep x && ls -l || wc -l; cat f\n";
    assert_eq!(
        kinds_of(source, Language::Bash, "grep"),
        vec![TokenKind::Function]
    );
    assert_eq!(
        kinds_of(source, Language::Bash, "ls"),
        vec![TokenKind::Function]
    );
    assert_eq!(
        kinds_of(source, Language::Bash, "wc"),
        vec![TokenKind::Function]
    );
    assert_eq!(
        kinds_of(source, Language::Bash, "cat"),
        vec![TokenKind::Function]
    );
    let source = "$(npm test)\n";
    assert_eq!(
        kinds_of(source, Language::Bash, "npm"),
        vec![TokenKind::Function]
    );
}

#[cfg(feature = "css")]
#[test]
fn css_nested_rules_and_declarations() {
    let source = "@media (min-width: 600px) {\n  .card {\n    color: red;\n  }\n}\n@layer base {\n  .grid > .item { display: grid; }\n}\n.wrap {\n  color: red;\n  &:hover {\n    background: blue;\n  }\n  margin: 0;\n}\n@supports (display: grid) {\n  .x { gap: 4px; }\n}";
    assert_eq!(
        kind_in(source, Language::Css, ".card {", "card"),
        TokenKind::Tag
    );
    assert_eq!(
        kind_in(source, Language::Css, "color: red", "color"),
        TokenKind::Property
    );
    assert_eq!(
        kind_in(source, Language::Css, ".grid > .item", "grid"),
        TokenKind::Tag
    );
    assert_eq!(
        kind_in(source, Language::Css, ".grid > .item", "item"),
        TokenKind::Tag
    );
    assert_eq!(
        kind_in(source, Language::Css, ".item { display", "display"),
        TokenKind::Property
    );
    assert_eq!(
        kind_in(source, Language::Css, "background: blue", "background"),
        TokenKind::Property
    );
    assert_eq!(
        kind_in(source, Language::Css, "margin: 0", "margin"),
        TokenKind::Property
    );
    assert_eq!(
        kind_in(source, Language::Css, "gap: 4px", "gap"),
        TokenKind::Property
    );
    assert_eq!(
        kind_in(source, Language::Css, "&:hover", "hover"),
        TokenKind::Keyword
    );
}

#[cfg(feature = "markdown")]
#[test]
fn markdown_underscores_inside_words() {
    assert_eq!(
        line_pairs("call snake_case_name now\n", Language::Markdown, 0),
        vec![(TokenKind::Plain, "call snake_case_name now\n")]
    );
    assert_eq!(
        line_pairs("_real_ and __strong__\n", Language::Markdown, 0),
        vec![
            (TokenKind::Emphasis, "_real_"),
            (TokenKind::Plain, " and "),
            (TokenKind::Emphasis, "__strong__"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs("_foo_bar_\n", Language::Markdown, 0),
        vec![(TokenKind::Emphasis, "_foo_bar_"), (TokenKind::Plain, "\n"),]
    );
}

#[cfg(any(feature = "typescript", feature = "javascript"))]
#[test]
fn js_nesting_cap_is_bounded() {
    let language = if cfg!(feature = "typescript") {
        Language::TypeScript
    } else {
        Language::JavaScript
    };
    let mut source = String::from("const html = <div>\n");
    for _ in 0..310 {
        source.push_str("<div>\n");
    }
    source.push_str("const sentinel = 1;\n");
    let mut highlighter = Highlighter::new(Some(language));
    highlighter.set_source(&source);
    assert_eq!(
        pairs(&source, highlighter.tokens_of_line(300)),
        vec![(TokenKind::Plain, "<div>\n")]
    );
    assert_eq!(
        line_pairs(&source, language, 300),
        vec![(TokenKind::Plain, "<div>\n")]
    );
}

#[cfg(feature = "bash")]
#[test]
fn bash_heredoc_cap_is_bounded() {
    let mut source = String::from("cat");
    for _ in 0..300 {
        source.push_str(" <<E");
    }
    source.push('\n');
    for _ in 0..256 {
        source.push_str("E\n");
    }
    source.push_str("echo sentinel\n");
    let last_line = source.lines().count() - 1;
    assert_eq!(
        line_pairs(&source, Language::Bash, last_line),
        vec![
            (TokenKind::Function, "echo"),
            (TokenKind::Plain, " sentinel\n"),
        ]
    );
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_anchor_and_tag_keep_value_start() {
    let cases: &[(&str, &[(TokenKind, &str)])] = &[
        (
            "key: !!str |\n  body\nnext: value",
            &[
                (TokenKind::Property, "key"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Attribute, "!!str"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "|"),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "key: &a |\n  body\nnext: value",
            &[
                (TokenKind::Property, "key"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Attribute, "&a"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "|"),
                (TokenKind::Plain, "\n"),
            ],
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(
            line_pairs(source, Language::Yaml, 0),
            *expected,
            "{source:?}"
        );
        assert_eq!(
            line_pairs(source, Language::Yaml, 1),
            vec![(TokenKind::String, "  body"), (TokenKind::Plain, "\n")],
            "{source:?}"
        );
        assert_eq!(
            last_line_pairs(source, Language::Yaml),
            vec![
                (TokenKind::Property, "next"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " value"),
            ],
            "{source:?}"
        );
    }

    let source = "key: !tag \"text\"\nnext: value";
    assert_eq!(
        line_pairs(source, Language::Yaml, 0),
        vec![
            (TokenKind::Property, "key"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "!tag"),
            (TokenKind::Plain, " "),
            (TokenKind::String, "\"text\""),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "next"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );

    let source = "key: &a \"multi\nline\"\nnext: value";
    assert_eq!(
        line_pairs(source, Language::Yaml, 0),
        vec![
            (TokenKind::Property, "key"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "&a"),
            (TokenKind::Plain, " "),
            (TokenKind::String, "\"multi"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Yaml, 1),
        vec![(TokenKind::String, "line\""), (TokenKind::Plain, "\n")]
    );
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "next"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_key_after_anchor_or_tag() {
    let source = "- &a name: x\n  other: y\nnext: value";
    assert_eq!(
        line_pairs(source, Language::Yaml, 0),
        vec![
            (TokenKind::Punctuation, "-"),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "&a"),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "name"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " x\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::Yaml, 1),
        vec![
            (TokenKind::Plain, "  "),
            (TokenKind::Property, "other"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " y\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "next"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );

    let source = "- !tag name: x\nnext: value";
    assert_eq!(
        line_pairs(source, Language::Yaml, 0),
        vec![
            (TokenKind::Punctuation, "-"),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "!tag"),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "name"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " x\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, Language::Yaml),
        vec![
            (TokenKind::Property, "next"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " value"),
        ]
    );
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_interface_extends() {
    assert_eq!(
        line_pairs("interface A extends B {\n", Language::TypeScript, 0),
        vec![
            (TokenKind::Keyword, "interface"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "A"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "extends"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "B"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(
            "export interface A extends B, C {\n",
            Language::TypeScript,
            0
        ),
        vec![
            (TokenKind::Keyword, "export"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "interface"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "A"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "extends"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "B"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "C"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, "\n"),
        ]
    );
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_declarations_brace_on_next_line() {
    let source = "interface A\n{\n  id: number;\n}\nenum Role\n{\n  Admin\n}\ntype Alias\n= string\nconst sentinel = 1;";
    assert_eq!(
        line_pairs(source, Language::TypeScript, 0),
        vec![
            (TokenKind::Keyword, "interface"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "A"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::TypeScript, 4),
        vec![
            (TokenKind::Keyword, "enum"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "Role"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        line_pairs(source, Language::TypeScript, 8),
        vec![
            (TokenKind::Keyword, "type"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "Alias"),
            (TokenKind::Plain, "\n"),
        ]
    );
    assert_eq!(
        last_line_pairs(source, Language::TypeScript),
        vec![
            (TokenKind::Keyword, "const"),
            (TokenKind::Plain, " sentinel "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
        ]
    );
}
