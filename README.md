<p align="center"><img src="assets/icon.png" width="120" alt="YAAT" /></p>

# YAAT — Yet Another Android Toolkit

Tác giả: [Haip1901](https://github.com/Haip1901) · Repo: https://github.com/Haip1901/YAAT

Công cụ Windows nhẹ, nhanh để quản lý điện thoại Android qua ADB — thay cho UAD-ng GUI + scrcpy GUI trong một app.
Rust (lõi) + Tauri v2 + Svelte 5 + Tailwind v4. Giao diện tiếng Việt / English, hỗ trợ màu nhấn và Monet.

## Tính năng
- **Thông tin thiết bị**: model, Android, chip, RAM, bộ nhớ, màn hình, pin (sức khoẻ, số lần sạc nếu máy cho đọc), bootloader, ảnh màn hình; nhận diện máy ở chế độ Fastboot (đọc `getvar`), Samsung Download mode, MTP, EDL/BROM. Chỉ đọc, không flash.
- **Ứng dụng**: danh sách app kèm icon và tên thật, nhãn an toàn theo [UAD-ng](https://github.com/Universal-Debloater-Alliance/universal-android-debloater-next-generation) (Safe / Advanced / Expert / Danger), gỡ / tắt / bật / khôi phục, tìm kiếm, tự sao lưu trước khi đổi. Có nút **Gỡ rác nhanh** theo hãng (Chung, Samsung, Xiaomi/POCO, Oppo/Realme/OnePlus, Google): chỉ gom app rác ít ai dùng, bạn xem lại rồi mới xác nhận.
- **Xoá quảng cáo**: quét app đội lốt dọn rác / tăng tốc / diệt virus, app tên giả, popup nền hung hãn; database cá nhân + whitelist; luôn xác nhận trước khi xoá (tạm tắt → kiểm tra → xoá).
- **Phản chiếu màn hình**: scrcpy tự tải và cập nhật, độ phân giải theo cạnh ngắn, codec, FPS, bitrate, âm thanh (kể cả giữ tiếng game trên máy + thu về PC), cấu hình nhanh, ghi hình.
- **Wi-Fi ADB**: ghép nối bằng mã QR, mã 6 số (tự dò máy), tcpip bằng cáp, tự kết nối lại, chẩn đoán.
- **Backup**: lưu / khôi phục trạng thái ứng dụng.
- Tự kiểm tra bản mới của YAAT trên GitHub mỗi lần mở app (tắt được trong Cài đặt), bấm là tải và chạy bộ cài.
- Tự tải và cập nhật platform-tools; sửa tường lửa Windows (chỉ thêm luật cho phép, không tắt tường lửa).

## Chạy thử (Windows)
1. Cài [Rust](https://rustup.rs), [Node.js 20+](https://nodejs.org), Microsoft C++ Build Tools, WebView2 (có sẵn trên Win 10/11).
2. Trong thư mục dự án:
   ```
   npm install
   npm run dev        # chế độ phát triển (Rust tự rebuild)
   npm run build      # bộ cài .exe trong target\release\bundle\nsis
   ```
adb và scrcpy được app tự tải; có thể chỉ đường dẫn riêng trong Cài đặt.

## Xem giao diện không cần điện thoại
`npm --prefix ui install && npm --prefix ui run dev` rồi mở http://localhost:5173 (dữ liệu giả).

## Phát triển
- Kiến trúc và quy tắc: [`AGENTS.md`](AGENTS.md). Icon cần `helper.dex` (xem [`helper/README.md`](helper/README.md)).
- Kiểm tra: `cargo test --workspace`, `npm --prefix ui run check`, `npm --prefix ui run build`.
- Mọi chuỗi giao diện dùng `tr()`; thêm bản tiếng Anh vào `ui/src/lib/en.ts`.
- GitHub Actions (`.github/workflows/build.yml`) build helper + bộ cài; đẩy tag `v*` (ví dụ `v1.0.0`) để tạo bản phát hành; bộ cài `.exe` đính kèm release là thứ tính năng tự cập nhật tải về.

## Giấy phép
GPL-3.0-or-later (xem [`LICENSE`](LICENSE)). Danh sách gói `uad_lists.json` lấy từ UAD-ng (GPL-3.0). scrcpy (Apache-2.0) và platform-tools (Google) được tải về lúc chạy, không đóng gói kèm.

Chưa kiểm chứng đầy đủ trên mọi máy: bộ quét quảng cáo và một số thông báo lỗi còn đang được chỉnh theo thực tế.
