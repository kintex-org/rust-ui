<script setup lang="ts">
import { AlertTriangle, Info, Lightbulb } from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    type?: 'note' | 'tip' | 'warning'
    title?: string
  }>(),
  {
    type: 'note',
    title: '',
  },
)

const icon = computed(() => {
  if (props.type === 'warning') return AlertTriangle
  if (props.type === 'tip') return Lightbulb
  return Info
})

const styles = computed(() => {
  if (props.type === 'warning') return 'border-amber-500/40 bg-amber-500/5'
  if (props.type === 'tip') return 'border-emerald-500/40 bg-emerald-500/5'
  return 'border-border bg-muted/40'
})
</script>

<template>
  <div class="my-5 flex gap-3 rounded-lg border px-4 py-3 text-sm" :class="styles">
    <component :is="icon" class="mt-0.5 h-4 w-4 shrink-0 text-muted-foreground" />
    <div class="min-w-0 flex-1 [&>p]:my-0">
      <p v-if="title" class="mb-1 font-medium text-foreground">{{ title }}</p>
      <slot />
    </div>
  </div>
</template>
