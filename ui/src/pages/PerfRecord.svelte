<script lang="ts">
  import { api, errText } from '../lib/api';
  import { app } from '../lib/store.svelte';
  import { tr } from '../lib/i18n.svelte';
  import LineChart from '../lib/LineChart.svelte';
  import { rec, summarize, rowsToCsv } from '../lib/record.svelte';

  let pinned = $state('');
  let busy = $state(false);

  const rows = $derived(rec.rows);
  const last = $derived(rows.length ? rows[rows.length - 1] : null);
  const sum = $derived(rows.length ? summarize(rows, rec.frames) : null);
  const col = (f: (r: (typeof rows)[number]) => number | null) => rows.map(f);
  const mmss = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  const n1 = (v: number | null | undefined, d = 1) => (v == null ? '—' : v.toFixed(d));

  async function toggle() {
    if (!app.serial || busy) return;
    busy = true;
    try {
      if (rec.active) await rec.stop();
      else await rec.start(app.serial, pinned);
    } finally {
      busy = false;
    }
  }

  function stamp() {
    const d = new Date();
    const p = (x: number) => String(x).padStart(2, '0');
    return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
  }
  async function save(name: string, content: string) {
    try {
      const path = await api.saveDownload(name, content);
      app.toast('ok', tr('Đã lưu: ') + path);
    } catch (e) {
      app.toast('error', errText(e));
    }
  }
  const exportSeconds = () => save(`yaat-${(rec.pkg ?? 'phien').replace(/[^\w.-]/g, '_')}-${stamp()}.csv`, rowsToCsv(rows, rec.pkg, rec.api));
  function exportFrames() {
    const lines = ['frame_index,frame_ms', ...rec.frames.map((f, i) => `${i},${Math.round(f * 100) / 100}`)];
    return save(`yaat-frametime-${stamp()}.csv`, '\uFEFF' + lines.join('\r\n') + '\r\n');
  }
  const fpsColor = (v: number) => (v >= 55 ? 'var(--safe)' : v >= 30 ? 'var(--expert)' : 'var(--danger)');
</script>

<div class="grid gap-4">
  <section class="card p-4">
    <div class="flex flex-wrap items-center gap-3">
      <button class="btn {rec.active ? '' : 'btn-primary'}" onclick={toggle} disabled={busy || !app.serial}>
        {rec.active ? tr('Dừng ghi') : tr('Bắt đầu ghi')}
      </button>
      <input
        class="input w-72 max-w-full"
        placeholder={tr('Tên gói (trống = theo app đang mở)')}
        bind:value={pinned}
        disabled={rec.active}
        spellcheck="false"
      />
      {#if rec.active}
        <span class="flex items-center gap-1.5 text-[13px] text-safe"><span class="h-2 w-2 animate-pulse rounded-full bg-[var(--danger)]"></span>{tr('Đang ghi')} · {mmss(rows.length)}</span>
      {/if}
      {#if rec.pkg}<span class="rounded-full border border-border px-2 py-0.5 text-[12px] text-muted">{rec.pkg}</span>{/if}
      {#if rec.api}<span class="rounded-full border border-border px-2 py-0.5 text-[12px] text-accent">{rec.api}</span>{/if}
    </div>
    {#if rec.err}<p class="mt-3 rounded-lg bg-danger-soft px-3 py-2 text-[13px] text-danger">{tr(rec.err)}</p>{/if}
    {#if rec.gaps > 0}<p class="mt-3 text-[12px] text-muted">{tr('Có {n} đoạn máy đọc không kịp, vài khung có thể bị thiếu.').replace('{n}', String(rec.gaps))}</p>{/if}
    {#if !rows.length && !rec.active}
      <p class="mt-3 text-[13px] leading-relaxed text-muted">
        {tr('Mở game hoặc app trên máy, bấm Bắt đầu ghi, chơi một lúc rồi Dừng. YAAT ghi mỗi giây: FPS, thời gian mỗi khung, giật (jank), CPU, tần số, GPU, công suất và nhiệt, rồi vẽ theo thời gian để bạn phân tích và xuất CSV. Không cần root.')}
      </p>
    {/if}
  </section>

  {#if last}
    <section class="grid grid-cols-2 gap-3 md:grid-cols-4 xl:grid-cols-6">
      <div class="card p-3"><div class="text-2xl font-semibold" style="color:{fpsColor(last.fps)}">{last.fps}</div><div class="text-[12px] text-muted">FPS</div></div>
      <div class="card p-3"><div class="text-2xl font-semibold">{n1(last.tsFps, 0)}</div><div class="text-[12px] text-muted">{tr('FPS theo TimeStats')}</div></div>
      <div class="card p-3"><div class="text-2xl font-semibold">{n1(last.avgMs)}<span class="text-sm text-muted"> ms</span></div><div class="text-[12px] text-muted">{tr('Thời gian khung TB')}</div></div>
      <div class="card p-3"><div class="text-2xl font-semibold">{n1(last.maxMs, 0)}<span class="text-sm text-muted"> ms</span></div><div class="text-[12px] text-muted">{tr('Khung dài nhất')}</div></div>
      <div class="card p-3"><div class="text-2xl font-semibold">{sum?.jank ?? 0} / {sum?.bigJank ?? 0}</div><div class="text-[12px] text-muted">{tr('Jank / Big jank')}</div></div>
      <div class="card p-3"><div class="text-2xl font-semibold">{n1(last.powerW == null ? null : Math.abs(last.powerW), 2)}<span class="text-sm text-muted"> W</span></div><div class="text-[12px] text-muted">{tr('Công suất')}</div></div>
    </section>

    <div class="grid gap-4 lg:grid-cols-2">
      <section class="card p-4">
        <h3 class="mb-2 text-[13px] font-semibold text-muted">FPS</h3>
        <LineChart series={[{ values: col((r) => r.fps), color: 'var(--accent)', label: 'FPS' }, { values: col((r) => r.tsFps), color: 'var(--muted)', label: 'TimeStats' }]} unit="" />
      </section>
      <section class="card p-4">
        <h3 class="mb-2 text-[13px] font-semibold text-muted">{tr('Thời gian mỗi khung (ms)')}</h3>
        <LineChart series={[{ values: col((r) => r.avgMs), color: 'var(--safe)', label: tr('Trung bình') }, { values: col((r) => r.maxMs), color: 'var(--danger)', label: tr('Dài nhất') }]} digits={1} />
      </section>
      <section class="card p-4">
        <h3 class="mb-2 text-[13px] font-semibold text-muted">{tr('CPU (%)')}</h3>
        <LineChart series={[{ values: col((r) => r.cpu), color: 'var(--accent)', label: 'CPU' }, { values: col((r) => r.gpuLoad), color: 'var(--expert)', label: 'GPU' }]} max={100} />
      </section>
      <section class="card p-4">
        <h3 class="mb-2 text-[13px] font-semibold text-muted">{tr('Tần số cao nhất (MHz)')}</h3>
        <LineChart series={[{ values: col((r) => r.cpuMhz), color: 'var(--accent)', label: 'CPU' }, { values: col((r) => r.gpuMhz), color: 'var(--expert)', label: 'GPU' }]} />
      </section>
      <section class="card p-4">
        <h3 class="mb-2 text-[13px] font-semibold text-muted">{tr('Công suất pin (W)')}</h3>
        <LineChart series={[{ values: col((r) => (r.powerW == null ? null : Math.abs(r.powerW))), color: 'var(--safe)', label: tr('Công suất') }]} digits={2} />
      </section>
      <section class="card p-4">
        <h3 class="mb-2 text-[13px] font-semibold text-muted">{tr('Nhiệt độ (°C)')}</h3>
        <LineChart series={[{ values: col((r) => r.socC), color: 'var(--danger)', label: 'SoC' }, { values: col((r) => r.batC), color: 'var(--expert)', label: tr('Pin') }]} min={20} digits={1} />
      </section>
    </div>
  {/if}

  {#if sum}
    <section class="card p-4">
      <div class="mb-3 flex flex-wrap items-center gap-2">
        <h3 class="text-[13px] font-semibold text-muted">{tr('Tổng kết phiên')} · {mmss(sum.seconds)}</h3>
        <div class="ml-auto flex flex-wrap gap-2">
          <button class="btn" onclick={exportSeconds}>{tr('Xuất CSV (mỗi giây)')}</button>
          <button class="btn" onclick={exportFrames} disabled={!rec.frameCount}>{tr('Xuất thời gian từng khung')}</button>
          <button class="btn" onclick={() => rec.clear()} disabled={rec.active}>{tr('Xoá phiên')}</button>
        </div>
      </div>
      <div class="grid grid-cols-2 gap-x-6 gap-y-2 text-[13px] md:grid-cols-4">
        {#each [
          [tr('FPS trung bình'), n1(sum.avgFps)],
          [tr('FPS thấp nhất / cao nhất'), `${sum.minFps} / ${sum.maxFps}`],
          [tr('1% thấp (FPS)'), n1(sum.low1)],
          [tr('0,1% thấp (FPS)'), n1(sum.low01)],
          [tr('Thời gian khung TB (ms)'), n1(sum.avgMs)],
          [tr('Khung chậm nhất 1% (ms)'), n1(sum.p99Ms)],
          ['Jank / Big jank', `${sum.jank} / ${sum.bigJank}`],
          [tr('Khung bị bỏ'), String(sum.dropped)],
          [tr('CPU trung bình (%)'), n1(sum.avgCpu, 0)],
          [tr('Công suất TB (W)'), n1(sum.avgPowerW, 2)],
          [tr('SoC nóng nhất (°C)'), n1(sum.maxSocC)],
          [tr('Pin nóng nhất (°C)'), n1(sum.maxBatC)],
        ] as [label, value] (label)}
          <div class="flex justify-between gap-2 border-b border-border py-1"><span class="text-muted">{label}</span><b>{value}</b></div>
        {/each}
      </div>
      <p class="mt-3 text-[12px] leading-relaxed text-muted">{tr('Jank và Big jank tính theo cách của PerfDog: khung lâu hơn gấp 2 (hoặc 3) lần trung bình 3 khung trước và hơn 83 ms (hoặc 125 ms). 1% thấp là FPS tương ứng với 1% khung chậm nhất.')}</p>
    </section>
  {/if}
</div>
