<script lang="ts">
  // Ring gauge, 0..100.
  let { value, label, sub = '', color = 'var(--accent)', size = 84 }: { value: number | null; label: string; sub?: string; color?: string; size?: number } = $props();
  const R = 15.9155;
  const dash = $derived(value == null ? 0 : Math.min(Math.max(value, 0), 100));
</script>

<div class="relative shrink-0" style="width:{size}px;height:{size}px">
  <svg viewBox="0 0 36 36" class="-rotate-90">
    <circle cx="18" cy="18" r={R} fill="none" stroke="var(--surface-2)" stroke-width="3.4" />
    <circle cx="18" cy="18" r={R} fill="none" stroke={color} stroke-width="3.4" stroke-linecap="round" stroke-dasharray="{dash} {100 - dash}" style="transition: stroke-dasharray 0.4s ease" />
  </svg>
  <div class="absolute inset-0 flex flex-col items-center justify-center leading-tight">
    <span class="text-[15px] font-semibold">{value == null ? '—' : Math.round(value) + '%'}</span>
    <span class="text-[10px] text-muted">{label}</span>
    {#if sub}<span class="text-[10px] text-muted">{sub}</span>{/if}
  </div>
</div>
