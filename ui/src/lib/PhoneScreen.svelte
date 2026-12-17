<script lang="ts">
  // A phone with a black screen and a caption, like the "recovery mode" picture shown for iPhones.
  let { label, sub = '', accent = '#4fe8b8' }: { label: string; sub?: string; accent?: string } = $props();
</script>

<svg viewBox="0 0 120 220" class="h-[190px] w-auto shrink-0" role="img" aria-label={label}>
  <rect x="6" y="4" width="108" height="212" rx="20" fill="#1b2e3f" stroke="#35506a" stroke-width="3" />
  <rect x="13" y="11" width="94" height="198" rx="14" fill="#05080c" />
  <rect x="46" y="16" width="28" height="6" rx="3" fill="#1b2e3f" />
  <g fill="none" stroke={accent} stroke-width="3.5" stroke-linecap="round" stroke-linejoin="round" opacity=".95">
    <path d="M60 70 v26" />
    <path d="M48 84 l12 -14 l12 14" />
    <rect x="40" y="100" width="40" height="30" rx="6" />
    <path d="M50 114 l6 5 l-6 5" />
    <path d="M62 124 h8" />
  </g>
  <text x="60" y="158" text-anchor="middle" font-size="13.5" font-weight="700" letter-spacing="1.6" fill="#fff" font-family="ui-sans-serif, system-ui, sans-serif">{label}</text>
  {#if sub}<text x="60" y="174" text-anchor="middle" font-size="8" fill="#8da2b5" font-family="ui-sans-serif, system-ui, sans-serif">{sub}</text>{/if}
</svg>
