<script setup lang="ts">
interface TocLink {
  id: string
  text: string
  depth: number
  children?: TocLink[]
}

const props = defineProps<{
  links?: TocLink[]
}>()

const activeId = ref<string>('')
let observer: IntersectionObserver | null = null

const flatIds = computed(() => {
  const ids: string[] = []
  const walk = (list: TocLink[] = []) => {
    for (const item of list) {
      ids.push(item.id)
      if (item.children) walk(item.children)
    }
  }
  walk(props.links)
  return ids
})

function setupObserver() {
  observer?.disconnect()
  if (!import.meta.client || flatIds.value.length === 0) return

  observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          activeId.value = entry.target.id
        }
      }
    },
    {
      rootMargin: '-80px 0px -70% 0px',
      threshold: 0,
    },
  )

  for (const id of flatIds.value) {
    const el = document.getElementById(id)
    if (el) observer.observe(el)
  }
}

watch(() => props.links, () => nextTick(setupObserver), { deep: true })
onMounted(() => nextTick(setupObserver))
onBeforeUnmount(() => observer?.disconnect())
</script>

<template>
  <aside
    v-if="links && links.length > 0"
    class="hidden text-sm xl:block"
  >
    <div class="sticky top-20 max-h-[calc(100vh-6rem)] overflow-y-auto pb-8">
      <p class="mb-3 text-xs font-semibold tracking-tight text-foreground">
        On This Page
      </p>
      <ul class="space-y-1.5 text-[13px]">
        <li v-for="link in links" :key="link.id">
          <a
            :href="`#${link.id}`"
            class="block truncate py-0.5 transition-colors hover:text-foreground"
            :class="activeId === link.id ? 'font-medium text-foreground' : 'text-muted-foreground'"
          >
            {{ link.text }}
          </a>
          <ul v-if="link.children?.length" class="mt-1 space-y-1 pl-3">
            <li v-for="child in link.children" :key="child.id">
              <a
                :href="`#${child.id}`"
                class="block truncate py-0.5 transition-colors hover:text-foreground"
                :class="activeId === child.id ? 'font-medium text-foreground' : 'text-muted-foreground'"
              >
                {{ child.text }}
              </a>
            </li>
          </ul>
        </li>
      </ul>
    </div>
  </aside>
</template>
