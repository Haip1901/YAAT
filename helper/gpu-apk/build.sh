#!/usr/bin/env bash
# Builds crates/toolkit-core/assets/yaat-gpu.apk (the optional GPU clock reader).
# Needs: JDK 11+, the Android SDK (platforms + build-tools: aapt, d8 or dx, zipalign, apksigner).
#   ANDROID_HOME=/path/to/sdk ./helper/gpu-apk/build.sh
# The signing key (yaat-gpu.jks) is committed on purpose: it only has to stay the same so updates of
# the app install over older versions. It protects nothing and is not a secret.
set -euo pipefail
cd "$(dirname "$0")"
if [ -n "${ANDROID_HOME:-}" ]; then
  JAR=$(ls -d "$ANDROID_HOME"/platforms/android-*/android.jar | sort -V | tail -1)
  BT=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
  AAPT="$BT/aapt"; ZIPALIGN="$BT/zipalign"; APKSIGNER="$BT/apksigner"; D8="$BT/d8"
else
  JAR=/usr/lib/android-sdk/platforms/android-23/android.jar
  AAPT=aapt; ZIPALIGN=zipalign; APKSIGNER=apksigner; D8=""
fi
rm -rf build && mkdir -p build/classes
javac --release 8 -cp "$JAR" -d build/classes src/com/yaat/gpu/*.java
if [ -n "$D8" ] && [ -x "$D8" ]; then
  "$D8" --release --min-api 21 --lib "$JAR" --output build build/classes/com/yaat/gpu/*.class
else
  /usr/lib/android-sdk/build-tools/debian/dx --dex --min-sdk-version=21 --output=build/classes.dex build/classes
fi
"$AAPT" package -f -M AndroidManifest.xml -I "$JAR" -F build/base.apk
(cd build && zip -q base.apk classes.dex)
"$ZIPALIGN" -f 4 build/base.apk build/aligned.apk
"$APKSIGNER" sign --ks yaat-gpu.jks --ks-pass pass:yaatgpu --key-pass pass:yaatgpu --out build/yaat-gpu.apk build/aligned.apk
mkdir -p ../../crates/toolkit-core/assets
cp build/yaat-gpu.apk ../../crates/toolkit-core/assets/yaat-gpu.apk
echo "OK -> crates/toolkit-core/assets/yaat-gpu.apk ($(wc -c < build/yaat-gpu.apk) bytes)"
