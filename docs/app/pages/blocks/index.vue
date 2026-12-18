<script setup lang="ts">
definePageMeta({
  layout: 'docs',
})

useSeoMeta({
  title: 'Blocks',
  description: 'Composed multi-component application blocks copied into your project with cargo rui add.',
})

const { data: items } = await useAsyncData('blocks-index', () =>
  queryCollection('blocks')
    .select('title', 'description', 'path', 'name', 'order', 'dependencies')
    .all(),
)

const sorted = computed(() =>
  [...(items.value ?? [])].sort((a, b) => (a.order ?? 99) - (b.order ?? 99)),
)
</script>

<template>
  <div class="max-w-4xl space-y-8">
    <header class="space-y-2">
      <h1 class="text-3xl font-semibold tracking-tight text-foreground">Blocks</h1>
      <p class="text-base text-muted-foreground">
        Multi-component layouts composed from registry components and pulled together automatically via
        <code class="rounded bg-muted px-1.5 py-0.5 font-mono text-sm">registry_dependencies</code>.
      </p>
    </header>

    <div class="grid gap-6 md:grid-cols-2">
      <NuxtLink
        v-for="block in sorted"
        :key="block.path"
        :to="block.path"
        class="group flex flex-col justify-between rounded-xl border border-border bg-card p-6 transition-colors hover:border-foreground/30 hover:bg-accent/40"
      >
        <div>
          <h2 class="text-lg font-semibold tracking-tight text-foreground group-hover:underline group-hover:underline-offset-4">
            {{ block.title }}
          </h2>
          <p class="mt-1.5 text-sm text-muted-foreground">
            {{ block.description }}
          </p>
          <div v-if="block.dependencies?.length" class="mt-4 flex flex-wrap gap-1.5">
            <span
              v-for="dep in block.dependencies"
              :key="dep"
              class="rounded bg-secondary px-2 py-0.5 font-mono text-[11px] text-secondary-foreground"
            >
              {{ dep }}
            </span>
          </div>
        </div>
        <code class="mt-5 block font-mono text-xs text-muted-foreground">
          cargo rui add {{ block.name }}
        </code>
      </NuxtLink>
    </div>
  </div>
</template>
