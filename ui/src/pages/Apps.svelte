<script lang="ts">
  import { tr } from '../lib/i18n.svelte';
  import { onMount, untrack } from 'svelte';
  import { app } from '../lib/store.svelte';
  import { api, on, errText } from '../lib/api';
  import { SAFETY, SAFETY_ORDER, debounce, toClient } from '../lib/utils';
  import type { Action, ActionResult, ClientApp, IconReady, Safety } from '../lib/types';
  import Icon from '../lib/Icon.svelte';
  import AppIcon from '../lib/AppIcon.svelte';
  import VirtualList from '../lib/VirtualList.svelte';
  import Modal from '../lib/Modal.svelte';
  import { PRESETS, matchesPreset, type Preset } from '../lib/presets';

  type Tab = 'all' | 'user' | 'system' | 'disabled' | 'removed';
  const TABS: { id: Tab; label: string }[] = [
    { id: 'all', label: tr('Tất cả') },
    { id: 'user', label: 'User' },
    { id: 'system', label: 'System' },
    { id: 'disabled', label: tr('Đã tắt') },
    { id: 'removed', label: tr('Đã gỡ') },
  ];
  const ACTIONS: Record<Action, { label: string; icon: 'trash' | 'power' | 'play' | 'undo'; past: string }> = {
    uninstall: { label: tr('Gỡ'), icon: 'trash', past: tr('đã gỡ') },
    disable: { label: tr('Tắt'), icon: 'power', past: tr('đã tắt') },
    enable: { label: tr('Bật'), icon: 'play', past: tr('đã bật') },
    restore: { label: tr('Khôi phục'), icon: 'undo', past: tr('đã khôi phục') },
  };
  const eligible = (a: ClientApp, act: Action) =>
    act === 'uninstall' ? a.state !== 'uninstalled'
    : act === 'disable' ? a.state === 'enabled'
    : act === 'enable' ? a.state === 'disabled'
    : a.state === 'uninstalled';

  let apps = $state.raw<ClientApp[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let query = $state('');
  let q = $state('');
  let tab = $state<Tab>('all');
  let safety = $state<Set<Safety>>(new Set());
  let sort = $state<'name' | 'safety' | 'package'>('name');
  let selected = $state<Set<string>>(new Set());
  let lastClicked = $state<number | null>(null);
  let detailPkg = $state<string | null>(null);
  let iconProgress = $state<{ done: number; total: number } | null>(null);

  let pending = $state<{ action: Action; pkgs: ClientApp[] } | null>(null);
  let ack = $state(false);
  let running = $state<{ done: number; total: number } | null>(null);
  let failures = $state<ActionResult[] | null>(null);

  const setQ = debounce((v: string) => (q = v), 120);
  $effect(() => setQ(query));

  const matchTab = (a: ClientApp, t: Tab) =>
    // Removed apps live only in their own tab so the other lists stay clean.
    t === 'removed' ? a.state === 'uninstalled'
    : a.state === 'uninstalled' ? false
    : t === 'all' ? true
    : t === 'user' ? a.kind === 'user'
    : t === 'system' ? a.kind === 'system'
    : a.state === 'disabled';

  const counts = $derived.by(() => {
    const c: Record<Tab, number> = { all: 0, user: 0, system: 0, disabled: 0, removed: 0 };
    for (const a of apps) {
      if (a.state === 'uninstalled') {
        c.removed++;
        continue;
      }
      c.all++;
      if (a.kind === 'user') c.user++;
      else c.system++;
      if (a.state === 'disabled') c.disabled++;
    }
    return c;
  });

  const filtered = $derived.by(() => {
    const ql = q.trim().toLowerCase();
    const r = apps.filter(
      (a) => matchTab(a, tab) && (safety.size === 0 || safety.has(a.safety)) && (!ql || a.search.includes(ql)),
    );
    const byName = (x: ClientApp, y: ClientApp) => x.name.localeCompare(y.name, 'vi', { sensitivity: 'base' });
    if (sort === 'name') r.sort(byName);
    else if (sort === 'package') r.sort((x, y) => x.package.localeCompare(y.package));
    else r.sort((x, y) => SAFETY[x.safety].rank - SAFETY[y.safety].rank || byName(x, y));
    return r;
  });

  // Per-brand "remove what you never use": installed apps from the preset, minus anything UAD rates Expert/Danger.
  const presetApps = (p: Preset) =>
    apps.filter((a) => a.state !== 'uninstalled' && a.safety !== 'expert' && a.safety !== 'danger' && matchesPreset(p, a.package));
  const presetCounts = $derived(Object.fromEntries(PRESETS.map((p) => [p.id, presetApps(p).length])));
  const runPreset = (p: Preset) => request('uninstall', presetApps(p));

  const detail = $derived(apps.find((a) => a.package === detailPkg) ?? null);
  const selApps = $derived(apps.filter((a) => selected.has(a.package)));
  const allFilteredSelected = $derived(filtered.length > 0 && filtered.every((a) => selected.has(a.package)));

  async function load() {
    const serial = app.serial;
    if (!serial) {
      apps = [];
      return;
    }
    loading = true;
    error = null;
    try {
      const list = await api.listApps(serial);
      if (serial !== app.serial) return; // device switched while loading
      apps = list.map(toClient);
      selected = new Set();
      detailPkg = null;
      api.fetchIcons(serial).catch(() => {});
    } catch (e) {
      error = errText(e);
      apps = [];
    } finally {
      loading = false;
    }
  }

  // Reload whenever the selected device changes.
  $effect(() => {
    app.serial;
    untrack(load);
  });

  onMount(() => {
    const offs: Promise<() => void>[] = [
      on<IconReady[]>('icons:ready', (batch) => {
        const m = new Map(batch.map((b) => [b.package, b]));
        apps = apps.map((a) => {
          const b = m.get(a.package);
          if (!b) return a;
          return toClientPatch(a, b);
        });
      }),
      on<{ done: number; total: number }>('icons:progress', (p) => (iconProgress = p)),
      on('icons:done', () => (iconProgress = null)),
      on<string>('icons:error', (m) => app.toast('error', tr('Lấy icon lỗi: {m}', { m }))),
    ];
    return () => offs.forEach((p) => p.then((f) => f()));
  });

  function toClientPatch(a: ClientApp, b: IconReady): ClientApp {
    const name = b.label ?? a.name;
    return {
      ...a,
      label: b.label ?? a.label,
      hasIcon: b.hasIcon,
      name,
      rev: a.rev + 1,
      search: `${name} ${a.package} ${a.description ?? ''}`.toLowerCase(),
    };
  }

  function toggleSafety(s: Safety) {
    const n = new Set(safety);
    n.has(s) ? n.delete(s) : n.add(s);
    safety = n;
  }

  function toggleRow(a: ClientApp, index: number, shift: boolean) {
    const n = new Set(selected);
    if (shift && lastClicked !== null) {
      const [lo, hi] = [Math.min(lastClicked, index), Math.max(lastClicked, index)];
      for (const x of filtered.slice(lo, hi + 1)) n.add(x.package);
    } else {
      n.has(a.package) ? n.delete(a.package) : n.add(a.package);
    }
    lastClicked = index;
    selected = n;
  }

  function toggleAll() {
    selected = allFilteredSelected ? new Set() : new Set(filtered.map((a) => a.package));
  }

  function request(action: Action, list: ClientApp[]) {
    const pkgs = list.filter((a) => eligible(a, action));
    if (pkgs.length === 0) return;
    ack = false;
    pending = { action, pkgs };
  }

  const dangerCount = $derived(pending ? pending.pkgs.filter((a) => a.safety === 'danger').length : 0);
  const expertCount = $derived(pending ? pending.pkgs.filter((a) => a.safety === 'expert').length : 0);
  const needsAck = $derived(
    !!pending && (pending.action === 'uninstall' || pending.action === 'disable') && dangerCount > 0,
  );

  async function confirm() {
    if (!pending || !app.serial) return;
    const { action, pkgs } = pending;
    const serial = app.serial;
    pending = null;
    running = { done: 0, total: pkgs.length };
    const off = await on<{ done: number; total: number }>('action:progress', (p) => (running = p));
    try {
      const out = await api.applyAction(serial, pkgs.map((p) => p.package), action);
      const ok = out.results.filter((r) => r.ok).length;
      const bad = out.results.filter((r) => !r.ok);
      app.toast(bad.length ? 'error' : 'ok', tr('{ok}/{length} ứng dụng {past}', { ok, length: out.results.length, past: ACTIONS[action].past }));
      if (out.backup) app.toast('info', tr('Đã tự động sao lưu trước khi thay đổi'));
      if (bad.length) failures = bad;
      await load();
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      off();
      running = null;
    }
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      app.toast('ok', tr('Đã sao chép'));
    } catch {
      /* clipboard may be unavailable */
    }
  }

  const stateLabel = { enabled: tr('Đang bật'), disabled: tr('Đã tắt'), uninstalled: tr('Đã gỡ') } as const;
</script>

{#if !app.serial}
  <div class="flex h-full flex-col items-center justify-center gap-3 text-center text-muted">
    <Icon name="phone" size={40} />
    <p class="text-base font-medium text-text">{tr('Chưa có thiết bị nào')}</p>
    <p class="max-w-sm">{tr('Cắm cáp USB và bật “Gỡ lỗi USB”, hoặc kết nối không dây ở mục Wi-Fi ADB.')}</p>
    <button class="btn btn-primary mt-1" onclick={() => (app.page = 'wifi')}><Icon name="wifi" size={16} />{tr('Kết nối Wi-Fi')}</button>
  </div>
{:else}
  <div class="flex h-full min-h-0">
    <div class="flex min-w-0 flex-1 flex-col">
      <!-- toolbar -->
      <div class="flex flex-wrap items-center gap-2 px-5 pt-4 pb-2">
        <div class="relative min-w-56 flex-1">
          <span class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-muted"><Icon name="search" size={15} /></span>
          <input class="input w-full !pl-8" placeholder={tr('Tìm theo tên, tên gói, mô tả…')} bind:value={query} />
        </div>
        <select class="input" bind:value={sort} aria-label={tr('Sắp xếp')}>
          <option value="name">{tr('Sắp xếp: Tên')}</option>
          <option value="package">{tr('Sắp xếp: Tên gói')}</option>
          <option value="safety">{tr('Sắp xếp: Độ an toàn')}</option>
        </select>
        <button class="btn" onclick={load} disabled={loading} title={tr('Tải lại danh sách')}><Icon name="refresh" size={15} />{tr('Tải lại')}</button>
      </div>
      <div class="flex flex-wrap items-center justify-between gap-2 px-5 pb-3">
        <div class="flex rounded-lg border border-border bg-surface p-0.5">
          {#each TABS as t (t.id)}
            <button
              class="rounded-md px-3 py-1 text-[13px] font-medium transition-colors {tab === t.id ? 'bg-accent-soft text-accent' : 'text-muted hover:text-text'}"
              onclick={() => (tab = t.id)}
            >
              {t.label} <span class="opacity-70">{counts[t.id]}</span>
            </button>
          {/each}
        </div>
        <div class="flex flex-wrap gap-1.5">
          {#each SAFETY_ORDER as s (s)}
            <button
              class="badge border transition-opacity {SAFETY[s].badge} {safety.has(s) ? 'border-current' : safety.size ? 'border-transparent opacity-45' : 'border-transparent'}"
              onclick={() => toggleSafety(s)}
              title={SAFETY[s].desc}
            >
              {SAFETY[s].label}
            </button>
          {/each}
        </div>
      </div>

      <div class="flex flex-wrap items-center gap-1.5 px-5 pb-3 text-[13px]">
        <span class="text-muted">{tr('Gỡ rác nhanh:')}</span>
        {#each PRESETS as p (p.id)}
          <button class="btn !py-1" disabled={!presetCounts[p.id] || !!running} title={p.desc} onclick={() => runPreset(p)}>
            {p.label} <span class="opacity-70">{presetCounts[p.id]}</span>
          </button>
        {/each}
        <span class="text-xs text-muted">{tr('Chỉ liệt kê app rác ít ai dùng, bạn xem lại danh sách rồi mới xác nhận.')}</span>
      </div>

      <!-- header row -->
      <div class="mx-5 flex items-center gap-3 rounded-t-xl border border-b-0 border-border bg-surface-2 px-3 py-2 text-xs font-medium text-muted">
        <input type="checkbox" checked={allFilteredSelected} onchange={toggleAll} aria-label={tr('Chọn tất cả')} />
        <span class="flex-1">{filtered.length} {tr('ứng dụng')}{selected.size ? tr(' · đã chọn {size}', { size: selected.size }) : ''}</span>
        {#if iconProgress}
          <span>{tr('Đang tải icon {done}/{total}…', { done: iconProgress.done, total: iconProgress.total })}</span>
        {:else if app.adb && !app.adb.helperAvailable}
          <span title={tr('Chưa có helper.dex – xem helper/README.md')}>{tr('Icon: chế độ chữ cái')}</span>
        {/if}
      </div>

      <!-- list -->
      <div class="mx-5 mb-3 min-h-0 flex-1 overflow-hidden rounded-b-xl border border-border bg-surface">
        {#if loading && apps.length === 0}
          <div class="flex h-full items-center justify-center text-muted">{tr('Đang đọc danh sách ứng dụng…')}</div>
        {:else if error}
          <div class="flex h-full flex-col items-center justify-center gap-3 p-6 text-center">
            <p class="selectable max-w-md text-danger">{error}</p>
            <button class="btn" onclick={load}>{tr('Thử lại')}</button>
          </div>
        {:else if filtered.length === 0}
          <div class="flex h-full items-center justify-center text-muted">{tr('Không có ứng dụng phù hợp')}</div>
        {:else}
          <VirtualList class="h-full" items={filtered} rowHeight={58} key={(a) => a.package}>
            {#snippet row(a: ClientApp, i: number)}
              <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
              <div
                class="flex h-[58px] cursor-pointer items-center gap-3 border-b border-border px-3 transition-colors hover:bg-surface-2 {detailPkg === a.package ? 'bg-accent-soft/60' : ''} {a.state === 'uninstalled' ? 'opacity-60' : ''}"
                onclick={() => (detailPkg = a.package)}
              >
                <input
                  type="checkbox"
                  checked={selected.has(a.package)}
                  onclick={(e) => {
                    e.stopPropagation();
                    toggleRow(a, i, e.shiftKey);
                  }}
                  aria-label={tr('Chọn {name}', { name: a.name })}
                />
                <AppIcon app={a} size={38} />
                <div class="min-w-0 flex-1">
                  <div class="truncate font-medium">{a.name}</div>
                  <div class="truncate font-mono text-xs text-muted">{a.package}</div>
                </div>
                {#if a.state !== 'enabled'}
                  <span class="badge bg-unknown-soft text-unknown">{stateLabel[a.state]}</span>
                {/if}
                {#if a.kind === 'system'}<span class="badge hidden bg-surface-2 text-muted lg:inline-flex">System</span>{/if}
                <span class="badge w-[76px] justify-center {SAFETY[a.safety].badge}">{SAFETY[a.safety].short}</span>
              </div>
            {/snippet}
          </VirtualList>
        {/if}
      </div>

      <!-- selection bar -->
      {#if selected.size > 0}
        <div class="mx-5 mb-4 flex flex-wrap items-center gap-2 rounded-xl border border-border bg-surface px-4 py-2.5">
          <span class="font-medium">{tr('Đã chọn {size}', { size: selected.size })}</span>
          <button class="btn btn-ghost text-muted" onclick={() => (selected = new Set())}>{tr('Bỏ chọn')}</button>
          <span class="flex-1"></span>
          {#each ['enable', 'disable', 'restore', 'uninstall'] as const as act (act)}
            {@const n = selApps.filter((a) => eligible(a, act)).length}
            <button class="btn {act === 'uninstall' ? 'btn-danger' : ''}" disabled={n === 0 || !!running} onclick={() => request(act, selApps)}>
              <Icon name={ACTIONS[act].icon} size={15} />{ACTIONS[act].label} ({n})
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <!-- detail drawer -->
    {#if detail}
      <aside class="selectable flex w-[340px] shrink-0 flex-col overflow-y-auto border-l border-border bg-surface">
        <div class="flex items-start gap-3 p-5 pb-3">
          <AppIcon app={detail} size={56} />
          <div class="min-w-0 flex-1">
            <div class="text-base leading-tight font-semibold break-words">{detail.name}</div>
            <button class="mt-1 flex items-center gap-1 text-left font-mono text-xs break-all text-muted hover:text-text" onclick={() => copy(detail.package)} title={tr('Sao chép')}>
              {detail.package}<Icon name="copy" size={12} />
            </button>
          </div>
          <button class="btn btn-ghost !h-7 !px-1.5" onclick={() => (detailPkg = null)} aria-label={tr('Đóng')}><Icon name="x" size={16} /></button>
        </div>
        <div class="flex flex-wrap gap-1.5 px-5">
          <span class="badge {SAFETY[detail.safety].badge}">{SAFETY[detail.safety].label}</span>
          <span class="badge bg-surface-2 text-muted">{detail.kind === 'system' ? 'System' : 'User'}</span>
          <span class="badge bg-surface-2 text-muted">{stateLabel[detail.state]}</span>
          {#if detail.uadList}<span class="badge bg-surface-2 text-muted">{detail.uadList}</span>{/if}
        </div>
        <p class="px-5 pt-3 text-[13px] text-muted">{SAFETY[detail.safety].desc}</p>
        {#if detail.description}
          <div class="px-5 pt-3">
            <div class="mb-1 text-xs font-semibold text-muted uppercase">{tr('Mô tả (UAD-ng)')}</div>
            <p class="text-[13px] leading-relaxed whitespace-pre-line">{detail.description}</p>
          </div>
        {/if}
        {#each [[tr('Phụ thuộc'), detail.dependencies], [tr('Cần bởi'), detail.neededBy]] as const as [title, list] (title)}
          {#if list.length}
            <div class="px-5 pt-3">
              <div class="mb-1 text-xs font-semibold text-muted uppercase">{title}</div>
              <div class="flex flex-wrap gap-1">
                {#each list as p (p)}<span class="rounded bg-surface-2 px-1.5 py-0.5 font-mono text-[11px] break-all">{p}</span>{/each}
              </div>
            </div>
          {/if}
        {/each}
        <div class="mt-auto flex flex-wrap gap-2 p-5">
          {#each ['enable', 'disable', 'restore', 'uninstall'] as const as act (act)}
            {#if eligible(detail, act)}
              <button class="btn {act === 'uninstall' ? 'btn-danger' : ''}" disabled={!!running} onclick={() => request(act, [detail])}>
                <Icon name={ACTIONS[act].icon} size={15} />{ACTIONS[act].label}
              </button>
            {/if}
          {/each}
        </div>
      </aside>
    {/if}
  </div>
{/if}

{#if running}
  <div class="fixed right-5 bottom-5 z-30 w-64 rounded-xl border border-border bg-surface p-3 shadow-lg">
    <div class="mb-1.5 text-[13px] font-medium">{tr('Đang thực hiện… {done}/{total}', { done: running.done, total: running.total })}</div>
    <div class="h-1.5 overflow-hidden rounded bg-surface-2"><div class="h-full bg-accent transition-[width]" style="width:{(running.done / Math.max(1, running.total)) * 100}%"></div></div>
  </div>
{/if}

<Modal open={!!pending} title={tr('{label} {count} ứng dụng?', { label: pending ? ACTIONS[pending.action].label : '', count: pending?.pkgs.length ?? 0 })} onclose={() => (pending = null)}>
  {#if pending}
    <ul class="mb-3 max-h-48 space-y-1 overflow-y-auto rounded-lg border border-border bg-surface-2 p-2 text-[13px]">
      {#each pending.pkgs.slice(0, 50) as a (a.package)}
        <li class="flex items-center justify-between gap-2"><span class="truncate">{a.name}</span><span class="badge {SAFETY[a.safety].badge}">{SAFETY[a.safety].short}</span></li>
      {/each}
      {#if pending.pkgs.length > 50}<li class="text-muted">{tr('… và')} {pending.pkgs.length - 50} {tr('ứng dụng khác')}</li>{/if}
    </ul>
    {#if pending.action === 'uninstall'}
      <p class="text-[13px] text-muted">{tr('Gỡ cho người dùng hiện tại (')}<code>--user {app.config.userId}</code>{tr('), dữ liệu được giữ lại. Có thể khôi phục ở tab “Đã gỡ”.')}</p>
    {/if}
    {#if app.config.autoBackupBeforeChange && (pending.action === 'uninstall' || pending.action === 'disable')}
      <p class="mt-2 text-[13px] text-muted">{tr('Hệ thống sẽ tự sao lưu trạng thái hiện tại trước khi thực hiện.')}</p>
    {/if}
    {#if dangerCount > 0}
      <div class="mt-3 rounded-lg bg-danger-soft p-3 text-[13px] text-danger">
        <div class="mb-1 flex items-center gap-1.5 font-semibold"><Icon name="alert" size={15} />{tr('{dangerCount} ứng dụng mức Danger', { dangerCount })}</div>
        {tr('Gỡ nhầm có thể khiến máy treo logo. Hãy chắc chắn bạn đã có cách khôi phục (backup, recovery).')}
        <label class="mt-2 flex items-center gap-2 font-medium"><input type="checkbox" bind:checked={ack} />{tr('Tôi hiểu rủi ro')}</label>
      </div>
    {:else if expertCount > 0}
      <p class="mt-3 rounded-lg bg-expert-soft p-3 text-[13px] text-expert">{tr('{expertCount} ứng dụng mức Expert: có thể mất chức năng của máy.', { expertCount })}</p>
    {/if}
  {/if}
  {#snippet footer()}
    <button class="btn" onclick={() => (pending = null)}>{tr('Huỷ')}</button>
    <button class="btn {pending?.action === 'uninstall' ? 'btn-danger' : 'btn-primary'}" disabled={needsAck && !ack} onclick={confirm}>{tr('Xác nhận')}</button>
  {/snippet}
</Modal>

<Modal open={!!failures} title={tr('Một số thao tác không thành công')} onclose={() => (failures = null)} width={560}>
  {#if failures}
    <p class="mb-2 text-[13px] text-muted">{tr('Nhiều máy (Samsung, Xiaomi…) chặn gỡ/tắt một số gói hệ thống. Thử “Tắt” thay vì “Gỡ”, hoặc bỏ qua gói đó.')}</p>
    <ul class="space-y-2 text-[13px]">
      {#each failures as f (f.package)}
        <li class="rounded-lg border border-border p-2"><div class="font-mono text-xs">{f.package}</div><div class="mt-0.5 text-danger">{tr(f.message)}</div></li>
      {/each}
    </ul>
  {/if}
  {#snippet footer()}<button class="btn btn-primary" onclick={() => (failures = null)}>{tr('Đóng')}</button>{/snippet}
</Modal>
