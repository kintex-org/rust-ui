import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const websiteRoot = path.resolve(__dirname, '..')
const repoRoot = path.resolve(websiteRoot, '..')
const registryDir = path.join(repoRoot, 'registry')
const indexPath = path.join(registryDir, 'index.json')

const componentsOut = path.join(websiteRoot, 'content', '3.components')
const blocksOut = path.join(websiteRoot, 'content', '4.blocks')
const fragmentsDir = path.join(__dirname, 'fragments')

fs.mkdirSync(componentsOut, { recursive: true })
fs.mkdirSync(blocksOut, { recursive: true })

// Group ordering matching apps/showcase/src/main.rs
const GROUP_MAP = {
  button: ['Components', 1],
  badge: ['Components', 2],
  card: ['Components', 3],
  label: ['Components', 4],
  separator: ['Components', 5],
  tabs: ['Components', 6],
  kbd: ['Components', 7],
  spinner: ['Components', 8],
  skeleton: ['Components', 9],
  progress: ['Components', 10],
  alert: ['Components', 11],
  avatar: ['Components', 12],
  empty: ['Components', 13],
  icon: ['Components', 14],
  collapsible: ['Components', 15],
  table: ['Components', 16],
  'window-controls': ['Components', 17],
  'code-block': ['Components', 18],
  markdown: ['Components', 19],
  input: ['Form Controls', 1],
  textarea: ['Form Controls', 2],
  checkbox: ['Form Controls', 3],
  'radio-group': ['Form Controls', 4],
  switch: ['Form Controls', 5],
  slider: ['Form Controls', 6],
  select: ['Form Controls', 7],
  combobox: ['Form Controls', 8],
  toggle: ['Form Controls', 9],
  'toggle-group': ['Form Controls', 10],
  field: ['Form Controls', 11],
  'input-group': ['Form Controls', 12],
  dialog: ['Overlays', 1],
  'alert-dialog': ['Overlays', 2],
  popover: ['Overlays', 3],
  'dropdown-menu': ['Overlays', 4],
  'context-menu': ['Overlays', 5],
  tooltip: ['Overlays', 6],
  toast: ['Overlays', 7],
  sheet: ['Overlays', 8],
  command: ['Overlays', 9],
  'scroll-area': ['Layout', 1],
  resizable: ['Layout', 2],
  sidebar: ['Layout', 3],
}

const BLOCK_ORDER = {
  'settings-page': 1,
  'app-shell': 2,
}

function toTitle(slug) {
  return slug
    .split('-')
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(' ')
}

function yamlStr(value) {
  return JSON.stringify(String(value ?? ''))
}

// Optional hand-written Markdown inserted between Installation and Ownership.
function readFragment(name) {
  const fragmentPath = path.join(fragmentsDir, `${name}.md`)
  return fs.existsSync(fragmentPath)
    ? fs.readFileSync(fragmentPath, 'utf8').trimEnd()
    : null
}

function extractStories(rustSource) {
  const stories = []
  const re = /#\[story\]\s*(?:#\[[^\]]*\]\s*)*pub\s+fn\s+([a-zA-Z0-9_]+)\s*\(/g
  let match
  while ((match = re.exec(rustSource)) !== null) {
    stories.push(match[1])
  }
  return stories
}

const index = JSON.parse(fs.readFileSync(indexPath, 'utf8'))

let componentCount = 0
let blockCount = 0

for (const entry of index.items) {
  const itemJsonPath = path.join(registryDir, entry.item)
  const item = JSON.parse(fs.readFileSync(itemJsonPath, 'utf8'))
  const fileDef = item.files?.[0]
  const target = fileDef?.target ?? `src/ui/${entry.name.replace(/-/g, '_')}.rs`
  const rsPath = fileDef?.path ? path.join(path.dirname(itemJsonPath), fileDef.path) : null
  const rustSource = rsPath && fs.existsSync(rsPath) ? fs.readFileSync(rsPath, 'utf8').trimEnd() : ''
  const stories = extractStories(rustSource)
  const primaryStory = stories.includes('variants') ? 'variants' : (stories[0] ?? 'default')
  const title = toTitle(entry.name)

  const lines = ['---']
  lines.push(`title: ${yamlStr(title)}`)
  lines.push(`description: ${yamlStr(entry.description)}`)
  lines.push(`name: ${yamlStr(entry.name)}`)
  lines.push(`module: ${yamlStr(target)}`)

  if (entry.type === 'block') {
    lines.push(`order: ${BLOCK_ORDER[entry.name] ?? 99}`)
    if (entry.categories?.length) {
      lines.push(`categories: ${JSON.stringify(entry.categories)}`)
    }
    if (item.registry_dependencies?.length) {
      lines.push(`dependencies: ${JSON.stringify(item.registry_dependencies)}`)
    }
    lines.push('---', '')
    lines.push(`::component-preview{name="${entry.name}" story="${primaryStory}"}`)
    lines.push('```rust')
    lines.push(rustSource)
    lines.push('```')
    lines.push('::', '')
    lines.push('## Installation', '')
    lines.push(`:cli-command{command="add ${entry.name}"}`, '')
    if (item.registry_dependencies?.length) {
      lines.push('## Included Components', '')
      for (const dep of item.registry_dependencies) {
        lines.push(`- [${toTitle(dep)}](/components/${dep})`)
      }
      lines.push('')
    }
    lines.push(`This block is copied to \`${target}\`. Edit it freely in your project.`)
    lines.push('')

    fs.writeFileSync(path.join(blocksOut, `${entry.name}.md`), lines.join('\n'), 'utf8')
    blockCount += 1
  } else {
    const [group, order] = GROUP_MAP[entry.name] ?? ['Components', 99]
    lines.push(`group: ${yamlStr(group)}`)
    lines.push(`order: ${order}`)
    if (entry.categories?.length) {
      lines.push(`categories: ${JSON.stringify(entry.categories)}`)
    }
    if (stories.length) {
      lines.push(`stories: ${JSON.stringify(stories)}`)
    }
    lines.push('---', '')
    lines.push(`::component-preview{name="${entry.name}" story="${primaryStory}"}`)
    lines.push('```rust')
    lines.push(rustSource)
    lines.push('```')
    lines.push('::', '')
    lines.push('## Installation', '')
    lines.push(`:cli-command{command="add ${entry.name}"}`, '')
    const fragment = readFragment(entry.name)
    if (fragment) {
      lines.push(fragment, '')
    }
    lines.push('## Ownership', '')
    lines.push(`Copies the component source to \`${target}\` and wires \`pub mod\` in \`src/ui/mod.rs\`.`)
    if (stories.length) {
      lines.push('', '## Stories', '')
      for (const s of stories) {
        lines.push(`- \`${s}\` — \`cargo rui screenshot ${entry.name} --story ${s}\``)
      }
    }
    lines.push('')

    fs.writeFileSync(path.join(componentsOut, `${entry.name}.md`), lines.join('\n'), 'utf8')
    componentCount += 1
  }
}

console.log(`Synced ${componentCount} components and ${blockCount} blocks from registry/.`)
