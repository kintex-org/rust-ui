<script setup lang="ts">
const searchOpen = useState('search-open', () => false)

function handleKeydown(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
    event.preventDefault()
    searchOpen.value = !searchOpen.value
  }
}

onMounted(() => {
  window.addEventListener('keydown', handleKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', handleKeydown)
})
</script>

<template>
  <div class="relative flex min-h-screen flex-col bg-background text-foreground">
    <SiteHeader />
    <NuxtLayout>
      <NuxtPage />
    </NuxtLayout>
    <SearchDialog />
  </div>
</template>
