// Browser-only fake backend so the UI can be developed/screenshotted without a phone.
// Only reachable through a dynamic import guarded by import.meta.env.DEV.
import type { AppInfo, BackupMeta, Config, Device, Safety, Suspect, WifiEvent } from './types';

type Cb = (p: any) => void;
const bus = new Map<string, Set<Cb>>();
export function mockListen<T>(event: string, cb: (p: T) => void): Promise<() => void> {
  if (!bus.has(event)) bus.set(event, new Set());
  bus.get(event)!.add(cb);
  return Promise.resolve(() => bus.get(event)!.delete(cb));
}
const emit = (event: string, payload: unknown) => bus.get(event)?.forEach((cb) => cb(payload));
let fpsTimer: ReturnType<typeof setInterval> | undefined;
let perfTimer: ReturnType<typeof setInterval> | undefined;
let calibrated = false;
let batFix = { flip: false, scale: 1, dual: false };
let gpuApkInstalled = false;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

const devices: Device[] = [
  { serial: 'R58M12345', state: 'device', model: 'RMX1925', product: 'RMX1925EEA', transport: 'usb' },
  { serial: '192.168.1.20:5555', state: 'device', model: 'Pixel_7', product: 'panther', transport: 'wifi' },
];

const KNOWN: [string, string, Safety, 'user' | 'system', string][] = [
  ['com.samsung.android.bixby.agent', 'Bixby Voice', 'safe', 'system', 'Samsung Bixby.'],
  ['com.samsung.android.app.spage', 'Samsung Free', 'safe', 'system', 'Samsung Free feed.'],
  ['com.samsung.android.arzone', 'AR Zone', 'safe', 'system', 'AR Zone.'],
  ['com.facebook.services', 'Facebook Services', 'safe', 'system', 'Facebook stub.'],
  ['com.google.android.videos', 'Google TV', 'safe', 'system', 'Google TV.'],
  ['com.facebook.katana', 'Facebook', 'advanced', 'user', 'Facebook app. Safe to remove if you do not use it.'],
  ['com.google.android.youtube', 'YouTube', 'advanced', 'system', 'Google YouTube app.'],
  ['com.google.android.gms', 'Google Play services', 'danger', 'system', 'Core Google services. Removing breaks most apps.'],
  ['com.android.vending', 'Google Play Store', 'expert', 'system', 'App store.'],
  ['com.android.chrome', 'Chrome', 'advanced', 'system', 'Google Chrome browser.'],
  ['com.miui.analytics', 'Analytics', 'safe', 'system', 'Xiaomi analytics. Safe to remove.'],
  ['com.heytap.market', 'App Market', 'safe', 'system', 'Oppo app market.'],
  ['com.coloros.weather.service', 'Weather Service', 'safe', 'system', 'ColorOS weather service.'],
  ['com.android.systemui', 'System UI', 'danger', 'system', 'The Android user interface. Do not remove.'],
  ['com.android.settings', 'Settings', 'danger', 'system', 'Android settings.'],
  ['org.telegram.messenger', 'Telegram', 'safe', 'user', ''],
  ['com.spotify.music', 'Spotify', 'safe', 'user', ''],
  ['com.netflix.mediaclient', 'Netflix', 'safe', 'user', ''],
  ['com.google.android.apps.maps', 'Maps', 'advanced', 'system', 'Google Maps.'],
  ['com.android.bluetooth', 'Bluetooth', 'expert', 'system', 'Bluetooth stack.'],
];

function makeApps(): AppInfo[] {
  const out: AppInfo[] = KNOWN.map(([p, , s, kind, d], i) => ({
    package: p, kind, state: i === 6 ? 'uninstalled' : i === 7 ? 'disabled' : 'enabled', versionCode: 100 + i,
    label: null, hasIcon: false, versionName: null, sizeBytes: null, sizeTotal: false, safety: s, uadList: kind === 'system' ? 'Oem' : 'Misc', description: d || null,
    dependencies: i === 1 ? ['com.google.android.gsf'] : [], neededBy: i === 2 ? ['com.google.android.youtube', 'com.android.vending'] : [],
  }));
  const words = ['camera', 'gallery', 'clock', 'notes', 'music', 'video', 'cloud', 'theme', 'wallet', 'health', 'game', 'store'];
  for (let i = 0; i < 420; i++) {
    const w = words[i % words.length];
    const safety = (['safe', 'advanced', 'expert', 'danger', 'unknown'] as Safety[])[i % 5];
    out.push({
      package: `com.vendor.${w}${i}`, kind: i % 4 === 0 ? 'user' : 'system', state: i % 17 === 0 ? 'disabled' : i % 23 === 0 ? 'uninstalled' : 'enabled',
      versionCode: i, label: null, hasIcon: false, versionName: null, sizeBytes: null, sizeTotal: false, safety, uadList: safety === 'unknown' ? null : 'Oem',
      description: safety === 'unknown' ? null : `Vendor ${w} component #${i}.`, dependencies: [], neededBy: [],
    });
  }
  return out;
}

let apps = makeApps();
let config: Config = { adbPath: null, userId: 0, theme: 'system', autoUpdateLists: true, autoBackupBeforeChange: true, tcpipPort: 5555, lastSerial: null, fetchIcons: true, adbServerPort: 5038, autoPlatformTools: true, autoScrcpy: true, autoAppUpdate: true, autoWifiReconnect: true, wifiKnown: [], language: 'auto', accent: '', monet: false };
let backups: BackupMeta[] = [
  { id: '1', name: 'Trước khi debloat', createdAt: 1765300000, serial: 'R58M12345', model: 'RMX1925', userId: 0, total: 435, removed: 0, disabled: 2, auto: false },
];

let suspects: Suspect[] = [
  { package: 'com.qwxz.k8s2', name: 'Chrome', level: 'high', score: 168, state: 'enabled', versionName: '1.0', targetSdk: 19, installer: null, hasLauncher: false, inDb: false, hasIcon: false,
    reasons: [{ text: 'Tự bật cửa sổ từ nền 9 lần trong nhật ký', points: 40 }, { text: 'Tên giống “chrome” nhưng gói không phải của app thật', points: 35 }, { text: 'targetSdk 19 (Android 5 trở xuống), cố tình né giới hạn mới', points: 30 }, { text: 'Không có icon trên màn hình chính', points: 25 }, { text: 'Được phép vẽ đè lên app khác', points: 20 }, { text: 'Tên gói trông như chuỗi ngẫu nhiên', points: 10 }, { text: 'Cài ngoài cửa hàng ứng dụng', points: 10 }] },
  { package: 'com.wifi.booster.pro9', name: 'Wifi Booster', level: 'high', score: 95, state: 'enabled', versionName: '1.2', targetSdk: 22, installer: null, hasLauncher: true, inDb: false, hasIcon: false,
    reasons: [{ text: 'Tự bật cửa sổ từ nền 4 lần trong nhật ký', points: 25 }, { text: 'targetSdk 22 (Android 5 trở xuống), cố tình né giới hạn mới', points: 30 }, { text: 'Được phép vẽ đè lên app khác', points: 20 }, { text: 'Chứa thành phần SDK quảng cáo', points: 10 }, { text: 'Cài ngoài cửa hàng ứng dụng', points: 10 }] },
  { package: 'com.known.toxic', name: 'Super Cleaner', level: 'high', score: 100, state: 'enabled', versionName: '3.0', targetSdk: 28, installer: 'com.android.vending', hasLauncher: true, inDb: true, hasIcon: false,
    reasons: [{ text: 'Có trong database YAAT Ads DB', points: 100 }] },
  { package: 'com.system.update.svc', name: 'System Update', level: 'medium', score: 58, state: 'enabled', versionName: '1.0', targetSdk: 24, installer: null, hasLauncher: false, inDb: false, hasIcon: false,
    reasons: [{ text: 'Tên giống “system update” nhưng gói không phải của app thật', points: 35 }, { text: 'Không có icon trên màn hình chính', points: 25 }] },
  { package: 'com.old.flashlight', name: 'Flashlight', level: 'low', score: 33, state: 'enabled', versionName: '2.1', targetSdk: 25, installer: 'com.android.vending', hasLauncher: true, inDb: false, hasIcon: false,
    reasons: [{ text: 'targetSdk 25 rất cũ', points: 20 }, { text: 'Chứa thành phần SDK quảng cáo', points: 10 }, { text: 'Xin quyền vẽ đè lên app khác', points: 3 }] },
];
let dbCount = 3;
let allow: string[] = ['com.mycorp.'];
const dbi = () => ({ name: 'My Ads DB', community: 12, communityName: 'YAAT Ads DB', path: 'C:\\Users\\you\\AppData\\Roaming\\com.yaat.app\\hai-ads.json', count: dbCount, allow });
let fwOk = false;
let scrcpyOpts: any = { shortSide: 0, codec: 'h264', bitrateMbps: 16, maxFps: 60, rotation: 'auto', renderer: 'auto', audio: true, audioSource: 'output', audioDup: 'off', hwdec: 'auto', audioCodec: 'opus', audioBufferMs: 0, videoBufferMs: 0, stayAwake: true, screenOff: false, alwaysOnTop: false, fullscreen: false, borderless: false, showTouches: false, viewOnly: false, record: false, recordDir: '', extra: '' };
const scrcpyRunning = new Set<string>();
let monitorEvents = 0;

export async function mockInvoke(cmd: string, args: Record<string, any> = {}): Promise<unknown> {
  await sleep(60);
  switch (cmd) {
    case 'ads_scan': await sleep(900); return { suspects, scanned: 87, popupEvents: 412 + monitorEvents, warnings: [], dbName: 'My Ads DB', dbCount, communityCount: 12, communityName: 'YAAT Ads DB' };
    case 'ads_apply': {
      const set = new Set<string>(args.packages);
      if (args.action === 'remove') { suspects = suspects.filter((s) => !set.has(s.package)); dbCount += set.size; }
      else suspects = suspects.map((s) => (set.has(s.package) ? { ...s, state: args.action === 'disable' ? 'disabled' : 'enabled' } : s));
      return [...set].map((p) => ({ package: p, ok: true, message: 'Success' }));
    }
    case 'ads_ignore': suspects = suspects.filter((s) => s.package !== args.package); return dbi();
    case 'ads_allow_add': if (!allow.includes(args.entry)) allow = [...allow, args.entry]; return dbi();
    case 'ads_allow_remove': allow = allow.filter((a) => a !== args.entry); return dbi();
    case 'ads_db_export': return '{\n  "name": "YAAT Ads DB",\n  "version": 1,\n  "packages": {}\n}';
    case 'ads_db_info': return dbi();
    case 'ads_db_add': dbCount++; return dbi();
    case 'ads_monitor_start': emit('ads:monitor', { running: true, events: monitorEvents, packages: 0 }); return null;
    case 'ads_monitor_stop': emit('ads:monitor', { running: false, events: monitorEvents, packages: 0 }); return null;
    case 'phone_info': await sleep(500); return { brand: 'samsung', manufacturer: 'samsung', model: 'SM-A075F', marketingName: 'Galaxy A07', codename: 'a07', android: '15', sdk: 35, securityPatch: '2026-10-01', build: 'AP3A.240905.015.A2.A075FXXU1AXK1', fingerprint: 'samsung/a07xx/a07:15/AP3A/A075FXXU1AXK1:user/release-keys', serial: 'R8YW1234ABC', baseband: 'A075FXXU1AXK1', bootloader: 'A075FXXU1AXK1', region: 'XXV', abi: 'arm64-v8a', soc: 'Mediatek MT6835', cpuCores: 8, ramTotalMb: 3710, ramAvailMb: 1855, storageTotal: 112640000000, storageUsed: 40960000000, screen: '720x1600', density: 280, refreshHz: 90, battery: { level: 58, status: 'charging', health: 'good', tempC: 31.2, voltageMv: 4012, plugged: 'usb', cycleCount: 251, healthPct: 82 }, uptimeSecs: 93784, wifiIp: '192.168.1.20', operator: 'Viettel', simState: 'LOADED', bootloaderUnlocked: false, verifiedBoot: 'green', rootHint: false, knoxTripped: false, encryption: 'file', treble: true, abSlots: false };
    case 'phone_screenshot': return 'data:image/svg+xml;utf8,' + encodeURIComponent("<svg xmlns='http://www.w3.org/2000/svg' width='360' height='800'><defs><linearGradient id='g' x1='0' y1='0' x2='1' y2='1'><stop offset='0' stop-color='#1f6f5b'/><stop offset='1' stop-color='#2b3a67'/></linearGradient></defs><rect width='360' height='800' fill='url(#g)'/><circle cx='180' cy='380' r='60' fill='white' opacity='.25'/></svg>");
    case 'phone_reboot': case 'fastboot_reboot': await sleep(300); return null;
    case 'usb_modes': return [
      { vid: '04e8', pid: '685d', serial: null, name: 'SAMSUNG Mobile USB Modem', vendor: 'Samsung', mode: 'samsung-download', storages: [], comPort: null },
      { vid: '2717', pid: 'ff10', serial: 'A1B2C3', name: 'Mi 11', vendor: 'Xiaomi', mode: 'mtp', storages: [{ name: 'Internal shared storage', total: 128000000000, free: 61000000000 }], comPort: null },
      { vid: '04e8', pid: '6860', serial: 'R58JC25MZFN', name: 'SM-N950F', vendor: 'Samsung', mode: 'samsung-mtp', storages: [{ name: 'Phone', total: 64000000000, free: 20000000000 }], comPort: 'COM8' },
    ];
    case 'samsung_at_info': await sleep(700); return { port: args.port, model: 'SM-N950F', versions: [['AP / CP', 'N950FXXUGDVG5'], ['CSC', 'N950FOXMGDUGA'], ['BL', 'N950FXXSGDUG6']], serial: 'R58JC25MZFN', imei: '353759098300654', imei2: null, bit: 'G', uniqueNumber: '988AD048353035525530', mcc: '452', mnc: '04', usbMode: 'AT,MTP', lock: 'NONE', raw: '' };
    case 'fastboot_devices': return ['FB0123456'];
    case 'fastboot_info': await sleep(600); return { serial: args.serial, product: 'marlin', variant: 'US', bootloader: 'MARLZ20f', baseband: 'M8996-2.0.50.1.20', secure: false, unlocked: true, slot: 'a', slotCount: 2, userspace: false, maxDownload: '0x20000000', batteryMv: '4120mV', hwRevision: 'rev_10', vars: [['product', 'marlin'], ['unlocked', 'yes'], ['current-slot', 'a'], ['slot-count', '2'], ['version-bootloader', 'MARLZ20f']] };
    case 'wifi_diagnose': await sleep(900); return { adbVersion: 'Android Debug Bridge version 1.0.41', localIp: '192.168.1.10', mdnsCheck: 'mdns daemon version [Openscreen discovery 0.0.0]', connectServices: [], pairingServices: [], devices: ['192.168.1.37:5555 (offline)'], known: [['192.168.1.37:5555', false]], hints: ['Không thấy điện thoại nào phát mDNS. Kiểm tra: (1) Gỡ lỗi không dây đang bật trên điện thoại; (2) cùng mạng Wi-Fi; (3) tường lửa Windows cho phép app và adb; (4) router không bật cách ly thiết bị (AP isolation).', '192.168.1.37:5555 không trả lời. Máy đang ngủ, tắt Wi-Fi hoặc đã đổi IP. Nên đặt IP tĩnh cho điện thoại trong router.'] };
    case 'wifi_scan_start': setTimeout(() => emit('wifi:pairing', [{ name: 'adb-RMX1925-x7Kq', ip: '192.168.1.37', port: 38123 }]), 900); return null;
    case 'wifi_scan_stop': return null;
    case 'wifi_pair_code': await sleep(800); return `${args.ip}:40111`;
    case 'scrcpy_status': return { installed: true, source: 'managed', path: 'C:\\Users\\you\\AppData\\Roaming\\com.yaat.app\\scrcpy\\scrcpy.exe', version: '3.3.3', tag: 'v3.3.3', checkedAt: Math.floor(Date.now() / 1000) - 7200 };
    case 'scrcpy_update': await sleep(1000); return { updated: false, installed: true, tag: 'v3.3.3', message: 'scrcpy đã là bản mới nhất' };
    case 'scrcpy_get_options': return scrcpyOpts;
    case 'scrcpy_set_options': scrcpyOpts = args.options; return null;
    case 'scrcpy_preview': return `scrcpy --serial=${args.serial} --video-codec=${args.options.codec} --video-bit-rate=${args.options.bitrateMbps}M` + (args.options.shortSide ? ` --max-size=${Math.round(args.options.shortSide * 2.2)}` : '') + (args.options.audio ? '' : ' --no-audio');
    case 'scrcpy_device_info': return { sdk: 36, model: 'POCO X6 Pro', width: 1220, height: 2712 };
    case 'scrcpy_running': return [...scrcpyRunning];
    case 'scrcpy_start': scrcpyRunning.add(args.serial); emit('scrcpy:state', { serial: args.serial, running: true, code: null }); setTimeout(() => emit('scrcpy:log', [args.serial, 'scrcpy 3.3.3 <https://github.com/Genymobile/scrcpy>']), 200); setTimeout(() => emit('scrcpy:log', [args.serial, 'INFO: Renderer: direct3d']), 400); return null;
    case 'scrcpy_stop': scrcpyRunning.delete(args.serial); emit('scrcpy:state', { serial: args.serial, running: false, code: null }); return null;
    case 'tools_status': return { managedPath: 'C:\\Users\\you\\AppData\\Roaming\\com.yaat.app\\platform-tools', installed: true, checkedAt: Math.floor(Date.now() / 1000) - 3600 };
    case 'tools_update': await sleep(1200); return { updated: false, installed: true, message: 'platform-tools đã là bản mới nhất' };
    case 'app_version': return '1.0.0';
    case 'update_check': await sleep(500); return { current: '1.0.0', latest: '1.0.0', available: false, notes: '', pageUrl: 'https://github.com/Haip1901/YAAT/releases', assetUrl: null, assetName: null };
    case 'update_install': await sleep(800); return null;
    case 'open_url': return null;
    case 'firewall_status': return { supported: true, ok: fwOk, programs: [] };
    case 'firewall_fix': await sleep(1000); fwOk = true; return { supported: true, ok: true, programs: [] };
    case 'adb_status': return { ok: true, path: 'C:\\platform-tools\\adb.exe', version: 'Android Debug Bridge version 1.0.41', error: null, helperAvailable: true, tooOld: false, serverPort: 5038 };
    case 'list_devices': return devices;
    case 'get_config': return config;
    case 'set_config': config = args.config; return config;
    case 'uad_info': return 5399;
    case 'uad_update': return { updated: false, count: 5399 };
    case 'list_apps': return apps;
    case 'fetch_icons': {
      const names = new Map(KNOWN.map(([p, n]) => [p, n]));
      (async () => {
        for (let i = 0; i < apps.length; i += 20) {
          await sleep(150);
          const batch = apps.slice(i, i + 20).map((a) => ({
            package: a.package,
            label: names.get(a.package) ?? a.package.split('.').pop()!.replace(/^./, (c) => c.toUpperCase()),
            hasIcon: true,
            versionName: `${1 + (i % 5)}.${i % 9}.${i % 4}`,
            sizeBytes: (3 + ((i * 7919) % 400)) * 1e6,
            sizeTotal: i % 3 !== 0,
          }));
          emit('icons:ready', batch);
          emit('icons:progress', { done: i + batch.length, total: apps.length });
        }
        emit('icons:done', null);
      })();
      return apps.length;
    }
    case 'perf_info': return { soc: 'SM8650', gpuName: 'Adreno (TM) 750', android: '16', clusters: [{ cores: [0, 1], maxKhz: 2265600 }, { cores: [2, 3, 4], maxKhz: 2707200 }, { cores: [5, 6], maxKhz: 3014400 }, { cores: [7], maxKhz: 3300000 }] };
    case 'perf_start': {
      if (perfTimer) clearInterval(perfTimer);
      let n = 0;
      perfTimer = setInterval(() => {
        n++;
        const wave = (p: number, a: number) => Math.max(0, Math.min(100, 30 + a * Math.sin(n / p) + Math.random() * 18));
        const cores = Array.from({ length: 8 }, (_, i) => ({ load: wave(3 + i, 25 + (i > 4 ? 15 : 0)), khz: [2035200, 2035200, 2707200, 2707200, 2707200, 2707200, 2707200, 2745600][i] }));
        emit('perf:sample', {
          up: 3_400_000 + n, cpu: cores.reduce((t, c) => t + c.load, 0) / 8, cores,
          memTotalKb: 15_700_000, memAvailKb: 4_500_000 - Math.round(Math.sin(n / 9) * 300_000), swapTotalKb: 16_777_216, swapFreeKb: 9_500_000, swapCachedKb: 17_000,
          gpu: { khz: gpuApkInstalled ? 305000 : null, load: wave(5, 20) },
          battery: (() => { const raw = -(0.3 + Math.random() * 0.3); const f = (batFix.flip ? -1 : 1) * batFix.scale * (batFix.dual ? 2 : 1); return { level: 89, mv: 4190, powerW: 4.19 * raw * f, currentMa: raw * 1000 * f, tempC: 30.4, status: 'Discharging', calibrated, fix: batFix }; })(),
          temps: [{ name: 'cpu-0-0-0', c: 35.6 + Math.sin(n / 10) }, { name: 'gpuss-0', c: 33.1 }, { name: 'battery', c: 30.4 }, { name: 'skin-msm', c: 41.6 }, { name: 'ddr', c: 62.0 }, { name: 'pm8550b-tz', c: 48.5 }, { name: 'xo-therm', c: 36.0 }],
          socC: 35.6 + Math.sin(n / 10),
          top: n % 3 === 1 ? [{ name: 'system_server', cpu: 31.4 }, { name: 'com.android.systemui', cpu: 22.1 }, { name: 'surfaceflinger', cpu: 17.0 }, { name: 'com.android.chrome', cpu: 8.3 }] : null,
        });
      }, Math.max(250, Number(args.intervalMs) || 1000));
      return null;
    }
    case 'fps_start': {
      if (fpsTimer) clearInterval(fpsTimer);
      let n = 0;
      fpsTimer = setInterval(() => {
        n++;
        const fps = Math.round(Math.max(20, Math.min(97, 84 + 12 * Math.sin(n / 7) - (n % 23 === 0 ? 40 : 0) + Math.random() * 4)));
        const ft = Array.from({ length: fps }, () => 1000 / fps + (Math.random() - 0.5) * 3 + (Math.random() < 0.02 ? 25 : 0));
        emit('fps:sample', {
          sec: n, package: args.package || 'com.pubg.krmobile', fps, avgFrameMs: 1000 / fps, maxFrameMs: Math.max(...ft), jank: n % 23 === 0 ? 1 : 0, bigJank: 0,
          dropped: Math.random() < 0.05 ? 1 : 0, frameMs: ft.map((x) => Math.round(x * 100) / 100), gaps: 0, tsFps: fps - 1 + Math.random() * 2, api: n > 3 ? 'OpenGL ES' : null,
        });
      }, 1000);
      return null;
    }
    case 'fps_stop': if (fpsTimer) clearInterval(fpsTimer); fpsTimer = undefined; return null;
    case 'save_download': return 'C:\\Users\\hai\\Downloads\\' + args.name;
    case 'perf_stop': if (perfTimer) clearInterval(perfTimer); perfTimer = undefined; return null;
    case 'perf_calibrate': await sleep(1500); calibrated = true; return { sign: 1, medianMa: 1850, samples: 16 };
    case 'perf_battery_fix': batFix = { ...(args.fix as typeof batFix) }; calibrated = true; return null;
    case 'perf_calibration_clear': calibrated = false; batFix = { flip: false, scale: 1, dual: false }; return null;
    case 'gpu_apk_status': return { available: true, installed: gpuApkInstalled, upToDate: true };
    case 'gpu_apk_install': await sleep(1200); gpuApkInstalled = true; return 'Success';
    case 'gpu_apk_uninstall': await sleep(500); gpuApkInstalled = false; return null;
    case 'tuning_status': return { shizukuInstalled: true, shizukuRunning: false, shizukuScript: true, shizukuLib: '/data/app/~~qR-wdd1D7fBBzIP4y32lxw==/moe.shizuku.privileged.api-l5-QSo3mNdm_TGHkEruPQg==/lib/arm64/libshizuku.so', sceneInstalled: true, sceneScript: false };
    case 'shizuku_start': await sleep(600); return 'info: shizuku_starter exit with 0';
    case 'scene_activate': throw new Error('Chưa có up.sh của Scene: mở Scene, chọn chế độ ADB/Shizuku một lần để nó tạo file, rồi thử lại.');
    case 'trim_caches': await sleep(700); return '';
    case 'dexopt_start': {
      const pkgs = ['com.android.chrome', 'com.google.android.youtube', 'com.facebook.katana', 'com.zhiliaoapp.musically'];
      pkgs.forEach((p, i) => setTimeout(() => emit('dexopt:line', `Success: ${p}`), 500 * (i + 1)));
      setTimeout(() => emit('dexopt:done', { ok: true, cancelled: false, error: null, skipped: 0 }), 500 * (pkgs.length + 1));
      return null;
    }
    case 'dexopt_cancel': return null;
    case 'clear_icon_cache': return null;
    case 'pick_install_files': return ['C:\\Users\\you\\Downloads\\Spotify_9.0.apkm'];
    case 'install_packages': {
      const out = [];
      for (const p of args.paths as string[]) {
        const file = p.split(/[\\/]/).pop()!;
        emit('install:stage', { file, stage: 'Đang đọc cấu hình máy' });
        await sleep(400);
        emit('install:stage', { file, stage: 'Đang cài 4 file APK' });
        await sleep(700);
        out.push(file.includes('bad') ? { ok: false, message: 'Đã có bản cài với chữ ký khác (ví dụ bản Play Store). Gỡ app cũ rồi cài lại (mất dữ liệu app). (Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE])', apks: 0, obb: 0, file } : { ok: true, message: 'Success', apks: file.endsWith('.apk') ? 1 : 4, obb: 0, file });
      }
      return out;
    }
    case 'apply_action': {
      const set = new Set<string>(args.packages);
      const st = { uninstall: 'uninstalled', disable: 'disabled', enable: 'enabled', restore: 'enabled' }[args.action as string] as AppInfo['state'];
      apps = apps.map((a) => (set.has(a.package) ? { ...a, state: st } : a));
      emit('action:progress', { done: set.size, total: set.size });
      return { results: [...set].map((p) => ({ package: p, ok: true, message: 'Success' })), backup: null };
    }
    case 'list_backups': return backups;
    case 'create_backup': {
      const b = { id: String(Date.now()), name: args.name || 'Backup thủ công', createdAt: Math.floor(Date.now() / 1000), serial: args.serial, model: 'RMX1925', userId: 0, total: apps.length, removed: apps.filter((a) => a.state === 'uninstalled').length, disabled: apps.filter((a) => a.state === 'disabled').length, auto: false };
      backups = [b, ...backups];
      return b;
    }
    case 'restore_backup': return { planned: 3, results: [], safetyBackup: null };
    case 'delete_backup': backups = backups.filter((b) => b.id !== args.id); return null;
    case 'rename_backup': return null;
    case 'backups_dir': return 'C:\\Users\\you\\AppData\\Roaming\\com.yaat.app\\backups';
    case 'wifi_qr_start': {
      const s = { name: 'adbkit-demo1234', password: 'abcdEFGH12', payload: 'WIFI:T:ADB;S:adbkit-demo1234;P:abcdEFGH12;;' };
      (async () => {
        const ev = (e: WifiEvent) => emit('wifi:event', e);
        ev({ stage: 'waiting', message: 'Mở Tuỳ chọn nhà phát triển → Gỡ lỗi không dây → Ghép nối bằng mã QR, rồi quét mã.', serial: null });
      })();
      return s;
    }
    case 'wifi_qr_cancel': return null;
    case 'wifi_tcpip': return '192.168.1.20:5555';
    case 'wifi_connect': return 'connected to ' + args.addr;
    case 'wifi_pair_manual': return 'Successfully paired';
    case 'wifi_disconnect': return null;
    default: throw new Error('mock: lệnh chưa hỗ trợ ' + cmd);
  }
}
