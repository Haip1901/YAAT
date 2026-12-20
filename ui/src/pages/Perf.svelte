<script lang="ts">
  import { onMount } from 'svelte';
  import { api, on, errText } from '../lib/api';
  import { app } from '../lib/store.svelte';
  import { tr } from '../lib/i18n.svelte';
  import Icon from '../lib/Icon.svelte';
  import Spark from '../lib/Spark.svelte';
  import Gauge from '../lib/Gauge.svelte';
  import PerfRecord from './PerfRecord.svelte';
  import { rec, clView, clusterName, PALETTE, TOTAL } from '../lib/record.svelte';
  import LineChart, { type Series } from '../lib/LineChart.svelte';
  import { kindOf, tempColor, LIMITS, type ThermalKind } from '../lib/thermal';
  import type { DexoptMode, Calibration, BatteryFix, FpsSample, GpuApkStatus, HelperStatus, PerfInfo, PerfSample } from '../lib/types';

  let tab = $state<'monitor' | 'record' | 'optimize' | 'helpers'>('monitor');

  // ---------- live monitor ----------
  const KEEP = 90;
  let info = $state<PerfInfo | null>(null);
  let sample = $state<PerfSample | null>(null);
  let top = $state<{ name: string; cpu: number }[]>([]);
  let hist = $state<{ cpu: number[]; ram: number[]; power: number[]; temp: number[]; gpu: number[] }>({ cpu: [], ram: [], power: [], temp: [], gpu: [] });
  // per-cluster CPU load history for the CPU chart
  let clHist = $state<number[][]>([]);
  let monitorErr = $state('');

  // Live FPS of the app in front (game frame rate from SurfaceFlinger). Optional: it is one more reader on the phone.
  const FPS_KEY = 'yaat.perf.fps';
  let fpsOn = $state((() => { try { return localStorage.getItem(FPS_KEY) !== '0'; } catch { return true; } })());
  let fpsNow = $state<FpsSample | null>(null);
  let fpsAt = $state(0);
  let fpsHist = $state<number[]>([]);
  let fpsNowMs = $state(Date.now());
  const fpsFresh = $derived(fpsNow != null && fpsNowMs - fpsAt < 4000 && fpsNow.fps > 0);
  function toggleFps() {
    fpsOn = !fpsOn;
    try { localStorage.setItem(FPS_KEY, fpsOn ? '1' : '0'); } catch { /* storage can be blocked */ }
  }
  function onFps(f: FpsSample) {
    fpsNow = f;
    fpsAt = Date.now();
    fpsHist = [...fpsHist, f.fps].slice(-KEEP);
  }
  let showZones = $state(false);

  const push = (a: number[], v: number | null | undefined) => (v == null ? a : [...a, v].slice(-KEEP));

  function onSample(s: PerfSample) {
    sample = s;
    if (s.top) top = s.top;
    const ramPct = s.memTotalKb ? (100 * (s.memTotalKb - s.memAvailKb)) / s.memTotalKb : null;
    const cls = info?.clusters ?? [];
    clHist = cls.map((c, i) => {
      const cores = c.cores.map((k) => s.cores[k]).filter(Boolean);
      const v = cores.length ? cores.reduce((t, x) => t + x.load, 0) / cores.length : 0;
      return [...(clHist[i] ?? []), v].slice(-KEEP);
    });
    hist = {
      cpu: push(hist.cpu, s.cpu),
      ram: push(hist.ram, ramPct),
      power: push(hist.power, s.battery?.powerW != null ? Math.abs(s.battery.powerW) : null),
      temp: push(hist.temp, s.socC),
      gpu: push(hist.gpu, s.gpu?.load),
    };
  }

  // How often the phone is read. Faster looks smoother but costs the phone a little more work.
  const SPEEDS: { ms: number; label: string }[] = [
    { ms: 500, label: 'Nhanh' },
    { ms: 1000, label: 'Vừa' },
    { ms: 2000, label: 'Chậm' },
    { ms: 5000, label: 'Rất chậm' },
  ];
  const SPEED_KEY = 'yaat.perf.intervalMs';
  function loadSpeed(): number {
    try {
      const n = Number(localStorage.getItem(SPEED_KEY));
      if (SPEEDS.some((x) => x.ms === n)) return n;
    } catch {}
    return 1000;
  }
  let intervalMs = $state(loadSpeed());
  function setSpeed(ms: number) {
    intervalMs = ms;
    try {
      localStorage.setItem(SPEED_KEY, String(ms));
    } catch {}
  }

  // Optional app that reads the GPU clock on phones whose shell may not (see helper/gpu-apk)
  let gpuApk = $state<GpuApkStatus | null>(null);
  let gpuApkBusy = $state(false);
  let gpuApkErr = $state('');
  let restartKey = $state(0);

  // Battery current calibration: phones disagree on whether charging is + or -
  let calOpen = $state(false);
  let calHelp = $state(false);
  let calBusy = $state(false);
  let calMsg = $state('');
  let calErr = $state('');

  async function calibrate(charging: boolean) {
    if (!app.serial || calBusy) return;
    calBusy = true;
    calErr = '';
    calMsg = '';
    try {
      const c: Calibration = await api.perfCalibrate(app.serial, charging);
      calMsg = c.sign > 0
        ? tr('Xong: máy này báo dòng sạc là số dương, giữ nguyên dấu.')
        : tr('Xong: máy này báo dòng sạc là số âm, đã đảo dấu.');
      calOpen = false;
      restartKey++;
    } catch (e) {
      calErr = errText(e);
    } finally {
      calBusy = false;
    }
  }

  async function setFix(cur: BatteryFix | null | undefined, patch: Partial<BatteryFix>) {
    if (!app.serial || calBusy) return;
    calBusy = true;
    calErr = '';
    calMsg = '';
    try {
      await api.perfBatteryFix(app.serial, { flip: false, scale: 1, dual: false, ...cur, ...patch });
      restartKey++;
    } catch (e) {
      calErr = errText(e);
    } finally {
      calBusy = false;
    }
  }

  async function clearCalibration() {
    if (!app.serial || calBusy) return;
    calBusy = true;
    try {
      await api.perfCalibrationClear(app.serial);
      calMsg = '';
      restartKey++;
    } catch (e) {
      calErr = errText(e);
    } finally {
      calBusy = false;
    }
  }

  function chargeState(st: string | null): { label: string; cls: string } | null {
    const t = (st ?? '').toLowerCase();
    if (t.startsWith('charg')) return { label: tr('Đang sạc'), cls: 'text-safe' };
    if (t.startsWith('disch')) return { label: tr('Đang xả'), cls: 'text-warn' };
    if (t.startsWith('full')) return { label: tr('Đã đầy'), cls: 'text-accent' };
    if (t.startsWith('not')) return { label: tr('Không sạc'), cls: 'text-muted' };
    return null;
  }

  async function installGpuApp() {
    if (!app.serial || gpuApkBusy) return;
    gpuApkBusy = true;
    gpuApkErr = '';
    try {
      await api.gpuApkInstall(app.serial);
      gpuApk = await api.gpuApkStatus(app.serial);
      restartKey++; // the sampler starts the app's service when it begins
    } catch (e) {
      gpuApkErr = errText(e);
    } finally {
      gpuApkBusy = false;
    }
  }

  async function removeGpuApp() {
    if (!app.serial || gpuApkBusy) return;
    gpuApkBusy = true;
    gpuApkErr = '';
    try {
      await api.gpuApkUninstall(app.serial);
      gpuApk = await api.gpuApkStatus(app.serial);
      restartKey++;
    } catch (e) {
      gpuApkErr = errText(e);
    } finally {
      gpuApkBusy = false;
    }
  }

  // FPS reader: only on this tab, and not while a recording owns it
  $effect(() => {
    const serial = app.serial;
    if (!serial || tab !== 'monitor' || !fpsOn || rec.active) return;
    fpsNow = null;
    fpsHist = [];
    api.fpsStart(serial).catch(() => {});
    const t = setInterval(() => (fpsNowMs = Date.now()), 1000);
    return () => {
      clearInterval(t);
      api.fpsStop().catch(() => {});
    };
  });

  // Sample only while this tab is on screen: the phone does the reading work.
  $effect(() => {
    const serial = app.serial;
    const every = intervalMs;
    void restartKey;
    if (!serial || tab !== 'monitor') return;
    // a recording already reads the phone every second: reuse its samples instead of starting a second reader
    if (rec.active) return;
    sample = null;
    top = [];
    hist = { cpu: [], ram: [], power: [], temp: [], gpu: [] };
    clHist = [];
    monitorErr = '';
    api.perfInfo(serial).then((i) => (info = i)).catch(() => {});
    api.gpuApkStatus(serial).then((g) => (gpuApk = g)).catch(() => (gpuApk = null));
    api.perfStart(serial, every).catch((e) => (monitorErr = errText(e)));
    return () => {
      api.perfStop().catch(() => {});
    };
  });

  const zoneGroups = $derived.by(() => {
    const temps = sample?.temps ?? [];
    const by = (k: ThermalKind) => temps.filter((t) => kindOf(t.name) === k);
    return [
      { kind: 'surface' as ThermalKind, title: 'Bề mặt và pin', items: by('surface') },
      { kind: 'chip' as ThermalKind, title: 'Chip (CPU, GPU, DDR, PMIC…)', items: by('chip') },
    ];
  });
  const zoneMax = $derived({
    surface: zoneGroups[0].items.length ? Math.max(...zoneGroups[0].items.map((t) => t.c)) : null,
    chip: zoneGroups[1].items.length ? Math.max(...zoneGroups[1].items.map((t) => t.c)) : null,
  });

  const gb = (kb: number) => (kb / 1048576).toFixed(1);
  const ramUsed = $derived(sample && sample.memTotalKb ? sample.memTotalKb - sample.memAvailKb : 0);
  const ramPct = $derived(sample && sample.memTotalKb ? (100 * ramUsed) / sample.memTotalKb : null);
  const swapUsed = $derived(sample ? sample.swapTotalKb - sample.swapFreeKb : 0);
  const swapPct = $derived(sample && sample.swapTotalKb ? (100 * swapUsed) / sample.swapTotalKb : null);
  const loadColor = (p: number) => (p >= 85 ? 'var(--danger)' : p >= 60 ? 'var(--expert)' : 'var(--accent)');
  const uptime = (s: number) => {
    const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
    return d ? `${d}d ${h}h ${m}m` : `${h}h ${m}m`;
  };
  // cores grouped by cluster when the phone told us the layout, otherwise one group
  const groups = $derived.by(() => {
    const n = sample?.cores.length ?? 0;
    if (info?.clusters.length && info.clusters.flatMap((c) => c.cores).length === n) return info.clusters;
    return [{ cores: Array.from({ length: n }, (_, i) => i), maxKhz: 0 }];
  });
  const layout = $derived(info?.clusters.length ? info.clusters.map((c) => c.cores.length).join('+') : '');

  // ---------- optimisation (dex2oat) ----------
  const MODES: { id: DexoptMode; title: string; desc: string; tag?: string }[] = [
    { id: 'speed-profile', title: 'Theo thói quen dùng', desc: 'Biên dịch phần code mỗi app hay chạy (speed-profile). Cân bằng tốc độ và dung lượng.', tag: 'Khuyên dùng' },
    { id: 'background', title: 'Chạy tác vụ nền của hệ thống', desc: 'Gọi đúng job tối ưu mà Android tự chạy khi sạc ban đêm.' },
    { id: 'speed', title: 'Tối đa tốc độ', desc: 'Biên dịch toàn bộ code (speed). App mở nhanh hơn nhưng chiếm thêm dung lượng, chờ lâu.' },
    { id: 'everything', title: 'Biên dịch mọi thứ', desc: 'Mức nặng nhất (everything). Ít khi đáng, tốn nhiều dung lượng.' },
    { id: 'reset', title: 'Trả về mặc định', desc: 'Xoá kết quả tối ưu, để hệ thống tự chọn lại (--reset).' },
  ];
  let mode = $state<DexoptMode>('speed-profile');
  let scopeAll = $state(true);
  let pkg = $state('');
  let running = $state(false);
  let log = $state<string[]>([]);
  let result = $state<{ ok: boolean; cancelled: boolean; error: string | null; skipped?: number } | null>(null);
  let trimBusy = $state(false);

  async function runDexopt() {
    const serial = app.serial;
    if (!serial || running) return;
    log = [];
    result = null;
    running = true;
    try {
      await api.dexoptStart(serial, mode, scopeAll ? null : pkg.trim());
    } catch (e) {
      running = false;
      app.toast('error', tr(errText(e)));
    }
  }
  async function trim() {
    if (!app.serial || trimBusy) return;
    trimBusy = true;
    try {
      await api.trimCaches(app.serial);
      app.toast('ok', tr('Đã xoá cache của các app'));
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      trimBusy = false;
    }
  }

  // ---------- Shizuku / Scene ----------
  let st = $state<HelperStatus | null>(null);
  let stBusy = $state(false);
  let out = $state<{ who: string; text: string; ok: boolean } | null>(null);
  // Current Shizuku runs its own libshizuku.so (random folder per install, so read from the phone);
  // older versions used start.sh. Scene shows the same command in its own dialog.
  const shizukuCmd = $derived(
    st?.shizukuLib ? `adb shell ${st.shizukuLib}` : 'adb shell sh /sdcard/Android/data/moe.shizuku.privileged.api/start.sh',
  );
  const SCENE_CMD = 'adb shell sh /storage/emulated/0/Android/data/com.omarea.vtools/up.sh';

  async function loadStatus() {
    if (!app.serial) return;
    try {
      st = await api.tuningStatus(app.serial);
    } catch (e) {
      app.toast('error', errText(e));
    }
  }
  $effect(() => {
    if (tab === 'helpers' && app.serial) loadStatus();
  });
  async function runHelper(who: 'Shizuku' | 'Scene') {
    if (!app.serial || stBusy) return;
    stBusy = true;
    out = null;
    try {
      const text = who === 'Shizuku' ? await api.shizukuStart(app.serial) : await api.sceneActivate(app.serial);
      out = { who, text: text || tr('(không có thông báo)'), ok: true };
    } catch (e) {
      out = { who, text: tr(errText(e)), ok: false };
    } finally {
      stBusy = false;
      loadStatus();
    }
  }
  const copy = (t: string) => navigator.clipboard.writeText(t).then(() => app.toast('ok', tr('Đã sao chép')));

  onMount(() => {
    const offs = [
      on<PerfSample>('perf:sample', onSample),
      on<FpsSample>('fps:sample', onFps),
      on<string | null>('perf:end', (e) => {
        if (e && tab === 'monitor') monitorErr = e;
      }),
      on<string>('dexopt:line', (l) => (log = [...log, l].slice(-300))),
      on<{ ok: boolean; cancelled: boolean; error: string | null; skipped?: number }>('dexopt:done', (r) => {
        running = false;
        result = r;
      }),
    ];
    return () => offs.forEach((p) => p.then((f) => f()));
  });
</script>

<div class="h-full overflow-y-auto px-6 py-5">
  <div class="mb-4 flex flex-wrap items-center gap-2">
    <div class="flex gap-1 rounded-xl border border-border bg-surface p-1">
      {#each [['monitor', 'Giám sát'], ['record', 'FPS recording'], ['optimize', 'Tối ưu (dex2oat)'], ['helpers', 'Shizuku / Scene']] as [id, label] (id)}
        <button
          class="rounded-lg px-3 py-1.5 text-[13px] font-medium transition-colors {tab === id ? 'nav-item-active text-accent' : 'text-muted hover:text-text'}"
          onclick={() => (tab = id as typeof tab)}>{tr(label)}</button>
      {/each}
    </div>
    {#if tab === 'monitor' && info}
      <span class="ml-1 text-[13px] text-muted">{info.soc}{layout ? ` (${layout})` : ''}{info.gpuName ? ` · ${info.gpuName}` : ''}</span>
    {/if}
    {#if tab === 'monitor'}
      <div class="ml-auto flex items-center gap-2 text-[12px] text-muted">
        <span>{tr('Tốc độ cập nhật')}</span>
        <div class="flex gap-1 rounded-xl border border-border bg-surface p-1">
          {#each SPEEDS as sp (sp.ms)}
            <button
              class="rounded-lg px-2.5 py-1 text-[12px] font-medium transition-colors {intervalMs === sp.ms ? 'nav-item-active text-accent' : 'text-muted hover:text-text'}"
              title={sp.ms / 1000 + ' s'}
              onclick={() => setSpeed(sp.ms)}>{tr(sp.label)}</button>
          {/each}
        </div>
      </div>
    {/if}
  </div>

  {#if !app.serial}
    <div class="card p-6 text-center text-muted">{tr('Chưa có thiết bị')}</div>
  {:else if tab === 'record'}
    <PerfRecord />
  {:else if tab === 'monitor'}
    {#if monitorErr}
      <div class="mb-3 rounded-lg bg-danger-soft px-3 py-2 text-[13px] text-danger">{tr(monitorErr)}</div>
    {/if}
    {#if !sample}
      <div class="card p-6 text-center text-muted">{tr('Đang đọc dữ liệu từ máy…')}</div>
    {:else}
      <div class="grid gap-4 lg:grid-cols-2">
        <!-- FPS of the app in front -->
        <section class="card p-4 lg:col-span-2">
          <div class="mb-3 flex items-center justify-between gap-3">
            <h3 class="text-[13px] font-semibold text-muted">FPS</h3>
            <div class="flex items-center gap-2 text-[12px]">
              {#if fpsOn && fpsFresh && fpsNow?.package}<span class="rounded-full border border-border px-2 py-0.5 text-muted">{fpsNow.package}</span>{/if}
              {#if fpsOn && fpsFresh && fpsNow?.api}<span class="rounded-full border border-border px-2 py-0.5 text-accent">{fpsNow.api}</span>{/if}
              <button class="btn" onclick={toggleFps}>{fpsOn ? tr('Tắt đo FPS') : tr('Bật đo FPS')}</button>
            </div>
          </div>
          {#if !fpsOn}
            <p class="text-[13px] text-muted">{tr('Đang tắt. Bật để xem FPS của game hoặc app đang mở trên máy.')}</p>
          {:else if fpsFresh && fpsNow}
            <div class="grid grid-cols-2 gap-3 text-[13px] sm:grid-cols-5">
              <div><div class="text-2xl font-semibold" style="color:{fpsNow.fps >= 55 ? 'var(--safe)' : fpsNow.fps >= 30 ? 'var(--expert)' : 'var(--danger)'}">{fpsNow.fps}</div><div class="text-muted">FPS</div></div>
              <div><div class="text-xl font-semibold">{fpsNow.tsFps != null ? Math.round(fpsNow.tsFps) : '—'}</div><div class="text-muted">{tr('TimeStats FPS')}</div></div>
              <div><div class="text-xl font-semibold">{fpsNow.avgFrameMs.toFixed(1)}<span class="text-sm text-muted"> ms</span></div><div class="text-muted">{tr('Avg frame time')}</div></div>
              <div><div class="text-xl font-semibold">{fpsNow.maxFrameMs.toFixed(0)}<span class="text-sm text-muted"> ms</span></div><div class="text-muted">{tr('Longest frame')}</div></div>
              <div><div class="text-xl font-semibold">{fpsNow.jank} / {fpsNow.bigJank}</div><div class="text-muted">{tr('Jank / Big jank')}</div></div>
            </div>
            {#if fpsHist.length > 1}<div class="mt-3"><Spark values={fpsHist} color="var(--accent)" height={42} /></div>{/if}
          {:else}
            <p class="text-[13px] text-muted">{tr('Mở game hoặc app có hình chuyển động trên máy để thấy FPS.')}</p>
          {/if}
        </section>

        <!-- Memory -->
        <section class="card p-4">
          <h3 class="mb-3 text-[13px] font-semibold text-muted">{tr('Bộ nhớ')}</h3>
          <div class="flex items-center gap-4">
            <Gauge value={ramPct} label="RAM" color={loadColor(ramPct ?? 0)} />
            <div class="min-w-0 flex-1 space-y-2 text-[13px]">
              <div>
                <div class="flex justify-between"><span>RAM</span><span class="text-muted">{gb(ramUsed)} / {gb(sample.memTotalKb)} GB</span></div>
                <div class="mt-1 h-1.5 overflow-hidden rounded bg-surface-2"><div class="h-full rounded bg-accent transition-all" style="width:{ramPct ?? 0}%"></div></div>
              </div>
              {#if sample.swapTotalKb}
                <div>
                  <div class="flex justify-between"><span>Swap</span><span class="text-muted">{gb(swapUsed)} / {gb(sample.swapTotalKb)} GB</span></div>
                  <div class="mt-1 h-1.5 overflow-hidden rounded bg-surface-2"><div class="h-full rounded bg-advanced transition-all" style="width:{swapPct ?? 0}%"></div></div>
                </div>
              {/if}
            </div>
          </div>
          <div class="mt-3"><Spark values={hist.ram} max={100} color="var(--advanced)" height={38} /></div>
        </section>

        <!-- GPU -->
        <section class="card p-4">
          <h3 class="mb-3 text-[13px] font-semibold text-muted">GPU</h3>
          {#if sample.gpu}
            <div class="flex items-center gap-4">
              <Gauge value={sample.gpu.load} label="GPU" color={loadColor(sample.gpu.load ?? 0)} />
              <div class="text-[13px]">
                <div class="text-xl font-semibold">{sample.gpu.khz != null ? Math.round(sample.gpu.khz / 1000) + ' MHz' : '—'}</div>
                <div class="text-muted">{info?.gpuName ?? ''}</div>
              </div>
            </div>
            {#if hist.gpu.length > 1}<div class="mt-3"><Spark values={hist.gpu} max={100} color="var(--expert)" height={38} /></div>{/if}
          {:else}
            <p class="text-[13px] text-muted">{tr('Máy này không cho đọc tải GPU qua ADB (nhiều hãng chặn file này).')}</p>
          {/if}
          {#if gpuApk?.available && sample.gpu?.khz == null}
            <div class="mt-3 rounded-lg border border-border bg-surface-2 p-3 text-[12px]">
              {#if !gpuApk.installed}
                <p class="text-muted">{tr('Máy này chặn đọc xung GPU qua ADB. Bạn có thể cài thêm một app rất nhỏ của YAAT để đọc giúp: không xin quyền nào, không có quyền Internet, gỡ được bất cứ lúc nào.')}</p>
                <button class="btn mt-2" onclick={installGpuApp} disabled={gpuApkBusy}>{gpuApkBusy ? tr('Đang cài…') : tr('Cài app đọc xung GPU')}</button>
              {:else}
                <p class="text-muted">{tr('Đã cài app đọc xung GPU nhưng chưa có số. Máy có thể đã dừng app nền: chờ vài giây, hoặc gỡ rồi cài lại.')}</p>
                <button class="btn mt-2" onclick={removeGpuApp} disabled={gpuApkBusy}>{tr('Gỡ app')}</button>
              {/if}
              {#if gpuApkErr}<p class="mt-2 text-danger">{tr(gpuApkErr)}</p>{/if}
            </div>
          {:else if gpuApk?.installed && sample.gpu?.khz != null}
            <button class="mt-3 text-[11px] text-muted underline-offset-2 hover:text-text hover:underline" onclick={removeGpuApp} disabled={gpuApkBusy}>{tr('Gỡ app đọc xung GPU')}</button>
          {/if}
        </section>

        <!-- CPU -->
        <section class="card p-4 lg:col-span-2">
          <div class="mb-3 flex items-center justify-between">
            <h3 class="text-[13px] font-semibold text-muted">CPU</h3>
            <div class="flex items-center gap-4 text-[13px]">
              {#if sample.socC != null}<span style="color:{tempColor('chip', sample.socC)}">{sample.socC.toFixed(1)} °C</span>{/if}
              <span class="font-semibold">{sample.cpu == null ? '—' : sample.cpu.toFixed(0) + '%'}</span>
            </div>
          </div>
          {#if (info?.clusters.length ?? 0) > 1}
            {@const cls = info?.clusters ?? []}
            {@const lines = [
              ...(clView.shown(TOTAL) ? [{ values: hist.cpu, color: 'var(--muted)', label: tr('Tổng') }] : []),
              ...cls.flatMap((_, i) => (clView.shown(String(i)) ? [{ values: clHist[i] ?? [], color: PALETTE[i % PALETTE.length], label: clusterName(cls, i) }] : [])),
            ] as Series[]}
            <LineChart series={lines} max={100} unit="%" height={90} stepS={intervalMs / 1000} />
            <div class="mt-2 flex flex-wrap gap-1.5">
              <button class="rounded-full border border-border px-2.5 py-0.5 text-[12px] {clView.shown(TOTAL) ? '' : 'opacity-40'}" onclick={() => clView.toggle(TOTAL)}><span style="color:var(--muted)">●</span> {tr('Tổng')}</button>
              {#each cls as _, i (i)}
                <button class="rounded-full border border-border px-2.5 py-0.5 text-[12px] {clView.shown(String(i)) ? '' : 'opacity-40'}" onclick={() => clView.toggle(String(i))}><span style="color:{PALETTE[i % PALETTE.length]}">●</span> {clusterName(cls, i)}</button>
              {/each}
            </div>
          {:else}
            <Spark values={hist.cpu} max={100} height={52} />
          {/if}
          <div class="mt-4 flex flex-wrap gap-x-5 gap-y-3">
            {#each groups as g, gi (gi)}
              <div>
                {#if groups.length > 1}<div class="mb-1 text-[11px] text-muted">{tr('Cụm {n}', { n: gi + 1 })}{g.maxKhz ? ` · max ${(g.maxKhz / 1e6).toFixed(2)} GHz` : ''}</div>{/if}
                <div class="flex flex-wrap gap-2">
                  {#each g.cores as ci (ci)}
                    {@const c = sample.cores[ci]}
                    <div class="w-[84px] rounded-lg border border-border bg-surface-2 p-2 text-center">
                      <div class="mx-auto flex h-10 w-3 items-end overflow-hidden rounded bg-surface">
                        <div class="w-full rounded" style="height:{c?.load ?? 0}%;background:{loadColor(c?.load ?? 0)};transition:height .4s"></div>
                      </div>
                      <div class="mt-1 text-[12px] font-medium">{c && c.khz ? Math.round(c.khz / 1000) : '—'}<span class="text-[10px] text-muted"> MHz</span></div>
                      <div class="text-[10px] text-muted">CPU{ci} · {Math.round(c?.load ?? 0)}%</div>
                    </div>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
        </section>

        <!-- Power / battery -->
        <section class="card p-4">
          <h3 class="mb-3 text-[13px] font-semibold text-muted">{tr('Pin và công suất')}</h3>
          {#if sample.battery}
            {@const b = sample.battery}
            {@const cs = chargeState(b.status)}
            <div class="mb-3 flex items-center gap-2 text-[12px]">
              {#if cs}<span class="rounded-full border border-border px-2 py-0.5 font-medium {cs.cls}">{cs.label}</span>{/if}
              <span class="text-muted">{b.calibrated ? tr('Đã chỉnh dòng điện') : tr('Dòng điện theo máy báo')}</span>
            </div>
            <div class="grid grid-cols-3 gap-3 text-[13px]">
              <div>
                <div class="text-xl font-semibold">{b.powerW != null ? b.powerW.toFixed(2) + ' W' : '—'}</div>
                <div class="text-muted">{b.currentMa != null ? Math.round(b.currentMa) + ' mA' : tr('Công suất')}</div>
              </div>
              <div><div class="text-xl font-semibold">{b.level ?? '—'}%</div><div class="text-muted">{b.mv != null ? (b.mv / 1000).toFixed(2) + ' V' : ''}</div></div>
              <div><div class="text-xl font-semibold" style="color:{tempColor('surface', b.tempC)}">{b.tempC != null ? b.tempC.toFixed(1) + ' °C' : '—'}</div><div class="text-muted">{tr('Nhiệt độ pin')}</div></div>
            </div>
            <div class="mt-3 flex flex-wrap items-center gap-2 text-[12px]">
              <button class="btn" onclick={() => (calOpen = !calOpen)} disabled={calBusy}>{tr('Hiệu chỉnh dòng điện')}</button>
              {#if b.calibrated}<button class="btn" onclick={clearCalibration} disabled={calBusy}>{tr('Đặt lại')}</button>{/if}
              <button class="flex h-6 w-6 items-center justify-center rounded-full border border-border text-muted hover:text-text" title={tr('Giải thích')} aria-label={tr('Giải thích')} onclick={() => (calHelp = !calHelp)}>?</button>
              {#if calBusy}<span class="text-muted">{tr('Đang đo…')}</span>{/if}
            </div>
            {#if calHelp}
              <p class="mt-2 rounded-lg bg-surface-2 p-2.5 text-[12px] leading-relaxed text-muted">{tr('Công suất = điện áp × dòng điện, dấu chỉ theo dấu của dòng điện máy báo (xả là âm, sạc là dương), không phụ thuộc trạng thái sạc. Máy nào báo ngược thì bấm Đảo dấu. Một số máy báo dòng lệch 10 lần: chọn ÷10 hoặc ×10 cho đến khi số mA khớp thực tế. Máy pin kép (hai cell) thường báo một cell: bật ×2. Nút đo tự động tìm chiều đúng khi máy đang sạc bằng củ sạc thật hoặc đang xả (rút cáp, dùng ADB Wi-Fi); cổng USB của máy tính thường quá yếu để đo.')}</p>
            {/if}
            {#if calOpen}
              {@const f = b.fix ?? { flip: false, scale: 1, dual: false }}
              <div class="mt-2 grid gap-3 rounded-lg border border-border p-3 text-[12px]">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="w-24 text-muted">{tr('Dấu dòng điện')}</span>
                  <div class="flex gap-1 rounded-xl border border-border bg-surface p-1">
                    <button class="rounded-lg px-2.5 py-1 font-medium {!f.flip ? 'nav-item-active text-accent' : 'text-muted hover:text-text'}" disabled={calBusy} onclick={() => setFix(b.fix, { flip: false })}>{tr('Như máy báo')}</button>
                    <button class="rounded-lg px-2.5 py-1 font-medium {f.flip ? 'nav-item-active text-accent' : 'text-muted hover:text-text'}" disabled={calBusy} onclick={() => setFix(b.fix, { flip: true })}>{tr('Đảo dấu')}</button>
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <span class="w-24 text-muted">{tr('Hệ số dòng')}</span>
                  <div class="flex gap-1 rounded-xl border border-border bg-surface p-1">
                    {#each [[0.1, '÷10'], [1, '×1'], [10, '×10']] as [v, label] (v)}
                      <button class="rounded-lg px-2.5 py-1 font-medium {f.scale === v ? 'nav-item-active text-accent' : 'text-muted hover:text-text'}" disabled={calBusy} onclick={() => setFix(b.fix, { scale: Number(v) })}>{label}</button>
                    {/each}
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <span class="w-24 text-muted">{tr('Số cell pin')}</span>
                  <div class="flex gap-1 rounded-xl border border-border bg-surface p-1">
                    <button class="rounded-lg px-2.5 py-1 font-medium {!f.dual ? 'nav-item-active text-accent' : 'text-muted hover:text-text'}" disabled={calBusy} onclick={() => setFix(b.fix, { dual: false })}>{tr('Một cell')}</button>
                    <button class="rounded-lg px-2.5 py-1 font-medium {f.dual ? 'nav-item-active text-accent' : 'text-muted hover:text-text'}" disabled={calBusy} onclick={() => setFix(b.fix, { dual: true })}>{tr('Pin kép (×2)')}</button>
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-2 border-t border-border pt-3">
                  <span class="w-24 text-muted">{tr('Đo tự động')}</span>
                  <button class="btn" onclick={() => calibrate(true)} disabled={calBusy}>{tr('Máy đang sạc (củ sạc thật, pin dưới 80%)')}</button>
                  <button class="btn" onclick={() => calibrate(false)} disabled={calBusy}>{tr('Máy đang xả (rút cáp, dùng ADB Wi-Fi)')}</button>
                </div>
              </div>
            {/if}
            {#if calMsg}<p class="mt-2 text-[12px] text-safe">{calMsg}</p>{/if}
            {#if calErr}<p class="mt-2 text-[12px] text-danger">{calErr}</p>{/if}
            {#if hist.power.length > 1}<div class="mt-3"><Spark values={hist.power} color="var(--safe)" height={38} /></div>{/if}
          {:else}
            <p class="text-[13px] text-muted">{tr('Máy này không cho đọc thông số pin qua ADB.')}</p>
          {/if}
        </section>

        <!-- Top processes + system -->
        <section class="card p-4">
          <h3 class="mb-3 text-[13px] font-semibold text-muted">{tr('Tiến trình dùng CPU nhiều nhất')}</h3>
          {#if top.length}
            <ul class="space-y-1.5 text-[13px]">
              {#each top as p (p.name)}
                <li class="flex items-center gap-2">
                  <span class="min-w-0 flex-1 truncate font-mono text-[12px]" title={p.name}>{p.name}</span>
                  <span class="h-1.5 w-20 overflow-hidden rounded bg-surface-2"><span class="block h-full rounded bg-accent" style="width:{Math.min(p.cpu, 100)}%"></span></span>
                  <span class="w-12 text-right text-muted">{p.cpu.toFixed(1)}%</span>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="text-[13px] text-muted">{tr('Đang đợi lượt đo đầu tiên…')}</p>
          {/if}
          <div class="mt-3 flex gap-4 border-t border-border pt-3 text-[12px] text-muted">
            {#if info?.android}<span>Android {info.android}</span>{/if}
            <span>{tr('Bật máy')} {uptime(sample.up)}</span>
          </div>
        </section>

        <!-- thermal zones, grouped because skin/battery and silicon have different safe limits -->
        {#if sample.temps.length}
          <section class="card p-4 lg:col-span-2">
            <button class="flex w-full items-center justify-between text-[13px] font-semibold text-muted" onclick={() => (showZones = !showZones)}>
              <span>{tr('Cảm biến nhiệt')} ({sample.temps.length})</span>
              <span class="flex items-center gap-3 font-normal">
                {#if zoneMax.surface != null}<span>{tr('Bề mặt và pin')} <b style="color:{tempColor('surface', zoneMax.surface)}">{zoneMax.surface.toFixed(1)}°</b></span>{/if}
                {#if zoneMax.chip != null}<span>{tr('Chip')} <b style="color:{tempColor('chip', zoneMax.chip)}">{zoneMax.chip.toFixed(1)}°</b></span>{/if}
                <span>{showZones ? '−' : '+'}</span>
              </span>
            </button>
            {#if showZones}
              {#each zoneGroups as grp (grp.kind)}
                {#if grp.items.length}
                  <h4 class="mb-1 mt-4 text-[12px] font-semibold text-muted">
                    {tr(grp.title)} <span class="font-normal">· {tr('vàng từ {a}°, đỏ từ {b}°', { a: LIMITS[grp.kind][0], b: LIMITS[grp.kind][1] })}</span>
                  </h4>
                  <div class="grid grid-cols-2 gap-x-6 gap-y-1 text-[12px] sm:grid-cols-3 lg:grid-cols-4">
                    {#each grp.items as t, i (i)}
                      <div class="flex justify-between gap-2"><span class="truncate text-muted" title={t.name}>{t.name}</span><span style="color:{tempColor(grp.kind, t.c)}">{t.c.toFixed(1)}°</span></div>
                    {/each}
                  </div>
                {/if}
              {/each}
            {/if}
          </section>
        {/if}
      </div>
    {/if}
  {:else if tab === 'optimize'}
    <div class="grid gap-4 lg:grid-cols-2">
      <section class="card p-4">
        <h3 class="mb-1 text-[14px] font-semibold">{tr('Tối ưu ứng dụng (dex2oat)')}</h3>
        <p class="mb-3 text-[12px] text-muted">{tr('Android biên dịch trước code của app để mở nhanh hơn. Hiệu quả rõ nhất sau khi cài hoặc gỡ nhiều app, hoặc sau khi lên bản Android mới. Máy đời mới tự tối ưu nền nên không nên kỳ vọng thay đổi lớn.')}</p>
        <div class="space-y-2">
          {#each MODES as m (m.id)}
            <label class="flex cursor-pointer items-start gap-3 rounded-xl border p-3 transition-colors {mode === m.id ? 'border-accent bg-accent-soft' : 'border-border hover:bg-surface-2'}">
              <input class="mt-1" type="radio" name="mode" value={m.id} bind:group={mode} disabled={running} />
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-2 text-[13px] font-medium">{tr(m.title)}{#if m.tag}<span class="badge bg-safe-soft text-safe">{tr(m.tag)}</span>{/if}</span>
                <span class="block text-[12px] text-muted">{tr(m.desc)}</span>
              </span>
            </label>
          {/each}
        </div>
        {#if mode !== 'background'}
          <div class="mt-3 flex flex-wrap items-center gap-3 text-[13px]">
            <label class="flex items-center gap-1.5"><input type="radio" name="scope" checked={scopeAll} onchange={() => (scopeAll = true)} disabled={running} />{tr('Tất cả app')}</label>
            <label class="flex items-center gap-1.5"><input type="radio" name="scope" checked={!scopeAll} onchange={() => (scopeAll = false)} disabled={running} />{tr('Một app')}</label>
            {#if !scopeAll}<input class="input flex-1 font-mono text-[12px]" placeholder="com.example.app" bind:value={pkg} disabled={running} />{/if}
          </div>
        {/if}
        <div class="mt-4 flex gap-2">
          {#if running}
            <button class="btn btn-danger" onclick={() => api.dexoptCancel()}>{tr('Huỷ')}</button>
            <span class="flex items-center text-[13px] text-muted">{tr('Đang chạy, có thể mất vài phút…')}</span>
          {:else}
            <button class="btn btn-primary" onclick={runDexopt} disabled={!scopeAll && mode !== 'background' && pkg.trim() === ''}><Icon name="play" size={14} />{tr('Bắt đầu')}</button>
          {/if}
        </div>
      </section>

      <div class="space-y-4">
        <section class="card p-4">
          <h3 class="mb-2 text-[13px] font-semibold text-muted">{tr('Kết quả')}</h3>
          {#if result}
            <div class="mb-2 text-[13px] font-medium {result.ok ? 'text-safe' : 'text-danger'}">
              {result.cancelled ? tr('Đã huỷ') : result.ok ? tr('Hoàn tất') : result.skipped ? tr('Hoàn tất, có {n} app bị bỏ qua vì lỗi (xem nhật ký)', { n: result.skipped }) : tr('Có lỗi')}{result.error ? `: ${tr(result.error)}` : ''}
            </div>
          {/if}
          <pre class="selectable max-h-72 min-h-24 overflow-auto rounded-lg bg-surface-2 p-3 font-mono text-[11px] leading-relaxed whitespace-pre-wrap">{log.length ? log.join('\n') : tr('Chưa có gì.')}</pre>
        </section>
        <section class="card p-4">
          <h3 class="mb-1 text-[13px] font-semibold text-muted">{tr('Xoá cache của mọi app')}</h3>
          <p class="mb-3 text-[12px] text-muted">{tr('Giải phóng dung lượng cache (không xoá dữ liệu). App có thể mở chậm hơn một lần để dựng lại cache.')}</p>
          <button class="btn" onclick={trim} disabled={trimBusy}>{trimBusy ? tr('Đang xoá…') : tr('Xoá cache')}</button>
        </section>
      </div>
    </div>
  {:else}
    <div class="grid gap-4 lg:grid-cols-2">
      {#each [{ who: 'Shizuku' as const, cmd: shizukuCmd }, { who: 'Scene' as const, cmd: SCENE_CMD }] as h (h.who)}
        {@const installed = h.who === 'Shizuku' ? st?.shizukuInstalled : st?.sceneInstalled}
        {@const script = h.who === 'Shizuku' ? st?.shizukuScript : st?.sceneScript}
        <section class="card p-4">
          <div class="mb-2 flex items-center gap-2">
            <h3 class="text-[14px] font-semibold">{h.who}</h3>
            {#if st}
              <span class="badge {installed ? 'bg-safe-soft text-safe' : 'bg-unknown-soft text-unknown'}">{installed ? tr('Đã cài') : tr('Chưa cài')}</span>
              {#if h.who === 'Shizuku' && installed}<span class="badge {st.shizukuRunning ? 'bg-safe-soft text-safe' : 'bg-expert-soft text-expert'}">{st.shizukuRunning ? tr('Đang chạy') : tr('Chưa chạy')}</span>{/if}
            {/if}
            <span class="flex-1"></span>
            <button class="btn btn-ghost !h-7 !px-2" onclick={loadStatus} aria-label={tr('Tải lại')}><Icon name="refresh" size={14} /></button>
          </div>
          <p class="mb-3 text-[12px] text-muted">
            {#if h.who === 'Shizuku'}
              {tr('Cấp quyền ADB cho app khác qua Shizuku. Mỗi lần khởi động lại máy phải chạy lại.')}
            {:else}
              {tr('Kích hoạt chế độ ADB của Scene bằng script mà Scene tạo. Cần mở Scene và chọn chế độ ADB/Shizuku ít nhất một lần.')}
            {/if}
          </p>
          <div class="mb-3 flex items-center gap-2 rounded-lg bg-surface-2 px-3 py-2">
            <code class="selectable min-w-0 flex-1 text-[11px] break-all">{h.cmd}</code>
            <button class="btn btn-ghost !h-7 !px-2" onclick={() => copy(h.cmd)} aria-label={tr('Sao chép')}><Icon name="copy" size={14} /></button>
          </div>
          {#if st && installed && !script}
            <p class="mb-2 text-[12px] text-expert">{h.who === 'Shizuku' ? tr('Không tìm thấy file khởi động của Shizuku: cập nhật Shizuku lên bản mới nhất, hoặc mở app Shizuku một lần.') : tr('Chưa có up.sh: mở Scene một lần để nó tạo file.')}</p>
          {/if}
          <button class="btn btn-primary" onclick={() => runHelper(h.who)} disabled={stBusy || !installed}>
            <Icon name="play" size={14} />{h.who === 'Shizuku' ? tr('Khởi động Shizuku') : tr('Kích hoạt Scene')}
          </button>
          {#if out && out.who === h.who}
            <pre class="selectable mt-3 max-h-48 overflow-auto rounded-lg p-3 font-mono text-[11px] whitespace-pre-wrap {out.ok ? 'bg-surface-2' : 'bg-danger-soft text-danger'}">{out.text}</pre>
          {/if}
        </section>
      {/each}
    </div>
    <p class="mt-4 text-[12px] text-muted">{tr('Xiaomi / POCO: bật thêm "Gỡ lỗi USB (Cài đặt bảo mật)" trong Tùy chọn nhà phát triển. Android 11 trở lên cũng có thể bật Shizuku bằng Gỡ lỗi không dây ngay trên máy.')}</p>
  {/if}
</div>
