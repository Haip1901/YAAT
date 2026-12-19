<script lang="ts">
  // Tiny line chart: values left to right, newest on the right. Scales to `max` (or the data).
  let {
    values,
    max,
    min = 0,
    color = 'var(--accent)',
    height = 44,
    points = 60,
  }: { values: number[]; max?: number; min?: number; color?: string; height?: number; points?: number } = $props();

  const W = 200;
  const path = $derived.by(() => {
    const v = values.slice(-points);
    if (v.length < 2) return { line: '', area: '' };
    const hi = max ?? Math.max(...v, min + 1);
    const lo = min;
    const span = Math.max(hi - lo, 1e-6);
    const step = W / (points - 1);
    const off = (points - v.length) * step;
    const pts = v.map((y, i) => [off + i * step, height - 2 - ((Math.min(Math.max(y, lo), hi) - lo) / span) * (height - 4)] as const);
    const line = pts.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join(' ');
    const area = `${line} L${pts[pts.length - 1][0].toFixed(1)} ${height} L${pts[0][0].toFixed(1)} ${height} Z`;
    return { line, area };
  });
</script>

<svg viewBox="0 0 {W} {height}" preserveAspectRatio="none" class="block w-full" style="height:{height}px" aria-hidden="true">
  <path d={path.area} fill={color} opacity="0.14" />
  <path d={path.line} fill="none" stroke={color} stroke-width="1.6" stroke-linejoin="round" vector-effect="non-scaling-stroke" />
</svg>
