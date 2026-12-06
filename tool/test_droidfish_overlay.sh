#!/usr/bin/env bash
set -euo pipefail
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell mkdir -p /data/local/tmp/plynova-evidence
adb install -g droidfish-fdroid.apk
mkdir -p plynova-evidence
result=0
(cd app/android && bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64 \
  -Pandroid.testInstrumentationRunnerArguments.class=io.github.otakuweber.chesspilot.DroidFishOverlayTest) || result=$?
adb pull /data/local/tmp/plynova-evidence/. plynova-evidence || result=1
adb logcat -d -s ActivityManager ActivityTaskManager AndroidRuntime flutter PlyNova > plynova-evidence/emulator-logcat.txt
if [ "$result" -ne 0 ]; then
  adb exec-out screencap -p > plynova-evidence/emulator-failure.png
fi
test -s plynova-evidence/droidfish-fresh.png || result=1
exit "$result"
