import type { Config } from './types';

const clamp = (n: number) => Math.max(0, Math.min(255, Math.round(n)));

function parseColor(input: string): [number, number, number] | null {
  const hex = /^#([0-9a-f]{6})$/i.exec(input.trim());
  if (hex) {
    const n = parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  const rgb = /rgba?\(\s*(\d+)[ ,]+(\d+)[ ,]+(\d+)/.exec(input);
  return rgb ? [clamp(+rgb[1]), clamp(+rgb[2]), clamp(+rgb[3])] : null;
}

const toHex = ([r, g, b]: [number, number, number]) => '#' + [r, g, b].map((v) => clamp(v).toString(16).padStart(2, '0')).join('');

/** Reads the Windows accent colour through the CSS `AccentColor` system colour (WebView2 / Chromium 111+). */
export function systemAccent(): string | null {
  try {
    const el = document.createElement('div');
    el.style.color = 'AccentColor';
    document.body.appendChild(el);
    const c = getComputedStyle(el).color;
    el.remove();
    const rgb = parseColor(c);
    return rgb ? toHex(rgb) : null;
  } catch {
    return null;
  }
}

const luminance = ([r, g, b]: [number, number, number]) => (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;

/** CSS that recolours the app from one seed colour. `monet` also tints backgrounds like Material You. */
export function accentCss(seed: string, monet: boolean): string {
  const rgb = parseColor(seed);
  if (!rgb) return '';
  const s = toHex(rgb);
  const mix = (pct: number, base: string) => `color-mix(in oklab, ${s} ${pct}%, ${base})`;
  const light = `
    --accent: ${mix(88, '#000')};
    --accent-fg: #fff;
    --accent-soft: ${mix(16, '#fff')};
    ${monet ? `--bg: ${mix(7, '#f6f7f9')}; --surface: ${mix(3, '#fff')}; --surface-2: ${mix(11, '#f1f2f5')}; --border: ${mix(14, '#e1e4e9')};` : ''}`;
  const dark = `
    --accent: ${mix(72, '#fff')};
    --accent-fg: ${luminance(rgb) > 0.45 ? '#0a0a0a' : '#0a0a0a'};
    --accent-soft: ${mix(24, '#0e1116')};
    ${monet ? `--bg: ${mix(8, '#0d0f13')}; --surface: ${mix(10, '#14171d')}; --surface-2: ${mix(15, '#1b1f27')}; --border: ${mix(20, '#252a33')};` : ''}`;
  return `:root{${light}}
@media (prefers-color-scheme: dark){:root:not([data-theme='light']){${dark}}}
:root[data-theme='dark']{${dark}}`;
}

export function applyAccent(cfg: Pick<Config, 'accent' | 'monet'>) {
  let el = document.getElementById('accent-style') as HTMLStyleElement | null;
  if (!el) {
    el = document.createElement('style');
    el.id = 'accent-style';
    document.head.appendChild(el);
  }
  const seed = cfg.accent === 'system' ? systemAccent() : cfg.accent;
  el.textContent = seed ? accentCss(seed, cfg.monet) : '';
}

export const ACCENTS = ['#0b8f6a', '#2f6fed', '#7c4dff', '#d6336c', '#e8590c', '#f08c00', '#0c8599', '#495057'];
