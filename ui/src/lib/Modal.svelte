<script lang="ts">
  import { tr } from './i18n.svelte';
  import type { Snippet } from 'svelte';

  let {
    open,
    title,
    onclose,
    children,
    footer,
    width = 460,
  }: {
    open: boolean;
    title: string;
    onclose: () => void;
    children: Snippet;
    footer?: Snippet;
    width?: number;
  } = $props();
</script>

<svelte:window onkeydown={(e) => open && e.key === 'Escape' && onclose()} />

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="fixed inset-0 z-40 flex items-center justify-center bg-black/50 p-6" onclick={onclose}>
    <div
      class="card card-modal flex max-h-full w-full flex-col"
      style="max-width:{width}px"
      role="dialog"
      aria-modal="true"
      aria-label={title}
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      <div class="flex items-center justify-between border-b border-border px-5 py-3.5">
        <h2 class="text-[15px] font-semibold">{title}</h2>
        <button class="btn btn-ghost !h-7 !px-1.5" onclick={onclose} aria-label={tr('Đóng')}>✕</button>
      </div>
      <div class="selectable min-h-0 flex-1 overflow-y-auto px-5 py-4">{@render children()}</div>
      {#if footer}
        <div class="flex justify-end gap-2 border-t border-border px-5 py-3">{@render footer()}</div>
      {/if}
    </div>
  </div>
{/if}
