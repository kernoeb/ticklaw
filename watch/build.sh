#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
BT="$SDK/build-tools/36.0.0"
JAR="$SDK/platforms/android-33/android.jar"
KEY="$HOME/.android/debug.keystore"
mkdir -p build "$HOME/.android"
cd build && rm -rf ./classes ./test ./*.apk ./*.dex && cd ..
javac --release 11 -d build/test src/dev/ticklaw/watch/Status.java test/dev/ticklaw/watch/*.java
java -cp build/test dev.ticklaw.watch.StatusTest
javac --release 11 -cp "$JAR" -d build/classes src/dev/ticklaw/watch/*.java
"$BT/d8" --release --min-api 28 --lib "$JAR" --output build build/classes/dev/ticklaw/watch/*.class
"$BT/aapt2" compile --dir res -o build/res.zip
"$BT/aapt2" link -o build/raw.apk build/res.zip --manifest AndroidManifest.xml -I "$JAR" --min-sdk-version 28 --target-sdk-version 28
(cd build && zip -q raw.apk classes.dex)
"$BT/zipalign" -f 4 build/raw.apk build/ticklaw.apk
[ -f "$KEY" ] || keytool -genkeypair -keystore "$KEY" -storepass android -keypass android -alias androiddebugkey -keyalg RSA -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
"$BT/apksigner" sign --ks "$KEY" --ks-pass pass:android build/ticklaw.apk
ls -l build/ticklaw.apk
