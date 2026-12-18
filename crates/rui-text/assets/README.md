# Bundled Fonts

These font files are embedded in `rui-text` so that layout and rasterization
run deterministically without system fonts (`ParleyTextSystem::without_system_fonts`).
All files are taken unchanged from the official releases of the respective projects.

| File | Family | Used for | License |
| --- | --- | --- | --- |
| `InterVariable.ttf` | Inter | SansSerif, UiSansSerif, SystemUi (regular) | SIL OFL 1.1, `Inter-LICENSE.txt` |
| `InterVariable-Italic.ttf` | Inter | SansSerif italic | SIL OFL 1.1, `Inter-LICENSE.txt` |
| `JetBrainsMono-Variable.ttf` | JetBrains Mono | Monospace, UiMonospace (regular) | SIL OFL 1.1, `JetBrainsMono-OFL.txt` |
| `JetBrainsMono-VariableItalic.ttf` | JetBrains Mono | Monospace italic | SIL OFL 1.1, `JetBrainsMono-OFL.txt` |
| `TwemojiMozilla.ttf` | Twemoji Mozilla | Emoji (COLR v0) | Code Apache-2.0, Twemoji graphics CC-BY-4.0, `Twemoji-LICENSE.md` |

## Sources

- Inter 4.1: <https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip>
  (`InterVariable.ttf`, `InterVariable-Italic.ttf`, `LICENSE.txt`)
- JetBrains Mono 2.304: <https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip>
  (variable TTFs, `OFL.txt`)
- Twemoji Mozilla v0.7.0: <https://github.com/mozilla/twemoji-colr/releases/tag/v0.7.0>
  (`TwemojiMozilla.ttf`, license from the repository `LICENSE.md`)

The license file names have been adjusted so that they remain unique in this
directory; their content is unchanged.
