# helper.dex — vì sao có và cách build

App lấy **tên + icon** của ứng dụng bằng một file dex nhỏ chạy trên điện thoại qua
`app_process` (cùng kỹ thuật scrcpy dùng). Android tự render icon (adaptive, vector, theme)
nên luôn đúng, và **một lệnh adb** trả về hàng trăm icon. Không cài app, không cần root.

Nếu chưa có `crates/toolkit-core/assets/helper.dex` thì app vẫn build và chạy bình thường,
chỉ là icon hiện dạng chữ cái màu và tên app suy ra từ tên gói.

## Cách build (chọn 1)

1. **GitHub Actions (dễ nhất)**: workflow `.github/workflows/build.yml` tự build helper rồi build app.
2. **Máy local**: cài JDK 11+ và Android SDK (`platforms;android-34`, `build-tools;34.0.0`),
   đặt `ANDROID_HOME`, rồi chạy `helper/build.sh` (Linux/macOS) hoặc `helper/build.ps1` (Windows).

Giao thức khung dữ liệu nằm ở đầu `Helper.java` và `crates/toolkit-core/src/helper.rs`;
sửa một bên thì sửa bên kia.

## Build không cần Android SDK (Debian/Ubuntu)
```
sudo apt install openjdk-17-jdk-headless dalvik-exchange libandroid-23-java
javac --release 8 -cp /usr/lib/android-sdk/platforms/android-23/android.jar -d build/classes tk/Helper.java
/usr/lib/android-sdk/build-tools/debian/dx --dex --min-sdk-version=21 --output=build/classes.dex build/classes
cp build/classes.dex ../crates/toolkit-core/assets/helper.dex
```
(Bản `helper.dex` đi kèm dự án được build theo cách này, biên dịch với API 23, chạy được trên Android 5+.)

## Tự kiểm tra trên máy thật
```
adb push helper.dex /data/local/tmp/t.dex
adb shell "CLASSPATH=/data/local/tmp/t.dex app_process /system/bin tk.Helper --size 96 com.android.settings" > out.bin
```
`out.bin` phải bắt đầu bằng chữ `I` và chứa dữ liệu PNG. Nếu lỗi: `adb shell cat /data/local/tmp/tk-helper.log`.
