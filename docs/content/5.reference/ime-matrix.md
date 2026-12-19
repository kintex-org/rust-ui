---
title: "IME matrix — manual test checklist"
order: 13
---

# IME matrix — manual test checklist

In addition to the automated harness tests (`rui-text/tests/editor.rs`,
`rui/tests/text_input.rs` with simulated Japanese/Chinese IME sequences,
dead keys, and emoji), this list checks the interplay with real
input methods on the window. Each point names steps and expected result.

Test setup: reference app with `TextInput` (single-line), `TextArea`
(multi-line, auto height), and a password `TextInput` (`password` prop).

Status: All points are to be checked manually on a real window and are
marked here without restriction as **not executed**. The automated
harness tests cover the logic; the interplay with the window backend
(`set_ime_allowed` releases the IME exactly when an editable field has
focus — wired in `rui::app`, backend side belongs to `platform-native`)
is not checkable without a real window.

## All platforms

- [ ] **Preedit underlining**: During the composition, the preedit text
  is underlined, the committed text before/after it is not.
- [ ] **Commit**: Confirming the composition (Enter or candidate
  selection) replaces the preedit with the committed text; `on_change`
  fires exactly once with the final value.
- [ ] **Commit with `submit_on_enter`**: In a `TextArea` with
  `submit_on_enter(true)`, the Enter that confirms the composition only
  commits the text; the next Enter calls `on_submit` once.
- [ ] **Abort**: Escape during the composition discards the preedit, the
  previous text remains unchanged, no `on_change`.
- [ ] **No undo entry during preedit**: Ctrl/Cmd+Z during active
  composition undoes the last committed edit, not the preedit; after
  commit, the commit is exactly one undo group.
- [ ] **No shortcuts during composition**: Ctrl/Cmd+A, -C, -X, -V and
  arrow keys with modifiers trigger no selection, no clipboard, and no
  cursor jumps during the composition.
- [ ] **DeleteSurrounding**: IME-own deletion (e.g. backspace in the
  composition with fcitx5) removes characters on both sides of the caret
  without an undo entry.
- [ ] **Password field**: Preedit and committed text appear exclusively
  as replacement characters; at no time is plaintext visible (also not
  in the candidate list of the IME-own preedit window, as far as
  controlled by the system).
- [ ] **Focus change**: Click into another field during the composition
  aborts it (preedit disappears, no commit).
- [ ] **Caret**: The caret blinks in the focused field; after focus loss
  it stands still and no continuous frames run (fan/CPU remain quiet).
- [ ] **Auto-scroll**: With long text, the visible area follows the
  caret when typing, arrow-navigating, and committing at the line end.
- [ ] **IME release follows focus**: The system IME is only activated as
  long as an editable field has focus; with readonly/disabled fields and
  after focus loss it remains off (`UiTree::ime_allowed`, wired in
  `rui::app` via `set_ime_allowed`).
- [ ] **Line height**: Placeholder and entered text sit on the same
  baseline; `leading-*` classes change editor text, placeholder, caret,
  and TextArea height together.
- [ ] **Word/line dragging**: After double-click, a drag within the
  marked word extends the selection word-wise, after triple-click
  line-wise; click without dragging within the marking sets the caret.

## Linux — fcitx5 (Wayland and X11)

- [ ] **Japanese (Mozc/Anthy)**: `konnichiha` → preedit shows hiragana
  underlined, space converts to kanji candidates, Enter commits
  "こんにちは" resp. the chosen kanji.
- [ ] **Chinese (Pinyin)**: `nihao` → candidate list appears, number keys
  select, Enter commits "你好".
- [ ] **Candidate window position**: The candidate window appears at the
  caret of the focused field (`FrameOutput::ime_area` follows the caret
  including node position and transformations), not in the window
  corner.
- [ ] **Preedit cursor**: Left/right within the preedit moves the IME
  cursor (underlined area) without moving the text caret.
- [ ] **Primary selection**: Marked text is written into the primary
  selection when marking; middle-click into another field inserts it
  (only X11 safe; Wayland depends on the data-control protocol of the
  backend).
- [ ] **Wayland text-input v3**: Preedit/commit arrive via the
  text-input protocol; with missing protocol support of the compositor,
  the system falls back to the next method without crashing.

## Linux — IBus

- [ ] **Japanese (IBus-Anthy/Mozc)**: same flow as fcitx5 above;
  preedit underlining and commit work.
- [ ] **Chinese (IBus-Pinyin)**: candidate selection per mouse and
  keyboard.
- [ ] **Unicode input**: Ctrl+Shift+U (IBus) creates a preedit with
  underlined `u`, hex input, and Enter commits the character
  (e.g. `1f600` → 😀).

## macOS

- [ ] **Pinyin (simplified Chinese)**: `nihao` + space → candidates,
  Enter commits; preedit is underlined.
- [ ] **Japanese (hiragana)**: `konnichiha` → hiragana preedit, live
  conversion with space, Enter commits.
- [ ] **Dead keys (keyboard "US International" or "ABC - Extended")**:
  `Alt+N` then `n` yields "ñ"; the accent appears as preedit
  (underlined), only the following letter commits. `Alt+E` then `e`
  yields "é".
- [ ] **Emoji & symbols palette (Ctrl+Cmd+space)**: Selection commits
  the emoji as one grapheme cluster; backspace deletes it completely
  (incl. ZWJ sequences and skin tone modifiers).
- [ ] **Candidate window**: appears at the caret of the focused field.
- [ ] **Cmd shortcuts**: Cmd+A/C/X/V and Cmd+arrows work as usual on
  macOS; Alt+arrows jump word-wise.
- [ ] **Ctrl shortcuts (Emacs)**: Ctrl+A/Ctrl+E jump to line start/end,
  Ctrl+K deletes to line end; up/down in the single-line field jump to
  document start/end.

## Windows (if a window backend exists)

- [ ] **Microsoft IME Japanese**: `konnichiha` → preedit with
  underlining, space converts, Enter commits.
- [ ] **Microsoft Pinyin**: candidates per mouse/keyboard, commit with
  Enter.
- [ ] **Dead keys (keyboard "United States-International")**: `'` then
  `e` yields "é" with visible accent preedit.
- [ ] **Ctrl shortcuts**: Ctrl+A/C/X/V and Ctrl+arrows (word-wise) work;
  Alt+arrows are not the word navigation on Windows.
- [ ] **Ins/Del shortcuts**: Shift+Ins pastes, Ctrl+Ins copies,
  Shift+Del cuts (also applies under Linux).

## Emoji and grapheme clusters (all platforms)

- [ ] **Emoji with ZWJ** (e.g. 👨‍👩‍👧‍👦, family): arrow keys move the caret
  cluster-wise (one jump per emoji), backspace deletes the whole
  cluster.
- [ ] **Skin tone modifiers** (👍🏽): one cluster, one deletion step.
- [ ] **Flags** (🇩🇪 from two regional indicators): one cluster.
- [ ] **Combining characters** (e + U+0301 = é): one cluster; arrow
  right jumps over both codepoints.
- [ ] **Insert emoji via clipboard**: Inserting an emoji text works
  cluster-wise on subsequent deletion.

## Accessibility

- [ ] **Screen reader (VoiceOver/NVDA/Orca)**: focused text field
  reports role (text field), current value, and the text selection
  (anchor/focus) when marking.
- [ ] **Password field**: screen reader does not report the value in
  plaintext.
- [ ] **Placeholder**: is announced as description/hint, not as value.
