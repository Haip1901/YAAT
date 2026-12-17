<div align="center">

<img src="assets/icon.png" width="128" alt="YAAT" />

# YAAT

### Yet Another Android Toolkit

A fast, lightweight Windows app to debloat, mirror, inspect and connect Android phones over ADB.
One small app instead of UAD-ng GUI + scrcpy GUI + a pile of scripts.

[![Release](https://img.shields.io/github/v/release/Haip1901/YAAT?style=for-the-badge&color=4fe8b8&labelColor=12283e)](https://github.com/Haip1901/YAAT/releases/latest)
[![License](https://img.shields.io/badge/license-GPL--3.0-4fe8b8?style=for-the-badge&labelColor=12283e)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-4fe8b8?style=for-the-badge&labelColor=12283e)](#install)
[![Built with](https://img.shields.io/badge/Rust%20%C2%B7%20Tauri%20v2%20%C2%B7%20Svelte%205-f08a4b?style=for-the-badge&labelColor=12283e)](#development)

**English** · [Tiếng Việt](README.md)

</div>

<br />

<p align="center">
  <img src="docs/screenshots/device-info.png" width="49%" alt="Device info" />
  <img src="docs/screenshots/apps.png" width="49%" alt="Apps and Quick debloat" />
</p>
<p align="center">
  <img src="docs/screenshots/mirror.png" width="49%" alt="Screen mirroring with scrcpy" />
  <img src="docs/screenshots/wifi-adb.png" width="49%" alt="Wi-Fi ADB pairing" />
</p>

## Highlights

- **Small and quick.** Rust core + Tauri, no Electron.
- **Safe by design.** Every destructive action is previewed and confirmed. Debloat is reversible (`pm uninstall --user 0`, restore any time).
- **Made for new and old phones.** Developed against real phones from Android 10 up to Android 16 (Xiaomi / POCO, Samsung, Realme).
- **Self-maintaining.** Downloads and updates `platform-tools` and `scrcpy` by itself, checks GitHub for new YAAT releases on launch.
- **English / Tiếng Việt**, accent colors and Material You (Monet) theming.

## Features

### Device info
Model, Android version and security patch, chip, RAM, storage, display, battery (health, temperature, voltage, charge cycles when the phone exposes them), bootloader state, live screenshot, reboot to Recovery / Bootloader.
Also recognizes phones that are **not** in ADB mode, read-only:
- **Fastboot** — reads `getvar` values.
- **Samsung MTP** — IMEI, serial, AP / BL / CP / CSC versions, lock status, via the Samsung modem COM port (`AT+DEVCONINFO` only).
- **Samsung Download mode, Qualcomm EDL, MediaTek BROM** — detection only.

> YAAT never flashes, unlocks or erases anything.

### Apps
Installed apps with real names and icons, plus the safety rating from [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation): **Safe / Advanced / Expert / Danger**.
Uninstall, disable, enable and restore, search, automatic backup before changes.

**Quick debloat** buttons per brand — Common, Samsung, Xiaomi / POCO, Oppo / Realme / OnePlus, Google. Each one only collects rarely used junk (ads, telemetry, promo apps) that is actually installed on the phone. You review the list before anything is removed.

### Remove ads
Finds apps disguised as cleaners / boosters / antivirus, fake-named apps and aggressive background popups. Live popup monitor, personal whitelist and the **YAAT Ads DB** — a shared database that lives in the source (`data/ads-db.json`) and is extended through pull requests. Packages in the DB are always flagged and pre-selected; you still confirm before anything is removed. See [CONTRIBUTING.md](CONTRIBUTING.md).

### Mirror
scrcpy front end with presets (Balanced, Gaming, High quality, Wi-Fi saver): resolution by short side, codec (H.264 / H.265 / AV1), FPS, bitrate, audio routing (including keeping game sound on the phone while capturing it on the PC), recording.

### Wi-Fi ADB
Pair with **QR code**, with the **6-digit pairing code** (auto-detects the phone), or enable `tcpip` with a cable. Auto-reconnect and diagnostics.

### Backup
Save and restore your app state.

### Settings
Language, accent color / Monet, tool paths, Windows Firewall fix (only adds allow rules, never turns the firewall off), automatic update check.

## Install

1. Download the latest `YAAT_x.y.z_x64-setup.exe` from [**Releases**](https://github.com/Haip1901/YAAT/releases/latest).
2. Run it. Windows SmartScreen may warn because the installer is not code-signed: click **More info → Run anyway**.
3. Plug in a phone with **USB debugging** enabled (or pair over Wi-Fi), and open YAAT.

`adb` and `scrcpy` are downloaded automatically on first run. You can point to your own copies in **Settings**.

YAAT checks for a newer release when it starts and can download and run the installer for you (can be turned off in **Settings**).

## Development

Requirements: [Rust](https://rustup.rs), [Node.js 20+](https://nodejs.org), Microsoft C++ Build Tools, WebView2.

```bash
npm install
npm run dev        # development mode, Rust rebuilds automatically
npm run build      # installer in target\release\bundle\nsis
```

Preview the UI in a browser with mock data (no phone needed):

```bash
npm --prefix ui install
npm --prefix ui run dev    # http://localhost:5173
```

Checks:

```bash
cargo test --workspace
npm --prefix ui run check
npm --prefix ui run build
```

Layout: `crates/toolkit-core` (logic and tests) · `src-tauri` (thin commands) · `ui` (Svelte 5 + Tailwind v4). Architecture and rules live in [`AGENTS.md`](AGENTS.md); the icon helper is described in [`helper/README.md`](helper/README.md).
All UI strings go through `tr()`; add the English text to `ui/src/lib/en.ts`.

Releases are built by GitHub Actions: push a tag such as `v1.0.1` and the installer is attached to a new release (the app's auto-update downloads that installer).

## Status

YAAT is at **v1.0.0** and is developed on real phones, but not every model and Android skin has been tested. The ad scanner and some Samsung / fastboot readouts are still being tuned. Bug reports with the phone model and Android version are very welcome.

## Credits and license

[GPL-3.0-or-later](LICENSE). Package lists (`uad_lists.json`) come from [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation) (GPL-3.0). [scrcpy](https://github.com/Genymobile/scrcpy) (Apache-2.0) and Android platform-tools (Google) are downloaded at runtime, not bundled.

<div align="center"><sub>Made by <a href="https://github.com/Haip1901">Haip1901</a></sub></div>
