<script lang="ts">
  import { tr } from '../lib/i18n.svelte';
  import { onMount, untrack } from 'svelte';
  import { app } from '../lib/store.svelte';
  import { api, on, errText } from '../lib/api';
  import type { DeviceInfo, ScrcpyOptions, ScrcpyStatus } from '../lib/types';
  import Icon from '../lib/Icon.svelte';
  import Toggle from '../lib/Toggle.svelte';

  /** Short side of the picture; the backend converts it to scrcpy's long-side `--max-size`. */
  const SIZES = [
    [0, tr('Gốc của máy')], [1440, '1440p (2K)'], [1080, '1080p (Full HD)'], [900, '900p'], [720, '720p (HD)'], [540, '540p'], [480, '480p'],
  ] as const;
  const FPS = [[0, tr('Mặc định')], [15, '15'], [24, '24'], [30, '30'], [60, '60'], [90, '90'], [120, '120'], [144, '144']] as const;
  const CODECS = [['h264', tr('H.264 — tương thích nhất')], ['h265', tr('H.265 — nhẹ băng thông')], ['av1', tr('AV1 — máy rất mới')]] as const;
  const ROT = [['auto', tr('Tự động')], ['0', '0°'], ['90', '90°'], ['180', '180°'], ['270', '270°']] as const;
  const RENDER = [['auto', tr('Tự động')], ['direct3d', 'Direct3D'], ['opengl', 'OpenGL'], ['opengles2', 'OpenGL ES 2'], ['opengles', 'OpenGL ES'], ['software', tr('Phần mềm (CPU)')]] as const;
  const ASRC = [['output', tr('Âm thanh hệ thống (Android 11+)')], ['playback', tr('Âm thanh từ app (Android 13+)')], ['mic', tr('Micro điện thoại')]] as const;
  const DUP = [
    ['off', tr('Tắt (điện thoại im, nghe qua PC)')],
    ['media', tr('Giữ tiếng trên điện thoại: chỉ nhạc/video')],
    ['game', tr('Giữ tiếng: nhạc + game')],
    ['game+voice', tr('Giữ tiếng: game + voice chat')],
    ['all', tr('Giữ tiếng: tất cả')],
  ] as const;
  const HWDEC = [['auto', tr('Tự động (khuyên dùng)')], ['d3d11va', 'D3D11 (GPU Windows)'], ['disabled', tr('Tắt (CPU)')]] as const;
  const ACODEC = [['opus', tr('Opus (nhẹ, chất lượng tốt)')], ['aac', 'AAC'], ['flac', tr('FLAC (không mất dữ liệu)')], ['raw', tr('Raw (nặng nhất)')]] as const;

  let opts = $state<ScrcpyOptions | null>(null);
  let status = $state<ScrcpyStatus | null>(null);
  let running = $state<Set<string>>(new Set());
  let busy = $state(false);
  let updating = $state(false);
  let preview = $state('');
  let log = $state<string[]>([]);
  let showLog = $state(false);
  let info = $state<DeviceInfo | null>(null);

  const androidVer = (sdk: number) => (sdk >= 33 ? sdk - 20 : ({ 32: '12L', 31: '12', 30: '11', 29: '10', 28: '9' } as Record<number, string>)[sdk] ?? '?');
  const canAudio = $derived(!info || info.sdk === 0 || info.sdk >= 30);
  const canDup = $derived(!info || info.sdk === 0 || info.sdk >= 33);

  /** One-click starting points; they adapt to what the phone supports. */
  const PRESETS = [
    { id: 'balanced', name: tr('Cân bằng'), hint: '1080p · H.264 · 12 Mbps · 60 fps', set: { shortSide: 1080, codec: 'h264', bitrateMbps: 12, maxFps: 60, videoBufferMs: 0 } },
    { id: 'game', name: tr('Chơi game'), hint: tr('720p · 16 Mbps · 120 fps · độ trễ thấp, giữ voice chat'), set: { shortSide: 720, codec: 'h264', bitrateMbps: 16, maxFps: 120, videoBufferMs: 0, stayAwake: true, screenOff: false, audioDup: 'game+voice' } },
    { id: 'quality', name: tr('Chất lượng cao'), hint: tr('Gốc · H.265 · 24 Mbps · 120 fps (USB / Wi-Fi 5GHz)'), set: { shortSide: 0, codec: 'h265', bitrateMbps: 24, maxFps: 120, videoBufferMs: 0 } },
    { id: 'saver', name: tr('Tiết kiệm Wi-Fi'), hint: '540p · H.265 · 4 Mbps · 30 fps', set: { shortSide: 540, codec: 'h265', bitrateMbps: 4, maxFps: 30, videoBufferMs: 0 } },
  ] as const;

  function applyPreset(id: string) {
    const p = PRESETS.find((x) => x.id === id);
    if (!p || !opts) return;
    const set: Partial<ScrcpyOptions> = { ...p.set };
    if (!canAudio) set.audio = false;
    if (!canDup && set.audioDup) set.audioDup = 'off';
    Object.assign(opts, set);
    app.toast('info', tr('Đã áp dụng “{name}”', { name: p.name }));
  }

  const isRunning = $derived(!!app.serial && running.has(app.serial));

  async function loadStatus() {
    try {
      status = await api.scrcpyStatus();
    } catch (e) {
      app.toast('error', errText(e));
    }
  }

  onMount(() => {
    api.scrcpyGetOptions().then((o) => (opts = o));
    api.scrcpyRunning().then((l) => (running = new Set(l)));
    loadStatus();
    const offs = [
      on<{ serial: string; running: boolean; code: number | null }>('scrcpy:state', (s) => {
        const r = new Set(running);
        s.running ? r.add(s.serial) : r.delete(s.serial);
        running = r;
        if (!s.running && s.code && s.code !== 0 && s.serial === app.serial) {
          showLog = true;
          app.toast('error', tr('scrcpy dừng với mã {code}, xem nhật ký bên dưới', { code: s.code }));
        }
      }),
      on<[string, string]>('scrcpy:log', ([serial, line]) => {
        if (serial === app.serial) log = [...log.slice(-199), line];
      }),
      on('scrcpy:updated', () => {
        app.toast('info', tr('Đã cập nhật scrcpy'));
        loadStatus();
      }),
    ];
    return () => offs.forEach((o) => o.then((f) => f()));
  });

  // Save + refresh the command preview whenever an option changes.
  $effect(() => {
    if (!opts) return;
    const snapshot = $state.snapshot(opts) as ScrcpyOptions;
    const serial = app.serial ?? 'SERIAL';
    const t = setTimeout(() => {
      api.scrcpySetOptions(snapshot).catch(() => {});
      api.scrcpyPreview(serial, snapshot).then((p) => (preview = p)).catch((e) => (preview = errText(e)));
    }, 300);
    return () => clearTimeout(t);
  });

  $effect(() => {
    const s = app.serial;
    untrack(() => (log = []));
    info = null;
    if (s) api.scrcpyDeviceInfo(s).then((d) => app.serial === s && (info = d)).catch(() => {});
  });

  async function start() {
    if (!app.serial || !opts) return;
    busy = true;
    log = [];
    try {
      await api.scrcpyStart(app.serial, $state.snapshot(opts) as ScrcpyOptions);
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      busy = false;
    }
  }

  async function stop() {
    if (app.serial) await api.scrcpyStop(app.serial).catch(() => {});
  }

  async function update(force: boolean) {
    updating = true;
    try {
      const o = await api.scrcpyUpdate(force);
      app.toast('ok', tr(o.message));
      await loadStatus();
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      updating = false;
    }
  }

  const label = (cls = '') => `mb-1 block text-[12px] font-medium text-muted ${cls}`;
</script>

<div class="h-full overflow-y-auto p-6">
  <div class="mx-auto flex max-w-5xl flex-col gap-4">
    <div class="flex flex-wrap items-center gap-3">
      <div class="min-w-0 flex-1">
        <h1 class="text-lg font-semibold">{tr('Phản chiếu màn hình')}</h1>
        <p class="text-[13px] text-muted">{tr('Chiếu và điều khiển điện thoại trên máy tính bằng scrcpy. Chỉnh xong bấm Bắt đầu, cài đặt được nhớ cho lần sau.')}</p>
      </div>
      {#if isRunning}
        <button class="btn btn-danger" onclick={stop}><Icon name="power" size={16} /> {tr('Dừng')}</button>
      {:else}
        <button class="btn btn-primary" onclick={start} disabled={!app.serial || !status?.installed || busy || !opts}>
          <Icon name="play" size={16} /> {busy ? tr('Đang mở…') : tr('Bắt đầu chiếu')}
        </button>
      {/if}
    </div>

    <!-- scrcpy binary -->
    <section class="card flex flex-wrap items-center gap-3 p-4">
      <div class="min-w-0 flex-1">
        <div class="font-medium">
          scrcpy {status?.version ? `v${status.version}` : ''}
          {#if status && !status.installed}<span class="badge bg-danger-soft text-danger">{tr('Chưa có')}</span>{/if}
          {#if status?.source === 'managed'}<span class="badge bg-accent-soft text-accent">{tr('App tự quản lý')}</span>{/if}
          {#if status?.source === 'path'}<span class="badge bg-unknown-soft text-unknown">{tr('Dùng bản trong PATH')}</span>{/if}
        </div>
        <div class="selectable truncate font-mono text-[12px] text-muted">
          {status?.path ?? tr('Bấm “Tải scrcpy” để app tự tải bản chính hãng từ GitHub.')}
        </div>
      </div>
      <label class="flex items-center gap-2 text-[13px] text-muted">
        <input type="checkbox" checked={app.config.autoScrcpy} onchange={(e) => app.saveConfig({ autoScrcpy: e.currentTarget.checked })} />
        {tr('Tự tải / cập nhật')}
      </label>
      <button class="btn" disabled={updating} onclick={() => update(true)}>
        {updating ? tr('Đang kiểm tra…') : status?.installed ? tr('Cập nhật scrcpy') : tr('Tải scrcpy')}
      </button>
    </section>

    {#if !app.serial}
      <div class="card p-6 text-center text-muted">{tr('Chưa có thiết bị. Kết nối điện thoại ở tab Wi-Fi hoặc cắm USB.')}</div>
    {/if}

    {#if opts}
      <section class="card p-4">
        <div class="mb-2 flex flex-wrap items-baseline gap-x-3 text-[13px]">
          <span class="font-medium">{tr('Cấu hình nhanh')}</span>
          {#if info && info.sdk}
            <span class="text-muted">{info.model} · Android {androidVer(info.sdk)} · {info.width}{tr('×')}{info.height}</span>
            {#if !canAudio}<span class="text-expert">{tr('Android dưới 11 không chuyển được âm thanh')}</span>{:else if !canDup}<span class="text-muted">{tr('Giữ tiếng trên điện thoại cần Android 13+')}</span>{/if}
          {/if}
        </div>
        <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
          {#each PRESETS as p}
            <button class="rounded-lg border border-border bg-surface-2 p-3 text-left transition-colors hover:border-accent" onclick={() => applyPreset(p.id)}>
              <div class="text-[13px] font-medium">{p.name}</div>
              <div class="text-[11px] text-muted">{p.hint}</div>
            </button>
          {/each}
        </div>
      </section>

      <div class="grid gap-4 md:grid-cols-2">
        <!-- video -->
        <section class="card p-4">
          <h2 class="mb-3 flex items-center gap-2 text-[14px] font-semibold"><Icon name="monitor" size={16} /> {tr('Hình ảnh')}</h2>
          <div class="grid grid-cols-2 gap-3">
            <div>
              <label class={label()} for="sz">{tr('Độ phân giải (cạnh ngắn)')}</label>
              <select id="sz" class="input w-full" bind:value={opts.shortSide}>{#each SIZES as [v, t]}<option value={v}>{t}</option>{/each}</select>
            </div>
            <div>
              <label class={label()} for="fps">{tr('FPS tối đa')}</label>
              <select id="fps" class="input w-full" bind:value={opts.maxFps}>{#each FPS as [v, t]}<option value={v}>{t}</option>{/each}</select>
            </div>
            <div class="col-span-2">
              <label class={label()} for="codec">Codec video</label>
              <select id="codec" class="input w-full" bind:value={opts.codec}>{#each CODECS as [v, t]}<option value={v}>{t}</option>{/each}</select>
            </div>
            <div class="col-span-2">
              <label class={label()} for="br">Bitrate: <b class="text-text">{opts.bitrateMbps} Mbps</b></label>
              <input id="br" type="range" min="1" max="80" step="1" class="w-full accent-[var(--color-accent)]" bind:value={opts.bitrateMbps} />
              <div class="text-[11px] text-muted">{tr('Wi-Fi yếu: 2–6. USB hoặc Wi-Fi 5GHz tốt: 10–30.')}</div>
            </div>
            <div>
              <label class={label()} for="rot">{tr('Xoay màn hình')}</label>
              <select id="rot" class="input w-full" bind:value={opts.rotation}>{#each ROT as [v, t]}<option value={v}>{t}</option>{/each}</select>
            </div>
            <div>
              <label class={label()} for="rd">Renderer</label>
              <select id="rd" class="input w-full" bind:value={opts.renderer}>{#each RENDER as [v, t]}<option value={v}>{t}</option>{/each}</select>
            </div>
            <div class="col-span-2">
              <label class={label()} for="hw">{tr('Giải mã video trên PC')}</label>
              <select id="hw" class="input w-full" bind:value={opts.hwdec}>{#each HWDEC as [v, t]}<option value={v}>{t}</option>{/each}</select>
            </div>
            <div class="col-span-2">
              <label class={label()} for="vb">{tr('Bộ đệm video (ms). Tăng nếu giật, 0 = độ trễ thấp nhất')}</label>
              <input id="vb" type="number" min="0" max="2000" class="input w-full" bind:value={opts.videoBufferMs} />
            </div>
          </div>
        </section>

        <!-- audio + behaviour -->
        <div class="flex flex-col gap-4">
          <section class="card p-4">
            <h2 class="mb-2 flex items-center gap-2 text-[14px] font-semibold"><Icon name="play" size={16} /> {tr('Âm thanh')}</h2>
            <Toggle label={tr('Chuyển âm thanh về máy tính')} hint={tr('Tắt nếu máy dưới Android 11 hoặc không cần tiếng')} bind:checked={opts.audio} disabled={!canAudio} />
            <div class="mt-2 grid grid-cols-2 gap-3 {opts.audio ? '' : 'pointer-events-none opacity-40'}">
              <div class="col-span-2">
                <label class={label()} for="du">{tr('Vẫn phát tiếng trên điện thoại (Android 13+, scrcpy 5)')}</label>
                <select id="du" class="input w-full" bind:value={opts.audioDup} disabled={!canDup}>{#each DUP as [v, t]}<option value={v}>{t}</option>{/each}</select>
                <div class="text-[11px] text-muted">{tr('Muốn vừa voice chat trong game vừa thu tiếng game về PC: chọn “game + voice chat”. App nào chặn thu âm thì PC không nghe được.')}</div>
              </div>
              <div class="col-span-2 {opts.audioDup !== 'off' ? 'pointer-events-none opacity-40' : ''}">
                <label class={label()} for="as">{tr('Nguồn âm thanh')}</label>
                <select id="as" class="input w-full" bind:value={opts.audioSource}>{#each ASRC as [v, t]}<option value={v}>{t}</option>{/each}</select>
              </div>
              <div>
                <label class={label()} for="ac">{tr('Codec âm thanh')}</label>
                <select id="ac" class="input w-full" bind:value={opts.audioCodec}>{#each ACODEC as [v, t]}<option value={v}>{t}</option>{/each}</select>
              </div>
              <div>
                <label class={label()} for="ab">{tr('Bộ đệm âm thanh (ms)')}</label>
                <input id="ab" type="number" min="0" max="2000" class="input w-full" bind:value={opts.audioBufferMs} />
              </div>
            </div>
          </section>

          <section class="card p-4">
            <h2 class="mb-2 flex items-center gap-2 text-[14px] font-semibold"><Icon name="settings" size={16} /> {tr('Phiên chiếu')}</h2>
            <Toggle label={tr('Giữ máy luôn sáng')} hint={tr('Không tự tắt màn hình khi đang cắm sạc')} bind:checked={opts.stayAwake} />
            <Toggle label={tr('Tắt màn hình điện thoại')} hint={tr('Chiếu nhưng màn hình máy tắt, đỡ hao pin')} bind:checked={opts.screenOff} />
            <Toggle label={tr('Chỉ xem (không điều khiển)')} hint={tr('Chuột và bàn phím không tác động lên máy')} bind:checked={opts.viewOnly} />
            <Toggle label={tr('Hiện chạm')} hint={tr('Hiển thị điểm chạm trên màn hình')} bind:checked={opts.showTouches} />
            <Toggle label={tr('Luôn trên cùng')} bind:checked={opts.alwaysOnTop} />
            <Toggle label={tr('Toàn màn hình')} bind:checked={opts.fullscreen} />
            <Toggle label={tr('Không viền cửa sổ')} bind:checked={opts.borderless} />
          </section>
        </div>

        <!-- record -->
        <section class="card p-4 md:col-span-2">
          <Toggle label={tr('Quay màn hình khi chiếu')} hint={tr('Lưu thành file .mkv (giữ được mọi codec)')} bind:checked={opts.record} />
          <div class="mt-2 {opts.record ? '' : 'pointer-events-none opacity-40'}">
            <label class={label()} for="rp">{tr('Thư mục lưu (để trống = thư mục Videos của bạn)')}</label>
            <input id="rp" class="input w-full font-mono" placeholder="C:\Users\you\Videos" bind:value={opts.recordDir} />
          </div>
          <div class="mt-3">
            <label class={label()} for="ex">{tr('Tham số scrcpy thêm (nâng cao, cách nhau bằng dấu cách)')}</label>
            <input id="ex" class="input w-full font-mono" placeholder="--no-clipboard-autosync --window-title=Phone" bind:value={opts.extra} />
          </div>
        </section>
      </div>

      <section class="card p-4">
        <div class="mb-1 text-[12px] font-medium text-muted">{tr('Lệnh sẽ chạy')}</div>
        <div class="selectable break-all font-mono text-[12px]">{preview}</div>
      </section>

      <section class="card p-4">
        <button class="flex w-full items-center justify-between text-[13px] font-medium" onclick={() => (showLog = !showLog)}>
          <span>{tr('Nhật ký scrcpy')} {log.length ? `(${log.length})` : ''}</span><span class="text-muted">{showLog ? tr('Ẩn') : tr('Hiện')}</span>
        </button>
        {#if showLog}
          <pre class="selectable mt-2 max-h-60 overflow-auto rounded-lg bg-surface-2 p-3 font-mono text-[12px] leading-relaxed">{log.join('\n') || tr('Chưa có dữ liệu.')}</pre>
        {/if}
      </section>
    {/if}
  </div>
</div>
