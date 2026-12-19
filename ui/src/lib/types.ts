export type Safety = 'safe' | 'advanced' | 'expert' | 'danger' | 'unknown';
export type PkgKind = 'user' | 'system';
export type PkgState = 'enabled' | 'disabled' | 'uninstalled';
export type Action = 'uninstall' | 'disable' | 'enable' | 'restore';
export type RestoreMode = 'bringback' | 'exact';
export type Page = 'device' | 'apps' | 'screen' | 'ads' | 'wifi' | 'backups' | 'perf' | 'settings';

export interface Device {
  serial: string;
  state: string;
  model: string | null;
  product: string | null;
  transport: 'usb' | 'wifi';
}

export interface AppInfo {
  package: string;
  kind: PkgKind;
  state: PkgState;
  versionCode: number;
  label: string | null;
  hasIcon: boolean;
  versionName: string | null;
  /** apk + data + cache when sizeTotal, else the apk files only. */
  sizeBytes: number | null;
  sizeTotal: boolean;
  safety: Safety;
  uadList: string | null;
  description: string | null;
  dependencies: string[];
  neededBy: string[];
}

/** AppInfo plus values computed once on the client. */
export interface ClientApp extends AppInfo {
  name: string; // display name
  search: string; // lowercase haystack
  rev: number; // bumps when the icon arrives (cache-busts the <img>)
}

export interface Config {
  adbPath: string | null;
  userId: number;
  theme: 'system' | 'dark' | 'light';
  autoUpdateLists: boolean;
  autoBackupBeforeChange: boolean;
  tcpipPort: number;
  lastSerial: string | null;
  fetchIcons: boolean;
  adbServerPort: number;
  autoPlatformTools: boolean;
  autoScrcpy: boolean;
  autoAppUpdate: boolean;
  autoWifiReconnect: boolean;
  wifiKnown: string[];
  language: 'auto' | 'vi' | 'en';
  accent: string;
  monet: boolean;
}

export interface AdbStatus {
  ok: boolean;
  path: string | null;
  version: string | null;
  error: string | null;
  helperAvailable: boolean;
  tooOld: boolean;
  serverPort: number;
}

export interface ActionResult {
  package: string;
  ok: boolean;
  message: string;
}

export interface BackupMeta {
  id: string;
  name: string;
  createdAt: number;
  serial: string;
  model: string | null;
  userId: number;
  total: number;
  removed: number;
  disabled: number;
  auto: boolean;
}

export interface ApplyOutcome {
  results: ActionResult[];
  backup: BackupMeta | null;
}

export interface RestoreOutcome {
  planned: number;
  results: ActionResult[];
  safetyBackup: BackupMeta | null;
}

export interface QrSession {
  name: string;
  password: string;
  payload: string;
}

export interface WifiEvent {
  stage: 'waiting' | 'pairing' | 'paired' | 'connecting' | 'done' | 'error';
  message: string;
  serial: string | null;
}

export interface IconReady {
  package: string;
  label: string | null;
  hasIcon: boolean;
  versionName: string | null;
  sizeBytes: number | null;
  sizeTotal: boolean;
}

export interface InstallOutcome {
  ok: boolean;
  message: string;
  apks: number;
  obb: number;
  file: string;
}

export interface UpdateOutcome {
  updated: boolean;
  count: number;
}

export type Level = 'high' | 'medium' | 'low';
export type AdsAction = 'disable' | 'enable' | 'remove';

export interface Reason {
  text: string;
  points: number;
}

export interface Suspect {
  package: string;
  name: string;
  level: Level;
  score: number;
  reasons: Reason[];
  state: PkgState;
  versionName: string | null;
  targetSdk: number;
  installer: string | null;
  hasLauncher: boolean;
  inDb: boolean;
  hasIcon: boolean;
}

export interface ScanReport {
  suspects: Suspect[];
  scanned: number;
  popupEvents: number;
  warnings: string[];
  dbName: string;
  dbCount: number;
  communityCount: number;
  communityName: string;
}

export interface DbInfo {
  name: string;
  path: string;
  count: number;
  community: number;
  communityName: string;
  allow: string[];
}

export interface MonitorStatus {
  running: boolean;
  events: number;
  packages: number;
}

export interface PairTarget {
  name: string;
  ip: string;
  port: number;
}

export interface FirewallStatus {
  supported: boolean;
  ok: boolean;
  programs: { path: string; allowIn: boolean; allowOut: boolean; blocked: boolean; detail: string }[];
}

export interface ToolsStatus {
  managedPath: string;
  installed: boolean;
  checkedAt: number;
}

export interface ToolsOutcome {
  updated: boolean;
  installed: boolean;
  message: string;
}

export interface ScrcpyOptions {
  shortSide: number;
  codec: string;
  bitrateMbps: number;
  maxFps: number;
  rotation: string;
  renderer: string;
  audio: boolean;
  audioSource: string;
  audioDup: string;
  hwdec: string;
  audioCodec: string;
  audioBufferMs: number;
  videoBufferMs: number;
  stayAwake: boolean;
  screenOff: boolean;
  alwaysOnTop: boolean;
  fullscreen: boolean;
  borderless: boolean;
  showTouches: boolean;
  viewOnly: boolean;
  record: boolean;
  recordDir: string;
  extra: string;
}

export interface ScrcpyStatus {
  installed: boolean;
  source: 'managed' | 'path' | null;
  path: string | null;
  version: string | null;
  tag: string | null;
  checkedAt: number;
}

export interface ScrcpyOutcome {
  updated: boolean;
  installed: boolean;
  tag: string;
  message: string;
}

export interface Diagnosis {
  adbVersion: string;
  localIp: string | null;
  mdnsCheck: string;
  connectServices: PairTarget[];
  pairingServices: PairTarget[];
  devices: string[];
  known: [string, boolean][];
  hints: string[];
}

export interface DeviceInfo {
  sdk: number;
  model: string;
  width: number;
  height: number;
}

export interface Battery {
  level: number | null; status: string | null; health: string | null; tempC: number | null;
  voltageMv: number | null; plugged: string | null; cycleCount: number | null; healthPct: number | null;
}
export interface PhoneInfo {
  brand: string | null; manufacturer: string | null; model: string | null; marketingName: string | null;
  codename: string | null; android: string | null; sdk: number | null; securityPatch: string | null;
  build: string | null; fingerprint: string | null; serial: string | null; baseband: string | null;
  bootloader: string | null; region: string | null; abi: string | null; soc: string | null;
  cpuCores: number | null; ramTotalMb: number | null; ramAvailMb: number | null;
  storageTotal: number | null; storageUsed: number | null; screen: string | null; density: number | null;
  refreshHz: number | null; battery: Battery; uptimeSecs: number | null; wifiIp: string | null;
  operator: string | null; simState: string | null; bootloaderUnlocked: boolean | null;
  verifiedBoot: string | null; rootHint: boolean; knoxTripped: boolean | null; encryption: string | null;
  treble: boolean | null; abSlots: boolean | null;
}
export interface UsbStorage { name: string; total: number; free: number }
export interface UsbDevice {
  vid: string; pid: string; serial: string | null; name: string; vendor: string | null; mode: string; storages: UsbStorage[]; comPort: string | null;
}
export interface FastbootInfo {
  serial: string; product: string | null; variant: string | null; bootloader: string | null; baseband: string | null;
  secure: boolean | null; unlocked: boolean | null; slot: string | null; slotCount: number | null;
  userspace: boolean | null; maxDownload: string | null; batteryMv: string | null; hwRevision: string | null;
  vars: [string, string][];
}
export interface UpdateInfo {
  current: string; latest: string | null; available: boolean; notes: string; pageUrl: string; assetUrl: string | null; assetName: string | null;
}

export interface SamsungAt {
  port: string; model: string | null; versions: [string, string][]; serial: string | null; imei: string | null; imei2: string | null; bit: string | null;
  uniqueNumber: string | null; mcc: string | null; mnc: string | null; usbMode: string | null; lock: string | null; raw: string;
}

export interface PerfCore { load: number; khz: number }
export interface PerfSample {
  up: number;
  cpu: number | null;
  cores: PerfCore[];
  memTotalKb: number;
  memAvailKb: number;
  swapTotalKb: number;
  swapFreeKb: number;
  swapCachedKb: number;
  gpu: { khz: number | null; load: number | null } | null;
  battery: { level: number | null; mv: number | null; powerW: number | null; tempC: number | null; status: string | null; calibrated?: boolean; fix?: BatteryFix | null; currentMa?: number | null } | null;
  temps: { name: string; c: number }[];
  socC: number | null;
  top: { name: string; cpu: number }[] | null;
}
export interface PerfInfo {
  soc: string;
  gpuName: string | null;
  android: string;
  clusters: { cores: number[]; maxKhz: number }[];
}
export type DexoptMode = 'background' | 'speed-profile' | 'speed' | 'everything' | 'reset';
export interface GpuApkStatus {
  available: boolean;
  installed: boolean;
  upToDate: boolean;
}

export interface HelperStatus {
  shizukuInstalled: boolean;
  shizukuRunning: boolean;
  shizukuScript: boolean;
  shizukuLib: string | null;
  sceneInstalled: boolean;
  sceneScript: boolean;
}

export interface Calibration { sign: number; medianMa: number; samples: number; }

export interface FpsSample {
  sec: number;
  package: string | null;
  fps: number;
  avgFrameMs: number;
  maxFrameMs: number;
  jank: number;
  bigJank: number;
  dropped: number;
  frameMs: number[];
  gaps: number;
  tsFps: number | null;
  api: string | null;
}

export interface BatteryFix { flip: boolean; scale: number; dual: boolean; }
