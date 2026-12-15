<script lang="ts" generics="T">
  import type { Snippet } from 'svelte';

  let {
    items,
    rowHeight,
    row,
    key,
    overscan = 8,
    class: cls = '',
  }: {
    items: T[];
    rowHeight: number;
    row: Snippet<[T, number]>;
    key: (item: T) => string;
    overscan?: number;
    class?: string;
  } = $props();

  let el: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let height = $state(0);

  const total = $derived(items.length * rowHeight);
  const start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - overscan));
  const end = $derived(Math.min(items.length, Math.ceil((scrollTop + height) / rowHeight) + overscan));
  const visible = $derived(items.slice(start, end));

  // Keep the scroll position valid when the list shrinks (filtering).
  $effect(() => {
    const max = Math.max(0, total - height);
    if (el && el.scrollTop > max) el.scrollTop = max;
  });

  export function scrollToTop() {
    if (el) el.scrollTop = 0;
  }
</script>

<div bind:this={el} bind:clientHeight={height} class="overflow-y-auto {cls}" onscroll={() => (scrollTop = el!.scrollTop)}>
  <div style="height:{total}px;position:relative">
    <div style="position:absolute;top:0;left:0;right:0;transform:translateY({start * rowHeight}px)">
      {#each visible as item, i (key(item))}
        {@render row(item, start + i)}
      {/each}
    </div>
  </div>
</div>
