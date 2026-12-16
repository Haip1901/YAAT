// One-click "remove what you never use" lists per brand. Deliberately narrow: ad/telemetry/promo apps,
// duplicate stores and stubs. Anything people commonly use (gallery, calendar, browser, app store…) is NOT here.
// A package listed here is still skipped when UAD-ng rates it Expert or Danger. Entries ending in "*" are prefixes.
import { tr } from './i18n.svelte';

export interface Preset {
  id: string;
  label: string;
  desc: string;
  packages: string[];
}

export const PRESETS: Preset[] = [
  {
    id: 'common',
    label: tr('Chung'),
    desc: tr('App cài sẵn quảng bá của bên thứ ba, có trên nhiều hãng.'),
    packages: [
      'com.facebook.appmanager',
      'com.facebook.services',
      'com.facebook.system',
      'com.netflix.partner.activation',
      'com.aura.oobe.*',
      'com.ironsource.appcloud.*',
      'com.dti.*',
    ],
  },
  {
    id: 'samsung',
    label: 'Samsung',
    desc: tr('Bixby, Samsung Free, AR Zone, Tips, quảng cáo/telemetry của Samsung.'),
    packages: [
      'com.samsung.android.bixby.agent',
      'com.samsung.android.bixby.wakeup',
      'com.samsung.android.bixby.service',
      'com.samsung.android.visionintelligence',
      'com.samsung.android.app.spage',
      'com.samsung.android.arzone',
      'com.samsung.android.app.tips',
      'com.samsung.android.rubin.app',
      'com.samsung.android.mapsagent',
      'com.samsung.android.beaconmanager',
      'com.samsung.android.kidsinstaller',
      'com.samsung.android.stickercenter',
      'com.samsung.sree',
      'com.samsung.android.app.social',
      'flipboard.boxer.app',
    ],
  },
  {
    id: 'xiaomi',
    label: 'Xiaomi / POCO',
    desc: tr('MSA (quảng cáo), analytics, GetApps, Mi Video/Music, Mi Community…'),
    packages: [
      'com.miui.analytics',
      'com.miui.msa.global',
      'com.miui.systemAdSolution',
      'com.xiaomi.mipicks',
      'com.miui.hybrid',
      'com.miui.hybrid.accessory',
      'com.mi.globalminusscreen',
      'com.miui.bugreport',
      'com.miui.miservice',
      'com.miui.yellowpage',
      'com.miui.videoplayer',
      'com.miui.player',
      'com.mi.global.bbs',
      'com.mi.global.shop',
      'com.xiaomi.midrop',
      'com.xiaomi.glgm',
    ],
  },
  {
    id: 'oppo',
    label: 'Oppo / Realme / OnePlus',
    desc: tr('Quảng cáo màn hình khoá, telemetry, Video/Music/Game Center, Quick Apps.'),
    packages: [
      'com.opos.ads',
      'com.heytap.pictorial',
      'com.coloros.assistantscreen',
      'com.nearme.statistics.rom',
      'com.oppo.quicksearchbox',
      'com.coloros.video',
      'com.heytap.music',
      'com.nearme.gamecenter',
      'com.coloros.operationManual',
      'com.nearme.instant.platform',
    ],
  },
  {
    id: 'google',
    label: 'Google',
    desc: tr('Google TV, YT Music, Podcasts, News, Meet/Duo (nếu bạn không dùng).'),
    packages: [
      'com.google.android.videos',
      'com.google.android.apps.youtube.music',
      'com.google.android.apps.podcasts',
      'com.google.android.apps.magazines',
      'com.google.android.apps.tachyon',
      'com.google.android.music',
    ],
  },
];

export const matchesPreset = (preset: Preset, pkg: string) =>
  preset.packages.some((p) => (p.endsWith('*') ? pkg.startsWith(p.slice(0, -1)) : pkg === p));
