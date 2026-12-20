//! Table tests with exact tokens for every language.
mod common;

#[allow(unused_imports)]
use common::assert_tokens;
use rui_code::{Language, TokenKind};

#[allow(dead_code)]
type Case<'a> = (&'a str, &'a str, &'a [(TokenKind, &'a str)]);

#[test]
fn language_names_and_aliases() {
    assert_eq!(TokenKind::Plain, TokenKind::Plain);
    assert_eq!(Language::from_name("unknown-language"), None);
    assert_eq!(Language::from_name(""), None);

    #[cfg(feature = "rust")]
    {
        for alias in ["rust", "RS", ".rs"] {
            assert_eq!(Language::from_name(alias), Some(Language::Rust));
        }
        assert_eq!(Language::from_name("rust").unwrap().name(), "Rust");
    }
    #[cfg(not(feature = "rust"))]
    assert_eq!(Language::from_name("rust"), None);

    #[cfg(feature = "typescript")]
    {
        for alias in ["typescript", "ts", "TSX", ".tsx"] {
            assert_eq!(Language::from_name(alias), Some(Language::TypeScript));
        }
        assert_eq!(Language::TypeScript.name(), "TypeScript");
    }
    #[cfg(feature = "javascript")]
    {
        for alias in ["javascript", "js", "JSX", ".js"] {
            assert_eq!(Language::from_name(alias), Some(Language::JavaScript));
        }
        assert_eq!(Language::JavaScript.name(), "JavaScript");
    }
    #[cfg(feature = "python")]
    {
        for alias in ["python", "py", "PYI", ".py"] {
            assert_eq!(Language::from_name(alias), Some(Language::Python));
        }
        assert_eq!(Language::Python.name(), "Python");
    }
    #[cfg(feature = "json")]
    {
        assert_eq!(Language::from_name("JSON"), Some(Language::Json));
        assert_eq!(Language::Json.name(), "JSON");
    }
    #[cfg(feature = "toml")]
    {
        assert_eq!(Language::from_name("toml"), Some(Language::Toml));
        assert_eq!(Language::Toml.name(), "TOML");
    }
    #[cfg(feature = "yaml")]
    {
        for alias in ["yaml", "yml", "YML"] {
            assert_eq!(Language::from_name(alias), Some(Language::Yaml));
        }
        assert_eq!(Language::Yaml.name(), "YAML");
    }
    #[cfg(feature = "html")]
    {
        for alias in ["html", "htm", "XHTML"] {
            assert_eq!(Language::from_name(alias), Some(Language::Html));
        }
        assert_eq!(Language::Html.name(), "HTML");
    }
    #[cfg(feature = "css")]
    {
        assert_eq!(Language::from_name("CSS"), Some(Language::Css));
        assert_eq!(Language::Css.name(), "CSS");
    }
    #[cfg(feature = "bash")]
    {
        for alias in ["bash", "sh", "ZSH", "shell"] {
            assert_eq!(Language::from_name(alias), Some(Language::Bash));
        }
        assert_eq!(Language::Bash.name(), "Bash");
    }
    #[cfg(feature = "sql")]
    {
        for alias in ["sql", "postgres", "MySQL"] {
            assert_eq!(Language::from_name(alias), Some(Language::Sql));
        }
        assert_eq!(Language::Sql.name(), "SQL");
    }
    #[cfg(feature = "go")]
    {
        for alias in ["go", "GOLANG"] {
            assert_eq!(Language::from_name(alias), Some(Language::Go));
        }
        assert_eq!(Language::Go.name(), "Go");
    }
    #[cfg(feature = "c")]
    {
        for alias in ["c", "H"] {
            assert_eq!(Language::from_name(alias), Some(Language::C));
        }
        assert_eq!(Language::C.name(), "C");
    }
    #[cfg(feature = "cpp")]
    {
        for alias in ["cpp", "c++", "CC", "hpp"] {
            assert_eq!(Language::from_name(alias), Some(Language::Cpp));
        }
        assert_eq!(Language::Cpp.name(), "C++");
    }
    #[cfg(feature = "markdown")]
    {
        for alias in ["markdown", "md", "MD"] {
            assert_eq!(Language::from_name(alias), Some(Language::Markdown));
        }
        assert_eq!(Language::Markdown.name(), "Markdown");
    }
    #[cfg(feature = "diff")]
    {
        for alias in ["diff", "patch", "PATCH"] {
            assert_eq!(Language::from_name(alias), Some(Language::Diff));
        }
        assert_eq!(Language::Diff.name(), "Diff");
    }
}

#[cfg(feature = "rust")]
#[test]
fn rust_table() {
    let cases: &[Case<'_>] = &[
        (
            "nested block comment",
            "/* a /* b */ c */ let x = 1;",
            &[
                (TokenKind::Comment, "/* a /* b */ c */"),
                (TokenKind::Plain, " "),
                (TokenKind::Keyword, "let"),
                (TokenKind::Plain, " x "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1"),
                (TokenKind::Punctuation, ";"),
            ],
        ),
        (
            "raw strings with hashes",
            "let s = r##\"a \"# b\"##; let t = r\"x\";",
            &[
                (TokenKind::Keyword, "let"),
                (TokenKind::Plain, " s "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "r##\"a \"# b\"##"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, " "),
                (TokenKind::Keyword, "let"),
                (TokenKind::Plain, " t "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "r\"x\""),
                (TokenKind::Punctuation, ";"),
            ],
        ),
        (
            "lifetimes against char literals",
            "'x' 'a 'static '\\'' b'a'",
            &[
                (TokenKind::String, "'x'"),
                (TokenKind::Plain, " "),
                (TokenKind::Lifetime, "'a"),
                (TokenKind::Plain, " "),
                (TokenKind::Lifetime, "'static"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "'\\''"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "b'a'"),
            ],
        ),
        (
            "attributes, keywords and calls",
            "#[derive(Debug)]\nfn main() { let MAX = 0xff_u8; println!(\"hi\"); }",
            &[
                (TokenKind::Punctuation, "#["),
                (TokenKind::Attribute, "derive"),
                (TokenKind::Punctuation, "("),
                (TokenKind::Attribute, "Debug"),
                (TokenKind::Punctuation, ")]"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Keyword, "fn"),
                (TokenKind::Plain, " "),
                (TokenKind::Function, "main"),
                (TokenKind::Punctuation, "()"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "{"),
                (TokenKind::Plain, " "),
                (TokenKind::Keyword, "let"),
                (TokenKind::Plain, " "),
                (TokenKind::Constant, "MAX"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "0xff_u8"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, " "),
                (TokenKind::Function, "println"),
                (TokenKind::Operator, "!"),
                (TokenKind::Punctuation, "("),
                (TokenKind::String, "\"hi\""),
                (TokenKind::Punctuation, ");"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "}"),
            ],
        ),
        (
            "multiline raw string and block comment",
            "let s = r#\"one\ntwo\"#;\n/* open\nstill */\nlet x = 2;",
            &[
                (TokenKind::Keyword, "let"),
                (TokenKind::Plain, " s "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "r#\"one"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "two\"#"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Comment, "/* open"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Comment, "still */"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Keyword, "let"),
                (TokenKind::Plain, " x "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "2"),
                (TokenKind::Punctuation, ";"),
            ],
        ),
    ];
    for (name, source, expected) in cases {
        let _ = name;
        assert_tokens(source, Language::Rust, expected);
    }
}

#[cfg(feature = "typescript")]
#[test]
fn typescript_table() {
    let cases: &[Case<'_>] = &[
        (
            "nested template interpolation",
            "const s = `a ${foo({ b: `c ${d}` })} e`;",
            &[
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " s "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "`a "),
                (TokenKind::Punctuation, "${"),
                (TokenKind::Function, "foo"),
                (TokenKind::Punctuation, "({"),
                (TokenKind::Plain, " "),
                (TokenKind::Property, "b"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "`c "),
                (TokenKind::Punctuation, "${"),
                (TokenKind::Plain, "d"),
                (TokenKind::Punctuation, "}"),
                (TokenKind::String, "`"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "})}"),
                (TokenKind::String, " e`"),
                (TokenKind::Punctuation, ";"),
            ],
        ),
        (
            "regex literal against division",
            "const a = /ab+c/gi; const b = x / y;",
            &[
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " a "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Regexp, "/ab+c/gi"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, " "),
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " b "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " x "),
                (TokenKind::Operator, "/"),
                (TokenKind::Plain, " y"),
                (TokenKind::Punctuation, ";"),
            ],
        ),
        (
            "jsx tags, attributes and expressions",
            "const el = <div className=\"a\">{x}</div>;",
            &[
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " el "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "<"),
                (TokenKind::Tag, "div"),
                (TokenKind::Plain, " "),
                (TokenKind::Attribute, "className"),
                (TokenKind::Operator, "="),
                (TokenKind::String, "\"a\""),
                (TokenKind::Punctuation, ">{"),
                (TokenKind::Plain, "x"),
                (TokenKind::Punctuation, "}</"),
                (TokenKind::Tag, "div"),
                (TokenKind::Punctuation, ">;"),
            ],
        ),
        (
            "typescript declarations and properties",
            "interface User { id: number; name?: string }\nconst u: User = { id: 1, name: \"a\" };",
            &[
                (TokenKind::Keyword, "interface"),
                (TokenKind::Plain, " "),
                (TokenKind::Type, "User"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "{"),
                (TokenKind::Plain, " "),
                (TokenKind::Property, "id"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Type, "number"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, " name"),
                (TokenKind::Punctuation, "?:"),
                (TokenKind::Plain, " "),
                (TokenKind::Type, "string"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "}"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " u"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Type, "User"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "{"),
                (TokenKind::Plain, " "),
                (TokenKind::Property, "id"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1"),
                (TokenKind::Punctuation, ","),
                (TokenKind::Plain, " "),
                (TokenKind::Property, "name"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"a\""),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "};"),
            ],
        ),
    ];
    for (_, source, expected) in cases {
        assert_tokens(source, Language::TypeScript, expected);
    }
}

#[cfg(feature = "javascript")]
#[test]
fn javascript_table() {
    let cases: &[Case<'_>] = &[
        (
            "multiline template and comment",
            "const s = `one\n${a + `two`}\nthree`; /* c\nc2 */ const x = 1;",
            &[
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " s "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "`one"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Punctuation, "${"),
                (TokenKind::Plain, "a "),
                (TokenKind::Operator, "+"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "`two`"),
                (TokenKind::Punctuation, "}"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "three`"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, " "),
                (TokenKind::Comment, "/* c"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Comment, "c2 */"),
                (TokenKind::Plain, " "),
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " x "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1"),
                (TokenKind::Punctuation, ";"),
            ],
        ),
        (
            "jsx in javascript",
            "const el = <div className=\"a\">{x}</div>;",
            &[
                (TokenKind::Keyword, "const"),
                (TokenKind::Plain, " el "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "<"),
                (TokenKind::Tag, "div"),
                (TokenKind::Plain, " "),
                (TokenKind::Attribute, "className"),
                (TokenKind::Operator, "="),
                (TokenKind::String, "\"a\""),
                (TokenKind::Punctuation, ">{"),
                (TokenKind::Plain, "x"),
                (TokenKind::Punctuation, "}</"),
                (TokenKind::Tag, "div"),
                (TokenKind::Punctuation, ">;"),
            ],
        ),
    ];
    for (_, source, expected) in cases {
        assert_tokens(source, Language::JavaScript, expected);
    }
}

#[cfg(feature = "python")]
#[test]
fn python_table() {
    let cases: &[Case<'_>] = &[
        (
            "multiline triple quotes",
            "s = \"\"\"one\ntwo\"\"\"\n",
            &[
                (TokenKind::Plain, "s "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"\"\"one"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "two\"\"\""),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "decorators and definitions",
            "@app.route\nclass Foo:\n    def bar(self, x: int = 1) -> str:\n        return f\"v={x}\"\n",
            &[
                (TokenKind::Attribute, "@app"),
                (TokenKind::Punctuation, "."),
                (TokenKind::Property, "route"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Keyword, "class"),
                (TokenKind::Plain, " "),
                (TokenKind::Type, "Foo"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Plain, "    "),
                (TokenKind::Keyword, "def"),
                (TokenKind::Plain, " "),
                (TokenKind::Function, "bar"),
                (TokenKind::Punctuation, "("),
                (TokenKind::Plain, "self"),
                (TokenKind::Punctuation, ","),
                (TokenKind::Plain, " x"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Type, "int"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1"),
                (TokenKind::Punctuation, ")"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "->"),
                (TokenKind::Plain, " "),
                (TokenKind::Type, "str"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Plain, "        "),
                (TokenKind::Keyword, "return"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "f\"v={x}\""),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "numbers and comments",
            "x = 0xff + 1.5e2 # note\n",
            &[
                (TokenKind::Plain, "x "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "0xff"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "+"),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1.5e2"),
                (TokenKind::Plain, " "),
                (TokenKind::Comment, "# note"),
                (TokenKind::Plain, "\n"),
            ],
        ),
    ];
    for (_, source, expected) in cases {
        assert_tokens(source, Language::Python, expected);
    }
}

#[cfg(feature = "json")]
#[test]
fn json_table() {
    assert_tokens(
        "{\"key\": \"value\", \"n\": -12.5, \"ok\": true, \"a\": [null, false]}",
        Language::Json,
        &[
            (TokenKind::Punctuation, "{"),
            (TokenKind::Property, "\"key\""),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::String, "\"value\""),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "\"n\""),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "-12.5"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "\"ok\""),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "true"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "\"a\""),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "["),
            (TokenKind::Constant, "null"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "false"),
            (TokenKind::Punctuation, "]}"),
        ],
    );
}

#[cfg(feature = "toml")]
#[test]
fn toml_table() {
    let cases: &[Case<'_>] = &[
        (
            "keys, tables and values",
            "title = \"hello\"\n[server]\nport = 8080\nenabled = true\n",
            &[
                (TokenKind::Property, "title"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"hello\""),
                (TokenKind::Plain, "\n"),
                (TokenKind::Punctuation, "["),
                (TokenKind::Property, "server"),
                (TokenKind::Punctuation, "]"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "port"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "8080"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "enabled"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Constant, "true"),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "multiline strings",
            "desc = \"\"\"line\nline2\"\"\"\nraw = '''x\ny'''\n",
            &[
                (TokenKind::Property, "desc"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"\"\"line"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "line2\"\"\""),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "raw"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "'''x"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "y'''"),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "comments, dates and arrays",
            "# c\nwhen = 1979-05-27T07:32:00Z\nlist = [1, 2]\nquoted = \"v\"\n",
            &[
                (TokenKind::Comment, "# c"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "when"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Constant, "1979-05-27T07:32:00Z"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "list"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "["),
                (TokenKind::Number, "1"),
                (TokenKind::Punctuation, ","),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "2"),
                (TokenKind::Punctuation, "]"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "quoted"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"v\""),
                (TokenKind::Plain, "\n"),
            ],
        ),
    ];
    for (_, source, expected) in cases {
        assert_tokens(source, Language::Toml, expected);
    }
}

#[cfg(feature = "yaml")]
#[test]
fn yaml_table() {
    let cases: &[Case<'_>] = &[
        (
            "keys, scalars and list items",
            "# cfg\nname: app\nport: 8080\nenabled: true\nitems:\n  - a\n  - b\n",
            &[
                (TokenKind::Comment, "# cfg"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "name"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " app\n"),
                (TokenKind::Property, "port"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "8080"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "enabled"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Constant, "true"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "items"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Plain, "  "),
                (TokenKind::Punctuation, "-"),
                (TokenKind::Plain, " a\n"),
                (TokenKind::Plain, "  "),
                (TokenKind::Punctuation, "-"),
                (TokenKind::Plain, " b\n"),
            ],
        ),
        (
            "block scalar",
            "script: |\n  echo hi\n  echo bye\nnext: value\n",
            &[
                (TokenKind::Property, "script"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "|"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "  echo hi"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "  echo bye"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "next"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " value\n"),
            ],
        ),
        (
            "anchors, aliases and flow mappings",
            "defaults: &defaults\n  adapter: postgres\n.copy: *defaults\nflow: {a: 1}\n",
            &[
                (TokenKind::Property, "defaults"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Attribute, "&defaults"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Plain, "  "),
                (TokenKind::Property, "adapter"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " postgres\n"),
                (TokenKind::Property, ".copy"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Constant, "*defaults"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Property, "flow"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "{"),
                (TokenKind::Plain, "a"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::Number, "1"),
                (TokenKind::Punctuation, "}"),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "multiline quoted string",
            "desc: \"line\nnext\"\n",
            &[
                (TokenKind::Property, "desc"),
                (TokenKind::Punctuation, ":"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"line"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "next\""),
                (TokenKind::Plain, "\n"),
            ],
        ),
    ];
    for (_, source, expected) in cases {
        assert_tokens(source, Language::Yaml, expected);
    }
}

#[cfg(feature = "html")]
#[test]
fn html_table() {
    assert_tokens(
        "<!DOCTYPE html>\n<div id=\"app\" class='x'>hello &amp; <!-- c\nc2 --></div>\n",
        Language::Html,
        &[
            (TokenKind::Keyword, "<!DOCTYPE html>"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Punctuation, "<"),
            (TokenKind::Tag, "div"),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "id"),
            (TokenKind::Operator, "="),
            (TokenKind::String, "\"app\""),
            (TokenKind::Plain, " "),
            (TokenKind::Attribute, "class"),
            (TokenKind::Operator, "="),
            (TokenKind::String, "'x'"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "hello "),
            (TokenKind::Constant, "&amp;"),
            (TokenKind::Plain, " "),
            (TokenKind::Comment, "<!-- c"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Comment, "c2 -->"),
            (TokenKind::Punctuation, "</"),
            (TokenKind::Tag, "div"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "\n"),
        ],
    );
}

#[cfg(feature = "css")]
#[test]
fn css_table() {
    let source = "/* c\nc2 */\n.card, #id:hover {\n  color: #fff;\n  margin: 1.5rem 10px;\n  background: rgb(0, 0, 0) !important;\n}\n@media (max-width: 600px) { .x { display: none; } }\n";
    assert_tokens(
        source,
        Language::Css,
        &[
            (TokenKind::Comment, "/* c"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Comment, "c2 */"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Tag, "card"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "#"),
            (TokenKind::Tag, "id"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Keyword, "hover"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "  "),
            (TokenKind::Property, "color"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "#fff"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "  "),
            (TokenKind::Property, "margin"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1.5rem"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "10px"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "  "),
            (TokenKind::Property, "background"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "rgb"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Number, "0"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "0"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "0"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "!important"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "@media"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "("),
            (TokenKind::Tag, "max-width"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "600px"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "."),
            (TokenKind::Tag, "x"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Property, "display"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "none"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
        ],
    );
}

#[cfg(feature = "bash")]
#[test]
fn bash_table() {
    let cases: &[Case<'_>] = &[
        (
            "heredoc, variables and strings",
            "#!/bin/bash\nname=\"world\"\ncat <<-'EOF'\n\tHello $name\n\tEOF\necho \"hi $name\" ${HOME} $((1+2))\n",
            &[
                (TokenKind::Comment, "#!/bin/bash"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Variable, "name"),
                (TokenKind::Operator, "="),
                (TokenKind::String, "\"world\""),
                (TokenKind::Plain, "\n"),
                (TokenKind::Function, "cat"),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "<<-"),
                (TokenKind::String, "'EOF'"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "\tHello $name"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "\tEOF"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Function, "echo"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"hi "),
                (TokenKind::Variable, "$name"),
                (TokenKind::String, "\""),
                (TokenKind::Plain, " "),
                (TokenKind::Variable, "${HOME}"),
                (TokenKind::Plain, " "),
                (TokenKind::Variable, "$"),
                (TokenKind::Punctuation, "(("),
                (TokenKind::Number, "1"),
                (TokenKind::Operator, "+"),
                (TokenKind::Number, "2"),
                (TokenKind::Punctuation, "))"),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "functions and keywords",
            "function greet() {\n  local who=$1 # c\n  if [ \"$who\" = \"x\" ]; then echo hi; fi\n}\ngreet\n",
            &[
                (TokenKind::Keyword, "function"),
                (TokenKind::Plain, " "),
                (TokenKind::Function, "greet"),
                (TokenKind::Punctuation, "()"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "{"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Plain, "  "),
                (TokenKind::Keyword, "local"),
                (TokenKind::Plain, " "),
                (TokenKind::Variable, "who"),
                (TokenKind::Operator, "="),
                (TokenKind::Variable, "$1"),
                (TokenKind::Plain, " "),
                (TokenKind::Comment, "# c"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Plain, "  "),
                (TokenKind::Keyword, "if"),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "["),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\""),
                (TokenKind::Variable, "$who"),
                (TokenKind::String, "\""),
                (TokenKind::Plain, " "),
                (TokenKind::Operator, "="),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"x\""),
                (TokenKind::Plain, " "),
                (TokenKind::Punctuation, "];"),
                (TokenKind::Plain, " "),
                (TokenKind::Keyword, "then"),
                (TokenKind::Plain, " "),
                (TokenKind::Function, "echo"),
                (TokenKind::Plain, " hi"),
                (TokenKind::Punctuation, ";"),
                (TokenKind::Plain, " "),
                (TokenKind::Keyword, "fi"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Punctuation, "}"),
                (TokenKind::Plain, "\n"),
                (TokenKind::Function, "greet"),
                (TokenKind::Plain, "\n"),
            ],
        ),
        (
            "multiline double quote",
            "echo \"line\nnext\"\n",
            &[
                (TokenKind::Function, "echo"),
                (TokenKind::Plain, " "),
                (TokenKind::String, "\"line"),
                (TokenKind::Plain, "\n"),
                (TokenKind::String, "next\""),
                (TokenKind::Plain, "\n"),
            ],
        ),
    ];
    for (_, source, expected) in cases {
        assert_tokens(source, Language::Bash, expected);
    }
}

#[cfg(feature = "sql")]
#[test]
fn sql_table() {
    let source = "-- c\nSELECT u.id, COUNT(*) AS n\nFROM users u\nWHERE u.name = 'O''Brien' AND u.active = TRUE /* c\nc2 */\nGROUP BY u.id;\n";
    assert_tokens(
        source,
        Language::Sql,
        &[
            (TokenKind::Comment, "-- c"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "SELECT"),
            (TokenKind::Plain, " u"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "id"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "COUNT"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Operator, "*"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "AS"),
            (TokenKind::Plain, " n\n"),
            (TokenKind::Keyword, "FROM"),
            (TokenKind::Plain, " users u\n"),
            (TokenKind::Keyword, "WHERE"),
            (TokenKind::Plain, " u"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "name"),
            (TokenKind::Plain, " "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::String, "'O''Brien'"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "AND"),
            (TokenKind::Plain, " u"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "active"),
            (TokenKind::Plain, " "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "TRUE"),
            (TokenKind::Plain, " "),
            (TokenKind::Comment, "/* c"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Comment, "c2 */"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "GROUP"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "BY"),
            (TokenKind::Plain, " u"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "id"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ],
    );
}

#[cfg(feature = "go")]
#[test]
fn go_table() {
    let source = "package main\n\nimport \"fmt\"\n\ntype Point struct { X, Y int }\n\nfunc (p *Point) Len() int {\n\treturn p.X + p.Y // c\n}\n\nfunc main() { fmt.Println(\"hi\", `raw\nstr`) }\n";
    assert_tokens(
        source,
        Language::Go,
        &[
            (TokenKind::Keyword, "package"),
            (TokenKind::Plain, " main\n"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "import"),
            (TokenKind::Plain, " "),
            (TokenKind::String, "\"fmt\""),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "type"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "Point"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "struct"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "X"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "Y"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "int"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "func"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "("),
            (TokenKind::Plain, "p "),
            (TokenKind::Operator, "*"),
            (TokenKind::Type, "Point"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "Len"),
            (TokenKind::Punctuation, "()"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "int"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "\t"),
            (TokenKind::Keyword, "return"),
            (TokenKind::Plain, " p"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "X"),
            (TokenKind::Plain, " "),
            (TokenKind::Operator, "+"),
            (TokenKind::Plain, " p"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Property, "Y"),
            (TokenKind::Plain, " "),
            (TokenKind::Comment, "// c"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "func"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "main"),
            (TokenKind::Punctuation, "()"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " fmt"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Function, "Println"),
            (TokenKind::Punctuation, "("),
            (TokenKind::String, "\"hi\""),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::String, "`raw"),
            (TokenKind::Plain, "\n"),
            (TokenKind::String, "str`"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
        ],
    );
}

#[cfg(feature = "c")]
#[test]
fn c_table() {
    let source = "#include <stdio.h>\n/* c\nc2 */\nstruct Point { int x; };\nint add(int a, int b) { return a + b; }\nint main(void) { char c = 'a'; printf(\"hi\\n\", c); return 0; }\n";
    assert_tokens(
        source,
        Language::C,
        &[
            (TokenKind::Attribute, "#include"),
            (TokenKind::Plain, " "),
            (TokenKind::String, "<stdio.h>"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Comment, "/* c"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Comment, "c2 */"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "struct"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "Point"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " x"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "};"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "add"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " a"),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " b"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "return"),
            (TokenKind::Plain, " a "),
            (TokenKind::Operator, "+"),
            (TokenKind::Plain, " b"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "main"),
            (TokenKind::Punctuation, "("),
            (TokenKind::Keyword, "void"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "char"),
            (TokenKind::Plain, " c "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::String, "'a'"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "printf"),
            (TokenKind::Punctuation, "("),
            (TokenKind::String, "\"hi\\n\""),
            (TokenKind::Punctuation, ","),
            (TokenKind::Plain, " c"),
            (TokenKind::Punctuation, ");"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "return"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "0"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
        ],
    );
}

#[cfg(feature = "cpp")]
#[test]
fn cpp_table() {
    let source = "#include <vector>\nnamespace app {\nclass Foo { public: int bar() const { auto x = 1.5f; return nullptr == nullptr ? 0 : 1; } };\n}\n";
    assert_tokens(
        source,
        Language::Cpp,
        &[
            (TokenKind::Attribute, "#include"),
            (TokenKind::Plain, " "),
            (TokenKind::String, "<vector>"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "namespace"),
            (TokenKind::Plain, " app "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "class"),
            (TokenKind::Plain, " "),
            (TokenKind::Type, "Foo"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "public"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " "),
            (TokenKind::Function, "bar"),
            (TokenKind::Punctuation, "()"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "const"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "auto"),
            (TokenKind::Plain, " x "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1.5f"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, " "),
            (TokenKind::Keyword, "return"),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "nullptr"),
            (TokenKind::Plain, " "),
            (TokenKind::Operator, "=="),
            (TokenKind::Plain, " "),
            (TokenKind::Constant, "nullptr"),
            (TokenKind::Plain, " "),
            (TokenKind::Operator, "?"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "0"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "};"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
        ],
    );
}

#[cfg(feature = "markdown")]
#[test]
fn markdown_table() {
    let source = "# Title\n\nSome **bold** and *em* and `code` and [link](https://example.com).\n\n- item\n1. ordered\n> quote\n\n```rust\nfn main() {}\n```\n";
    assert_tokens(
        source,
        Language::Markdown,
        &[
            (TokenKind::Heading, "# Title"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, "Some "),
            (TokenKind::Emphasis, "**bold**"),
            (TokenKind::Plain, " and "),
            (TokenKind::Emphasis, "*em*"),
            (TokenKind::Plain, " and "),
            (TokenKind::String, "`code`"),
            (TokenKind::Plain, " and [link"),
            (TokenKind::Punctuation, "]("),
            (TokenKind::Link, "https://example.com"),
            (TokenKind::Punctuation, ")"),
            (TokenKind::Plain, ".\n"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Punctuation, "-"),
            (TokenKind::Plain, " item\n"),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, "."),
            (TokenKind::Plain, " ordered\n"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, " quote\n"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "```"),
            (TokenKind::Attribute, "rust"),
            (TokenKind::Plain, "\n"),
            (TokenKind::String, "fn main() {}"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Keyword, "```"),
            (TokenKind::Plain, "\n"),
        ],
    );
}

#[cfg(feature = "diff")]
#[test]
fn diff_table() {
    let source = "diff --git a/x b/x\nindex 1..2\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n old\n-removed\n+added\n\\ No newline at end of file\n";
    assert_tokens(
        source,
        Language::Diff,
        &[
            (TokenKind::Meta, "diff --git a/x b/x"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Meta, "index 1..2"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Meta, "--- a/x"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Meta, "+++ b/x"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Meta, "@@ -1,2 +1,2 @@"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Plain, " old\n"),
            (TokenKind::Deleted, "-removed"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Inserted, "+added"),
            (TokenKind::Plain, "\n"),
            (TokenKind::Meta, "\\ No newline at end of file"),
            (TokenKind::Plain, "\n"),
        ],
    );
}
