<script setup lang="ts">
import { ChevronLeft, ChevronRight } from 'lucide-vue-next'

definePageMeta({
  layout: 'docs',
})

const route = useRoute()
const path = computed(() => route.path.replace(/\/$/, '') || '/getting-started')

const { data: page } = await useAsyncData(`doc-${path.value}`, () =>
  queryCollection('docs').path(path.value).first(),
)

if (!page.value) {
  throw createError({
    statusCode: 404,
    statusMessage: `Page not found: ${path.value}`,
    fatal: true,
  })
}

const { data: surround } = await useAsyncData(`surround-${path.value}`, () =>
  queryCollectionItemSurroundings('docs', path.value, {
    fields: ['title', 'path'],
  }),
)

const sectionLabel = computed(() => {
  if (path.value.startsWith('/guide')) return 'Guide'
  if (path.value.startsWith('/reference')) return 'Reference'
  return 'Docs'
})

useSeoMeta({
  title: () => page.value?.title ?? 'Documentation',
  description: () => page.value?.description ?? '',
})
</script>

<template>
  <div v-if="page" class="xl:grid xl:grid-cols-[minmax(0,1fr)_220px] xl:gap-10">
    <article class="min-w-0 max-w-3xl">
      <div class="mb-4 flex items-center gap-1.5 text-xs text-muted-foreground">
        <span>{{ sectionLabel }}</span>
        <ChevronRight class="h-3.5 w-3.5" />
        <span class="font-medium text-foreground">{{ page.title }}</span>
      </div>

      <header v-if="page.title" class="mb-8 space-y-2">
        <h1 class="text-3xl font-semibold tracking-tight text-foreground sm:text-4xl">
          {{ page.title }}
        </h1>
        <p v-if="page.description" class="text-base text-muted-foreground">
          {{ page.description }}
        </p>
      </header>

      <div class="docs-prose">
        <ContentRenderer :value="page" />
      </div>

      <nav
        v-if="surround && (surround[0] || surround[1])"
        class="mt-12 flex items-center justify-between gap-4 border-t border-border pt-6"
        aria-label="Page pagination"
      >
        <NuxtLink
          v-if="surround[0]"
          :to="surround[0].path"
          class="group inline-flex items-center gap-2 rounded-lg border border-border px-4 py-2.5 text-sm transition-colors hover:bg-accent"
        >
          <ChevronLeft class="h-4 w-4 text-muted-foreground transition-transform group-hover:-translate-x-0.5" />
          <div class="flex flex-col">
            <span class="text-[11px] text-muted-foreground">Previous</span>
            <span class="font-medium text-foreground">{{ surround[0].title }}</span>
          </div>
        </NuxtLink>
        <div v-else />

        <NuxtLink
          v-if="surround[1]"
          :to="surround[1].path"
          class="group inline-flex items-center gap-2 rounded-lg border border-border px-4 py-2.5 text-right text-sm transition-colors hover:bg-accent"
        >
          <div class="flex flex-col">
            <span class="text-[11px] text-muted-foreground">Next</span>
            <span class="font-medium text-foreground">{{ surround[1].title }}</span>
          </div>
          <ChevronRight class="h-4 w-4 text-muted-foreground transition-transform group-hover:translate-x-0.5" />
        </NuxtLink>
      </nav>
    </article>

    <DocsToc :links="page.body?.toc?.links" />
  </div>
</template>
