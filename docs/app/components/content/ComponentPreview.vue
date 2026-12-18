<script setup lang="ts">
import { Check, Copy, Moon, Sun } from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    name: string
    story?: string
  }>(),
  {
    story: 'default',
  },
)

const colorMode = useColorMode()
const activeTab = ref<'preview' | 'code'>('preview')
const previewTheme = ref<'light' | 'dark'>('light')
const imageFailed = ref(false)
const copied = ref(false)
const codeContainer = ref<HTMLElement | null>(null)

onMounted(() => {
  previewTheme.value = colorMode.value === 'dark' ? 'dark' : 'light'
})

watch(
  () => colorMode.value,
  (val) => {
    if (val === 'dark' || val === 'light') {
      previewTheme.value = val
    }
  },
)

const previewSrc = computed(() => `/previews/${props.name}-${previewTheme.value}.png`)

watch(previewSrc, () => {
  imageFailed.value = false
})

async function copyCode() {
  if (!import.meta.client) return
  const text = codeContainer.value?.textContent ?? ''
  if (!text) return
  await navigator.clipboard.writeText(text)
  copied.value = true
  setTimeout(() => {
    copied.value = false
  }, 1500)
}
</script>

<template>
  <div class="my-6 overflow-hidden rounded-xl border border-border bg-background shadow-xs">
    <div class="flex items-center justify-between border-b border-border bg-muted/30 px-3 py-2">
      <div class="inline-flex items-center gap-1 rounded-lg bg-muted p-0.5 text-xs">
        <button
          type="button"
          class="rounded-md px-2.5 py-1 font-medium transition-colors"
          :class="activeTab === 'preview' ? 'bg-background text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground'"
          @click="activeTab = 'preview'"
        >
          Preview
        </button>
        <button
          type="button"
          class="rounded-md px-2.5 py-1 font-medium transition-colors"
          :class="activeTab === 'code' ? 'bg-background text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground'"
          @click="activeTab = 'code'"
        >
          Code
        </button>
      </div>

      <div class="flex items-center gap-1.5">
        <ClientOnly>
          <button
            v-if="activeTab === 'preview'"
            type="button"
            class="inline-flex h-7 items-center gap-1.5 rounded-md border border-border bg-background px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
            :aria-label="`Toggle preview theme (currently ${previewTheme})`"
            @click="previewTheme = previewTheme === 'dark' ? 'light' : 'dark'"
          >
            <Sun v-if="previewTheme === 'dark'" class="h-3.5 w-3.5" />
            <Moon v-else class="h-3.5 w-3.5" />
            <span class="capitalize">{{ previewTheme }}</span>
          </button>

          <button
            v-else
            type="button"
            class="inline-flex h-7 items-center gap-1.5 rounded-md border border-border bg-background px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
            @click="copyCode"
          >
            <Check v-if="copied" class="h-3.5 w-3.5 text-emerald-500" />
            <Copy v-else class="h-3.5 w-3.5" />
            <span>{{ copied ? 'Copied' : 'Copy' }}</span>
          </button>
        </ClientOnly>
      </div>
    </div>

    <div
      v-if="activeTab === 'preview'"
      class="flex min-h-60 items-center justify-center p-6 transition-colors"
      :class="previewTheme === 'dark' ? 'bg-[#09090b] text-zinc-50' : 'bg-background text-foreground'"
    >
      <img
        v-if="!imageFailed"
        :src="previewSrc"
        :alt="`${name} component (${previewTheme} theme)`"
        class="max-h-96 w-auto rounded-lg border-0 object-contain"
        loading="lazy"
        @error="imageFailed = true"
      />
      <div v-else class="flex flex-col items-center gap-2 text-center text-xs text-muted-foreground">
        <span class="rounded-md border border-dashed border-border bg-muted/40 px-3 py-1.5 font-mono text-foreground">
          cargo rui screenshot {{ name }} --story {{ story }}
        </span>
        <p>Run the native screenshot command (with a GPU adapter) to render this preview.</p>
      </div>
    </div>

    <div
      v-else
      ref="codeContainer"
      class="max-h-[32rem] overflow-auto bg-[var(--code-bg)] p-4 [&_pre]:!m-0 [&_pre]:!border-0 [&_pre]:!bg-transparent [&_pre]:!p-0"
    >
      <slot />
    </div>
  </div>
</template>
