<script setup lang="ts">
defineProps<{
  title?: string
}>()
</script>

<template>
  <div class="relative [counter-increment:step] before:absolute before:-left-[2.1rem] before:top-0.5 before:flex before:h-6 before:w-6 before:items-center before:justify-center before:rounded-full before:border before:border-border before:bg-muted before:font-mono before:text-xs before:font-medium before:text-foreground before:content-[counter(step)]">
    <h3 v-if="title" class="!mt-0 !mb-2 text-base font-semibold tracking-tight">{{ title }}</h3>
    <div class="text-sm [&>p]:my-2">
      <slot />
    </div>
  </div>
</template>
