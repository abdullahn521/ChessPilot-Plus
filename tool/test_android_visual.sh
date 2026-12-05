#!/usr/bin/env bash
set -u
status=0
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell mkdir -p /data/local/tmp/plynova-evidence
(cd app/android && bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64) || status=$?
adb pull /data/local/tmp/plynova-evidence plynova-evidence || {
  if [ "$status" -eq 0 ]; then status=1; fi
}
mkdir -p plynova-evidence
if [ "$status" -ne 0 ]; then
  adb exec-out screencap -p > plynova-evidence/emulator-failure.png
  adb logcat -d -s ActivityManager ActivityTaskManager AndroidRuntime flutter PlyNova > plynova-evidence/emulator-logcat.txt
fi
exit "$status"
