// Deterministic content generators, mirrored 1:1 by
// bench/bench-rui/src/lib.rs. Both sides must produce identical content so
// the screens being measured are the same.

export const ROW_COUNT = 10_000
export const ROW_HEIGHT = 32
export const OVERSCAN = 3
export const CARD_COUNT = 200
export const ANIM_BOX_COUNT = 100
export const DIALOG_ROWS = 15
export const FORM_CONTROL_COUNT = 30
export const DETAIL_TARGET_WORDS = 5_000
export const FILTER_QUERY = 'row 123456'
export const TYPING_UNIT = 'the quick brown fox jumps over the lazy dog '

export const WORDS = [
  'alpha', 'bridge', 'canvas', 'delta', 'ember', 'forest', 'grain', 'harbor', 'island', 'jungle',
  'kernel', 'ladder', 'marble', 'needle', 'orchard', 'pillar', 'quartz', 'river', 'summit',
  'timber', 'umbrella', 'valley', 'window', 'xenon', 'yonder', 'zephyr', 'anchor', 'beacon',
  'compass', 'drift', 'engine', 'falcon', 'garden', 'horizon', 'inlet', 'jacket', 'kayak',
  'lantern', 'meadow', 'nectar', 'onyx', 'prairie', 'quarry', 'ridge', 'saddle', 'tundra',
  'upland', 'vessel', 'willow', 'xylem', 'yield', 'zenith', 'arena', 'basin', 'crest',
  'estuary', 'fjord', 'glade', 'heath', 'isle', 'jetty', 'knoll', 'lagoon', 'mesa',
] as const

/** Advances the xorshift32 generator; mirrors next_u32 in lib.rs. */
function nextU32(state: { v: number }): number {
  let x = state.v
  x = (x ^ (x << 13)) >>> 0
  x = (x ^ (x >>> 17)) >>> 0
  x = (x ^ (x << 5)) >>> 0
  state.v = x
  return x
}

function cap(word: string): string {
  return word.charAt(0).toUpperCase() + word.slice(1)
}

export interface Block {
  heading: boolean
  text: string
}

/** Mirrors detail_blocks() in lib.rs. */
export function detailBlocks(): Block[] {
  const rng = { v: 0x9e3779b9 }
  const blocks: Block[] = []
  let words = 0
  let sentences: string[] = []
  let paragraphsInSection = 0
  while (words < DETAIL_TARGET_WORDS) {
    const count = 6 + (nextU32(rng) % 7)
    const parts: string[] = []
    for (let index = 0; index < count; index++) {
      const word = WORDS[nextU32(rng) % 64]
      parts.push(index === 0 ? cap(word) : word)
    }
    words += count
    sentences.push(parts.join(' ') + '.')
    if (sentences.length === 5) {
      blocks.push({ heading: false, text: sentences.join(' ') })
      sentences = []
      paragraphsInSection += 1
      if (paragraphsInSection === 4) {
        const headingCount = 2 + (nextU32(rng) % 3)
        const headingParts: string[] = []
        for (let index = 0; index < headingCount; index++) {
          headingParts.push(cap(WORDS[nextU32(rng) % 64]))
        }
        blocks.push({ heading: true, text: headingParts.join(' ') })
        words += headingCount
        paragraphsInSection = 0
      }
    }
  }
  if (sentences.length > 0) {
    blocks.push({ heading: false, text: sentences.join(' ') })
  }
  return blocks
}

/** Mirrors detail_word_count() in lib.rs. */
export function detailWordCount(blocks: Block[]): number {
  return blocks.reduce((sum, block) => sum + block.text.split(/\s+/).length, 0)
}

/** Mirrors typing_text() in lib.rs (ASCII, so slice matches chars().take()). */
export function typingText(): string {
  return TYPING_UNIT.repeat(12).slice(0, 500)
}

/** Mirrors filter_steps() in lib.rs. */
export function filterSteps(): string[] {
  return Array.from({ length: FILTER_QUERY.length }, (_, index) =>
    FILTER_QUERY.slice(0, index + 1),
  )
}

/** Mirrors filter_rows() in lib.rs. */
export function filterRows(query: string): number[] {
  const needle = query.toLowerCase()
  const rows: number[] = []
  for (let index = 0; index < ROW_COUNT; index++) {
    if (needle === '' || `Row ${index}`.toLowerCase().includes(needle)) {
      rows.push(index)
    }
  }
  return rows
}

/** Mirrors card_percent() in lib.rs. */
export function cardPercent(index: number): number {
  return [25, 50, 75, 100, 33][index % 5]
}

/** Progress bar widths; mirrors bar_class() in lib.rs (w-1/4 .. w-1/3). */
export const BAR_WIDTHS = ['25%', '50%', '75%', '100%', '33.3333%'] as const

/** Shape colors; mirrors shape_class() in lib.rs (zinc-900/700/500/300). */
export const SHAPE_COLORS = ['#18181b', '#3f3f46', '#71717a', '#d4d4d8'] as const

export type ControlKind = 'text' | 'checkbox' | 'switch' | 'select' | 'button'

/** Mirrors form_controls() in lib.rs. */
export function formControls(): Array<[ControlKind, string]> {
  const controls: Array<[ControlKind, string]> = []
  for (const label of [
    'Name', 'Email', 'Company', 'Street', 'City', 'Zip', 'Phone', 'Website', 'Job title',
    'Notes',
  ]) {
    controls.push(['text', label])
  }
  for (const label of ['Newsletter', 'Updates', 'Beta access', 'Terms', 'Privacy', 'Cookies']) {
    controls.push(['checkbox', label])
  }
  for (const label of [
    'Dark mode', 'Auto save', 'Notifications', 'Sounds', 'Analytics', 'Sync',
  ]) {
    controls.push(['switch', label])
  }
  for (const label of ['Country', 'Language', 'Timezone', 'Plan']) {
    controls.push(['select', label])
  }
  for (const label of ['Save', 'Cancel', 'Delete', 'Help']) {
    controls.push(['button', label])
  }
  return controls
}

/** Mirrors select_options() in lib.rs. */
export function selectOptions(kind: string): string[] {
  switch (kind) {
    case 'Country':
      return ['Germany', 'Austria', 'Switzerland']
    case 'Language':
      return ['German', 'English', 'French']
    case 'Timezone':
      return ['UTC+1', 'UTC+2', 'UTC-5']
    default:
      return ['Free', 'Pro', 'Team']
  }
}
