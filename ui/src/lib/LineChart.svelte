<script module lang="ts">
  export interface Series {
    values: (number | null)[];
    color: string;
    label: string;
  }
</script>

<script lang="ts">
  // Line chart over session time (one point per second). Several series share one y axis.
  // Hover shows the values at that second.
  let {
    series,
    height = 130,
    min = 0,
    max,
    unit = '',
    digits = 0,
  }: { series: Series[]; height?: number; min?: number; max?: number; unit?: string; digits?: number } = $props();

  const W = 600;
  const n = $derived(Math.max(0, ...series.map((s) => s.values.length)));
  const hi = $derived.by(() => {
    if (max != null) return max;
    const all = series.flatMap((s) => s.values).filter((v): v is number => v != null);
    const top = all.length ? Math.max(...all) : 1;
    return Math.max(top * 1.1, min + 1);
  });
  const x = (i: number) => (n <= 1 ? 0 : (i / (n - 1)) * W);
  const y = (v: number) => height - 3 - ((Math.min(Math.max(v, min), hi) - min) / Math.max(hi - min, 1e-6)) * (height - 6);
  const paths = $derived(
    series.map((s) => {
      let d = '';
      let pen = false;
      s.values.forEach((v, i) => {
        if (v == null) {
          pen = false;
          return;
        }
        d += `${pen ? 'L' : 'M'}${x(i).toFixed(1)} ${y(v).toFixed(1)} `;
        pen = true;
      });
      return d;
    }),
  );
  const fmt = (v: number) => v.toFixed(digits);
  const mmss = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;

  let hover = $state<number | null>(null);
  function move(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement;
    const r = el.getBoundingClientRect();
    if (n < 1 || r.width <= 0) return;
    hover = Math.round(Math.min(Math.max((e.clientX - r.left) / r.width, 0), 1) * (n - 1));
  }
</script>

<div class="relative select-none" style="height:{height}px" onpointermove={move} onpointerleave={() => (hover = null)} role="img" aria-label={series.map((s) => s.label).join(', ')}>
  <svg viewBox="0 0 {W} {height}" preserveAspectRatio="none" class="absolute inset-0 h-full w-full" aria-hidden="true">
    {#each [0.25, 0.5, 0.75] as g (g)}
      <line x1="0" x2={W} y1={height * g} y2={height * g} stroke="var(--border)" stroke-width="1" vector-effect="non-scaling-stroke" />
    {/each}
    {#each paths as d, i (i)}
      <path {d} fill="none" stroke={series[i].color} stroke-width="1.6" stroke-linejoin="round" vector-effect="non-scaling-stroke" />
    {/each}
    {#if hover != null}
      <line x1={x(hover)} x2={x(hover)} y1="0" y2={height} stroke="var(--muted)" stroke-width="1" vector-effect="non-scaling-stroke" />
    {/if}
  </svg>
  <span class="pointer-events-none absolute left-1 top-0 text-[10px] text-muted">{fmt(hi)}{unit}</span>
  <span class="pointer-events-none absolute bottom-0 left-1 text-[10px] text-muted">{fmt(min)}</span>
  {#if n > 1}<span class="pointer-events-none absolute bottom-0 right-1 text-[10px] text-muted">{mmss(n - 1)}</span>{/if}
  {#if hover != null}
    <div
      class="pointer-events-none absolute top-1 z-10 rounded-md border border-border bg-surface px-2 py-1 text-[11px] shadow"
      style="{hover > n / 2 ? 'right' : 'left'}:{hover > n / 2 ? (1 - x(hover) / W) * 100 : (x(hover) / W) * 100}%"
    >
      <div class="text-muted">{mmss(hover)}</div>
      {#each series as s (s.label)}
        {@const v = s.values[hover]}
        {#if v != null}<div><span style="color:{s.color}">●</span> {s.label}: <b>{fmt(v)}{unit}</b></div>{/if}
      {/each}
    </div>
  {/if}
</div>
