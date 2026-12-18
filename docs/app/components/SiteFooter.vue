<template>
  <footer class="border-t border-border py-8">
    <div class="mx-auto flex w-full max-w-[1440px] flex-col items-center justify-between gap-4 px-4 text-xs text-muted-foreground sm:flex-row sm:px-6 lg:px-8">
      <p>
        Built with Rust, wgpu, and Tailwind-style utilities. Dual-licensed under
        <a
          href="https://github.com/kintex-org/rust-ui/blob/main/LICENSE-MIT"
          target="_blank"
          rel="noopener noreferrer"
          class="font-medium underline underline-offset-4 hover:text-foreground"
        >MIT</a>
        or
        <a
          href="https://github.com/kintex-org/rust-ui/blob/main/LICENSE-APACHE"
          target="_blank"
          rel="noopener noreferrer"
          class="font-medium underline underline-offset-4 hover:text-foreground"
        >Apache-2.0</a>.
      </p>
      <div class="flex items-center gap-4">
        <NuxtLink to="/reference/error-codes" class="hover:text-foreground">Error Codes</NuxtLink>
        <NuxtLink to="/reference/releasing" class="hover:text-foreground">Releases</NuxtLink>
        <a
          href="https://github.com/kintex-org/rust-ui"
          target="_blank"
          rel="noopener noreferrer"
          class="hover:text-foreground"
        >GitHub</a>
      </div>
    </div>
  </footer>
</template>
