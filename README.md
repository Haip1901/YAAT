<div align="center">

<img src="assets/icon.png" width="128" alt="YAAT" />

# YAAT

### Yet Another Android Toolkit

App Windows nhẹ và nhanh để debloat, mirror, xem thông tin và kết nối điện thoại Android qua ADB.
Một app nhỏ thay cho UAD-ng GUI + scrcpy GUI + một đống script.

[![Release](https://img.shields.io/github/v/release/Haip1901/YAAT?style=for-the-badge&color=4fe8b8&labelColor=12283e)](https://github.com/Haip1901/YAAT/releases/latest)
[![License](https://img.shields.io/badge/license-GPL--3.0-4fe8b8?style=for-the-badge&labelColor=12283e)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-4fe8b8?style=for-the-badge&labelColor=12283e)](#cài-đặt)
[![Built with](https://img.shields.io/badge/Rust%20%C2%B7%20Tauri%20v2%20%C2%B7%20Svelte%205-f08a4b?style=for-the-badge&labelColor=12283e)](#phát-triển)

[English](README.en.md) · **Tiếng Việt**

</div>

<br />

<p align="center">
  <img src="docs/screenshots/device-info.png" width="49%" alt="Device info" />
  <img src="docs/screenshots/apps.png" width="49%" alt="Apps và Quick debloat" />
</p>
<p align="center">
  <img src="docs/screenshots/mirror.png" width="49%" alt="Mirror màn hình bằng scrcpy" />
  <img src="docs/screenshots/wifi-adb.png" width="49%" alt="Ghép nối Wi-Fi ADB" />
</p>

## Điểm nổi bật

- **Nhẹ và nhanh.** Lõi Rust + Tauri, không Electron.
- **An toàn.** Mọi thao tác xoá đều xem trước và xác nhận. Debloat khôi phục được (`pm uninstall --user 0`).
- **Cho cả máy cũ lẫn mới.** Phát triển trên máy thật từ Android 10 đến Android 16 (Xiaomi / POCO, Samsung, Realme).
- **Tự bảo trì.** Tự tải và cập nhật `platform-tools`, `scrcpy`; mỗi lần mở app tự kiểm tra bản YAAT mới trên GitHub.
- **English / Tiếng Việt**, màu nhấn và theme Material You (Monet).

## Tính năng

### Device info
Model, Android version, security patch, chip, RAM, storage, display, battery (health, temperature, voltage, charge cycles nếu máy cho đọc), bootloader, screenshot trực tiếp, reboot vào Recovery / Bootloader.
Nhận diện cả máy **không** ở chế độ ADB, chỉ đọc:
- **Fastboot** — đọc giá trị `getvar`.
- **Samsung MTP** — IMEI, serial, version AP / BL / CP / CSC, lock status, qua cổng COM modem của Samsung (chỉ gửi `AT+DEVCONINFO`).
- **Samsung Download mode, Qualcomm EDL, MediaTek BROM** — chỉ nhận diện.

> YAAT không flash, không unlock, không erase bất cứ thứ gì.

### Apps
Danh sách app kèm icon và tên thật, nhãn an toàn theo [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation): **Safe / Advanced / Expert / Danger**.
Uninstall, disable, enable, restore, tìm kiếm, tự backup trước khi đổi.

Các nút **Quick debloat** theo hãng — Common, Samsung, Xiaomi / POCO, Oppo / Realme / OnePlus, Google. Mỗi nút chỉ gom app rác ít ai dùng (ads, telemetry, promo) đang có thật trên máy. Bạn xem lại danh sách rồi mới xác nhận.

### Remove ads
Tìm app đội lốt cleaner / booster / antivirus, app tên giả và popup nền hung hãn. Có monitor popup trực tiếp, whitelist cá nhân và **YAAT Ads DB** — database chung nằm ngay trong source (`data/ads-db.json`), ai cũng đóng góp được qua pull request. Package có trong DB luôn được đánh dấu và chọn sẵn; vẫn luôn hỏi xác nhận trước khi xoá. Xem [CONTRIBUTING.md](CONTRIBUTING.md).

### Mirror
Giao diện cho scrcpy với preset (Balanced, Gaming, High quality, Wi-Fi saver): độ phân giải theo cạnh ngắn, codec (H.264 / H.265 / AV1), FPS, bitrate, audio routing (kể cả giữ tiếng game trên máy trong khi thu về PC), recording.

### Wi-Fi ADB
Pair bằng **QR code**, bằng **mã 6 số** (tự dò máy), hoặc bật `tcpip` bằng cáp. Tự reconnect và có diagnostics.

### Backup
Lưu và khôi phục trạng thái app.

### Settings
Ngôn ngữ, màu nhấn / Monet, đường dẫn tool, sửa Windows Firewall (chỉ thêm luật cho phép, không bao giờ tắt firewall), tự kiểm tra cập nhật.

## Cài đặt

1. Tải `YAAT_x.y.z_x64-setup.exe` mới nhất ở [**Releases**](https://github.com/Haip1901/YAAT/releases/latest).
2. Chạy file. Windows SmartScreen có thể cảnh báo vì bộ cài chưa ký số: bấm **More info → Run anyway**.
3. Cắm điện thoại đã bật **USB debugging** (hoặc pair qua Wi-Fi) rồi mở YAAT.

`adb` và `scrcpy` được tự tải ở lần chạy đầu. Có thể trỏ tới bản của bạn trong **Settings**.

Khi mở, YAAT kiểm tra bản mới và có thể tự tải rồi chạy bộ cài (tắt được trong **Settings**).

## Phát triển

Cần: [Rust](https://rustup.rs), [Node.js 20+](https://nodejs.org), Microsoft C++ Build Tools, WebView2.

```bash
npm install
npm run dev        # development mode, Rust tự rebuild
npm run build      # installer trong target\release\bundle\nsis
```

Xem giao diện trên trình duyệt với dữ liệu giả (không cần điện thoại):

```bash
npm --prefix ui install
npm --prefix ui run dev    # http://localhost:5173
```

Kiểm tra:

```bash
cargo test --workspace
npm --prefix ui run check
npm --prefix ui run build
```

Cấu trúc: `crates/toolkit-core` (logic và test) · `src-tauri` (command mỏng) · `ui` (Svelte 5 + Tailwind v4). Kiến trúc và quy tắc ở [`AGENTS.md`](AGENTS.md); phần helper icon ở [`helper/README.md`](helper/README.md).
Mọi chuỗi giao diện đi qua `tr()`; thêm bản tiếng Anh vào `ui/src/lib/en.ts`.

Release do GitHub Actions build: đẩy tag như `v1.0.1` là bộ cài được đính vào release mới (tính năng tự cập nhật của app tải đúng bộ cài này).

## Tình trạng

YAAT đang ở **v1.0.0**, phát triển trên máy thật nhưng chưa thử hết mọi model và Android skin. Bộ quét quảng cáo và vài phần đọc Samsung / fastboot vẫn đang chỉnh. Báo lỗi kèm model máy và Android version rất được hoan nghênh.

## Credits và giấy phép

[GPL-3.0-or-later](LICENSE). Danh sách gói (`uad_lists.json`) lấy từ [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation) (GPL-3.0). [scrcpy](https://github.com/Genymobile/scrcpy) (Apache-2.0) và Android platform-tools (Google) được tải lúc chạy, không đóng gói kèm.

<div align="center"><sub>Made by <a href="https://github.com/Haip1901">Haip1901</a></sub></div>
