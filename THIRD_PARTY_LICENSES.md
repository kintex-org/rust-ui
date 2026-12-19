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

## Lucide - Icons

The constants in [`crates/rui-icons/src/generated.rs`](crates/rui-icons/src/generated.rs)
contain the icons of [Lucide](https://github.com/lucide-icons/lucide), release
[1.94.0](https://github.com/lucide-icons/lucide/releases/tag/1.94.0). The
drawings are unchanged; the markup is normalized.

These files embed drawings that match icons of that release:

| File | Lucide icons |
| --- | --- |
| `registry/items/alert.rs` | `circle-exclamation-point` |
| `registry/items/avatar.rs` | `plus` |
| `registry/items/checkbox.rs` | `check`, `minus` |
| `registry/items/combobox.rs` | `check`, `chevron-down` |
| `registry/items/dialog.rs` | `x` |
| `registry/items/dropdown-menu.rs` | `check`, `chevron-right` |
| `registry/items/empty.rs` | `folder` |
| `registry/items/select.rs` | `check`, `chevron-down` |
| `registry/items/spinner.rs` | `loader-circle` |
| `registry/items/toast.rs` | `circle-check`, `info`, `loader-circle`, `octagon-x`, `triangle-exclamation-point` |
| `apps/agent-desktop/src/icons.rs` | `arrow-up`, `chevron-down` |
| `apps/notes-api/src/icons.rs` | `plus` |
| `apps/showcase/src/items.rs` | `folder` |

The component pages in `docs/content/3.components/` repeat the source of the
registry items.

Lucide is licensed under the ISC License, and the icons derived from
[Feather](https://github.com/feathericons/feather) under the MIT License.
Applications that enable the feature `icons` and projects that copy one of the
registry items above must include this text, which is also in
[`crates/rui-icons/assets/Lucide-LICENSE.txt`](crates/rui-icons/assets/Lucide-LICENSE.txt):

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The following Lucide icons are derived from the Feather project:

airplay, alert-circle, alert-octagon, alert-triangle, aperture, arrow-down-circle, arrow-down-left, arrow-down-right, arrow-down, arrow-left-circle, arrow-left, arrow-right-circle, arrow-right, arrow-up-circle, arrow-up-left, arrow-up-right, arrow-up, at-sign, calendar, cast, check, chevron-down, chevron-left, chevron-right, chevron-up, chevrons-down, chevrons-left, chevrons-right, chevrons-up, circle, clipboard, clock, code, columns, command, compass, corner-down-left, corner-down-right, corner-left-down, corner-left-up, corner-right-down, corner-right-up, corner-up-left, corner-up-right, crosshair, database, divide-circle, divide-square, dollar-sign, download, external-link, feather, frown, hash, headphones, help-circle, info, italic, key, layout, life-buoy, link-2, link, loader, lock, log-in, log-out, maximize, meh, minimize, minimize-2, minus-circle, minus-square, minus, monitor, moon, more-horizontal, more-vertical, move, music, navigation-2, navigation, octagon, pause-circle, percent, plus-circle, plus-square, plus, power, radio, rss, search, server, share, shopping-bag, sidebar, smartphone, smile, square, table-2, tablet, target, terminal, trash-2, trash, triangle, tv, type, upload, x-circle, x-octagon, x-square, x, zoom-in, zoom-out

The MIT License (MIT) (for the icons listed above)

Copyright (c) 2013-present Cole Bemis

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
