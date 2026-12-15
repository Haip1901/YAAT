<script lang="ts">
  import { tr } from '../lib/i18n.svelte';
  import { onMount } from 'svelte';
  import QRCode from 'qrcode';
  import { app } from '../lib/store.svelte';
  import { api, on, errText } from '../lib/api';
  import type { Diagnosis, PairTarget, QrSession, WifiEvent } from '../lib/types';
  import Icon from '../lib/Icon.svelte';

  let qr = $state<QrSession | null>(null);
  let qrSvg = $state('');
  let status = $state<WifiEvent | null>(null);
  let busy = $state<string | null>(null);
  let connectAddr = $state('');
  let pairAddr = $state('');
  let pairCode = $state('');
  let tcpipResult = $state<string | null>(null);
  let diag = $state<Diagnosis | null>(null);
  let diagBusy = $state(false);
  async function runDiag() {
    diagBusy = true;
    try {
      diag = await api.wifiDiagnose();
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      diagBusy = false;
    }
  }
  let targets = $state<PairTarget[]>([]);
  let codes = $state<Record<string, string>>({});
  const key = (t: PairTarget) => `${t.ip}:${t.port}`;

  const waiting = $derived(!!qr && status?.stage !== 'done' && status?.stage !== 'error');
  const usb = $derived(app.readyDevices.filter((d) => d.transport === 'usb'));
  const wireless = $derived(app.devices.filter((d) => d.transport === 'wifi'));
  let tcpipSerial = $state<string>('');
  $effect(() => {
    if (!usb.some((d) => d.serial === tcpipSerial)) tcpipSerial = usb[0]?.serial ?? '';
  });

  async function submitCode(t: PairTarget) {
    const code = (codes[key(t)] ?? '').trim();
    busy = 'code:' + key(t);
    try {
      const serial = await api.wifiPairCode(t.ip, t.port, code);
      app.toast('ok', tr('Đã ghép nối và kết nối {serial}', { serial }));
      codes = {};
      await app.refreshDevices();
      await app.selectDevice(serial);
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      busy = null;
    }
  }

  onMount(() => {
    const offScan = on<PairTarget[]>('wifi:pairing', (l) => (targets = l));
    api.wifiScanStart().catch(() => {});
    const off = on<WifiEvent>('wifi:event', async (e) => {
      status = e;
      if (e.stage === 'done' && e.serial) {
        app.toast('ok', tr(e.message));
        await app.refreshDevices();
        await app.selectDevice(e.serial);
        qr = null;
      }
    });
    return () => {
      off.then((f) => f());
      offScan.then((f) => f());
      api.wifiScanStop().catch(() => {});
      if (qr) api.wifiQrCancel().catch(() => {});
    };
  });

  async function startQr() {
    status = null;
    try {
      qr = await api.wifiQrStart();
      qrSvg = await QRCode.toString(qr.payload, { type: 'svg', margin: 1, width: 232 });
    } catch (e) {
      qr = null;
      app.toast('error', errText(e));
    }
  }

  async function cancelQr() {
    await api.wifiQrCancel().catch(() => {});
    qr = null;
    status = null;
  }

  async function run(name: string, fn: () => Promise<unknown>, okText?: string) {
    busy = name;
    try {
      await fn();
      if (okText) app.toast('ok', okText);
      await app.refreshDevices();
    } catch (e) {
      app.toast('error', errText(e));
    } finally {
      busy = null;
    }
  }

  async function tcpip() {
    tcpipResult = null;
    await run('tcpip', async () => {
      tcpipResult = await api.wifiTcpip(tcpipSerial);
      await app.refreshDevices();
      await app.selectDevice(tcpipResult);
    });
  }
</script>

<div class="selectable h-full overflow-y-auto px-5 py-4">
  <div class="mx-auto grid max-w-5xl gap-4 lg:grid-cols-2">
    <!-- pairing code, auto-discovered -->
    <section class="card p-5 lg:col-span-2">
      <h2 class="mb-1 flex items-center gap-2 text-[15px] font-semibold"><Icon name="phone" size={18} />{tr('Ghép nối bằng mã 6 số (tự dò máy)')}</h2>
      <p class="mb-3 text-[13px] text-muted">
        {tr('Trên điện thoại:')} <b class="text-text">{tr('Gỡ lỗi không dây → Ghép nối thiết bị bằng mã ghép nối')}</b> {tr('và giữ nguyên màn hình đó. Máy sẽ hiện ở đây, bạn chỉ cần gõ mã.')}
      </p>
      {#if targets.length === 0}
        <div class="flex items-center gap-2 rounded-lg bg-surface-2 p-3 text-[13px] text-muted">
          <span class="inline-block h-2 w-2 animate-pulse rounded-full bg-accent"></span>
          {tr('Đang tìm máy đang chờ ghép nối trong mạng…')}
        </div>
      {:else}
        <ul class="space-y-2">
          {#each targets as t (key(t))}
            <li>
              <form class="flex flex-wrap items-center gap-2 rounded-lg bg-surface-2 p-3" onsubmit={(e) => { e.preventDefault(); submitCode(t); }}>
                <div class="min-w-0 flex-1">
                  <div class="truncate font-medium">{t.name || tr('Điện thoại')}</div>
                  <div class="font-mono text-xs text-muted">{key(t)}</div>
                </div>
                <input class="input w-32 text-center font-mono tracking-widest" placeholder="123456" inputmode="numeric" maxlength="6" bind:value={codes[key(t)]} />
                <button class="btn btn-primary" disabled={(codes[key(t)] ?? '').trim().length !== 6 || busy === 'code:' + key(t)}>
                  {busy === 'code:' + key(t) ? tr('Đang ghép nối…') : tr('Ghép nối & kết nối')}
                </button>
              </form>
            </li>
          {/each}
        </ul>
      {/if}
    </section>

    <!-- QR -->
    <section class="card p-5">
      <h2 class="mb-1 flex items-center gap-2 text-[15px] font-semibold"><Icon name="qr" size={18} />{tr('Ghép nối bằng mã QR')}</h2>
      <p class="mb-4 text-[13px] text-muted">{tr('Android 11 trở lên. Máy tính và điện thoại phải cùng mạng Wi-Fi.')}</p>
      {#if !qr}
        <ol class="mb-4 list-decimal space-y-1 pl-5 text-[13px] text-muted">
          <li>{tr('Vào')} <b class="text-text">{tr('Cài đặt → Tuỳ chọn nhà phát triển → Gỡ lỗi không dây')}</b>.</li>
          <li>{tr('Chọn')} <b class="text-text">{tr('Ghép nối thiết bị bằng mã QR')}</b>.</li>
          <li>{tr('Bấm nút bên dưới rồi quét mã.')}</li>
        </ol>
        <button class="btn btn-primary" onclick={startQr}><Icon name="qr" size={16} />{tr('Tạo mã QR')}</button>
      {:else}
        <div class="flex flex-col items-center gap-3">
          <div class="rounded-xl bg-white p-2">{@html qrSvg}</div>
          <div class="flex items-center gap-2 text-[13px] {status?.stage === 'error' ? 'text-danger' : 'text-muted'}">
            {#if waiting}<span class="inline-block h-2 w-2 animate-pulse rounded-full bg-accent"></span>{/if}
            {status?.message ? tr(status.message) : tr('Đang khởi động…')}
          </div>
          <div class="flex gap-2">
            {#if status?.stage === 'error'}<button class="btn btn-primary" onclick={startQr}>{tr('Tạo lại mã')}</button>{/if}
            <button class="btn" onclick={cancelQr}>{tr('Huỷ')}</button>
          </div>
        </div>
      {/if}
    </section>

    <!-- tcpip -->
    <section class="card p-5">
      <h2 class="mb-1 flex items-center gap-2 text-[15px] font-semibold"><Icon name="usb" size={18} />{tr('Bật Wi-Fi ADB bằng cáp (tcpip {tcpipPort})', { tcpipPort: app.config.tcpipPort })}</h2>
      <p class="mb-4 text-[13px] text-muted">{tr('Cách cổ điển, chạy trên mọi Android. Cắm USB một lần, sau đó rút cáp và dùng không dây.')}</p>
      {#if usb.length === 0}
        <p class="rounded-lg bg-surface-2 p-3 text-[13px] text-muted">{tr('Chưa thấy thiết bị USB. Cắm cáp, bật Gỡ lỗi USB và cho phép máy tính này.')}</p>
      {:else}
        <div class="flex flex-wrap items-center gap-2">
          <select class="input min-w-0 flex-1" bind:value={tcpipSerial}>
            {#each usb as d (d.serial)}<option value={d.serial}>{d.model?.replace(/_/g, " ") ?? d.serial}</option>{/each}
          </select>
          <button class="btn btn-primary" disabled={busy === 'tcpip' || !tcpipSerial} onclick={tcpip}>
            {busy === 'tcpip' ? tr('Đang bật…') : tr('Bật & kết nối')}
          </button>
        </div>
        {#if tcpipResult}<p class="mt-3 text-[13px] text-safe">{tr('Đã kết nối {tcpipResult}. Bạn có thể rút cáp USB.', { tcpipResult })}</p>{/if}
      {/if}
    </section>

    <!-- manual -->
    <section class="card p-5">
      <h2 class="mb-3 text-[15px] font-semibold">{tr('Kết nối thủ công')}</h2>
      <form class="mb-4 flex gap-2" onsubmit={(e) => { e.preventDefault(); run('connect', () => api.wifiConnect(connectAddr), tr('Đã kết nối')); }}>
        <input class="input flex-1" placeholder="192.168.1.20:5555" bind:value={connectAddr} />
        <button class="btn btn-primary" disabled={!connectAddr.trim() || busy === 'connect'}>{tr('Kết nối')}</button>
      </form>
      <div class="mb-1 text-xs font-semibold text-muted uppercase">{tr('Ghép nối bằng mã 6 số')}</div>
      <form class="flex flex-wrap gap-2" onsubmit={(e) => { e.preventDefault(); run('pair', () => api.wifiPairManual(pairAddr, pairCode), tr('Ghép nối thành công, giờ hãy kết nối bằng địa chỉ ở màn hình Gỡ lỗi không dây')); }}>
        <input class="input min-w-0 flex-1" placeholder={tr('IP:cổng ghép nối')} bind:value={pairAddr} />
        <input class="input w-28" placeholder={tr('Mã')} inputmode="numeric" bind:value={pairCode} />
        <button class="btn" disabled={!pairAddr.trim() || !pairCode.trim() || busy === 'pair'}>{tr('Ghép nối')}</button>
      </form>
    </section>

    <!-- connected wireless -->
    <section class="card p-5">
      <h2 class="mb-3 text-[15px] font-semibold">{tr('Thiết bị không dây đang kết nối')}</h2>
      {#if wireless.length === 0}
        <p class="text-[13px] text-muted">{tr('Chưa có thiết bị nào.')}</p>
      {:else}
        <ul class="divide-y divide-border">
          {#each wireless as d (d.serial)}
            <li class="flex items-center justify-between gap-2 py-2">
              <div class="min-w-0"><div class="truncate font-medium">{d.model?.replace(/_/g, ' ') ?? tr('Thiết bị')}</div><div class="truncate font-mono text-xs text-muted">{d.serial}</div></div>
              <button class="btn" disabled={busy === 'disc'} onclick={() => run('disc', () => api.wifiDisconnect(d.serial))}>{tr('Ngắt')}</button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>

    <!-- diagnostics -->
    <section class="card p-5 lg:col-span-2">
      <div class="flex flex-wrap items-center gap-3">
        <div class="min-w-0 flex-1">
          <h2 class="text-[15px] font-semibold">{tr('Hay mất kết nối Wi-Fi?')}</h2>
          <p class="text-[13px] text-muted">{tr('App tự nối lại thiết bị Wi-Fi mỗi vài giây (cả cổng gỡ lỗi không dây lẫn địa chỉ tcpip đã nhớ). Nếu vẫn lỗi, bấm chẩn đoán để biết do tường lửa, mạng hay điện thoại.')}</p>
        </div>
        <label class="flex items-center gap-2 text-[13px] text-muted">
          <input type="checkbox" checked={app.config.autoWifiReconnect} onchange={(e) => app.saveConfig({ autoWifiReconnect: e.currentTarget.checked })} /> {tr('Tự nối lại')}
        </label>
        <button class="btn" disabled={diagBusy} onclick={runDiag}>{diagBusy ? tr('Đang kiểm tra…') : tr('Chẩn đoán Wi-Fi')}</button>
      </div>
      {#if diag}
        <ul class="mt-3 space-y-1.5 text-[13px]">
          {#each diag.hints as h}<li class="rounded-lg bg-surface-2 px-3 py-2">{tr(h)}</li>{/each}
        </ul>
        <details class="mt-2 text-[12px] text-muted">
          <summary class="cursor-pointer">{tr('Chi tiết kỹ thuật')}</summary>
          <div class="selectable mt-1 space-y-0.5 font-mono">
            <div>{diag.adbVersion.split('\n')[0]}</div>
            <div>{tr('IP máy tính:')} {diag.localIp ?? '?'}</div>
            <div>mdns check: {diag.mdnsCheck.split('\n')[0]}</div>
            <div>{tr('Dịch vụ kết nối thấy:')} {diag.connectServices.map((s) => `${s.ip}:${s.port}`).join(', ') || tr('không')}</div>
            <div>{tr('Dịch vụ ghép nối thấy:')} {diag.pairingServices.map((s) => `${s.ip}:${s.port}`).join(', ') || tr('không')}</div>
            <div>{tr('Thiết bị:')} {diag.devices.join(', ') || tr('không')}</div>
            <div>{tr('Địa chỉ đã nhớ:')} {diag.known.map(([a, ok]) => tr('{a} ({v})', { a, v: ok ? tr('trả lời') : tr('không trả lời') })).join(', ') || tr('chưa có')}</div>
          </div>
        </details>
      {/if}
    </section>
  </div>
</div>
