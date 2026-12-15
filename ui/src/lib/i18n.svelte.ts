import { EN } from './en';

/** Language preference. `auto` follows the OS/browser language (Vietnamese or English). */
class I18n {
  pref = $state<'auto' | 'vi' | 'en'>('auto');

  get lang(): 'vi' | 'en' {
    if (this.pref !== 'auto') return this.pref;
    const nav = typeof navigator !== 'undefined' ? navigator.language.toLowerCase() : 'en';
    return nav.startsWith('vi') ? 'vi' : 'en';
  }
}

export const i18n = new I18n();
export const locale = () => (i18n.lang === 'vi' ? 'vi-VN' : 'en-US');

const esc = (s: string) => s.replace(/[.*+?^$()|[\]\\]/g, '\\$&');

// Keys with placeholders also act as patterns, so backend messages such as
// "Không hỏi được Google: {e}" translate even though the placeholder is already filled in.
const PATTERNS: { re: RegExp; names: string[]; en: string }[] = Object.entries(EN)
  .filter(([k]) => /\{[^}]*\}/.test(k))
  .map(([k, en]) => ({
    re: new RegExp('^' + esc(k).replace(/\{[^}]*\}/g, '(.+?)') + '$', 's'),
    names: [...k.matchAll(/\{([^}]*)\}/g)].map((m) => m[1]),
    en,
  }));

function viaPattern(s: string): string | null {
  for (const p of PATTERNS) {
    const m = p.re.exec(s);
    if (!m) continue;
    let pos = 0;
    return p.en.replace(/\{([^}]*)\}/g, (_, name: string) => {
      if (name === '') return m[++pos] ?? '';
      const i = p.names.indexOf(name);
      return i >= 0 ? (m[i + 1] ?? '') : `{${name}}`;
    });
  }
  return null;
}

/** Translate a Vietnamese source string (the key). Reads `i18n.lang`, so templates update reactively. */
export function tr(vi: string, params?: Record<string, string | number>): string {
  let s = vi;
  if (i18n.lang === 'en') s = EN[vi] ?? (params ? null : viaPattern(vi)) ?? vi;
  return params ? s.replace(/\{(\w+)\}/g, (_, k: string) => String(params[k] ?? `{${k}}`)) : s;
}
