<script setup lang="ts">
import { Check, Copy } from 'lucide-vue-next'

const props = defineProps<{
  command: string
}>()

const mode = ref<'installed' | 'repo'>('installed')
const copied = ref(false)

const fullCommand = computed(() =>
  mode.value === 'installed'
    ? `cargo rui ${props.command}`
    : `cargo run -p cargo-rui -- ${props.command}`,
)

async function copy() {
  if (!import.meta.client) return
  await navigator.clipboard.writeText(fullCommand.value)
  copied.value = true
  setTimeout(() => {
    copied.value = false
  }, 1500)
}
</script>

<template>
  <div class="my-4 overflow-hidden rounded-xl border border-border bg-[var(--code-bg)]">
    <div class="flex items-center justify-between border-b border-border px-3 py-1.5">
      <div class="flex items-center gap-3 text-xs">
        <button
          type="button"
          class="border-b-2 py-1 font-mono transition-colors"
          :class="mode === 'installed' ? 'border-foreground font-medium text-foreground' : 'border-transparent text-muted-foreground hover:text-foreground'"
          @click="mode = 'installed'"
        >
          cargo rui
        </button>
        <button
          type="button"
          class="border-b-2 py-1 font-mono transition-colors"
          :class="mode === 'repo' ? 'border-foreground font-medium text-foreground' : 'border-transparent text-muted-foreground hover:text-foreground'"
          @click="mode = 'repo'"
        >
          workspace
        </button>
      </div>

      <button
        type="button"
        class="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
        :aria-label="copied ? 'Copied' : 'Copy command'"
        @click="copy"
      >
        <Check v-if="copied" class="h-3.5 w-3.5 text-emerald-500" />
        <Copy v-else class="h-3.5 w-3.5" />
      </button>
    </div>

    <div class="overflow-x-auto px-4 py-3 font-mono text-[13px] text-foreground">
      <code class="!bg-transparent !p-0 !font-normal !text-inherit">{{ fullCommand }}</code>
    </div>
  </div>
</template>
