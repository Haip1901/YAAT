# ADB Toolkit — hướng dẫn cho AI/dev

Ứng dụng Windows (Tauri v2) quản lý Android qua ADB: debloat theo UAD-ng, Wi-Fi ADB (QR / tcpip), backup/restore.
Ưu tiên: nhẹ, mượt trên máy yếu, mở rộng dần nhiều tính năng.

## Kiến trúc (giữ nguyên khi thêm tính năng)
```
crates/toolkit-core/   Rust thuần, KHÔNG phụ thuộc Tauri. Toàn bộ logic + test nằm ở đây.
  adb.rs        chạy adb (tìm adb, timeout, không bật cửa sổ console). Mọi module khác chỉ nói chuyện với máy qua đây.
  device.rs     parse `adb devices -l`
  wifi.rs       QR pairing (mDNS), pair/connect thủ công, `adb tcpip`
  packages.rs   liệt kê gói (1 lệnh shell), trạng thái, gỡ/tắt/bật/khôi phục (gộp 40 gói/lệnh)
  uad.rs        danh sách UAD-ng: bản đóng gói sẵn + tự cập nhật (ETag), nhãn Safe/Advanced/Expert/Danger
  icons.rs      cache icon+tên trên đĩa (index.json + <pkg>.png)
  helper.rs     lấy icon+tên hàng loạt bằng helper.dex chạy qua app_process
  backup.rs     backup/restore trạng thái ứng dụng (+ kế hoạch khôi phục)
  config.rs     config.json
src-tauri/      Lớp mỏng: command + event + scheme `icon://`. KHÔNG đặt logic nghiệp vụ ở đây.
ui/             Svelte 5 + Tailwind v4. `lib/api.ts` là cổng duy nhất gọi backend. `lib/mock.ts` = backend giả cho `npm --prefix ui run dev` trên trình duyệt.
helper/         Java -> helper.dex chạy trên điện thoại (xem helper/README.md)
```

## Thêm một tính năng mới (quy trình)
1. Viết module trong `crates/toolkit-core/src/` + unit test (parse output thật của adb bằng chuỗi mẫu).
2. Thêm command mỏng trong `src-tauri/src/commands.rs`, đăng ký trong `main.rs` (`generate_handler!`).
3. Thêm hàm vào `ui/src/lib/api.ts` + kiểu trong `types.ts` (JSON là camelCase: Rust dùng `#[serde(rename_all = "camelCase")]`).
4. Thêm trang `ui/src/pages/X.svelte`, mục menu trong `App.svelte`, và case trong `lib/mock.ts`.

## Quy tắc bắt buộc
- Tên gói / serial đi vào lệnh shell trên máy => luôn qua `adb::is_safe_token`. Không bao giờ nối chuỗi người dùng nhập vào shell.
- Thao tác thay đổi máy (gỡ/tắt) phải có backup tự động (config `autoBackupBeforeChange`) và xác nhận ở UI.
- Không dùng blur/backdrop-filter/shadow nặng; animation chỉ `transform`/`opacity`. Danh sách dài luôn dùng `VirtualList`.
- Lệnh adb luôn async; UI không được đứng.
- Giao thức khung dữ liệu helper nằm ở 2 nơi (`helper/tk/Helper.java`, `helper.rs`): sửa cùng lúc.

## Kiểm tra
- `cargo test -p toolkit-core` (có test chạy qua adb giả, chỉ trên Linux/macOS)
- `cargo check -p adb-toolkit`
- `npm --prefix ui run check` và `npm --prefix ui run build`
- Xem giao diện không cần điện thoại: `npm --prefix ui run dev` rồi mở http://localhost:5173 (dùng dữ liệu giả).

## Giấy phép
`crates/toolkit-core/assets/uad_lists.json` lấy từ UAD-ng (GPL-3.0). Dự án này để GPL-3.0-or-later.

## Ad remover ("Xoá quảng cáo")
- Core: `blocklist.rs` (personal DB `hai-ads.json`, name `Hai Ads DB`, change via `DB_FILE`/`DB_NAME`), `adware.rs` (pure scoring `analyze()`, `scan()`, `monitor()`), helper `--scan` mode in `helper/tk/Helper.java` (rebuild helper.dex after editing).
- Commands: `ads_scan`, `ads_apply` (disable/enable/remove, no backup; removed pkgs go to the DB), `ads_ignore`, `ads_db_*`, `ads_monitor_*`. UI: `ui/src/pages/Ads.svelte`.
- Flow: scan -> user confirms table -> temp-disable -> if popups stop, remove. Never auto-remove.
- Heuristics unverified on real devices (events-log format, appops output): tune `adware.rs` parsers with real output.

## platform-tools & firewall
- `platform_tools.rs` keeps `<root>/platform-tools` current (preferred by `Adb::resolve` when `autoPlatformTools`). `firewall.rs` (Windows only; PowerShell + one UAC prompt) removes block rules and allows the app and adb. Never disable the firewall itself.

## i18n
Mọi chuỗi UI dùng `tr()`; thêm bản tiếng Anh vào `ui/src/lib/en.ts`.
