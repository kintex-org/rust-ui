# Test Fixture: Bitmap Emoji

`bitmap-emoji.ttf` is a minimal test font (840 bytes) created in-house for the
integration tests; it does not come from an external project.

- Family: `RuiTestBitmapEmoji`, glyphs: `.notdef` and `emoji` (glyph ID 1, U+1F600)
- Contains an `sbix` table with one strike (ppem 32) and a 32×32 PNG:
  four opaque color quadrants (red, green, blue, yellow)
- Generated with FontTools (Python) as an in-house test artifact; no third-party data.

Purpose: deterministic test of bitmap rasterization (`BitmapData::Png`, scaling)
alongside the COLR tests with `TwemojiMozilla.ttf`.

# Test Fixture: Static Outline Font

`static-outline.ttf` is a minimal static test font (904 bytes) created in-house
for the integration tests; it does not come from an external project.

- Family: `RuiTestStatic`, glyphs: `.notdef` and `box` (U+0041)
- Static face (weight 400, no italic face); `box` is a rectangle
  from (300, 0) to (650, 700), advance 750, upem 1000, ascender 800, descent -200
- Generated with FontTools (Python) as an in-house test artifact; no third-party data.

Purpose: deterministic test of synthesis (artificial bold and slant) as well as
the stability of `FontId` across `register_font` and cache hits.
