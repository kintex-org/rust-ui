<script setup lang="ts">
import { ArrowRight, Check, Copy, Terminal, Layers, Cpu, Bot } from 'lucide-vue-next'

useSeoMeta({
  title: 'Native Rust Desktop UI Toolkit',
  description:
    'Build native desktop interfaces in Rust with Tailwind-style utility classes, headless primitives, copy-paste components, and a custom wgpu renderer.',
})

const copied = ref(false)
const installCmd = 'cargo install --git https://github.com/kintex-org/rust-ui --tag 0.4.2 --locked cargo-rui' // x-release-please-version

async function copyInstall() {
  if (!import.meta.client) return
  await navigator.clipboard.writeText(installCmd)
  copied.value = true
  setTimeout(() => {
    copied.value = false
  }, 1500)
}

const features = [
  {
    icon: Layers,
    title: 'Compile-time Utilities',
    description:
      'Tailwind-style classes are checked at compile time and resolved into const-constructible Rust structs with zero CSS cascade.',
  },
  {
    icon: Terminal,
    title: 'Open Code Registry',
    description:
      'cargo rui add copies component source directly into src/ui/. You own, read, and edit every line with three-way merge updates.',
  },
  {
    icon: Cpu,
    title: 'Native wgpu Renderer',
    description:
      'No webview and no browser runtime. Runs on Linux (Wayland/X11), macOS, and Windows with taffy layout, parley text, and accesskit.',
  },
  {
    icon: Bot,
    title: 'Built for Agents',
    description:
      'Debug inspect/MCP server, structured RUIxxxx error codes with suggestions, headless snapshot tests, and story screenshots.',
  },
]

const showcaseTabs = [
  { id: 'showcase', label: 'Showcase Gallery', cmd: 'cargo run -p showcase' },
]

const activeShowcase = ref('showcase')
const colorMode = useColorMode()

const showcaseSrc = computed(
  () => `/previews/showcase-${colorMode.value === 'dark' ? 'dark' : 'light'}.png`,
)
</script>

<template>
  <div>
    <!-- Hero -->
    <section class="mx-auto flex w-full max-w-4xl flex-col items-center px-4 pb-16 pt-20 text-center sm:px-6 lg:pt-28">
      <NuxtLink
        to="/getting-started"
        class="mb-6 inline-flex items-center gap-2 rounded-full border border-border bg-muted/50 px-3 py-1 text-xs font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
      >
        <span class="rounded-full bg-primary px-1.5 py-0.5 text-[10px] font-semibold text-primary-foreground">Experimental</span>
        <span>Components, blocks, and headless primitives</span>
        <ArrowRight class="h-3 w-3" />
      </NuxtLink>

      <h1 class="text-4xl font-semibold tracking-tight text-foreground sm:text-5xl lg:text-6xl">
        Build your native UI library.
      </h1>

      <p class="mt-5 max-w-2xl text-base text-muted-foreground sm:text-lg">
        A native Rust desktop toolkit with Tailwind-style utility classes, accessible headless primitives,
        and copy-paste components rendered directly with wgpu. No webview.
      </p>

      <div class="mt-8 flex flex-wrap items-center justify-center gap-3">
        <NuxtLink
          to="/getting-started"
          class="inline-flex h-10 items-center justify-center gap-2 rounded-md bg-primary px-5 text-sm font-medium text-primary-foreground transition-colors hover:bg-primary/90"
        >
          Get Started
          <ArrowRight class="h-4 w-4" />
        </NuxtLink>
        <NuxtLink
          to="/components"
          class="inline-flex h-10 items-center justify-center rounded-md border border-border bg-background px-5 text-sm font-medium text-foreground transition-colors hover:bg-accent hover:text-accent-foreground"
        >
          Browse Components
        </NuxtLink>
      </div>

      <!-- Copyable install command -->
      <div class="mt-8 flex w-full max-w-3xl items-center justify-between gap-3 rounded-lg border border-border bg-muted/40 px-4 py-2.5 text-left font-mono text-xs text-foreground">
        <span class="truncate">{{ installCmd }}</span>
        <button
          type="button"
          class="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
          :aria-label="copied ? 'Copied install command' : 'Copy install command'"
          @click="copyInstall"
        >
          <Check v-if="copied" class="h-3.5 w-3.5 text-emerald-500" />
          <Copy v-else class="h-3.5 w-3.5" />
        </button>
      </div>
    </section>

    <!-- Showcase Preview -->
    <section class="mx-auto w-full max-w-5xl px-4 pb-20 sm:px-6">
      <div class="overflow-hidden rounded-xl border border-border bg-card shadow-xs">
        <div class="flex flex-wrap items-center justify-between gap-2 border-b border-border bg-muted/30 px-4 py-2.5">
          <div class="flex flex-wrap items-center gap-1">
            <button
              v-for="tab in showcaseTabs"
              :key="tab.id"
              type="button"
              class="rounded-md px-3 py-1 text-xs font-medium transition-colors"
              :class="
                activeShowcase === tab.id
                  ? 'bg-background text-foreground shadow-xs'
                  : 'text-muted-foreground hover:text-foreground'
              "
              @click="activeShowcase = tab.id"
            >
              {{ tab.label }}
            </button>
          </div>
          <code class="rounded bg-muted px-2 py-0.5 font-mono text-[11px] text-muted-foreground">
            cargo run -p showcase
          </code>
        </div>

        <div class="flex min-h-[20rem] items-center justify-center bg-muted/20 p-4 sm:p-6">
          <ClientOnly>
            <img
              :src="showcaseSrc"
              alt="Native rust-ui showcase application rendered with wgpu"
              class="w-full max-w-4xl rounded-lg border border-border object-contain shadow-sm"
            />
            <template #fallback>
              <img
                src="/previews/showcase-dark.png"
                alt="Native rust-ui showcase application rendered with wgpu"
                class="w-full max-w-4xl rounded-lg border border-border object-contain shadow-sm"
              />
            </template>
          </ClientOnly>
        </div>
      </div>
    </section>

    <!-- Feature Grid -->
    <section class="border-t border-border bg-muted/20 py-16">
      <div class="mx-auto w-full max-w-5xl px-4 sm:px-6">
        <div class="grid gap-6 sm:grid-cols-2">
          <div
            v-for="feature in features"
            :key="feature.title"
            class="rounded-xl border border-border bg-card p-6"
          >
            <div class="mb-3 inline-flex h-9 w-9 items-center justify-center rounded-lg border border-border bg-muted/50">
              <component :is="feature.icon" class="h-4 w-4 text-foreground" />
            </div>
            <h2 class="text-base font-semibold tracking-tight text-foreground">
              {{ feature.title }}
            </h2>
            <p class="mt-1.5 text-sm leading-relaxed text-muted-foreground">
              {{ feature.description }}
            </p>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>
