<script lang="ts">
  import { tr } from '../lib/i18n.svelte';
  import { onMount } from 'svelte';
  import { app } from '../lib/store.svelte';
  import { api, errText } from '../lib/api';
  import type { FastbootInfo, PhoneInfo, SamsungAt, UsbDevice } from '../lib/types';
  import Icon from '../lib/Icon.svelte';
  import Modal from '../lib/Modal.svelte';
  import PhoneScreen from '../lib/PhoneScreen.svelte';
  import { cache, clearCache, pruneCache } from '../lib/devcache.svelte';

  const info = $derived<PhoneInfo | null>(app.serial ? (cache.phone[app.serial]?.info ?? null) : null);
  const shot = $derived(app.serial ? (cache.phone[app.serial]?.shot ?? '') : '');
  let loading = $state(false);
  let usb = $state<UsbDevice[]>([]);
  let fbSerials = $state<string[]>([]);
  const fb = cache.fb;
  let fbBusy = $state<string | null>(null);
  let showVars = $state<string | null>(null);
  let confirm = $state<{ kind: 'adb' | 'fastboot'; serial: string; mode: string; label: string } | null>(null);

  const dev = $derived(app.devices.find((d) => d.serial === app.serial && d.state === 'device') ?? null);

  /** Reads the phone once; later visits reuse the cache. `force` = the user pressed Refresh. */
  async function loadPhone(force = false) {
    const serial = app.serial;
    if (!serial || !dev) return;
    if (!force && cache.phone[serial]) return;
    loading = true;
    try {
      const [i, s] = await Promise.allSettled([api.phoneInfo(serial), api.phoneScreenshot(serial)]);
      if (serial !== app.serial) return;
      if (i.status === 'rejected') app.toast('error', errText(i.reason));
      else cache.phone[serial] = { info: i.value, shot: s.status === 'fulfilled' ? s.value : '' };
    } finally {
      loading = false;
    }
  }
  const usbKey = (u: UsbDevice) => `${u.vid}:${u.pid}:${u.serial ?? ''}`;
  /** Detection poll is cheap and never touches the phone; `full` also reads MTP storage (once). */
  async function loadModes(full = false) {
    try {
      const [u, f] = await Promise.all([api.usbModes(full), api.fastbootDevices()]);
      const old = new Map(usb.map((x) => [usbKey(x), x.storages]));
      const merged = u.map((x) => (x.storages.length || full ? x : { ...x, storages: old.get(usbKey(x)) ?? [] }));
      if (JSON.stringify(merged) !== JSON.stringify(usb)) usb = merged;
      if (JSON.stringify(f) !== JSON.stringify(fbSerials)) fbSerials = f;
      pruneCache({ adb: app.devices.filter((d) => d.state === 'device').map((d) => d.serial), fastboot: f, ports: u.map((x) => x.comPort).filter((p): p is string => !!p) });
      // a phone that just appeared in MTP: read its storage once
      for (const k of [...seenMtp]) if (!merged.some((x) => usbKey(x) === k)) seenMtp.delete(k);
      const fresh = merged.some((x) => x.mode.endsWith('mtp') && !seenMtp.has(usbKey(x)));
      for (const x of merged) if (x.mode.endsWith('mtp')) seenMtp.add(usbKey(x));
      if (fresh && !full) loadModes(true);
    } catch {
      /* the scan is best effort */
    }
  }
  const seenMtp = new Set<string>();
  function refreshAll() {
    clearCache();
    seenMtp.clear();
    loadPhone(true);
    loadModes(true);
  }
  async function readFastboot(serial: string) {
    fbBusy = serial;
    try {
      fb[serial] = await api.fastbootInfo(serial);
      delete cache.fbErr[serial];
    } catch (e) {
      cache.fbErr[serial] = errText(e); // remembered so we do not retry in a loop
      app.toast('error', errText(e));
    } finally {
      fbBusy = null;
    }
  }
  const at = cache.at;
  let atBusy = $state<string | null>(null);
  async function readAt(port: string) {
    atBusy = port;
    try {
      at[port] = await api.samsungAtInfo(port);
    } catch (e) {
      at[port] = errText(e);
    } finally {
      atBusy = null;
    }
  }
  const atRows = (a: SamsungAt): Row[] => [
    [tr('Mã model'), v(a.model)],
    ...a.versions.map(([k, val]): Row => [k, val]),
    [tr('Số serial'), v(a.serial)],
    ['IMEI', v(a.imei)],
    ...(a.imei2 ? ([['IMEI 2', a.imei2]] as Row[]) : []),
    ...(a.bit ? ([['Bit', a.bit]] as Row[]) : []),
    [tr('Mã định danh (UN)'), v(a.uniqueNumber)],
    ['MCC / MNC', `${v(a.mcc)} / ${v(a.mnc)}`],
    [tr('Chế độ USB'), v(a.usbMode)],
    [tr('Trạng thái khoá'), v(a.lock)],
  ];
  async function doReboot() {
    const c = confirm;
    confirm = null;
    if (!c) return;
    try {
      if (c.kind === 'adb') await api.phoneReboot(c.serial, c.mode);
      else await api.fastbootReboot(c.serial, c.mode);
      app.toast('ok', tr('Đã gửi lệnh “{label}”', { label: c.label }));
      delete cache.phone[c.serial];
    } catch (e) {
      app.toast('error', errText(e));
    }
  }

  let lastSerial = '';
  $effect(() => {
    const s = app.serial + '|' + (dev ? '1' : '0');
    if (s !== lastSerial) {
      lastSerial = s;
      loadPhone();
    }
  });
  onMount(() => {
    loadModes(true);
    const t = setInterval(() => document.visibilityState === 'visible' && loadModes(), 5000);
    return () => clearInterval(t);
  });
  $effect(() => {
    for (const u of others) {
      if (u.mode === 'samsung-mtp' && u.comPort && !(u.comPort in at) && atBusy !== u.comPort) readAt(u.comPort);
    }
  });
  // fastboot devices appear/disappear while the page is open
  $effect(() => {
    for (const s of fbSerials) if (!fb[s] && !cache.fbErr[s] && fbBusy !== s) readFastboot(s);
  });

  const GB = 1e9;
  const fmtBytes = (n: number | null | undefined) => (n == null ? '—' : n >= GB ? `${(n / GB).toFixed(n >= 100 * GB ? 0 : 1)} GB` : `${Math.round(n / 1e6)} MB`);
  function fmtUp(s: number | null) {
    if (s == null) return '—';
    const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
    return d ? `${d}d ${h}h ${m}m` : h ? `${h}h ${m}m` : `${m}m`;
  }
  const yn = (v: boolean | null | undefined, y: string, n: string) => (v == null ? '—' : v ? y : n);
  const v = (x: string | number | null | undefined) => (x == null || x === '' ? '—' : String(x));

  const STATUS: Record<string, string> = { charging: 'Đang sạc', discharging: 'Đang xả', not_charging: 'Không sạc', full: 'Đầy', unknown: 'Không rõ' };
  const HEALTH: Record<string, string> = { good: 'Tốt', overheat: 'Quá nóng', dead: 'Hỏng', over_voltage: 'Quá áp', failure: 'Lỗi', cold: 'Quá lạnh', unknown: 'Không rõ' };
  const PLUG: Record<string, string> = { usb: 'USB', ac: 'Sạc tường', wireless: 'Sạc không dây' };

  type Row = [string, string];
  const groups = $derived.by((): { title: string; rows: Row[] }[] => {
    const i = info;
    if (!i) return [];
    const b = i.battery;
    return [
      {
        title: tr('Thông tin chung'),
        rows: [
          [tr('Tên máy'), v(i.marketingName ?? i.model)],
          [tr('Mã model'), v(i.model)],
          [tr('Hãng'), v(i.manufacturer ?? i.brand)],
          [tr('Tên mã'), v(i.codename)],
          [tr('Số serial'), v(i.serial)],
          [tr('Vùng / CSC'), v(i.region)],
          [tr('Nhà mạng'), v(i.operator)],
          [tr('Trạng thái SIM'), v(i.simState)],
        ],
      },
      {
        title: tr('Hệ thống'),
        rows: [
          [tr('Phiên bản Android'), i.android ? `${i.android}${i.sdk ? ` (SDK ${i.sdk})` : ''}` : '—'],
          [tr('Bản vá bảo mật'), v(i.securityPatch)],
          [tr('Số build'), v(i.build)],
          [tr('Baseband'), v(i.baseband)],
          [tr('Phiên bản bootloader'), v(i.bootloader)],
          [tr('Thời gian đã bật'), fmtUp(i.uptimeSecs)],
          [tr('IP Wi-Fi'), v(i.wifiIp)],
        ],
      },
      {
        title: tr('Phần cứng'),
        rows: [
          [tr('Chip'), v(i.soc)],
          [tr('Số nhân / kiến trúc'), `${v(i.cpuCores)} · ${v(i.abi)}`],
          [tr('RAM'), i.ramTotalMb ? `${(i.ramTotalMb / 1024).toFixed(1)} GB (${tr('trống')} ${((i.ramAvailMb ?? 0) / 1024).toFixed(1)} GB)` : '—'],
          [tr('Bộ nhớ trong'), i.storageTotal ? `${fmtBytes(i.storageUsed)} / ${fmtBytes(i.storageTotal)}` : '—'],
          [tr('Màn hình'), i.screen ? `${i.screen}${i.density ? ` · ${i.density} dpi` : ''}${i.refreshHz ? ` · ${Math.round(i.refreshHz)} Hz` : ''}` : '—'],
        ],
      },
      {
        title: tr('Pin'),
        rows: [
          [tr('Dung lượng pin'), b.level != null ? `${b.level}%` : '—'],
          [tr('Trạng thái'), b.status ? tr(STATUS[b.status] ?? b.status) + (b.plugged ? ` · ${tr(PLUG[b.plugged] ?? b.plugged)}` : '') : '—'],
          [tr('Sức khoẻ pin'), b.healthPct != null ? `${b.healthPct}%` : b.health ? tr(HEALTH[b.health] ?? b.health) : '—'],
          [tr('Số lần sạc'), v(b.cycleCount)],
          [tr('Nhiệt độ'), b.tempC != null ? `${b.tempC.toFixed(1)} °C` : '—'],
          [tr('Điện áp'), b.voltageMv != null ? `${b.voltageMv} mV` : '—'],
        ],
      },
      {
        title: tr('Bảo mật'),
        rows: [
          [tr('Bootloader'), yn(i.bootloaderUnlocked, tr('Đã mở khoá'), tr('Đã khoá'))],
          [tr('Xác minh khởi động'), v(i.verifiedBoot)],
          [tr('Dấu hiệu root'), i.rootHint ? tr('Có thể đã root') : tr('Không thấy')],
          [tr('Cờ bảo hành Knox'), yn(i.knoxTripped, tr('Đã bị kích hoạt'), tr('Nguyên vẹn'))],
          [tr('Mã hoá'), v(i.encryption)],
          [tr('Treble / A-B'), `${yn(i.treble, tr('Có'), tr('Không'))} / ${yn(i.abSlots, tr('Có'), tr('Không'))}`],
        ],
      },
    ];
  });

  async function copyAll() {
    const text = groups.map((g) => `${g.title}\n` + g.rows.map(([k, val]) => `  ${k}: ${val}`).join('\n')).join('\n\n');
    try {
      await navigator.clipboard.writeText(text);
      app.toast('ok', tr('Đã sao chép'));
    } catch {
      app.toast('error', tr('Không sao chép được'));
    }
  }

  const MODE: Record<string, string> = {
    'samsung-download': 'Samsung Download mode',
    'samsung-mtp': 'Samsung MTP',
    mtp: 'MTP',
    'qualcomm-edl': 'Qualcomm EDL (9008)',
    'mediatek-brom': 'MediaTek BROM / Preloader',
  };
  const others = $derived(usb.filter((u) => u.mode !== 'adb' && u.mode !== 'fastboot'));
  const fbWithoutTool = $derived(usb.some((u) => u.mode === 'fastboot') && fbSerials.length === 0);
  const empty = $derived(!dev && !others.length && !fbSerials.length && !fbWithoutTool);

  const FB_ROWS = (f: FastbootInfo): Row[] => [
    [tr('Sản phẩm'), v(f.product)],
    [tr('Biến thể'), v(f.variant)],
    [tr('Số serial'), f.serial],
    [tr('Phiên bản bootloader'), v(f.bootloader)],
    [tr('Baseband'), v(f.baseband)],
    [tr('Bootloader đã mở khoá'), yn(f.unlocked, tr('Có'), tr('Không'))],
    [tr('Secure'), yn(f.secure, tr('Có'), tr('Không'))],
    [tr('Slot hiện tại'), f.slot ? `${f.slot}${f.slotCount ? ` / ${f.slotCount}` : ''}` : '—'],
    [tr('fastbootd (userspace)'), yn(f.userspace, tr('Có'), tr('Không'))],
    [tr('Dung lượng tải tối đa'), v(f.maxDownload)],
    [tr('Điện áp pin'), v(f.batteryMv)],
    [tr('Bản phần cứng'), v(f.hwRevision)],
  ];
</script>

<div class="h-full overflow-y-auto"><div class="mx-auto flex w-full max-w-[1000px] flex-col gap-4 p-5">
  <div class="flex items-center gap-3">
    <div class="flex-1">
      <h1 class="text-lg font-semibold">{tr('Thông tin thiết bị')}</h1>
    </div>
    {#if info}<button class="btn" onclick={copyAll}><Icon name="copy" size={14} /> {tr('Sao chép')}</button>{/if}
    <button class="btn" disabled={loading} onclick={refreshAll}><Icon name="refresh" size={14} /> {tr('Làm mới')}</button>
  </div>

  {#if empty}
    <div class="card p-8 text-center text-muted">
      <Icon name="usb" size={28} />
      <p class="mt-2">{tr('Chưa thấy máy nào. Cắm cáp USB; app nhận ra cả máy ở chế độ ADB, Fastboot, Samsung Download và MTP.')}</p>
    </div>
  {/if}

  {#if dev}
    <section class="grid gap-4 md:grid-cols-[230px_1fr]">
      <div class="card flex flex-col items-center gap-3 p-4">
        {#if shot}
          <img src={shot} alt="" class="max-h-[420px] w-auto rounded-xl border border-border" />
        {:else}
          <div class="flex h-[300px] w-full items-center justify-center rounded-xl bg-surface-2 text-muted">{loading ? tr('Đang đọc…') : tr('Không chụp được màn hình')}</div>
        {/if}
        <div class="grid w-full grid-cols-2 gap-2">
          <button class="btn" onclick={() => (confirm = { kind: 'adb', serial: dev.serial, mode: 'system', label: tr('Khởi động lại') })}>{tr('Khởi động lại')}</button>
          <button class="btn" onclick={() => (confirm = { kind: 'adb', serial: dev.serial, mode: 'poweroff', label: tr('Tắt nguồn') })}>{tr('Tắt nguồn')}</button>
          <button class="btn" onclick={() => (confirm = { kind: 'adb', serial: dev.serial, mode: 'recovery', label: 'Recovery' })}>Recovery</button>
          <button class="btn" onclick={() => (confirm = { kind: 'adb', serial: dev.serial, mode: 'bootloader', label: 'Bootloader' })}>Bootloader</button>
        </div>
      </div>
      <div class="grid content-start gap-4 sm:grid-cols-2">
        {#if !info}
          <div class="card col-span-full p-6 text-center text-muted">{loading ? tr('Đang đọc thông tin…') : tr('Chưa đọc được thông tin.')}</div>
        {/if}
        {#each groups as g (g.title)}
          <div class="card p-4">
            <h2 class="mb-2 text-[13px] font-semibold">{g.title}</h2>
            <dl class="space-y-1.5 text-[13px]">
              {#each g.rows as [k, val] (k)}
                <div class="flex justify-between gap-3"><dt class="shrink-0 text-muted">{k}</dt><dd class="selectable min-w-0 break-words text-right">{val}</dd></div>
              {/each}
            </dl>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  {#each fbSerials as s (s)}
    <section class="card p-4">
      <div class="mb-3 flex items-center gap-3">
        <span class="badge bg-expert-soft text-expert">Fastboot</span>
        <b class="selectable">{fb[s]?.product ?? s}</b>
        <span class="flex-1"></span>
        <button class="btn" disabled={fbBusy === s} onclick={() => readFastboot(s)}><Icon name="refresh" size={14} /> {tr('Đọc lại')}</button>
      </div>
      <div class="flex gap-5">
      <PhoneScreen label="FASTBOOT" sub={fb[s]?.product ?? ''} />
      <div class="min-w-0 flex-1">
      {#if fb[s]}
        <dl class="grid gap-x-8 gap-y-1.5 text-[13px] sm:grid-cols-2">
          {#each FB_ROWS(fb[s]) as [k, val] (k)}
            <div class="flex justify-between gap-3"><dt class="text-muted">{k}</dt><dd class="selectable text-right">{val}</dd></div>
          {/each}
        </dl>
        <button class="mt-3 text-[12px] text-accent" onclick={() => (showVars = showVars === s ? null : s)}>{showVars === s ? tr('Ẩn') : tr('Xem tất cả biến')} ({fb[s].vars.length})</button>
        {#if showVars === s}
          <pre class="selectable mt-2 max-h-56 overflow-auto rounded-lg bg-surface-2 p-3 font-mono text-[11px]">{fb[s].vars.map(([k, val]) => `${k}: ${val}`).join('\n')}</pre>
        {/if}
      {:else}
        <p class="text-[13px] text-muted">{fbBusy === s ? tr('Đang đọc…') : (cache.fbErr[s] ?? tr('Chưa đọc được thông tin.'))}</p>
      {/if}
      <div class="mt-3 flex flex-wrap gap-2">
        <button class="btn" onclick={() => (confirm = { kind: 'fastboot', serial: s, mode: 'system', label: tr('Khởi động lại') })}>{tr('Khởi động lại hệ thống')}</button>
        <button class="btn" onclick={() => (confirm = { kind: 'fastboot', serial: s, mode: 'bootloader', label: 'Bootloader' })}>Bootloader</button>
        <button class="btn" onclick={() => (confirm = { kind: 'fastboot', serial: s, mode: 'recovery', label: 'Recovery' })}>Recovery</button>
        <button class="btn" onclick={() => (confirm = { kind: 'fastboot', serial: s, mode: 'fastboot', label: 'fastbootd' })}>fastbootd</button>
      </div>
      </div>
      </div>
    </section>
  {/each}

  {#if fbWithoutTool}
    <div class="card p-4 text-[13px] text-expert">{tr('Windows thấy một máy ở chế độ Fastboot nhưng fastboot không liệt kê được. Kiểm tra driver USB (Google USB / bootloader) và cáp.')}</div>
  {/if}

  {#each others as u (u.vid + u.pid + (u.serial ?? ''))}
    <section class="card p-4">
      <div class="mb-2 flex flex-wrap items-center gap-3">
        <span class="badge {u.mode === 'samsung-download' || u.mode === 'qualcomm-edl' || u.mode === 'mediatek-brom' ? 'bg-expert-soft text-expert' : 'bg-accent-soft text-accent'}">{MODE[u.mode] ?? u.mode}</span>
        <b class="selectable">{u.name}</b>
        <span class="selectable font-mono text-[12px] text-muted">{u.vid.toUpperCase()}:{u.pid.toUpperCase()}{u.serial ? ` · ${u.serial}` : ''}</span>
      </div>
      {#if u.mode === 'samsung-download'}
        <div class="flex items-center gap-5">
        <PhoneScreen label="DOWNLOAD" sub="Samsung" accent="#f4b04a" />
        <p class="text-[13px] text-muted">{tr('Máy Samsung đang ở Download mode (dùng để nạp firmware bằng Odin). Tool này chỉ nhận diện, không nạp gì. Để thoát: giữ nút nguồn + giảm âm lượng khoảng 7–10 giây cho tới khi máy khởi động lại.')}</p>
        </div>
      {:else if u.mode === 'qualcomm-edl' || u.mode === 'mediatek-brom'}
        <p class="text-[13px] text-muted">{tr('Máy đang ở chế độ nạp cấp thấp của chip. Tool này chỉ nhận diện. Rút cáp và giữ nút nguồn lâu để thoát.')}</p>
      {:else}
        <p class="mb-2 text-[13px] text-muted">{tr('Máy đang ở chế độ truyền file, chưa bật gỡ lỗi USB. Bật Gỡ lỗi USB và chọn “Luôn cho phép” để xem đầy đủ thông tin.')}</p>
        {#if !u.comPort && u.vid === '04e8'}
          <p class="mb-2 text-[13px] text-danger">{tr('Không thấy cổng “SAMSUNG Mobile USB Modem” trong Device Manager. Cài Samsung USB Driver, mở khoá màn hình, chọn USB = Truyền file (MTP) rồi bấm Làm mới.')}</p>
        {/if}
        {#if u.comPort}
          {@const a = at[u.comPort]}
          {#if a && typeof a !== 'string'}
            <dl class="mb-3 grid gap-x-8 gap-y-1.5 text-[13px] sm:grid-cols-2">
              {#each atRows(a) as [k, val] (k)}
                <div class="flex justify-between gap-3"><dt class="text-muted">{k}</dt><dd class="selectable text-right">{val}</dd></div>
              {/each}
            </dl>
          {:else}
            <p class="mb-2 text-[13px] {typeof a === 'string' ? 'text-danger' : 'text-muted'}">{typeof a === 'string' ? a : tr('Đang đọc thông tin qua cổng {port}…', { port: u.comPort })}</p>
          {/if}
          {#if a && typeof a !== 'string' && a.raw}
            <details class="mb-3 text-[12px] text-muted"><summary class="cursor-pointer">{tr('Dữ liệu thô từ máy')}</summary><pre class="selectable mt-1 whitespace-pre-wrap break-all">{a.raw}</pre></details>
          {/if}
          <button class="btn mb-3" disabled={atBusy === u.comPort} onclick={() => readAt(u.comPort!)}><Icon name="refresh" size={14} /> {tr('Đọc lại')}</button>
        {/if}
        {#each u.storages as st (st.name)}
          <div class="mb-2 text-[13px]">
            <div class="flex justify-between"><span>{st.name}</span><span class="text-muted">{fmtBytes(st.total - st.free)} / {fmtBytes(st.total)}</span></div>
            <div class="mt-1 h-1.5 overflow-hidden rounded-full bg-surface-2"><div class="h-full bg-accent" style="width:{st.total ? Math.min(100, ((st.total - st.free) / st.total) * 100) : 0}%"></div></div>
          </div>
        {:else}
          <p class="text-[12px] text-muted">{tr('Chưa đọc được dung lượng (máy đang khoá màn hình hoặc chưa cho phép truy cập).')}</p>
        {/each}
      {/if}
    </section>
  {/each}
</div></div>

<Modal open={!!confirm} title={confirm?.label ?? ''} onclose={() => (confirm = null)}>
  <p class="text-[13px]">{tr('Gửi lệnh “{label}” tới máy? Máy sẽ ngắt kết nối khi khởi động lại.', { label: confirm?.label ?? '' })}</p>
  {#snippet footer()}
    <button class="btn" onclick={() => (confirm = null)}>{tr('Huỷ')}</button>
    <button class="btn btn-primary" onclick={doReboot}>{tr('Xác nhận')}</button>
  {/snippet}
</Modal>
