//! Realistic multi-line samples for every language, including the regression constructs.
#![allow(dead_code)]
mod common;

use common::{assert_invariants, collect_highlighter};
use rui_code::{Highlighter, Language, TokenKind, highlight};

const RUST: &str = r###"//! Sample fixture for the Rust lexer.

use std::fmt::Debug;

/// A nested block comment contains another comment.
/* outer /* inner */ done */

#[derive(Debug)]
struct Packet<'a> {
    tag: &'a str,
    size: u32,
}

union Slot {
    int: u32,
    float: f32,
}

fn checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for byte in data {
        sum = sum.wrapping_add(*byte as u32);
    }
    sum
}

fn main() {
    let query = "SELECT id
  FROM packets
  WHERE ready = true";
    let raw = r##"keep "# and """ text"##;
    let byte = b'x';
    let escaped = '\'';
    let name: &'static str = "packet";
    let r#type = 42;
    let mut slot = Slot { int: 1 };
    slot.union(&(slot));
    let future = async_ready();
    let value = future.await;
    let union = 2;
    println!("{name} {query} {raw} {byte} {escaped} {value} {union} {}", slot.int);
    let _ = checksum(&[1, 2, 3, 4]);
}

fn async_ready() -> Ready {
    Ready
}

struct Ready;
"###;

const TYPESCRIPT: &str = r###"/* GraphQL-ish client sample for TypeScript. */
type Handler<T> = (value: T) => T;

interface User {
  id: number;
  name?: string;
  tags: string[];
}

const initial = {
  type: "button",
  label: "Save",
};

function idOf(value: { id: number }): number {
  return value.id;
}

const identity = <T,>(x: T) => x;
const cast = <T extends User>(x: T) => x;
type Mapper = <T>(x: T) => T;

const map = new Map<number, User>();
map.set(1, { id: 1, name: "Ada", tags: ["rust", "ui"] });
map.get(1);
Array.from([1, 2, 3]);
Promise.resolve(1).catch(() => 0);

const el = <Foo>(text)</Foo>;
const card = <div
  className="card"
  title="hello">
  {identity(initial.label)}
</div>;

const panel = <section
  className="panel
  wide">text</section>;

const snippet = `name: ${map.get(1)?.name ?? "unknown"}
tags: ${["a", "b"].map((tag) => `<${tag}>`).join(",")}`;

const pattern = /[a-z]+/gi;
const ratio = 10 / 2;
const type = "literal";

async function* values() {
  yield 1;
}

async function load() {
  const job = async (x: number) => x + 1;
  return job(1);
}
"###;

const JAVASCRIPT: &str = r###"/* Dashboard sample for JavaScript. */
const cache = new Map();
const config = {
  type: "card",
  label: "Queue",
  async: false,
};
const getLabel = (item) => item.label;
cache.set("main", config);
cache.get("main");
Array.from(document.querySelectorAll(".item"));
fetch("/api").catch((error) => console.error(error));

const panel = (
  <div className="panel
  wide">
    {config.label}
  </div>
);

const view = (
  <div className="panel" title="status">
    <Foo>(text)</Foo>
    <button onClick={() => cache.get("main")}>Refresh</button>
  </div>
);

const message = `status: ${config.label}
count: ${cache.size}`;

const pattern = /[a-z_]+/gi;
const half = 8 / 2;
const from = "queue";
const of = ["a", "b"];
const async = () => Promise.resolve(1);
const staticValue = { static: 1, get: 2 };
const item = [...of, from].filter(Boolean);

function render(req, res) {
  return req + res;
}

const snakeCase = "plain";
"###;

const PYTHON: &str = r###"#!/usr/bin/env python3
"""Module docstring.
It spans two lines.
"""
from dataclasses import dataclass
import re

DEFAULT_LIMIT = 25

@dataclass
class Record:
    name: str
    count: int = 0

    def summary(self) -> str:
        return f"{self.name}: {self.count}"

def classify(values):
    """Return kinds for the values."""
    result = []
    for value in values:
        match value:
            case 0:
                result.append("zero")
            case int() if value > 10:
                result.append("big")
            case _:
                result.append("other")
    return result

type Alias = dict[str, int]

text = 'single quoted # not a comment'
long_text = """first
second
third"""
pattern = re.match(r"item-(\d+)", "item-7")
kind = type(pattern)
numbers = [0xff, 1.5e2, 3j]
if pattern:
    print(classify([0, 5, 12]))
"###;

const JSON: &str = r###"{
  "name": "sample",
  "version": 3,
  "enabled": true,
  "missing": null,
  "ratio": -1.25,
  "tags": [
    "alpha",
    "beta",
    "gamma"
  ],
  "nested": {
    "count": 12,
    "items": [
      {
        "id": 1,
        "label": "one",
        "active": false
      },
      {
        "id": 2,
        "label": "two",
        "active": true
      }
    ],
    "limits": {
      "min": 0,
      "max": 100
    }
  },
  "empty": [],
  "escaped": "line\nquote\"slash\\",
  "digits": [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
}
"###;

const TOML: &str = r###"# Configuration sample
title = "Queue Service"

[server]
host = "127.0.0.1"
port = 8080
workers = 4
enabled = true
tags = ["ui", "queue", "code"]
started = 2026-12-18T09:30:00Z

[database]
url = "postgres://localhost/app"
pool = 12
timeout = 30.5
options = { retries = 3, tls = false }

[limits]
max_items = 10_000
min_ratio = 0.25
infinity = inf
not_number = nan

[notes]
basic = "plain \"quoted\" text"
literal = 'no \n escapes'
multiline = """
first line
second line
"""
raw = '''
raw first
raw second
'''
# trailing comment
"###;

const YAML: &str = r###"# Deployment sample
name: queue-runner
enabled: true
port: 8080
message: don't stop here
command: echo hi > out.txt
quoted: "line one
line two"
single: 'it''s ok'
image: &default-image
  registry: local
  tag: v1
copy: *default-image
script: |
  npm ci
  npm run build
- run: |
    npm test
  name: check
steps:
  - name: build
    run: make
  - name: test
    run: make test
flow: {retries: 3, mode: fast}
items: [one, two, "three"]
desc: >
  folded text
  still folded
after: plain
empty:
above: done
"###;

const HTML: &str = r###"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Queue</title>
  <style>
    .panel {
      color: #fff;
      margin: 1.5rem;
    }
    @media (min-width: 600px) {
      .panel { display: grid; }
    }
  </style>
</head>
<body>
  <!-- A comment
       that spans lines -->
  <div
    id="app"
    class="panel
      wide"
    data-count="3">
    <p>Hello &amp; welcome</p>
    <button disabled>Run</button>
    <script>
      const limit = 10;
      for (let i = 0; i < limit; i) {
        if (i<n) console.log(i);
      }
      const view = <span>{i}</span>;
    </script>
  </div>
  <footer><small>end</small></footer>
</body>
</html>
"###;

const CSS: &str = r###"/* Layout sample
   with a multiline comment. */
:root {
  --gap: 1rem;
  color-scheme: light dark;
}

.card,
.panel > .item {
  color: #fff;
  gap: 1.5rem;
  background: rgb(10, 20, 30);
  border: 1px solid currentColor !important;
}

@layer base {
  html {
    font-size: 16px;
  }
  .grid > .cell {
    display: grid;
  }
}

@media (min-width: 600px) {
  .card {
    padding: 2rem;
  }
  .card:hover {
    outline: 2px solid blue;
  }
}

.wrap {
  color: red;
  &:hover {
    background: blue;
  }
  @supports (display: grid) {
    display: grid;
  }
  margin: 0;
}
"###;

const BASH: &str = r###"#!/usr/bin/env bash
set -euo pipefail

name="world"
export GREETING="hello $name"
cd "$(dirname "$0")"

greet() {
  local who="$1"
  echo "hello ${who}"
}

function build() {
  npm install
  npm run build | tee build.log
}

build && echo ok || echo fail

cat <<'EOF'
line one
line two
EOF

if [ "$name" = "world" ]; then
  echo "match"
fi

for item in one two three; do
  echo "$item"
done

count=$((1 << 2))
(( count = count + 1 ))
let "shifted=1<<2"
echo "count=${count} shifted=${shifted}"
docker exec -it app sh -c "echo hi"
git commit --set
"###;

const SQL: &str = r###"-- Report sample
SELECT
  u.id,
  u.name,
  COUNT(o.id) AS order_count
FROM users AS u
LEFT JOIN orders AS o
  ON o.user_id = u.id
WHERE u.name LIKE 'A%'
  AND u.status = 'active'
GROUP BY u.id, u.name
HAVING COUNT(o.id) > 0
ORDER BY order_count DESC
LIMIT 25;

/* A block comment
   spanning lines. */
WITH recent AS (
  SELECT id, total
  FROM invoices
  WHERE created_at >= '2026-01-01'
)
SELECT r.id, r.total
FROM recent r
WHERE r.total BETWEEN 10 AND 100
  AND r.id IN (1, 2, 3);

CREATE TABLE notes (
  id INTEGER PRIMARY KEY,
  body TEXT NOT NULL,
  ratio DECIMAL(5, 2) DEFAULT 0.5,
  ok BOOLEAN DEFAULT TRUE
);

UPDATE notes SET body = 'O''Brien' WHERE id = 1;
DELETE FROM notes WHERE id = 2;
"###;

const GO: &str = r###"package sample

import (
  "fmt"
  "strings"
)

const maxItems = 25

type Point struct {
  X int
  Y int
}

type Runner interface {
  Run(ctx string) error
}

func (p *Point) Len() int {
  return p.X + p.Y
}

func (r *Runner) describe() string {
  var b strings.Builder
  for i := 0; i < 3; i++ {
    fmt.Fprintf(&b, "%d", i)
  }
  raw := `first
second`
  return raw + b.String()
}

func main() {
  p := &Point{X: 1, Y: 2}
  values := []int{1, 2, 3}
  for _, v := range values {
    fmt.Println(v, p.Len())
  }
  /* a comment
     over lines */
}
"###;

const C: &str = r###"#include <stdio.h>
#include <string.h>

#define LIMIT 16

struct Point {
  int x;
  int y;
};

enum { STATE_A, STATE_B, STATE_C };

/* A block comment
   across lines. */
static int add(int a, int b) {
  return a + b;
}

int main(void) {
  struct Point p = { 1, 2 };
  char letter = 'A';
  const char *text = "value";
  unsigned long total = 0;
  for (int i = 0; i < LIMIT; i++) {
    total += (unsigned long)add(i, p.x);
    if (i % 2 == 0) {
      printf("%s %lu %c\n", text, total, letter);
    }
  }
  switch (STATE_A) {
    case STATE_A:
      break;
    case STATE_B:
      return 1;
    default:
      break;
  }
  return 0;
}
"###;

const CPP: &str = r###"#include <iostream>
#include <vector>
#include <string>

namespace app {

class Counter {
 public:
  explicit Counter(int start) : value_(start) {}

  int value() const {
    return value_;
  }

  void increment() {
    ++value_;
  }

 private:
  int value_;
};

template <typename T>
T twice(T value) {
  return value + value;
}

}  // namespace app

int main() {
  app::Counter counter(1);
  counter.increment();
  std::vector<int> values{1, 2, 3};
  for (int v : values) {
    std::cout << v << '\n';
  }
  auto total = twice<int>(counter.value());
  const char *label = "counter";
  if (total > 0 && label != nullptr) {
    std::cout << label << total << std::endl;
  }
  return 0;
}
"###;

const MARKDOWN: &str = r###"# Sample Document

A short paragraph with **bold**, *emphasis*, and `inline code`.
Also _underscored_ and __strong__ text, and snake_case_name stays plain.

## Lists

- first item
- second item with [a link](https://example.com)
- third item

1. ordered one
2. ordered two

> A block quote with *style*.

```rust
fn main() {
    let message = "hello";
    println!("{message}");
}
```

~~~text
plain fenced block
with two lines
~~~

## Closing Notes

Another paragraph with **strong words** and a final [link](docs/guide.md).

- one more item
- and another item

Final paragraph with trailing text.
"###;

const DIFF: &str = r###"diff --git a/app/main.rs b/app/main.rs
index 3a1c2d4..9b8e7f6 100644
--- a/app/main.rs
+++ b/app/main.rs
@@ -1,9 +1,11 @@
 fn main() {
-    let old = compute(1);
+    let new = compute(2);
+    let extra = new + 1;
     println!("{old}");
+    println!("{new}");
 }

diff --git a/docs/guide.md b/docs/guide.md
index 1111111..2222222 100644
--- a/docs/guide.md
+++ b/docs/guide.md
@@ -4,6 +4,7 @@
 ## Intro
+
+Updated paragraph text.
 Old paragraph text.
 
 ## Usage
@@ -20,4 +21,4 @@
 context line one
 context line two
-removed line
+added line
\ No newline at end of file
"###;

fn kind_at_byte(source: &str, language: Language, pos: usize) -> TokenKind {
    let tokens = highlight(source, Some(language));
    assert_invariants(source, &tokens);
    tokens
        .iter()
        .find(|token| token.range.start <= pos && pos < token.range.end)
        .map(|token| token.kind)
        .expect("no token at byte")
}

fn kind_in(source: &str, language: Language, snippet: &str, word: &str) -> TokenKind {
    let start = source.find(snippet).expect("snippet not found");
    let word_rel = snippet.find(word).expect("word not in snippet");
    kind_at_byte(source, language, start + word_rel)
}

fn line_pairs(source: &str, language: Language, line: usize) -> Vec<(TokenKind, &str)> {
    let mut highlighter = Highlighter::new(Some(language));
    highlighter.set_source(source);
    highlighter
        .tokens_of_line(line)
        .iter()
        .map(|token| (token.kind, &source[token.range.clone()]))
        .collect()
}

fn check(
    language: Language,
    sample: &str,
    sentinel: &str,
    sentinel_tokens: &[(TokenKind, &str)],
    selected: &[(&str, &str, TokenKind)],
) {
    let lines = sample.lines().count();
    assert!(
        (30..=60).contains(&lines),
        "{language:?} sample has {lines} lines"
    );
    let full = format!("{sample}{sentinel}\n");
    assert_eq!(
        line_pairs(&full, language, lines),
        sentinel_tokens,
        "{language:?} sentinel was derailed"
    );
    for (snippet, word, kind) in selected {
        assert_eq!(
            kind_in(sample, language, snippet, word),
            *kind,
            "{language:?} word {word} in {snippet:?}"
        );
    }

    let expected = highlight(&full, Some(language));
    assert_invariants(&full, &expected);
    let mut highlighter = Highlighter::new(Some(language));
    for ch in full.chars() {
        highlighter.append(&ch.to_string());
    }
    assert_eq!(collect_highlighter(&highlighter), expected);
}

const RUST_SENTINEL: &[(TokenKind, &str)] = &[
    (TokenKind::Keyword, "let"),
    (TokenKind::Plain, " sentinel "),
    (TokenKind::Operator, "="),
    (TokenKind::Plain, " "),
    (TokenKind::Number, "1"),
    (TokenKind::Punctuation, ";"),
    (TokenKind::Plain, "\n"),
];

const JS_SENTINEL: &[(TokenKind, &str)] = &[
    (TokenKind::Keyword, "const"),
    (TokenKind::Plain, " sentinel "),
    (TokenKind::Operator, "="),
    (TokenKind::Plain, " "),
    (TokenKind::Number, "1"),
    (TokenKind::Punctuation, ";"),
    (TokenKind::Plain, "\n"),
];

const PY_SENTINEL: &[(TokenKind, &str)] = &[
    (TokenKind::Plain, "sentinel "),
    (TokenKind::Operator, "="),
    (TokenKind::Plain, " "),
    (TokenKind::Number, "1"),
    (TokenKind::Plain, "\n"),
];

#[cfg(feature = "rust")]
#[test]
fn sample_rust() {
    check(
        Language::Rust,
        RUST,
        "let sentinel = 1;",
        RUST_SENTINEL,
        &[
            ("union Slot", "union", TokenKind::Keyword),
            ("slot.union", "union", TokenKind::Function),
            ("future.await", "await", TokenKind::Keyword),
            ("let r#type", "r#type", TokenKind::Plain),
            ("let raw =", "raw", TokenKind::Plain),
        ],
    );
}

#[cfg(feature = "typescript")]
#[test]
fn sample_typescript() {
    check(
        Language::TypeScript,
        TYPESCRIPT,
        "const sentinel = 1;",
        JS_SENTINEL,
        &[
            ("type Handler", "type", TokenKind::Keyword),
            ("interface User", "interface", TokenKind::Keyword),
            ("map.get", "get", TokenKind::Function),
            ("type: \"button\"", "type", TokenKind::Property),
            ("<Foo>", "Foo", TokenKind::Tag),
            ("id: number", "number", TokenKind::Type),
        ],
    );
}

#[cfg(feature = "javascript")]
#[test]
fn sample_javascript() {
    check(
        Language::JavaScript,
        JAVASCRIPT,
        "const sentinel = 1;",
        JS_SENTINEL,
        &[
            ("cache.get", "get", TokenKind::Function),
            ("type: \"card\"", "type", TokenKind::Property),
            ("const from", "from", TokenKind::Plain),
            ("const async", "async", TokenKind::Plain),
            ("<Foo>", "Foo", TokenKind::Tag),
        ],
    );
}

#[cfg(feature = "python")]
#[test]
fn sample_python() {
    check(
        Language::Python,
        PYTHON,
        "sentinel = 1",
        PY_SENTINEL,
        &[
            ("@dataclass", "dataclass", TokenKind::Attribute),
            ("re.match", "match", TokenKind::Function),
            ("type(pattern)", "type", TokenKind::Function),
            ("match value", "match", TokenKind::Keyword),
            ("type Alias", "type", TokenKind::Keyword),
        ],
    );
}

#[cfg(feature = "json")]
#[test]
fn sample_json() {
    check(
        Language::Json,
        JSON,
        "{\"sentinel\": 1}",
        &[
            (TokenKind::Punctuation, "{"),
            (TokenKind::Property, "\"sentinel\""),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, "}"),
            (TokenKind::Plain, "\n"),
        ],
        &[
            ("\"name\"", "\"name\"", TokenKind::Property),
            ("\"sample\"", "\"sample\"", TokenKind::String),
            ("true", "true", TokenKind::Constant),
        ],
    );
}

#[cfg(feature = "toml")]
#[test]
fn sample_toml() {
    check(
        Language::Toml,
        TOML,
        "sentinel = 1",
        &[
            (TokenKind::Property, "sentinel"),
            (TokenKind::Plain, " "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Plain, "\n"),
        ],
        &[
            ("title =", "title", TokenKind::Property),
            ("[server]", "server", TokenKind::Property),
            ("started =", "started", TokenKind::Property),
            ("true", "true", TokenKind::Constant),
        ],
    );
}

#[cfg(feature = "yaml")]
#[test]
fn sample_yaml() {
    check(
        Language::Yaml,
        YAML,
        "sentinel: ok",
        &[
            (TokenKind::Property, "sentinel"),
            (TokenKind::Punctuation, ":"),
            (TokenKind::Plain, " ok\n"),
        ],
        &[
            ("name: queue", "name", TokenKind::Property),
            ("script: |", "script", TokenKind::Property),
            ("message: don't", "don't", TokenKind::Plain),
            ("command: echo hi > out", "out", TokenKind::Plain),
            (
                "copy: *default-image",
                "*default-image",
                TokenKind::Constant,
            ),
        ],
    );
}

#[cfg(feature = "html")]
#[test]
fn sample_html() {
    let mut selected = vec![
        ("<title>", "title", TokenKind::Tag),
        ("class=\"panel", "class", TokenKind::Attribute),
        ("&amp;", "&amp;", TokenKind::Constant),
    ];
    if cfg!(any(feature = "javascript", feature = "typescript")) {
        selected.push(("const limit", "const", TokenKind::Keyword));
    }
    if cfg!(feature = "css") {
        selected.push((".panel {", "panel", TokenKind::Tag));
    }
    check(
        Language::Html,
        HTML,
        "<p>sentinel</p>",
        &[
            (TokenKind::Punctuation, "<"),
            (TokenKind::Tag, "p"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "sentinel"),
            (TokenKind::Punctuation, "</"),
            (TokenKind::Tag, "p"),
            (TokenKind::Punctuation, ">"),
            (TokenKind::Plain, "\n"),
        ],
        &selected,
    );
}

#[cfg(feature = "css")]
#[test]
fn sample_css() {
    check(
        Language::Css,
        CSS,
        ".sentinel {}",
        &[
            (TokenKind::Punctuation, "."),
            (TokenKind::Tag, "sentinel"),
            (TokenKind::Plain, " "),
            (TokenKind::Punctuation, "{}"),
            (TokenKind::Plain, "\n"),
        ],
        &[
            (".panel > .item", "panel", TokenKind::Tag),
            ("color: #fff", "color", TokenKind::Property),
            ("&:hover", "hover", TokenKind::Keyword),
            ("@media", "@media", TokenKind::Keyword),
            ("margin: 0", "margin", TokenKind::Property),
        ],
    );
}

#[cfg(feature = "bash")]
#[test]
fn sample_bash() {
    check(
        Language::Bash,
        BASH,
        "echo sentinel",
        &[
            (TokenKind::Function, "echo"),
            (TokenKind::Plain, " sentinel\n"),
        ],
        &[
            ("npm install", "npm", TokenKind::Function),
            ("docker exec", "docker", TokenKind::Function),
            ("docker exec", "exec", TokenKind::Plain),
            ("git commit", "git", TokenKind::Function),
            ("git commit", "commit", TokenKind::Plain),
            ("echo \"hello ${who}\"", "${who}", TokenKind::Variable),
            ("count=$((1", "count", TokenKind::Variable),
            ("let \"shifted", "let", TokenKind::Keyword),
            ("for item in", "for", TokenKind::Keyword),
            ("for item in", "in", TokenKind::Keyword),
            ("; do", "do", TokenKind::Keyword),
        ],
    );
}

#[cfg(feature = "sql")]
#[test]
fn sample_sql() {
    check(
        Language::Sql,
        SQL,
        "SELECT sentinel;",
        &[
            (TokenKind::Keyword, "SELECT"),
            (TokenKind::Plain, " sentinel"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ],
        &[
            ("SELECT", "SELECT", TokenKind::Keyword),
            ("COUNT(", "COUNT", TokenKind::Function),
            ("INTEGER", "INTEGER", TokenKind::Type),
            ("ON o.user_id", "ON", TokenKind::Keyword),
            ("'O''Brien'", "'O''Brien'", TokenKind::String),
        ],
    );
}

#[cfg(feature = "go")]
#[test]
fn sample_go() {
    check(
        Language::Go,
        GO,
        "var sentinel = 1",
        &[
            (TokenKind::Keyword, "var"),
            (TokenKind::Plain, " sentinel "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Plain, "\n"),
        ],
        &[
            ("package sample", "package", TokenKind::Keyword),
            ("type Point", "Point", TokenKind::Type),
            ("(p *Point) Len", "Len", TokenKind::Function),
            ("return p.X", "X", TokenKind::Property),
            ("raw := `first", "`first", TokenKind::String),
        ],
    );
}

#[cfg(feature = "c")]
#[test]
fn sample_c() {
    check(
        Language::C,
        C,
        "int sentinel = 1;",
        &[
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " sentinel "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ],
        &[
            ("#include", "#include", TokenKind::Attribute),
            ("struct Point", "Point", TokenKind::Type),
            ("enum {", "enum", TokenKind::Keyword),
            ("STATE_A", "STATE_A", TokenKind::Constant),
            ("printf(", "printf", TokenKind::Function),
        ],
    );
}

#[cfg(feature = "cpp")]
#[test]
fn sample_cpp() {
    check(
        Language::Cpp,
        CPP,
        "int sentinel = 1;",
        &[
            (TokenKind::Keyword, "int"),
            (TokenKind::Plain, " sentinel "),
            (TokenKind::Operator, "="),
            (TokenKind::Plain, " "),
            (TokenKind::Number, "1"),
            (TokenKind::Punctuation, ";"),
            (TokenKind::Plain, "\n"),
        ],
        &[
            ("namespace app", "namespace", TokenKind::Keyword),
            ("class Counter", "Counter", TokenKind::Type),
            ("public:", "public", TokenKind::Keyword),
            ("return value + value", "return", TokenKind::Keyword),
            ("!= nullptr", "nullptr", TokenKind::Constant),
        ],
    );
}

#[cfg(feature = "markdown")]
#[test]
fn sample_markdown() {
    check(
        Language::Markdown,
        MARKDOWN,
        "# Sentinel",
        &[(TokenKind::Heading, "# Sentinel"), (TokenKind::Plain, "\n")],
        &[
            ("# Sample Document", "# Sample Document", TokenKind::Heading),
            ("**bold**", "**bold**", TokenKind::Emphasis),
            ("snake_case_name", "snake_case_name", TokenKind::Plain),
            (
                "https://example.com",
                "https://example.com",
                TokenKind::Link,
            ),
            ("```rust", "```", TokenKind::Keyword),
        ],
    );
}

#[cfg(feature = "diff")]
#[test]
fn sample_diff() {
    check(
        Language::Diff,
        DIFF,
        "+sentinel",
        &[(TokenKind::Inserted, "+sentinel"), (TokenKind::Plain, "\n")],
        &[
            (
                "diff --git a/app/main.rs b/app/main.rs",
                "diff --git a/app/main.rs b/app/main.rs",
                TokenKind::Meta,
            ),
            (
                "-    let old = compute(1);",
                "-    let old = compute(1);",
                TokenKind::Deleted,
            ),
            (
                "+    let new = compute(2);",
                "+    let new = compute(2);",
                TokenKind::Inserted,
            ),
            ("@@ -1,9 +1,11 @@", "@@ -1,9 +1,11 @@", TokenKind::Meta),
        ],
    );
}
