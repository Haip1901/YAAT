<script lang="ts">
  let { label, hint = '', checked = $bindable(false), disabled = false }: { label: string; hint?: string; checked?: boolean; disabled?: boolean } = $props();
</script>

<label class="relative flex cursor-pointer items-center justify-between gap-3 rounded-lg px-1 py-1.5 {disabled ? 'opacity-50' : ''}" title={hint}>
  <span class="min-w-0">
    <span class="text-[13px] font-medium">{label}</span>
    {#if hint}<span class="block truncate text-[12px] text-muted">{hint}</span>{/if}
  </span>
  <input type="checkbox" class="peer sr-only" bind:checked {disabled} />
  <span class="relative h-5 w-9 shrink-0 rounded-full bg-border transition-colors peer-checked:bg-accent peer-focus-visible:ring-2 peer-focus-visible:ring-accent after:absolute after:left-0.5 after:top-0.5 after:h-4 after:w-4 after:rounded-full after:bg-white after:transition-transform peer-checked:after:translate-x-4"></span>
</label>
