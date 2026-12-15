#!/usr/bin/env bash
# Builds crates/toolkit-core/assets/helper.dex from Helper.java.
# Needs: JDK 11+ and the Android SDK (platforms;android-34 + build-tools;34.0.0).
#   ANDROID_HOME=/path/to/sdk ./helper/build.sh
set -euo pipefail
cd "$(dirname "$0")"
: "${ANDROID_HOME:?set ANDROID_HOME to your Android SDK}"
JAR=$(ls -d "$ANDROID_HOME"/platforms/android-*/android.jar | sort -V | tail -1)
D8=$(ls -d "$ANDROID_HOME"/build-tools/*/d8 | sort -V | tail -1)
rm -rf build && mkdir -p build/classes
javac --release 8 -cp "$JAR" -d build/classes tk/Helper.java
"$D8" --release --min-api 21 --lib "$JAR" --output build build/classes/tk/*.class
mkdir -p ../crates/toolkit-core/assets
cp build/classes.dex ../crates/toolkit-core/assets/helper.dex
echo "OK -> crates/toolkit-core/assets/helper.dex ($(wc -c < ../crates/toolkit-core/assets/helper.dex) bytes)"
