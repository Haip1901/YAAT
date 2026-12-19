<script lang="ts">
  let fwHidden = $state(false);
  import { tr, i18n } from './lib/i18n.svelte';
  import { onMount } from 'svelte';
  import { app } from './lib/store.svelte';
  import type { Page } from './lib/types';
  import Icon from './lib/Icon.svelte';
  import Device from './pages/Device.svelte';
  import Apps from './pages/Apps.svelte';
  import Ads from './pages/Ads.svelte';
  import Screen from './pages/Screen.svelte';
  import Wifi from './pages/Wifi.svelte';
  import Backups from './pages/Backups.svelte';
  import Perf from './pages/Perf.svelte';
  import Settings from './pages/Settings.svelte';

  const NAV: { id: Page; label: string; icon: 'apps' | 'wifi' | 'archive' | 'settings' | 'shield' | 'monitor' | 'phone' | 'chip' }[] = $derived([
    { id: 'device', label: tr('Thông tin thiết bị'), icon: 'phone' },
    { id: 'apps', label: tr('Quản lý ứng dụng'), icon: 'apps' },
    { id: 'perf', label: tr('Giám sát phần cứng'), icon: 'chip' },
    { id: 'ads', label: tr('Xoá quảng cáo'), icon: 'shield' },
    { id: 'screen', label: tr('Phản chiếu'), icon: 'monitor' },
    { id: 'wifi', label: 'Wi-Fi ADB', icon: 'wifi' },
    { id: 'backups', label: 'Backup', icon: 'archive' },
    { id: 'settings', label: tr('Cài đặt'), icon: 'settings' },
  ]);
  // Settings is pinned to the bottom of the sidebar.
  const MAIN_NAV = $derived(NAV.filter((n) => n.id !== 'settings'));
  const SETTINGS_NAV = $derived(NAV.find((n) => n.id === 'settings')!);

  onMount(() => {
    app.init();
  });

  const unauthorized = $derived(app.devices.filter((d) => d.state === 'unauthorized'));
</script>

{#key i18n.lang}
<div class="flex h-full">
  <nav class="flex w-[212px] shrink-0 flex-col gap-1 border-r border-border bg-surface px-3 py-4 shadow-[4px_0_14px_-8px_rgba(0,0,0,0.35)] relative z-20">
    <div class="mb-4 flex items-center gap-2 px-2 text-[15px] font-semibold">
      <img src="/icon.svg" alt="" class="h-8 w-8" draggable="false" />YAAT
    </div>
    {#each MAIN_NAV as n (n.id)}
      <button
        class="flex items-center gap-2.5 rounded-lg px-3 py-2 text-left font-medium transition-colors {app.page === n.id ? 'nav-item-active text-accent' : 'text-muted hover:bg-surface-2 hover:text-text'}"
        onclick={() => (app.page = n.id)}
      >
        <Icon name={n.icon} />{n.label}
      </button>
    {/each}
    <div class="mt-auto"></div>
    <button
      class="flex items-center gap-2.5 rounded-lg px-3 py-2 text-left font-medium transition-colors {app.page === SETTINGS_NAV.id ? 'nav-item-active text-accent' : 'text-muted hover:bg-surface-2 hover:text-text'}"
      onclick={() => (app.page = SETTINGS_NAV.id)}
    >
      <Icon name={SETTINGS_NAV.icon} />{SETTINGS_NAV.label}
    </button>
    <div class="mt-1 flex items-center justify-between px-2 text-[11px] text-muted"><span>{tr('UAD-ng: {uadCount} gói', { uadCount: app.uadCount })}</span><span class="font-mono">v{app.version}</span></div>
  </nav>

  <main class="flex min-w-0 flex-1 flex-col">
    <header class="flex items-center gap-3 border-b border-border bg-surface px-5 py-2.5 bar-raised relative z-10">
      <h1 class="text-[15px] font-semibold">{NAV.find((n) => n.id === app.page)?.label}</h1>
      <span class="flex-1"></span>
      <Icon name="phone" size={16} />
      {#if app.readyDevices.length}
        <select class="input max-w-64" value={app.serial ?? ''} onchange={(e) => app.selectDevice(e.currentTarget.value)} aria-label={tr('Thiết bị')}>
          {#each app.readyDevices as d (d.serial)}
            <option value={d.serial}>{d.transport === 'wifi' ? '📶' : '🔌'} {d.model?.replace(/_/g, ' ') ?? d.serial}</option>
          {/each}
        </select>
      {:else}
        <span class="text-[13px] text-muted">{tr('Chưa có thiết bị')}</span>
      {/if}
      <button class="btn btn-ghost !px-2" onclick={() => app.refreshDevices()} aria-label={tr('Làm mới thiết bị')}><Icon name="refresh" size={16} /></button>
    </header>

    {#if app.update?.available && !app.updateHidden}
      <div class="flex items-center gap-3 bg-accent-soft px-5 py-2 text-[13px] text-accent">
        <Icon name="refresh" size={16} /><span class="flex-1">{tr('Có bản YAAT mới: v{latest} (đang dùng v{current}).', { latest: app.update.latest ?? '', current: app.update.current })}</span>
        <button class="btn btn-ghost" onclick={() => (app.updateHidden = true)}>{tr('Để sau')}</button>
        <button class="btn btn-primary" disabled={app.updateBusy} onclick={() => app.installUpdate()}>{app.updateBusy ? tr('Đang tải…') : app.update.assetUrl ? tr('Cập nhật ngay') : tr('Mở trang tải')}</button>
      </div>
    {/if}
    {#if app.firewall?.supported && !app.firewall.ok && !fwHidden}
      <div class="flex items-center gap-3 bg-expert-soft px-5 py-2 text-[13px] text-expert">
        <Icon name="shield" size={16} /><span class="flex-1">{tr('Tường lửa Windows đang chặn app hoặc adb, nên ghép nối Wi-Fi/QR có thể treo. Bấm sửa (hiện 1 lần hỏi quyền quản trị).')}</span>
        <button class="btn btn-ghost" onclick={() => (fwHidden = true)}>{tr('Để sau')}</button>
        <button class="btn btn-primary" disabled={app.firewallBusy} onclick={() => app.fixFirewall()}>{app.firewallBusy ? tr('Đang sửa…') : tr('Sửa tường lửa')}</button>
      </div>
    {/if}
    {#if app.adb && !app.adb.ok}
      <div class="flex items-center gap-3 bg-danger-soft px-5 py-2 text-[13px] text-danger">
        <Icon name="alert" size={16} /><span class="flex-1">{app.adb.error}</span>
        <button class="btn" onclick={() => (app.page = 'settings')}>{tr('Mở Cài đặt')}</button>
      </div>
    {:else if app.adb?.tooOld}
      <div class="flex items-center gap-3 bg-expert-soft px-5 py-2 text-[13px] text-expert">
        <Icon name="alert" size={16} /><span class="flex-1">{tr('adb quá cũ ({version}), không hỗ trợ ghép nối Wi-Fi. Tải platform-tools mới và chỉ đường dẫn trong Cài đặt.', { version: app.adb.version ?? '' })}</span>
        <button class="btn" onclick={() => (app.page = 'settings')}>{tr('Mở Cài đặt')}</button>
      </div>
    {:else if unauthorized.length}
      <div class="flex items-center gap-2 bg-expert-soft px-5 py-2 text-[13px] text-expert">
        <Icon name="alert" size={16} />{tr('Hãy chấp nhận hộp thoại “Cho phép gỡ lỗi USB” trên điện thoại (')}{unauthorized.map((d) => d.serial).join(', ')}).
      </div>
    {/if}

    <div class="min-h-0 flex-1">
      {#if app.page === 'apps'}<Apps />
      {:else if app.page === 'device'}<Device />
      {:else if app.page === 'screen'}<Screen />
      {:else if app.page === 'ads'}<Ads />
      {:else if app.page === 'wifi'}<Wifi />
      {:else if app.page === 'backups'}<Backups />
      {:else if app.page === 'perf'}<Perf />
      {:else}<Settings />{/if}
    </div>
  </main>
</div>
{/key}

<div class="pointer-events-none fixed top-14 right-4 z-50 flex w-80 flex-col gap-2">
  {#each app.toasts as t (t.id)}
    <div
      class="pointer-events-auto flex items-start gap-2 card px-3 py-2.5 text-[13px] shadow-lg {t.kind === 'error' ? 'text-danger' : t.kind === 'ok' ? 'text-safe' : 'text-text'}"
      role="status"
    >
      <span class="selectable flex-1 break-words">{t.text}</span>
      <button class="text-muted" onclick={() => app.dismiss(t.id)} aria-label={tr('Đóng')}><Icon name="x" size={14} /></button>
    </div>
  {/each}
</div>
