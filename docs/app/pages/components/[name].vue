<script setup lang="ts">
import { ChevronRight } from 'lucide-vue-next'

definePageMeta({
  layout: 'docs',
})

const route = useRoute()
const name = computed(() => String(route.params.name ?? ''))
const path = computed(() => `/components/${name.value}`)

const { data: page } = await useAsyncData(`component-${name.value}`, () =>
  queryCollection('components').path(path.value).first(),
)

if (!page.value) {
  throw createError({
    statusCode: 404,
    statusMessage: `Component not found: ${name.value}`,
    fatal: true,
  })
}

useSeoMeta({
  title: () => page.value?.title ?? name.value,
  description: () => page.value?.description ?? '',
})
</script>

<template>
  <div v-if="page" class="xl:grid xl:grid-cols-[minmax(0,1fr)_220px] xl:gap-10">
    <article class="min-w-0 max-w-3xl">
      <div class="mb-4 flex items-center gap-1.5 text-xs text-muted-foreground">
        <NuxtLink to="/components" class="hover:text-foreground">Components</NuxtLink>
        <ChevronRight class="h-3.5 w-3.5" />
        <span>{{ page.group }}</span>
        <ChevronRight class="h-3.5 w-3.5" />
        <span class="font-medium text-foreground">{{ page.title }}</span>
      </div>

      <header class="mb-6 space-y-2">
        <h1 class="text-3xl font-semibold tracking-tight text-foreground sm:text-4xl">
          {{ page.title }}
        </h1>
        <p class="text-base text-muted-foreground">
          {{ page.description }}
        </p>
        <div class="flex flex-wrap items-center gap-2 pt-2">
          <span class="rounded-md bg-secondary px-2 py-0.5 font-mono text-xs text-secondary-foreground">
            {{ page.module }}
          </span>
          <span
            v-for="cat in page.categories ?? []"
            :key="cat"
            class="rounded-md border border-border px-2 py-0.5 text-xs text-muted-foreground"
          >
            {{ cat }}
          </span>
        </div>
      </header>

      <div class="docs-prose">
        <ContentRenderer :value="page" />
      </div>
    </article>

    <DocsToc :links="page.body?.toc?.links" />
  </div>
</template>
