import { tr } from './i18n.svelte';
import { invoke, convertFileSrc } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  Action, AdbStatus, ApplyOutcome, BackupMeta, Config, Device, QrSession,
  RestoreMode, RestoreOutcome, AppInfo, UpdateOutcome, ActionResult, AdsAction, DbInfo, ScanReport, FirewallStatus, ToolsStatus, ToolsOutcome, ScrcpyOptions, ScrcpyStatus, ScrcpyOutcome, Diagnosis, DeviceInfo, PhoneInfo, UsbDevice, FastbootInfo, SamsungAt, UpdateInfo, InstallOutcome, PerfInfo, HelperStatus, GpuApkStatus, DexoptMode, Calibration, BatteryFix,
} from './types';

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) return invoke<T>(cmd, args);
  if (import.meta.env.DEV) {
    // Browser-only preview with fake data (tree-shaken from production builds).
    const m = await import('./mock');
    return m.mockInvoke(cmd, args) as Promise<T>;
  }
  throw new Error(tr('Ứng dụng phải chạy trong Tauri'));
}

/** Subscribe to a backend event. Returns an unsubscribe function. */
export function on<T>(event: string, cb: (payload: T) => void): Promise<UnlistenFn> {
  if (inTauri) return listen<T>(event, (e) => cb(e.payload));
  if (import.meta.env.DEV) return import('./mock').then((m) => m.mockListen(event, cb));
  return Promise.resolve(() => {});
}

export function iconUrl(pkg: string, rev: number): string {
  if (inTauri) return `${convertFileSrc(pkg, 'icon')}?v=${rev}`;
  const hue = [...pkg].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96"><rect width="96" height="96" rx="22" fill="hsl(${hue} 55% 48%)"/><circle cx="48" cy="48" r="22" fill="white" opacity=".85"/></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

export const api = {
  adbStatus: () => call<AdbStatus>('adb_status'),
  listDevices: () => call<Device[]>('list_devices'),
  getConfig: () => call<Config>('get_config'),
  setConfig: (config: Config) => call<Config>('set_config', { config }),

  listApps: (serial: string) => call<AppInfo[]>('list_apps', { serial }),
  fetchIcons: (serial: string) => call<number>('fetch_icons', { serial }),
  clearIconCache: () => call<void>('clear_icon_cache'),
  applyAction: (serial: string, packages: string[], action: Action) =>
    call<ApplyOutcome>('apply_action', { serial, packages, action }),

  listBackups: () => call<BackupMeta[]>('list_backups'),
  createBackup: (serial: string, name: string) => call<BackupMeta>('create_backup', { serial, name }),
  restoreBackup: (serial: string, id: string, mode: RestoreMode) =>
    call<RestoreOutcome>('restore_backup', { serial, id, mode }),
  deleteBackup: (id: string) => call<void>('delete_backup', { id }),
  renameBackup: (id: string, name: string) => call<void>('rename_backup', { id, name }),
  backupsDir: () => call<string>('backups_dir'),

  uadInfo: () => call<number>('uad_info'),
  uadUpdate: () => call<UpdateOutcome>('uad_update'),

  wifiQrStart: () => call<QrSession>('wifi_qr_start'),
  wifiQrCancel: () => call<void>('wifi_qr_cancel'),
  wifiPairManual: (addr: string, code: string) => call<string>('wifi_pair_manual', { addr, code }),
  wifiConnect: (addr: string) => call<string>('wifi_connect', { addr }),
  wifiDisconnect: (addr: string) => call<void>('wifi_disconnect', { addr }),
  wifiTcpip: (serial: string) => call<string>('wifi_tcpip', { serial }),
  wifiDiagnose: () => call<Diagnosis>('wifi_diagnose'),
  wifiScanStart: () => call<void>('wifi_scan_start'),
  wifiScanStop: () => call<void>('wifi_scan_stop'),
  wifiPairCode: (ip: string, port: number, code: string) => call<string>('wifi_pair_code', { ip, port, code }),

  scrcpyStatus: () => call<ScrcpyStatus>('scrcpy_status'),
  scrcpyUpdate: (force: boolean) => call<ScrcpyOutcome>('scrcpy_update', { force }),
  scrcpyGetOptions: () => call<ScrcpyOptions>('scrcpy_get_options'),
  scrcpySetOptions: (options: ScrcpyOptions) => call<void>('scrcpy_set_options', { options }),
  scrcpyPreview: (serial: string, options: ScrcpyOptions) => call<string>('scrcpy_preview', { serial, options }),
  scrcpyDeviceInfo: (serial: string) => call<DeviceInfo>('scrcpy_device_info', { serial }),
  scrcpyRunning: () => call<string[]>('scrcpy_running'),
  scrcpyStart: (serial: string, options: ScrcpyOptions) => call<void>('scrcpy_start', { serial, options }),
  scrcpyStop: (serial: string) => call<void>('scrcpy_stop', { serial }),
  toolsStatus: () => call<ToolsStatus>('tools_status'),
  toolsUpdate: (force: boolean) => call<ToolsOutcome>('tools_update', { force }),
  appVersion: () => call<string>('app_version'),
  updateCheck: () => call<UpdateInfo>('update_check'),
  updateInstall: (assetUrl: string) => call<void>('update_install', { assetUrl }),
  openUrl: (url: string) => call<void>('open_url', { url }),
  firewallStatus: () => call<FirewallStatus>('firewall_status'),
  firewallFix: () => call<FirewallStatus>('firewall_fix'),

  adsScan: (serial: string) => call<ScanReport>('ads_scan', { serial }),
  adsApply: (serial: string, packages: string[], action: AdsAction) =>
    call<ActionResult[]>('ads_apply', { serial, packages, action }),
  adsIgnore: (pkg: string) => call<DbInfo>('ads_ignore', { package: pkg }),
  adsDbInfo: () => call<DbInfo>('ads_db_info'),
  pickInstallFiles: () => call<string[]>('pick_install_files'),
  perfInfo: (serial: string) => call<PerfInfo>('perf_info', { serial }),
  fpsStart: (serial: string, pkg?: string) => call<void>('fps_start', { serial, package: pkg || null }),
  fpsStop: () => call<void>('fps_stop'),
  saveDownload: (name: string, content: string) => call<string>('save_download', { name, content }),
  perfCalibrate: (serial: string, charging: boolean) => call<Calibration>('perf_calibrate', { serial, charging }),
  perfBatteryFix: (serial: string, fix: BatteryFix) => call<void>('perf_battery_fix', { serial, fix }),
  perfCalibrationClear: (serial: string) => call<void>('perf_calibration_clear', { serial }),
  gpuApkStatus: (serial: string) => call<GpuApkStatus>('gpu_apk_status', { serial }),
  gpuApkInstall: (serial: string) => call<string>('gpu_apk_install', { serial }),
  gpuApkUninstall: (serial: string) => call<void>('gpu_apk_uninstall', { serial }),
  /** `top: false` skips the process list (the recording does not show it), which saves the phone some work. */
  perfStart: (serial: string, intervalMs?: number, top?: boolean) => call<void>('perf_start', { serial, intervalMs, top }),
  perfStop: () => call<void>('perf_stop'),
  tuningStatus: (serial: string) => call<HelperStatus>('tuning_status', { serial }),
  shizukuStart: (serial: string) => call<string>('shizuku_start', { serial }),
  sceneActivate: (serial: string) => call<string>('scene_activate', { serial }),
  trimCaches: (serial: string) => call<string>('trim_caches', { serial }),
  dexoptStart: (serial: string, mode: DexoptMode, pkg: string | null) => call<void>('dexopt_start', { serial, mode, package: pkg }),
  dexoptCancel: () => call<void>('dexopt_cancel'),
  installPackages: (serial: string, paths: string[]) => call<InstallOutcome[]>('install_packages', { serial, paths }),
  adsDbExport: () => call<string>('ads_db_export'),
  adsDbAdd: (pkg: string, note: string) => call<DbInfo>('ads_db_add', { package: pkg, note }),
  phoneInfo: (serial: string) => call<PhoneInfo>('phone_info', { serial }),
  phoneScreenshot: (serial: string) => call<string>('phone_screenshot', { serial }),
  phoneReboot: (serial: string, mode: string) => call<void>('phone_reboot', { serial, mode }),
  usbModes: (withStorage = false) => call<UsbDevice[]>('usb_modes', { withStorage }),
  samsungAtInfo: (port: string) => call<SamsungAt>('samsung_at_info', { port }),
  fastbootDevices: () => call<string[]>('fastboot_devices'),
  fastbootInfo: (serial: string) => call<FastbootInfo>('fastboot_info', { serial }),
  fastbootReboot: (serial: string, mode: string) => call<void>('fastboot_reboot', { serial, mode }),
  adsAllowAdd: (entry: string) => call<DbInfo>('ads_allow_add', { entry }),
  adsAllowRemove: (entry: string) => call<DbInfo>('ads_allow_remove', { entry }),
  adsMonitorStart: (serial: string) => call<void>('ads_monitor_start', { serial }),
  adsMonitorStop: () => call<void>('ads_monitor_stop'),
};

export function errText(e: unknown): string {
  return tr(typeof e === 'string' ? e : e instanceof Error ? e.message : JSON.stringify(e));
}
