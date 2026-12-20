## Features and languages

`cargo rui add code-block` adds the facade features `code`, `code-all` and
`icons` to `Cargo.toml`. The facade keeps `code` language-free so applications
can choose only the lexers they ship:

- `code` brings `rui::code` and `rui::code_view` without languages; every
  source is rendered as plain text.
- `code-rust`, `code-typescript`, `code-javascript`, `code-python`,
  `code-json`, `code-toml`, `code-yaml`, `code-html`, `code-css`, `code-bash`,
  `code-sql`, `code-go`, `code-c`, `code-cpp`, `code-markdown` and `code-diff`
  each enable one language.
- `code-all` enables every language. The item requests it so that a freshly
  added code block highlights every fence name a Markdown document can use
  without extra manual steps; replace `code-all` with individual features in
  `Cargo.toml` to trim the binary.

`language` accepts the name written after a Markdown fence, such as `"rs"`,
`"tsx"` or `"diff"`. Known names resolve through `rui::code::Language::from_name`
and display the language name (`Rust`, `TypeScript`, `Diff`) in the header.
Unknown or disabled names fall back to plain text and keep the raw name in the
header; an empty name shows `Plain text`.

The item brings the `code-plain`, `code-keyword`, `code-type`, `code-function`,
`code-string`, `code-number`, `code-comment`, `code-operator`,
`code-punctuation`, `code-property`, `code-attribute`, `code-constant`,
`code-tag`, `code-regexp`, `code-heading`, `code-link`, `code-emphasis`,
`code-lifetime`, `code-variable`, `code-inserted`, `code-deleted` and
`code-meta` tokens in light and dark. Every token color has at least 4.5:1
contrast on the block's `muted` background in both themes, checked by the
fixture test `registry_code_block_tokens_meet_contrast_in_light_and_dark`.
Diff rows keep the `+`/`-` sign from the source and add a tinted row, so the
meaning does not depend on color alone.

Streaming `source` values that start with the previous source use
`Highlighter::append` and rebuild only the changed lines. Sources longer than
16 KiB (`rui::code_view::LARGE_SOURCE_THRESHOLD`) show plain text at once and
are highlighted on a worker thread; outdated results are dropped and unmounting
while the worker runs is safe. The copy button copies the exact `source`
including CRLF, tabs, trailing spaces and a missing final newline, also while a
large source is still highlighting. `src/ui/code_block.rs` stays readable by
using the documented `rui::code_view` line model and worker from the facade.
