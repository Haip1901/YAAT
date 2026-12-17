import { pruneCache } from './devcache.svelte';
import { tr } from './i18n.svelte';
import { api, on, errText } from './api';
import { applyAccent } from './theme';
import { i18n } from './i18n.svelte';
import type { UpdateInfo, AdbStatus, Config, Device, FirewallStatus, MonitorStatus, Page, ToolsOutcome } from './types';

export interface Toast {
  id: number;
  kind: 'ok' | 'error' | 'info';
  text: string;
}

const DEFAULT_CONFIG: Config = {
  adbPath: null,
  userId: 0,
  theme: 'system',
  autoUpdateLists: true,
  autoBackupBeforeChange: true,
  tcpipPort: 5555,
  lastSerial: null,
  fetchIcons: true,
  adbServerPort: 5038,
  autoPlatformTools: true,
  autoScrcpy: true,
  autoAppUpdate: true,
  autoWifiReconnect: true,
  wifiKnown: [],
  language: 'auto',
  accent: '',
  monet: false,
};

class Store {
  page = $state<Page>('apps');
  devices = $state.raw<Device[]>([]);
  serial = $state<string | null>(null);
  config = $state<Config>({ ...DEFAULT_CONFIG });
  adb = $state<AdbStatus | null>(null);
  toasts = $state<Toast[]>([]);
  uadCount = $state(0);
  firewall = $state<FirewallStatus | null>(null);
  firewallBusy = $state(false);
  monitor = $state<MonitorStatus>({ running: false, events: 0, packages: 0 });
  ready = $state(false);
  version = $state('');
  update = $state<UpdateInfo | null>(null);
  updateBusy = $state(false);
  updateHidden = $state(false);
  #toastId = 0;

  get device(): Device | null {
    return this.devices.find((d) => d.serial === this.serial) ?? null;
  }

  get readyDevices(): Device[] {
    return this.devices.filter((d) => d.state === 'device');
  }

  /** Asks GitHub for a newer release. `manual` also reports "already latest" and errors. */
  async checkUpdate(manual = false) {
    try {
      const u = await api.updateCheck();
      this.update = u;
      if (manual) this.toast('ok', u.available ? tr('Có bản mới {v}', { v: u.latest ?? '' }) : tr('Bạn đang dùng bản mới nhất'));
    } catch (e) {
      if (manual) this.toast('error', errText(e));
    }
  }

  async installUpdate() {
    const u = this.update;
    if (!u?.assetUrl) {
      api.openUrl(u?.pageUrl ?? 'https://github.com/Haip1901/YAAT/releases').catch(() => {});
      return;
    }
    this.updateBusy = true;
    try {
      await api.updateInstall(u.assetUrl); // the app closes itself once the installer is running
    } catch (e) {
      this.toast('error', errText(e));
      this.updateBusy = false;
    }
  }

  async checkFirewall() {
    try {
      this.firewall = await api.firewallStatus();
    } catch {
      this.firewall = null; // adb missing or PowerShell unavailable: nothing to show
    }
  }

  async fixFirewall() {
    this.firewallBusy = true;
    try {
      this.firewall = await api.firewallFix();
      this.toast(this.firewall.ok ? 'ok' : 'error', this.firewall.ok ? tr('Đã cho phép app và adb qua tường lửa') : tr('Tường lửa vẫn còn chặn, thử lại hoặc xem Cài đặt'));
    } catch (e) {
      this.toast('error', errText(e));
    } finally {
      this.firewallBusy = false;
    }
  }

  toast(kind: Toast['kind'], text: string) {
    const id = ++this.#toastId;
    this.toasts = [...this.toasts, { id, kind, text }];
    setTimeout(() => this.dismiss(id), kind === 'error' ? 9000 : 4500);
  }

  dismiss(id: number) {
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }

  setDevices(list: Device[]) {
    this.devices = list;
    pruneCache({ adb: list.filter((d) => d.state === 'device').map((d) => d.serial) });
    const ready = list.filter((d) => d.state === 'device');
    if (!this.serial || !ready.some((d) => d.serial === this.serial)) {
      const pick = ready.find((d) => d.serial === this.config.lastSerial) ?? ready[0];
      this.serial = pick?.serial ?? null;
    }
  }

  async refreshDevices() {
    try {
      this.setDevices(await api.listDevices());
    } catch (e) {
      this.toast('error', errText(e));
    }
  }

  async selectDevice(serial: string) {
    this.serial = serial;
    await this.saveConfig({ lastSerial: serial });
  }

  applyTheme() {
    const root = document.documentElement;
    root.dataset.theme = this.config.theme;
    applyAccent(this.config);
    i18n.pref = this.config.language;
  }

  async saveConfig(patch: Partial<Config>) {
    const next = { ...this.config, ...patch };
    try {
      this.config = await api.setConfig(next);
      this.applyTheme();
    } catch (e) {
      this.toast('error', errText(e));
    }
  }

  async refreshAdb() {
    this.adb = await api.adbStatus();
  }

  async init() {
    try {
      this.config = await api.getConfig();
    } catch {
      /* keep defaults */
    }
    api.appVersion().then((v) => (this.version = v)).catch(() => {});
    this.applyTheme();
    await Promise.allSettled([
      this.refreshAdb(),
      this.refreshDevices(),
      api.uadInfo().then((n) => (this.uadCount = n)),
    ]);
    await on<Device[]>('devices:changed', (list) => this.setDevices(list));
    await on<{ updated: boolean; count: number }>('uad:updated', (o) => {
      this.uadCount = o.count;
      if (o.updated) this.toast('info', tr('Đã cập nhật danh sách UAD-ng ({count} gói)', { count: o.count }));
    });
    await on<string>('uad:update-failed', () => {
      /* offline is normal; the cached/bundled list is still used */
    });
    await on<ToolsOutcome>('tools:updated', async () => {
      this.toast('info', tr('Đã cập nhật platform-tools (adb) lên bản mới nhất'));
      await this.refreshAdb();
      await this.refreshDevices();
    });
    this.checkFirewall();
    await on<UpdateInfo>('app:update', (u) => (this.update = u));
    await on<MonitorStatus>('ads:monitor', (m) => (this.monitor = m));
    await on<string>('ads:monitor-error', (m) => this.toast('error', tr('Theo dõi popup lỗi: {m}', { m })));
    this.ready = true;
  }
}

export const app = new Store();
