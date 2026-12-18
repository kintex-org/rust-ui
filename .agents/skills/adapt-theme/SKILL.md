---
name: adapt-theme
description: Adapt theme tokens in theme.toml, import a CSS theme and check resolution in rust-ui. Use when colors, spacings, radii or other design tokens change.
---

# Adapting a Theme

The theme lives as `theme.toml` in the package root directory
(`CARGO_MANIFEST_DIR`). `view!`, `tw!` and `variants!` check string literals
against it at compile time. If the file is missing, the built-in default theme
applies.

## Steps

1. **Check existing tokens.** `cargo rui init` creates `theme.toml` with
   semantic color tokens for light and dark. Modify existing tokens
   instead of inventing new names when the meaning stays the same.
2. **Choose a namespace.** Supported are `[spacing]` (the key `base` is the
   basis for `p-4` & Co.), `[color]` with `[color.dark]`, `[radius]`, `[font]`,
   `[text]`, `[shadow]`, `[breakpoint]`, `[ease]`, `[animate]` and
   `[keyframes]`. An unknown namespace is an error.
3. **Maintain light and dark.** Every entry in `[color.dark]` needs a
   light token in `[color]`. Colors accept `oklch(...)`, hex, `rgb(...)`
   and `hsl(...)`. `dark:` classes override base values at runtime; the
   dark value of a color token comes from the token itself.
4. **Use classes.** A color token `brand` is referenced by `bg-brand`,
   `text-brand`, `border-brand` etc.; `[radius]` by `rounded-<name>`,
   `[spacing]` by `p-<name>`/`gap-<name>`, `[text]` by `text-<name>`,
   `[animate]` by `animate-<name>`. An unknown class name is `RUI1001`, a
   missing token `RUI1002`, an invalid `theme.toml` in the macro `RUI3003`.
5. **Adopt a CSS theme (optional).** `cargo rui theme import <file.css>`
   reads `@theme`, `:root` and global dark selectors. It only adds missing
   tokens and leaves existing tokens and comments unchanged; entries that
   cannot be represented appear as warnings on `stderr`. With
   `--dry-run` nothing is written. `@keyframes` inside `@theme`
   are adopted as theme keyframes; in `theme.toml` this works via
   `[keyframes.<name>]` with selectors like `"0%"` and properties like
   `opacity`, `transform`, colors, `box-shadow` and `animation-timing-function`.
6. **Verify.** `cargo rui explain RUI1002` explains a code,
   `cargo test` compiles all `tw!` and `view!` literals against the theme.

## Example

```rust
use rui::style::{Length, ResolveCx, Theme, parse_class, resolve};

fn main() {
    let theme = Theme::from_toml(
        r##"
        [spacing]
        base = "4px"

        [color]
        brand = "#112233"

        [color.dark]
        brand = "oklch(0.8 0.1 250)"

        [radius]
        card = "10px"
        "##,
    )
    .expect("valid theme");

    let brand = theme.get_color("brand").expect("brand token");
    assert_eq!(brand.light.to_u8(), [17, 34, 51, 255]);
    assert_eq!(theme.get_radius("card"), Some(Length::px(10.0)));

    let class = parse_class("bg-brand rounded-md p-4", &theme).expect("valid classes");
    let style = resolve(&[&class], &ResolveCx::default(), &Default::default());
    assert_eq!(style.background_color, brand.light);
    assert_eq!(style.padding_left, Length::px(16.0));
}
```

This is what the corresponding excerpt in `theme.toml` looks like:

```toml
[spacing]
base = "4px"

[color]
brand = "#112233"

[color.dark]
brand = "oklch(0.8 0.1 250)"

[radius]
card = "10px"
```

## Verifying

```bash
cargo rui theme import --dry-run theme.css
cargo rui theme import theme.css
cargo rui explain RUI1002
cargo fmt --all -- --check
cargo test
```

After the import, check `git diff theme.toml` and keep only the intended tokens.
In the repository, additionally run
`RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`.
