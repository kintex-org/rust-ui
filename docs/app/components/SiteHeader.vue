<script setup lang="ts">
import { Menu, Search } from 'lucide-vue-next'

const route = useRoute()
const searchOpen = useState('search-open', () => false)
const mobileNavOpen = useState('mobile-nav-open', () => false)

const navItems = [
  { label: 'Docs', to: '/getting-started', match: '/getting-started' },
  { label: 'Guide', to: '/guide/getting-started', match: '/guide' },
  { label: 'Components', to: '/components', match: '/components' },
  { label: 'Blocks', to: '/blocks', match: '/blocks' },
  { label: 'Reference', to: '/reference/error-codes', match: '/reference' },
]

function isActive(match: string) {
  return route.path === match || route.path.startsWith(`${match}/`)
}
</script>

<template>
  <header class="sticky top-0 z-40 w-full border-b border-border bg-background/95 backdrop-blur supports-[backdrop-filter]:bg-background/80">
    <div class="mx-auto flex h-14 w-full max-w-[1440px] items-center justify-between gap-4 px-4 sm:px-6 lg:px-8">
      <div class="flex items-center gap-6">
        <button
          type="button"
          class="inline-flex h-8 w-8 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground md:hidden"
          aria-label="Open navigation"
          @click="mobileNavOpen = true"
        >
          <Menu class="h-4 w-4" />
        </button>

        <NuxtLink to="/" class="flex items-center gap-2 whitespace-nowrap">
          <span class="flex h-6 w-6 items-center justify-center rounded-md bg-primary text-xs font-bold text-primary-foreground">
            r
          </span>
          <span class="text-sm font-semibold tracking-tight">rust-ui</span>
          <span class="hidden rounded-md border border-border bg-muted px-1.5 py-0.5 font-mono text-[10px] font-medium text-muted-foreground sm:inline-block">
            experimental
          </span>
        </NuxtLink>

        <nav class="hidden items-center gap-5 text-sm md:flex" aria-label="Main navigation">
          <NuxtLink
            v-for="item in navItems"
            :key="item.to"
            :to="item.to"
            class="transition-colors hover:text-foreground"
            :class="isActive(item.match) ? 'font-medium text-foreground' : 'text-muted-foreground'"
          >
            {{ item.label }}
          </NuxtLink>
        </nav>
      </div>

      <div class="flex items-center gap-2">
        <button
          type="button"
          class="inline-flex h-8 items-center gap-2 rounded-md border border-border bg-muted/50 px-2.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground sm:w-52 sm:justify-between lg:w-64"
          aria-label="Search documentation"
          @click="searchOpen = true"
        >
          <span class="flex items-center gap-1.5">
            <Search class="h-3.5 w-3.5" />
            <span class="hidden sm:inline">Search documentation...</span>
          </span>
          <kbd class="pointer-events-none hidden h-5 select-none items-center gap-0.5 rounded border border-border bg-background px-1.5 font-mono text-[10px] font-medium text-muted-foreground sm:inline-flex">
            <span class="text-xs">&#8984;</span>K
          </kbd>
        </button>

        <a
          href="https://github.com/kintex-org/rust-ui"
          target="_blank"
          rel="noopener noreferrer"
          class="inline-flex h-8 w-8 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          aria-label="GitHub repository"
        >
          <svg viewBox="0 0 24 24" class="h-4 w-4 fill-current" aria-hidden="true">
            <path d="M12 .5C5.65.5.5 5.65.5 12c0 5.08 3.29 9.39 7.86 10.91.57.11.78-.25.78-.55v-1.93c-3.2.7-3.87-1.54-3.87-1.54-.52-1.33-1.28-1.69-1.28-1.69-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.76 2.7 1.25 3.36.96.1-.75.4-1.25.73-1.54-2.55-.29-5.23-1.28-5.23-5.68 0-1.25.45-2.28 1.18-3.08-.12-.29-.51-1.46.11-3.04 0 0 .97-.31 3.17 1.18a11.02 11.02 0 0 1 5.77 0c2.2-1.49 3.17-1.18 3.17-1.18.62 1.58.23 2.75.11 3.04.74.8 1.18 1.83 1.18 3.08 0 4.41-2.69 5.38-5.25 5.67.41.35.78 1.05.78 2.12v3.14c0 .31.21.67.79.55A11.51 11.51 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5Z" />
          </svg>
        </a>

        <ColorModeToggle />
      </div>
    </div>
  </header>
</template>
