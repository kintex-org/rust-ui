<script setup lang="ts">
const route = useRoute()

const { data: docsNav } = await useAsyncData('sidebar-docs', () =>
  queryCollectionNavigation('docs', ['order']),
)
const { data: componentItems } = await useAsyncData('sidebar-components', () =>
  queryCollection('components')
    .select('title', 'path', 'name', 'group', 'order')
    .all(),
)
const { data: blockItems } = await useAsyncData('sidebar-blocks', () =>
  queryCollection('blocks')
    .select('title', 'path', 'name', 'order')
    .all(),
)

const groupOrder = ['Components', 'Form Controls', 'Overlays', 'Layout']

const groupedComponents = computed(() => {
  const items = componentItems.value ?? []
  const map = new Map<string, typeof items>()
  for (const g of groupOrder) {
    map.set(g, [])
  }
  for (const item of items) {
    const bucket = map.get(item.group) ?? []
    bucket.push(item)
    map.set(item.group, bucket)
  }
  return Array.from(map.entries())
    .filter(([, list]) => list.length > 0)
    .map(([group, list]) => ({
      group,
      items: list.sort((a, b) => (a.order ?? 99) - (b.order ?? 99) || a.title.localeCompare(b.title)),
    }))
})

const sortedBlocks = computed(() =>
  [...(blockItems.value ?? [])].sort((a, b) => (a.order ?? 99) - (b.order ?? 99)),
)

function docSection(prefix: string) {
  const root = (docsNav.value ?? []).find((n) => n.path === prefix)
  const children = root?.children ?? []
  return [...children].sort((a, b) => {
    const ao = typeof a.order === 'number' ? a.order : 99
    const bo = typeof b.order === 'number' ? b.order : 99
    return ao - bo || a.title.localeCompare(b.title)
  })
}

const gettingStarted = computed(() => docSection('/getting-started'))
const guides = computed(() => docSection('/guide'))
const references = computed(() => docSection('/reference'))

function isActive(path: string) {
  return route.path === path
}
</script>

<template>
  <nav class="w-full space-y-6 text-sm" aria-label="Documentation sidebar">
    <!-- Getting Started -->
    <div v-if="gettingStarted.length">
      <h4 class="mb-2 px-2 text-xs font-semibold tracking-tight text-foreground">
        Getting Started
      </h4>
      <ul class="space-y-0.5">
        <li v-for="item in gettingStarted" :key="item.path">
          <NuxtLink
            :to="item.path"
            class="flex w-full items-center rounded-md px-2 py-1.5 text-[13px] transition-colors"
            :class="
              isActive(item.path)
                ? 'bg-accent font-medium text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
            "
          >
            {{ item.title }}
          </NuxtLink>
        </li>
      </ul>
    </div>

    <!-- Guide -->
    <div v-if="guides.length">
      <h4 class="mb-2 px-2 text-xs font-semibold tracking-tight text-foreground">
        Guide
      </h4>
      <ul class="space-y-0.5">
        <li v-for="item in guides" :key="item.path">
          <NuxtLink
            :to="item.path"
            class="flex w-full items-center rounded-md px-2 py-1.5 text-[13px] transition-colors"
            :class="
              isActive(item.path)
                ? 'bg-accent font-medium text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
            "
          >
            {{ item.title }}
          </NuxtLink>
        </li>
      </ul>
    </div>

    <!-- Components grouped by category -->
    <div v-for="section in groupedComponents" :key="section.group">
      <h4 class="mb-2 px-2 text-xs font-semibold tracking-tight text-foreground">
        {{ section.group }}
      </h4>
      <ul class="space-y-0.5">
        <li v-for="item in section.items" :key="item.path">
          <NuxtLink
            :to="item.path"
            class="flex w-full items-center rounded-md px-2 py-1.5 text-[13px] transition-colors"
            :class="
              isActive(item.path)
                ? 'bg-accent font-medium text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
            "
          >
            {{ item.title }}
          </NuxtLink>
        </li>
      </ul>
    </div>

    <!-- Blocks -->
    <div v-if="sortedBlocks.length">
      <h4 class="mb-2 px-2 text-xs font-semibold tracking-tight text-foreground">
        Blocks
      </h4>
      <ul class="space-y-0.5">
        <li v-for="item in sortedBlocks" :key="item.path">
          <NuxtLink
            :to="item.path"
            class="flex w-full items-center rounded-md px-2 py-1.5 text-[13px] transition-colors"
            :class="
              isActive(item.path)
                ? 'bg-accent font-medium text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
            "
          >
            {{ item.title }}
          </NuxtLink>
        </li>
      </ul>
    </div>

    <!-- Reference -->
    <div v-if="references.length">
      <h4 class="mb-2 px-2 text-xs font-semibold tracking-tight text-foreground">
        Reference
      </h4>
      <ul class="space-y-0.5">
        <li v-for="item in references" :key="item.path">
          <NuxtLink
            :to="item.path"
            class="flex w-full items-center rounded-md px-2 py-1.5 text-[13px] transition-colors"
            :class="
              isActive(item.path)
                ? 'bg-accent font-medium text-accent-foreground'
                : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
            "
          >
            {{ item.title }}
          </NuxtLink>
        </li>
      </ul>
    </div>
  </nav>
</template>
