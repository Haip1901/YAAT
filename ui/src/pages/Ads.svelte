<script lang="ts">
  import { tr } from '../lib/i18n.svelte';
  import { onMount } from 'svelte';
  import { app } from '../lib/store.svelte';
  import { api, on, errText } from '../lib/api';
  import type { ActionResult, AdsAction, ClientApp, DbInfo, IconReady, Level, ScanReport, Suspect } from '../lib/types';
  import Icon from '../lib/Icon.svelte';
  import AppIcon from '../lib/AppIcon.svelte';
  import Modal from '../lib/Modal.svelte';

  const LEVEL: Record<Level, { label: string; badge: string }> = {
    high: { label: 'Cao', badge: 'bg-danger-soft text-danger' },
    medium: { label: tr('Trung bình'), badge: 'bg-advanced-soft text-advanced' },
    low: { label: tr('Thấp'), badge: 'bg-unknown-soft text-unknown' },
  };

  type Row = Suspect & { rev: number };

  let rows = $state<Row[]>([]);
  let report = $state<ScanReport | null>(null);
  let scanning = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let selected = $state<Set<string>>(new Set());
  let showLow = $state(false);
  let expanded = $state<string | null>(null);
  let tempOff = $state(false); // user temp-disabled something this session
  let confirmRemove = $state(false);
  let failures = $state<ActionResult[]>([]);
  let db = $state<DbInfo | null>(null);
  let addPkg = $state('');
  let addNote = $state('');

  const visible = $derived(rows.filter((r) => showLow || r.level !== 'low'));
  const hiddenLow = $derived(rows.filter((r) => r.level === 'low').length);
  const chosen = $derived(rows.filter((r) => selected.has(r.package)));
  const chosenEnabled = $derived(chosen.filter((r) => r.state === 'enabled'));
  const chosenDisabled = $derived(chosen.filter((r) => r.state === 'disabled'));
  const allChecked = $derived(visible.length > 0 && visible.every((r) => selected.has(r.package)));

  const asApp = (r: Row) => ({ package: r.package, name: r.name, hasIcon: r.hasIcon, rev: r.rev }) as unknown as ClientApp;

  onMount(() => {
    api.adsDbInfo().then((d) => (db = d)).catch(() => {});
    const off = on<IconReady[]>('icons:ready', (batch) => {
      const m = new Map(batch.map((b) => [b.package, b]));
      rows = rows.map((r) => {
        const b = m.get(r.package);
        return b ? { ...r, hasIcon: b.hasIcon, name: b.label ?? r.name, rev: r.rev + 1 } : r;
      });
    });
    return () => off.then((f) => f());
  });

  // Device switched: drop stale results.
  $effect(() => {
    app.serial;
    rows = [];
    report = null;
    selected = new Set();
    tempOff = false;
  });

  async function scan() {
    const serial = app.serial;
    if (!serial || scanning) return;
    scanning = true;
    error = null;
    failures = [];
    try {
      const r = await api.adsScan(serial);
      if (serial !== app.serial) return;
      report = r;
      rows = r.suspects.map((s) => ({ ...s, rev: 0 }));
      selected = new Set(r.suspects.filter((s) => s.level === 'high').map((s) => s.package));
      db = { name: r.dbName, path: db?.path ?? '', count: r.dbCount, community: r.communityCount, communityName: r.communityName, allow: db?.allow ?? [] };
      api.fetchIcons(serial).catch(() => {});
    } catch (e) {
      error = errText(e);
    } finally {
      scanning = false;
    }
  }

  function toggle(pkg: string) {
    const s = new Set(selected);
    s.has(pkg) ? s.delete(pkg) : s.add(pkg);
    selected = s;
  }
  function toggleAll() {
    selected = allChecked ? new Set() : new Set(visible.map((r) => r.package));
  }

  async function apply(action: AdsAction, list: Row[]) {
    const serial = app.serial;
    if (!serial || !list.length || busy) return;
    busy = true;
    failures = [];
    try {
      const res = await api.adsApply(serial, list.map((r) => r.package), action);
      const ok = new Set(res.filter((x) => x.ok).map((x) => x.package));
      failures = res.filter((x) => !x.ok);
      if (action === 'remove') {
        rows = rows.filter((r) => !ok.has(r.package));
        db = db ? { ...db, count: db.count + ok.size } : db;
      } else {
        rows = rows.map((r) => (ok.has(r.package) ? { ...r, state: action === 'disable' ? 'disabled' : 'enabled' } : r));
        if (action === 'disable' && ok.size) tempOff = true;
      }
      if (action === 'remove') {
        const s = new Set(selected);
        ok.forEach((p) => s.delete(p));
        selected = s;
      }
      const verb = { disable: tr('Đã tạm tắt'), enable: tr('Đã bật lại'), remove: tr('Đã xoá') }[action];
      if (ok.size) app.toast('ok', `${verb} ${ok.size} app`);
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      busy = false;
      confirmRemove = false;
    }
  }

  async function ignore(r: Row) {
    try {
      db = await api.adsIgnore(r.package);
      rows = rows.filter((x) => x.package !== r.package);
      app.toast('info', tr('Đã bỏ qua {name} (không báo lại)', { name: r.name }));
    } catch (e) {
      app.toast('error', errText(e));
    }
  }

  async function exportDb() {
    try {
      await navigator.clipboard.writeText(await api.adsDbExport());
    } catch (e) {
      error = errText(e);
    }
  }

  async function addManual() {
    const p = addPkg.trim();
    if (!p) return;
    try {
      db = await api.adsDbAdd(p, addNote.trim());
      addPkg = '';
      addNote = '';
      app.toast('ok', tr('Đã thêm {p} vào {name}', { p, name: db.name }));
    } catch (e) {
      app.toast('error', errText(e));
    }
  }

  let showAllow = $state(false);
  let allowText = $state('');
  async function allowAdd() {
    const e = allowText.trim();
    if (!e) return;
    try {
      db = await api.adsAllowAdd(e);
      allowText = '';
    } catch (err) {
      app.toast('error', errText(err));
    }
  }
  async function allowRemove(e: string) {
    try {
      db = await api.adsAllowRemove(e);
    } catch (err) {
      app.toast('error', errText(err));
    }
  }

  async function toggleMonitor() {
    if (!app.serial) return;
    try {
      if (app.monitor.running) await api.adsMonitorStop();
      else await api.adsMonitorStart(app.serial);
    } catch (e) {
      app.toast('error', errText(e));
    }
  }
</script>

<div class="flex h-full min-h-0 flex-col gap-4 p-6">
  <div class="flex flex-wrap items-center gap-3">
    <div class="min-w-0 flex-1">
      <h1 class="text-lg font-semibold">{tr('Xoá quảng cáo')}</h1>
      <p class="text-[13px] text-muted">
        {tr('Quét app đội lốt dọn rác / tăng tốc / diệt virus, app tên giả và popup nền hung hãn; kèm database')} {db?.communityName ?? 'YAAT Ads DB'}{tr(', rồi bạn xác nhận trước khi xoá.')}
      </p>
    </div>
    <button class="btn" onclick={toggleMonitor} disabled={!app.serial} title={tr('Ghi lại popup nền trong lúc bạn dùng máy để quét chính xác hơn')}>
      <span class="inline-block h-2 w-2 rounded-full {app.monitor.running ? 'animate-pulse bg-danger' : 'bg-muted'}"></span>
      {app.monitor.running ? tr('Đang theo dõi · {events} sự kiện', { events: app.monitor.events }) : tr('Theo dõi popup')}
    </button>
    <button class="btn btn-primary" onclick={scan} disabled={!app.serial || scanning}>
      <Icon name="shield" size={16} />
      {scanning ? tr('Đang quét…') : rows.length || report ? tr('Quét lại') : tr('Quét & xoá quảng cáo')}
    </button>
  </div>

  {#if !app.serial}
    <div class="card p-8 text-center text-muted">{tr('Chưa có thiết bị. Kết nối điện thoại ở tab Wi-Fi hoặc cắm USB.')}</div>
  {:else if error}
    <div class="card border-danger/40 bg-danger-soft p-4 text-[13px] text-danger">{error}</div>
  {:else if scanning}
    <div class="card flex flex-1 flex-col items-center justify-center gap-2 p-8 text-muted">
      <div class="h-6 w-6 animate-spin rounded-full border-2 border-border border-t-accent"></div>
      {tr('Đang đọc thông tin app, quyền và nhật ký popup…')}
    </div>
  {:else if !report}
    <div class="card flex flex-1 flex-col items-center justify-center gap-2 p-8 text-center text-muted">
      <Icon name="shield" size={36} />
      <div>{tr('Bấm')} <b class="text-text">{tr('Quét & xoá quảng cáo')}</b> {tr('để bắt đầu.')}</div>
      <div class="max-w-md text-[12px]">{tr('Mẹo: bật “Theo dõi popup”, dùng máy một lúc cho tới khi popup hiện, rồi quét — kết quả sẽ chính xác hơn nhiều.')}</div>
    </div>
  {:else}
    {#if tempOff}
      <div class="card flex items-center gap-3 border-advanced/40 bg-advanced-soft p-3 text-[13px]">
        <Icon name="alert" size={16} />
        <span class="flex-1">{tr('Đã tạm tắt. Dùng máy một lúc: nếu hết popup thì bấm')} <b>{tr('Xoá đã chọn')}</b>{tr('; nếu không phải app đó thì')} <b>{tr('Bật lại')}</b>.</span>
      </div>
    {/if}
    {#if report.warnings.length}
      <div class="card p-3 text-[12px] text-muted">
        {#each report.warnings as w}<div>⚠ {tr(w)}</div>{/each}
      </div>
    {/if}

    <div class="flex flex-wrap items-center gap-2 text-[13px]">
      <span class="text-muted">
        {tr('{length} nghi ngờ / {scanned} app user · {popupEvents} sự kiện cửa sổ', { length: rows.length, scanned: report.scanned, popupEvents: report.popupEvents })}
      </span>
      <span class="flex-1"></span>
      {#if hiddenLow}
        <label class="flex items-center gap-1.5 text-muted"><input type="checkbox" bind:checked={showLow} /> {tr('Hiện mức Thấp ({hiddenLow})', { hiddenLow })}</label>
      {/if}
      <button class="btn" disabled={busy || !chosenDisabled.length} onclick={() => apply('enable', chosenDisabled)}>
        <Icon name="play" size={14} /> {tr('Bật lại ({length})', { length: chosenDisabled.length })}
      </button>
      <button class="btn" disabled={busy || !chosenEnabled.length} onclick={() => apply('disable', chosenEnabled)}>
        <Icon name="power" size={14} /> {tr('Tạm tắt đã chọn ({length})', { length: chosenEnabled.length })}
      </button>
      <button class="btn btn-danger" disabled={busy || !chosen.length} onclick={() => (confirmRemove = true)}>
        <Icon name="trash" size={14} /> {tr('Xoá đã chọn ({length})', { length: chosen.length })}
      </button>
    </div>

    {#if failures.length}
      <div class="card border-danger/40 bg-danger-soft p-3 text-[12px] text-danger">
        {#each failures as f}<div><b>{f.package}</b>: {tr(f.message)}</div>{/each}
        <div class="mt-1 text-muted">{tr('Nếu app tự bảo vệ: vào Cài đặt › Bảo mật › Quản trị viên thiết bị / Trợ năng, tắt app đó rồi thử lại.')}</div>
      </div>
    {/if}

    {#if visible.length === 0}
      <div class="card flex-1 p-8 text-center text-muted">
        {rows.length ? tr('Chỉ còn mức Thấp (đang ẩn).') : tr('Không thấy app nào đáng ngờ. 🎉')}
      </div>
    {:else}
      <div class="card min-h-0 flex-1 overflow-y-auto">
        <div class="flex items-center gap-3 border-b border-border px-4 py-2 text-[12px] text-muted">
          <input type="checkbox" checked={allChecked} onchange={toggleAll} aria-label={tr('Chọn tất cả')} />
          <span>{tr('Chọn tất cả')}</span>
        </div>
        {#each visible as r (r.package)}
          <div class="border-b border-border last:border-0">
            <div class="flex items-center gap-3 px-4 py-3">
              <input type="checkbox" checked={selected.has(r.package)} onchange={() => toggle(r.package)} aria-label={r.name} />
              <AppIcon app={asApp(r)} size={40} />
              <button class="min-w-0 flex-1 text-left" onclick={() => (expanded = expanded === r.package ? null : r.package)}>
                <div class="flex items-center gap-2">
                  <span class="truncate font-medium">{r.name}</span>
                  <span class="badge {LEVEL[r.level].badge}">{LEVEL[r.level].label}</span>
                  {#if r.inDb}<span class="badge bg-accent-soft text-accent">Trong DB</span>{/if}
                  {#if r.state === 'disabled'}<span class="badge bg-unknown-soft text-unknown">{tr('Đang tắt')}</span>{/if}
                </div>
                <div class="selectable truncate font-mono text-[12px] text-muted">{r.package}</div>
                <div class="mt-1 flex flex-wrap gap-1">
                  {#each r.reasons.slice(0, expanded === r.package ? 99 : 3) as x}
                    <span class="rounded-md bg-surface-2 px-1.5 py-0.5 text-[11px] text-muted">{tr(x.text)}</span>
                  {/each}
                  {#if expanded !== r.package && r.reasons.length > 3}
                    <span class="px-1 text-[11px] text-muted">+{r.reasons.length - 3}</span>
                  {/if}
                </div>
                {#if expanded === r.package}
                  <div class="mt-2 text-[12px] text-muted">
                    {tr('Điểm')} {r.score} · targetSdk {r.targetSdk || '?'} · v{r.versionName ?? '?'} {tr('· nguồn cài')} {r.installer ?? tr('không rõ (ngoài store)')} · {r.hasLauncher ? tr('có icon') : tr('không icon')}
                  </div>
                {/if}
              </button>
              <button class="btn btn-ghost" onclick={() => ignore(r)} title={tr('App này lành, đừng báo nữa')}>{tr('Bỏ qua')}</button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  {/if}

  <div class="card flex shrink-0 flex-col gap-2 p-3 text-[12px]">
    <div class="flex items-center gap-3 text-muted">
      <span><b class="text-text">{db?.communityName ?? 'YAAT Ads DB'}</b> · {db?.community ?? 0} {tr('gói')}</span>
      <span><b class="text-text">{db?.name ?? 'My Ads DB'}</b> · {db?.count ?? 0} {tr('gói')}</span>
      {#if db?.path}<span class="selectable min-w-0 flex-1 truncate font-mono" title={db.path}>{db.path}</span>{/if}
      <button class="btn !h-8" onclick={exportDb} title={tr('Sao chép JSON các gói trong DB cá nhân (chưa có trong DB chung) để gửi pull request')}>{tr('Sao chép DB để gửi PR')}</button>
      <button class="btn !h-8" onclick={() => (showAllow = !showAllow)}>{tr('Whitelist')} ({db?.allow.length ?? 0})</button>
    </div>
    <div class="flex items-center gap-2">
      <input class="input !h-8 min-w-0 flex-1 font-mono" placeholder="com.package.name" bind:value={addPkg} />
      <input class="input !h-8 min-w-0 flex-1" placeholder={tr('Ghi chú')} bind:value={addNote} />
      <button class="btn !h-8" onclick={addManual} disabled={!addPkg.trim()}>{tr('Thêm vào DB')}</button>
    </div>
  </div>
  {#if showAllow}
    <div class="card shrink-0 p-3 text-[12px]">
      <p class="mb-2 text-muted">{tr('Whitelist: app trong đây không bao giờ bị báo. Nhập tên gói, hoặc tiền tố kết thúc bằng dấu chấm (vd com.congty.) để cho phép cả hãng.')}</p>
      <div class="mb-2 flex flex-wrap gap-1.5">
        {#each db?.allow ?? [] as a (a)}
          <span class="badge bg-surface-2 font-mono">{a}<button class="ml-1.5 text-muted hover:text-danger" aria-label={tr('Xoá')} onclick={() => allowRemove(a)}>×</button></span>
        {:else}
          <span class="text-muted">{tr('Chưa có.')}</span>
        {/each}
      </div>
      <div class="flex gap-2">
        <input class="input !h-8 w-64 font-mono" placeholder="com.package.name  /  com.congty." bind:value={allowText} onkeydown={(e) => e.key === 'Enter' && allowAdd()} />
        <button class="btn" onclick={allowAdd} disabled={!allowText.trim()}>{tr('Thêm vào whitelist')}</button>
      </div>
    </div>
  {/if}
</div>

<Modal open={confirmRemove} title={tr('Xoá {length} app?', { length: chosen.length })} onclose={() => (confirmRemove = false)}>
  <p class="mb-3 text-[13px] text-muted">{tr('Các app này sẽ bị gỡ khỏi người dùng hiện tại, không sao lưu, và package name được thêm vào')} {db?.name ?? 'My Ads DB'}.</p>
  <ul class="space-y-1 text-[13px]">
    {#each chosen as r}
      <li class="flex items-center gap-2"><span class="truncate font-medium">{r.name}</span><span class="selectable truncate font-mono text-[12px] text-muted">{r.package}</span></li>
    {/each}
  </ul>
  {#snippet footer()}
    <button class="btn" onclick={() => (confirmRemove = false)}>{tr('Huỷ')}</button>
    <button class="btn btn-danger" disabled={busy} onclick={() => apply('remove', chosen)}>{busy ? tr('Đang xoá…') : tr('Xoá')}</button>
  {/snippet}
</Modal>
