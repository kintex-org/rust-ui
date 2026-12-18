import { defineCollection, defineContentConfig, z } from '@nuxt/content'

export default defineContentConfig({
  collections: {
    docs: defineCollection({
      type: 'page',
      source: {
        include: '**/*.md',
        exclude: ['3.components/**', '4.blocks/**'],
      },
      schema: z.object({
        title: z.string().optional(),
        description: z.string().optional(),
        order: z.number().optional(),
      }),
    }),

    components: defineCollection({
      type: 'page',
      source: '3.components/**/*.md',
      schema: z.object({
        title: z.string(),
        description: z.string(),
        name: z.string(),
        module: z.string(),
        group: z.string(),
        order: z.number().optional(),
        categories: z.array(z.string()).optional(),
        stories: z.array(z.string()).optional(),
      }),
    }),

    blocks: defineCollection({
      type: 'page',
      source: '4.blocks/**/*.md',
      schema: z.object({
        title: z.string(),
        description: z.string(),
        name: z.string(),
        module: z.string(),
        order: z.number().optional(),
        categories: z.array(z.string()).optional(),
        dependencies: z.array(z.string()).optional(),
      }),
    }),
  },
})
