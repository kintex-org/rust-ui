# Third-Party Licenses

This file records the origin, license, and attribution of incorporated content.

## shadcn/ui - Registry components

The components and blocks under [`registry/`](registry/) are Rust ports and
adopt utility classes and styling from
[shadcn/ui](https://github.com/shadcn-ui/ui) (new-york-v4). They are also
embedded in the `cargo-rui` binary. The MIT license applies:

```text
MIT License

Copyright (c) 2023 shadcn

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Fonts

rust-ui bundles font files in [`crates/rui-text/assets/`](crates/rui-text/assets/),
which are embedded via `include_bytes!` in `crates/rui-text/src/fonts.rs` so
layout and rasterization run deterministically without system fonts
(`ParleyTextSystem::without_system_fonts`). All files are taken unchanged from
the official project releases; the full license texts are located next to the
files.

### Twemoji - `TwemojiMozilla.ttf`

Emoji font (COLR v0) from
[mozilla/twemoji-colr](https://github.com/mozilla/twemoji-colr), release
[v0.7.0](https://github.com/mozilla/twemoji-colr/releases/tag/v0.7.0).

- **Artwork:** The emoji artwork comes from
  [Twemoji](https://twitter.github.io/twemoji) and is licensed under
  [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/).
  Attribution: "Emoji art from Twemoji (https://twitter.github.io/twemoji),
  licensed under CC-BY 4.0
  (https://creativecommons.org/licenses/by/4.0/)". The artwork is incorporated
  unchanged (no modifications).
- **Code:** Copyright 2016-2018 Mozilla Foundation, Apache License 2.0.
- **Full text:** [`crates/rui-text/assets/Twemoji-LICENSE.md`](crates/rui-text/assets/Twemoji-LICENSE.md).

### Inter - `InterVariable.ttf`, `InterVariable-Italic.ttf`

Sans-serif font (regular and italic) from
[rsms/inter](https://github.com/rsms/inter), release 4.1.

- **License:** SIL Open Font License 1.1,
  Copyright (c) 2016 The Inter Project Authors (https://github.com/rsms/inter).
- **Full text:** [`crates/rui-text/assets/Inter-LICENSE.txt`](crates/rui-text/assets/Inter-LICENSE.txt).

### JetBrains Mono - `JetBrainsMono-Variable.ttf`, `JetBrainsMono-VariableItalic.ttf`

Monospace font (regular and italic) from
[JetBrains/JetBrainsMono](https://github.com/JetBrains/JetBrainsMono),
release 2.304.

- **License:** SIL Open Font License 1.1,
  Copyright 2020 The JetBrains Mono Project Authors
  (https://github.com/JetBrains/JetBrainsMono).
- **Full text:** [`crates/rui-text/assets/JetBrainsMono-OFL.txt`](crates/rui-text/assets/JetBrainsMono-OFL.txt).

### Test fixtures

The fonts under `crates/rui-text/tests/assets/` (`bitmap-emoji.ttf`,
`static-outline.ttf`) are custom test artifacts generated with FontTools and
do not come from third-party projects (see
[`crates/rui-text/tests/assets/README.md`](crates/rui-text/tests/assets/README.md)).
