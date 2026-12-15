<script lang="ts">
  import { iconUrl } from './api';
  import type { ClientApp } from './types';

  let { app, size = 40 }: { app: ClientApp; size?: number } = $props();
  let failed = $state(false);

  $effect(() => {
    app.rev;
    failed = false;
  });

  const hue = $derived([...app.package].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7));
  const letter = $derived((app.name.match(/[\p{L}\p{N}]/u)?.[0] ?? '?').toUpperCase());
</script>

{#if app.hasIcon && !failed}
  <img
    src={iconUrl(app.package, app.rev)}
    alt=""
    width={size}
    height={size}
    decoding="async"
    class="shrink-0 rounded-[22%]"
    style="width:{size}px;height:{size}px"
    onerror={() => (failed = true)}
  />
{:else}
  <div
    class="flex shrink-0 items-center justify-center rounded-[22%] font-semibold text-white"
    style="width:{size}px;height:{size}px;background:hsl({hue} 42% 40%);font-size:{size * 0.42}px"
    aria-hidden="true"
  >
    {letter}
  </div>
{/if}
