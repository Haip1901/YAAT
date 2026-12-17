import { tr, locale } from './i18n.svelte';
import type { AppInfo, ClientApp, Safety } from './types';

const GENERIC = new Set([
  'app', 'apps', 'android', 'client', 'service', 'services', 'provider', 'providers',
  'overlay', 'core', 'main', 'mobile', 'phone', 'system', 'ui', 'common',
]);

/** Readable fallback when the device did not give us a label: "com.foo.bar_baz" -> "Bar baz". */
export function prettyName(pkg: string): string {
  const parts = pkg.split('.');
  let i = parts.length - 1;
  while (i > 1 && GENERIC.has(parts[i].toLowerCase())) i--;
  const word = parts[i].replace(/[_-]+/g, ' ').trim();
  return word.charAt(0).toUpperCase() + word.slice(1);
}

export function toClient(a: AppInfo): ClientApp {
  const name = a.label ?? prettyName(a.package);
  return {
    ...a,
    name,
    rev: 0,
    search: `${name} ${a.package} ${a.description ?? ''}`.toLowerCase(),
  };
}

export function fmtSize(n: number | null | undefined): string {
  if (n == null || n <= 0) return '';
  if (n >= 1e9) return `${(n / 1e9).toFixed(n >= 1e10 ? 0 : 1)} GB`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(n >= 1e8 ? 0 : 1)} MB`;
  return `${Math.max(1, Math.round(n / 1e3))} KB`;
}

export const SAFETY: Record<Safety, { label: string; short: string; desc: string; badge: string; rank: number }> = {
  safe: {
    label: 'Safe',
    short: 'Safe',
    desc: tr('Gỡ được, không ảnh hưởng hoạt động bình thường của máy.'),
    badge: 'bg-safe-soft text-safe',
    rank: 0,
  },
  advanced: {
    label: 'Advanced',
    short: 'Advanced',
    desc: tr('Có thể mất một vài tính năng. Chỉ gỡ khi hiểu rõ công dụng.'),
    badge: 'bg-advanced-soft text-advanced',
    rank: 1,
  },
  expert: {
    label: 'Expert',
    short: 'Expert',
    desc: tr('Dành cho người rành. Dễ gây lỗi chức năng nếu gỡ nhầm.'),
    badge: 'bg-expert-soft text-expert',
    rank: 2,
  },
  danger: {
    label: 'Danger',
    short: 'Danger',
    desc: tr('Có thể gây treo logo (bootloop) hoặc hỏng hệ thống.'),
    badge: 'bg-danger-soft text-danger',
    rank: 3,
  },
  unknown: {
    label: 'Unknown',
    short: 'Unknown',
    desc: tr('Chưa có trong danh sách UAD-ng nên không có đánh giá.'),
    badge: 'bg-unknown-soft text-unknown',
    rank: 4,
  },
};

export const SAFETY_ORDER: Safety[] = ['safe', 'advanced', 'expert', 'danger', 'unknown'];

export function fmtDate(unixSecs: number): string {
  return new Date(unixSecs * 1000).toLocaleString(locale(), {
    day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}

export function debounce<A extends unknown[]>(fn: (...a: A) => void, ms: number) {
  let t: ReturnType<typeof setTimeout> | undefined;
  return (...a: A) => {
    clearTimeout(t);
    t = setTimeout(() => fn(...a), ms);
  };
}
