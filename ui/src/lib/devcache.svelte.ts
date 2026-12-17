// What was read from each connected phone, kept for as long as the phone stays plugged in.
// Pages read once when a device shows up and only again when the user presses Refresh.
import type { FastbootInfo, PhoneInfo, SamsungAt } from './types';

export const cache = $state({
  phone: {} as Record<string, { info: PhoneInfo | null; shot: string }>,
  fb: {} as Record<string, FastbootInfo>,
  fbErr: {} as Record<string, string>,
  at: {} as Record<string, SamsungAt | string>,
});

/** Forget everything about devices that are no longer connected. */
export function pruneCache(keep: { adb: string[]; fastboot?: string[]; ports?: string[] }) {
  for (const k of Object.keys(cache.phone)) if (!keep.adb.includes(k)) delete cache.phone[k];
  if (keep.fastboot) {
    for (const k of Object.keys(cache.fb)) if (!keep.fastboot.includes(k)) delete cache.fb[k];
    for (const k of Object.keys(cache.fbErr)) if (!keep.fastboot.includes(k)) delete cache.fbErr[k];
  }
  if (keep.ports) for (const k of Object.keys(cache.at)) if (!keep.ports.includes(k)) delete cache.at[k];
}

export function clearCache() {
  for (const k of Object.keys(cache.phone)) delete cache.phone[k];
  for (const k of Object.keys(cache.fb)) delete cache.fb[k];
  for (const k of Object.keys(cache.fbErr)) delete cache.fbErr[k];
  for (const k of Object.keys(cache.at)) delete cache.at[k];
}
