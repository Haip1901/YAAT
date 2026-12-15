export type Safety = 'safe' | 'advanced' | 'expert' | 'danger' | 'unknown';
export type PkgKind = 'user' | 'system';
export type PkgState = 'enabled' | 'disabled' | 'uninstalled';
export type Action = 'uninstall' | 'disable' | 'enable' | 'restore';
export type RestoreMode = 'bringback' | 'exact';
export type Page = 'apps' | 'screen' | 'ads' | 'wifi' | 'backups' | 'settings';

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
}

export interface DbInfo {
  name: string;
  path: string;
  count: number;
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
