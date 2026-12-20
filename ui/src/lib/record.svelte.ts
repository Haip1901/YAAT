// Recording of one session: game frame numbers (fps:sample) joined with the phone's CPU, GPU,
// power and temperature (perf:sample), one row per second. It lives here, not in a page, so a
// session keeps running while the user looks at another tab.
import { api, on, errText } from './api';
import type { FpsSample, PerfInfo, PerfSample } from './types';

/** One CPU cluster at one moment: average load, average clock of its cores, and work done per second. */
export interface ClusterStat {
  load: number; // %
  mhz: number; // average clock of the cores
  gcps: number; // giga-cycles per second = sum over cores of GHz x load
}

/** CPU, GPU and battery numbers of one second. */
export interface Live {
  cpu: number | null;
  cl: ClusterStat[];
  gpuLoad: number | null;
  gpuMhz: number | null;
  powerW: number | null;
  batPct: number | null;
}

export interface Row extends Live {
  t: number; // seconds since the start
  fps: number;
  tsFps: number | null;
  avgMs: number;
  maxMs: number;
  jank: number;
  bigJank: number;
  dropped: number;
  cpuMhz: number | null;
  ramPct: number | null;
  batC: number | null;
  socC: number | null;
}

export interface Summary {
  seconds: number;
  avgFps: number;
  minFps: number;
  maxFps: number;
  low1: number; // average FPS of the worst 1% of frames
  low01: number;
  avgMs: number;
  p99Ms: number;
  jank: number;
  bigJank: number;
  dropped: number;
  avgCpu: number | null;
  avgPowerW: number | null;
  maxSocC: number | null;
  maxBatC: number | null;
  avgTsFps: number | null;
}

const mean = (a: number[]) => (a.length ? a.reduce((x, y) => x + y, 0) / a.length : 0);
const avgOf = (rows: Row[], f: (r: Row) => number | null): number | null => {
  const v = rows.map(f).filter((x): x is number => x != null);
  return v.length ? mean(v) : null;
};
const maxOf = (rows: Row[], f: (r: Row) => number | null): number | null => {
  const v = rows.map(f).filter((x): x is number => x != null);
  return v.length ? Math.max(...v) : null;
};

/** "1% low": the frame rate of the slowest 1% of frames (mean of their times, inverted). */
export function lowFps(frameMs: ArrayLike<number>, share: number): number {
  const n = frameMs.length;
  if (!n) return 0;
  const sorted = Array.from(frameMs).sort((a, b) => b - a);
  const k = Math.max(1, Math.ceil(n * share));
  const worst = mean(sorted.slice(0, k));
  return worst > 0 ? 1000 / worst : 0;
}

export function summarize(rows: Row[], frameMs: ArrayLike<number>): Summary | null {
  if (!rows.length) return null;
  const fps = rows.map((r) => r.fps);
  const sorted = Array.from(frameMs).sort((a, b) => a - b);
  return {
    seconds: rows.length,
    avgFps: mean(fps),
    minFps: Math.min(...fps),
    maxFps: Math.max(...fps),
    low1: lowFps(frameMs, 0.01),
    low01: lowFps(frameMs, 0.001),
    avgMs: sorted.length ? mean(sorted) : 0,
    p99Ms: sorted.length ? sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.99))] : 0,
    jank: rows.reduce((t, r) => t + r.jank, 0),
    bigJank: rows.reduce((t, r) => t + r.bigJank, 0),
    dropped: rows.reduce((t, r) => t + r.dropped, 0),
    avgCpu: avgOf(rows, (r) => r.cpu),
    avgPowerW: avgOf(rows, (r) => (r.powerW == null ? null : Math.abs(r.powerW))),
    maxSocC: maxOf(rows, (r) => r.socC),
    maxBatC: maxOf(rows, (r) => r.batC),
    avgTsFps: avgOf(rows, (r) => r.tsFps),
  };
}

const csvCell = (v: unknown) => {
  if (v == null) return '';
  const s = typeof v === 'number' ? String(Math.round(v * 1000) / 1000) : String(v);
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

export function rowsToCsv(rows: Row[], pkg: string | null, apiName: string | null): string {
  const nCl = Math.max(0, ...rows.map((r) => r.cl.length));
  const clHead: string[] = [];
  for (let i = 0; i < nCl; i++) clHead.push(`cluster${i}_load_percent`, `cluster${i}_mhz`, `cluster${i}_gcycles_per_s`);
  const head = ['time_s', 'fps', 'timestats_fps', 'avg_frame_ms', 'max_frame_ms', 'jank', 'big_jank', 'dropped', 'cpu_percent', 'cpu_max_mhz', 'gpu_load_percent', 'gpu_mhz', 'ram_percent', 'power_w', 'battery_percent', 'battery_c', 'soc_c', ...clHead, 'package', 'graphics_api'];
  const lines = [head.join(',')];
  for (const r of rows) {
    const cl: (number | null)[] = [];
    for (let i = 0; i < nCl; i++) cl.push(r.cl[i]?.load ?? null, r.cl[i]?.mhz ?? null, r.cl[i]?.gcps ?? null);
    lines.push([r.t, r.fps, r.tsFps, r.avgMs, r.maxMs, r.jank, r.bigJank, r.dropped, r.cpu, r.cpuMhz, r.gpuLoad, r.gpuMhz, r.ramPct, r.powerW, r.batPct, r.batC, r.socC, ...cl, pkg, apiName].map(csvCell).join(','));
  }
  // BOM so Excel reads UTF-8 and the header correctly
  return '\uFEFF' + lines.join('\r\n') + '\r\n';
}

export const PALETTE = ['var(--safe)', 'var(--accent)', 'var(--expert)', 'var(--danger)', '#a855f7', '#14b8a6'];
export const TOTAL = 'total';
const HIDE_KEY = 'yaat.perf.hiddenClusters';

/** "0–3 · 2.0 GHz" for a CPU cluster. */
export function clusterName(clusters: PerfInfo['clusters'], i: number): string {
  const c = clusters[i];
  if (!c || !c.cores.length) return `#${i}`;
  const a = Math.min(...c.cores);
  const b = Math.max(...c.cores);
  return `${a === b ? a : `${a}–${b}`} · ${(c.maxKhz / 1e6).toFixed(1)} GHz`;
}

/** Which cluster lines are hidden in the CPU charts (shared by the Monitor and the recording tab, remembered). */
class ClusterView {
  hidden = $state<string[]>(
    (() => {
      try {
        return JSON.parse(localStorage.getItem(HIDE_KEY) ?? '[]');
      } catch {
        return [];
      }
    })(),
  );
  shown = (k: string) => !this.hidden.includes(k);
  toggle(k: string) {
    this.hidden = this.hidden.includes(k) ? this.hidden.filter((x) => x !== k) : [...this.hidden, k];
    try {
      localStorage.setItem(HIDE_KEY, JSON.stringify(this.hidden));
    } catch {
      /* not remembered */
    }
  }
}
export const clView = new ClusterView();

class Recorder {
  active = $state(false);
  rows = $state.raw<Row[]>([]);
  frameCount = $state(0);
  pkg = $state<string | null>(null);
  api = $state<string | null>(null);
  gaps = $state(0);
  err = $state('');
  /** Frame times of the whole session, in order. Plain array: it grows by ~100 values a second. */
  frames: number[] = [];

  /** CPU clusters of the phone (from perfInfo), used to split the CPU charts. */
  clusters = $state.raw<PerfInfo['clusters']>([]);

  private perf: PerfSample | null = null;
  private offs: Array<Promise<() => void>> = [];

  private stat(p: PerfSample): Live {
    const cl: ClusterStat[] = this.clusters.map((c) => {
      const cores = c.cores.map((i) => p.cores[i]).filter(Boolean);
      if (!cores.length) return { load: 0, mhz: 0, gcps: 0 };
      const load = cores.reduce((t, x) => t + x.load, 0) / cores.length;
      const mhz = cores.reduce((t, x) => t + (x.khz ?? 0), 0) / cores.length / 1000;
      const gcps = cores.reduce((t, x) => t + ((x.khz ?? 0) / 1e6) * (x.load / 100), 0);
      return { load, mhz, gcps };
    });
    const pw = p.battery?.powerW;
    return {
      cpu: p.cpu ?? null,
      cl,
      gpuLoad: p.gpu?.load ?? null,
      gpuMhz: p.gpu?.khz ? p.gpu.khz / 1000 : null,
      powerW: pw == null ? null : Math.abs(pw),
      batPct: p.battery?.level ?? null,
    };
  }

  async start(serial: string, pinned: string) {
    if (this.active) return;
    this.clear();
    this.err = '';
    this.active = true;
    api.perfInfo(serial).then((i) => (this.clusters = i.clusters)).catch(() => {});
    this.offs = [
      on<PerfSample>('perf:sample', (s) => (this.perf = s)),
      on<FpsSample>('fps:sample', (s) => this.onFps(s)),
      on<string | null>('fps:end', (e) => {
        if (e) this.err = e;
        this.finish();
      }),
    ];
    try {
      await api.perfStart(serial, 1000, false);
      await api.fpsStart(serial, pinned.trim() || undefined);
    } catch (e) {
      this.err = errText(e);
      this.finish();
    }
  }

  async stop() {
    if (!this.active) return;
    await Promise.allSettled([api.fpsStop(), api.perfStop()]);
    this.finish();
  }

  private finish() {
    this.active = false;
    this.offs.forEach((p) => p.then((f) => f()));
    this.offs = [];
  }

  clear() {
    this.rows = [];
    this.frames = [];
    this.frameCount = 0;
    this.pkg = null;
    this.api = null;
    this.gaps = 0;
    this.perf = null;
  }

  private onFps(s: FpsSample) {
    const p = this.perf;
    const ramPct = p && p.memTotalKb ? (100 * (p.memTotalKb - p.memAvailKb)) / p.memTotalKb : null;
    const maxKhz = p && p.cores.length ? Math.max(...p.cores.map((c) => c.khz ?? 0)) : 0;
    const row: Row = {
      t: this.rows.length,
      fps: s.fps,
      tsFps: s.tsFps,
      avgMs: s.avgFrameMs,
      maxMs: s.maxFrameMs,
      jank: s.jank,
      bigJank: s.bigJank,
      dropped: s.dropped,
      ...(p ? this.stat(p) : { cpu: null, cl: [], gpuLoad: null, gpuMhz: null, powerW: null, batPct: null }),
      cpuMhz: maxKhz ? maxKhz / 1000 : null,
      ramPct,
      batC: p?.battery?.tempC ?? null,
      socC: p?.socC ?? null,
    };
    this.rows = [...this.rows, row];
    for (const f of s.frameMs) this.frames.push(f);
    this.frameCount = this.frames.length;
    if (s.package) this.pkg = s.package;
    if (s.api) this.api = s.api;
    this.gaps = s.gaps;
  }
}

export const rec = new Recorder();
