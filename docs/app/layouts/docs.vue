<script setup lang="ts">
const mobileNavOpen = useState('mobile-nav-open', () => false)
const route = useRoute()

watch(
  () => route.fullPath,
  () => {
    mobileNavOpen.value = false
  },
)
</script>

<template>
  <div class="flex-1">
    <div class="mx-auto w-full max-w-[1440px] px-4 sm:px-6 lg:px-8">
      <div class="flex-1 items-start md:grid md:grid-cols-[220px_minmax(0,1fr)] md:gap-8 lg:grid-cols-[240px_minmax(0,1fr)] lg:gap-12">
        <!-- Desktop Sidebar -->
        <aside class="sticky top-14 z-30 hidden h-[calc(100vh-3.5rem)] w-full shrink-0 overflow-y-auto border-r border-border py-6 pr-4 md:block">
          <DocsSidebar />
        </aside>

        <!-- Mobile Drawer -->
        <Teleport to="body">
          <div
            v-if="mobileNavOpen"
            class="fixed inset-0 z-50 md:hidden"
            role="dialog"
            aria-modal="true"
            aria-label="Documentation navigation"
          >
            <div
              class="fixed inset-0 bg-black/50 backdrop-blur-xs"
              @click="mobileNavOpen = false"
            />
            <aside class="fixed inset-y-0 left-0 z-50 flex w-72 max-w-[85vw] flex-col border-r border-border bg-background p-6 shadow-lg">
              <div class="mb-4 flex items-center justify-between border-b border-border pb-4">
                <NuxtLink to="/" class="flex items-center gap-2 font-semibold">
                  <span class="flex h-6 w-6 items-center justify-center rounded-md bg-primary text-xs font-bold text-primary-foreground">r</span>
                  <span class="text-sm tracking-tight">rust-ui</span>
                </NuxtLink>
                <button
                  type="button"
                  class="rounded-md p-1.5 text-muted-foreground hover:bg-accent hover:text-foreground"
                  aria-label="Close navigation"
                  @click="mobileNavOpen = false"
                >
                  <span class="text-lg leading-none">&times;</span>
                </button>
              </div>
              <div class="flex-1 overflow-y-auto">
                <DocsSidebar />
              </div>
            </aside>
          </div>
        </Teleport>

        <!-- Main content + right TOC slot -->
        <main class="min-w-0 py-6 lg:py-8">
          <slot />
        </main>
      </div>
    </div>
  </div>
</template>
