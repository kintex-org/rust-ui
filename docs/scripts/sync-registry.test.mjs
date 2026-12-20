import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const websiteRoot = path.resolve(__dirname, '..')
const repoRoot = path.resolve(websiteRoot, '..')

function readTree(root) {
  const files = new Map()
  const visit = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name)
      if (entry.isDirectory()) {
        visit(full)
      } else {
        files.set(path.relative(root, full), fs.readFileSync(full, 'utf8'))
      }
    }
  }
  visit(root)
  return files
}

test('sync-registry keeps code-block docs reproducible and idempotent', () => {
  const tempRoot = fs.mkdtempSync(path.join(repoRoot, '.sync-registry-test-'))
  try {
    fs.cpSync(path.join(repoRoot, 'registry'), path.join(tempRoot, 'registry'), {
      recursive: true,
    })
    const scriptsDir = path.join(tempRoot, 'docs', 'scripts')
    fs.mkdirSync(scriptsDir, { recursive: true })
    fs.copyFileSync(
      path.join(__dirname, 'sync-registry.mjs'),
      path.join(scriptsDir, 'sync-registry.mjs'),
    )
    fs.cpSync(path.join(__dirname, 'fragments'), path.join(scriptsDir, 'fragments'), {
      recursive: true,
    })
    const script = path.join(scriptsDir, 'sync-registry.mjs')
    const output = path.join(tempRoot, 'docs', 'content')

    execFileSync(process.execPath, [script], { cwd: tempRoot, encoding: 'utf8' })
    const first = readTree(output)
    execFileSync(process.execPath, [script], { cwd: tempRoot, encoding: 'utf8' })
    const second = readTree(output)
    assert.deepEqual([...second.keys()], [...first.keys()])
    for (const [file, content] of first) {
      assert.equal(second.get(file), content, `${file} changed on the second sync`)
      const checkedIn = path.join(websiteRoot, 'content', file)
      assert.equal(fs.readFileSync(checkedIn, 'utf8'), content, `${file} drifted from the repo`)
    }

    const page = first.get(path.join('3.components', 'code-block.md'))
    assert.ok(page, 'code-block page was generated')
    assert.match(page, /^group: "Components"$/m)
    assert.match(page, /^order: 18$/m)
    const windowControls = first.get(path.join('3.components', 'window-controls.md'))
    assert.ok(windowControls, 'window-controls page was generated')
    assert.match(windowControls, /^order: 17$/m)
    assert.match(page, /^stories: \["default","line_numbers","languages","diff","streaming","unknown_language"\]$/m)
    const fragment = fs.readFileSync(path.join(__dirname, 'fragments', 'code-block.md'), 'utf8').trimEnd()
    assert.ok(page.includes(fragment), 'the maintained fragment is missing from the page')
    const source = fs
      .readFileSync(path.join(repoRoot, 'registry', 'items', 'code-block.rs'), 'utf8')
      .trimEnd()
    assert.ok(page.includes('```rust\n' + source + '\n```'), 'the embedded source is stale')

    const markdownPage = first.get(path.join('3.components', 'markdown.md'))
    assert.ok(markdownPage, 'markdown page was generated')
    assert.match(markdownPage, /^group: "Components"$/m)
    assert.match(markdownPage, /^order: 19$/m)
    assert.match(
      markdownPage,
      /^stories: \["default","blocks","callbacks","streaming"\]$/m,
    )
    const markdownFragment = fs
      .readFileSync(path.join(__dirname, 'fragments', 'markdown.md'), 'utf8')
      .trimEnd()
    assert.ok(markdownPage.includes(markdownFragment), 'markdown fragment is missing')
    const markdownSource = fs
      .readFileSync(path.join(repoRoot, 'registry', 'items', 'markdown.rs'), 'utf8')
      .trimEnd()
    assert.ok(
      markdownPage.includes('```rust\n' + markdownSource + '\n```'),
      'the embedded markdown source is stale',
    )
  } finally {
    fs.rmSync(tempRoot, { recursive: true, force: true })
  }
})
