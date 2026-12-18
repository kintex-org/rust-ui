<script setup lang="ts">
definePageMeta({
  layout: 'docs',
})

useSeoMeta({
  title: 'Components',
  description: 'Copy-paste shadcn-styled components built on accessible rust-ui headless primitives.',
})

const { data: items } = await useAsyncData('components-index', () =>
  queryCollection('components')
    .select('title', 'description', 'path', 'name', 'group', 'order')
    .all(),
)

const groupOrder = ['Components', 'Form Controls', 'Overlays', 'Layout']

const sections = computed(() => {
  const list = items.value ?? []
  return groupOrder
    .map((group) => ({
      group,
      items: list
        .filter((i) => i.group === group)
        .sort((a, b) => (a.order ?? 99) - (b.order ?? 99) || a.title.localeCompare(b.title)),
    }))
    .filter((s) => s.items.length > 0)
})
</script>

<template>
  <div class="max-w-4xl space-y-10">
    <header class="space-y-2">
      <h1 class="text-3xl font-semibold tracking-tight text-foreground">Components</h1>
      <p class="text-base text-muted-foreground">
        22 shadcn/ui-styled components copied straight into your project with
        <code class="rounded bg-muted px-1.5 py-0.5 font-mono text-sm">cargo rui add &lt;name&gt;</code>.
      </p>
    </header>

    <section v-for="section in sections" :key="section.group" class="space-y-4">
      <h2 class="border-b border-border pb-2 text-lg font-semibold tracking-tight text-foreground">
        {{ section.group }}
      </h2>
      <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        <NuxtLink
          v-for="item in section.items"
          :key="item.path"
          :to="item.path"
          class="group flex flex-col justify-between rounded-xl border border-border bg-card p-4 transition-colors hover:border-foreground/30 hover:bg-accent/40"
        >
          <div>
            <h3 class="font-medium text-foreground group-hover:underline group-hover:underline-offset-4">
              {{ item.title }}
            </h3>
            <p class="mt-1 line-clamp-2 text-xs text-muted-foreground">
              {{ item.description }}
            </p>
          </div>
          <code class="mt-3 block font-mono text-[11px] text-muted-foreground">
            cargo rui add {{ item.name }}
          </code>
        </NuxtLink>
      </div>
    </section>
  </div>
</template>
