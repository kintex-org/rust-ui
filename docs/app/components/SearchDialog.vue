<script setup lang="ts">
import { FileText, Layers, Search, LayoutGrid } from 'lucide-vue-next'

const open = useState('search-open', () => false)
const query = ref('')
const inputRef = ref<HTMLInputElement | null>(null)
const selectedIndex = ref(0)

interface SearchItem {
  id: string
  title: string
  description: string
  path: string
  section: string
}

const { data: allDocs } = await useAsyncData('search-docs', () =>
  queryCollection('docs').select('id', 'title', 'description', 'path').all(),
)
const { data: allComponents } = await useAsyncData('search-components', () =>
  queryCollection('components').select('id', 'title', 'description', 'path', 'group').all(),
)
const { data: allBlocks } = await useAsyncData('search-blocks', () =>
  queryCollection('blocks').select('id', 'title', 'description', 'path').all(),
)

const items = computed<SearchItem[]>(() => {
  const result: SearchItem[] = []
  for (const c of allComponents.value ?? []) {
    result.push({
      id: `comp-${c.id}`,
      title: c.title,
      description: c.description ?? '',
      path: c.path,
      section: c.group || 'Components',
    })
  }
  for (const b of allBlocks.value ?? []) {
    result.push({
      id: `block-${b.id}`,
      title: b.title,
      description: b.description ?? '',
      path: b.path,
      section: 'Blocks',
    })
  }
  for (const d of allDocs.value ?? []) {
    const section = d.path.startsWith('/guide')
      ? 'Guide'
      : d.path.startsWith('/reference')
        ? 'Reference'
        : 'Getting Started'
    result.push({
      id: `doc-${d.id}`,
      title: d.title ?? d.path,
      description: d.description ?? '',
      path: d.path,
      section,
    })
  }
  return result
})

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) return items.value.slice(0, 14)
  return items.value
    .filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        item.description.toLowerCase().includes(q) ||
        item.section.toLowerCase().includes(q) ||
        item.path.toLowerCase().includes(q),
    )
    .slice(0, 20)
})

watch(open, (val) => {
  if (val) {
    query.value = ''
    selectedIndex.value = 0
    nextTick(() => inputRef.value?.focus())
  }
})

watch(query, () => {
  selectedIndex.value = 0
})

function close() {
  open.value = false
}

async function select(item: SearchItem) {
  close()
  await navigateTo(item.path)
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape') {
    close()
  } else if (event.key === 'ArrowDown') {
    event.preventDefault()
    if (filtered.value.length > 0) {
      selectedIndex.value = (selectedIndex.value + 1) % filtered.value.length
    }
  } else if (event.key === 'ArrowUp') {
    event.preventDefault()
    if (filtered.value.length > 0) {
      selectedIndex.value =
        (selectedIndex.value - 1 + filtered.value.length) % filtered.value.length
    }
  } else if (event.key === 'Enter' && filtered.value[selectedIndex.value]) {
    event.preventDefault()
    select(filtered.value[selectedIndex.value]!)
  }
}

function iconFor(section: string) {
  if (section === 'Blocks') return LayoutGrid
  if (section === 'Guide' || section === 'Reference' || section === 'Getting Started') return FileText
  return Layers
}
</script>

<template>
  <Teleport to="body">
    <div
      v-if="open"
      class="fixed inset-0 z-50 flex items-start justify-center pt-[12vh]"
      role="dialog"
      aria-modal="true"
      aria-label="Search documentation"
      @keydown="onKeydown"
    >
      <div class="fixed inset-0 bg-black/50 backdrop-blur-xs" @click="close" />

      <div class="relative z-10 w-full max-w-lg overflow-hidden rounded-xl border border-border bg-popover text-popover-foreground shadow-2xl mx-4">
        <div class="flex items-center border-b border-border px-3">
          <Search class="mr-2 h-4 w-4 shrink-0 text-muted-foreground" />
          <input
            ref="inputRef"
            v-model="query"
            type="text"
            placeholder="Search docs, guides, components..."
            class="h-11 w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
          />
          <button
            type="button"
            class="rounded border border-border px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground hover:text-foreground"
            @click="close"
          >
            Esc
          </button>
        </div>

        <div class="max-h-80 overflow-y-auto p-2">
          <p v-if="filtered.length === 0" class="py-8 text-center text-sm text-muted-foreground">
            No results found.
          </p>

          <ul v-else class="space-y-0.5">
            <li v-for="(item, index) in filtered" :key="item.id">
              <button
                type="button"
                class="flex w-full items-start gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors"
                :class="index === selectedIndex ? 'bg-accent text-accent-foreground' : 'hover:bg-accent/50'"
                @mouseenter="selectedIndex = index"
                @click="select(item)"
              >
                <component :is="iconFor(item.section)" class="mt-0.5 h-4 w-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0 flex-1">
                  <div class="flex items-center justify-between gap-2">
                    <span class="truncate font-medium">{{ item.title }}</span>
                    <span class="shrink-0 text-[11px] text-muted-foreground">{{ item.section }}</span>
                  </div>
                  <p v-if="item.description" class="truncate text-xs text-muted-foreground">
                    {{ item.description }}
                  </p>
                </div>
              </button>
            </li>
          </ul>
        </div>
      </div>
    </div>
  </Teleport>
</template>
