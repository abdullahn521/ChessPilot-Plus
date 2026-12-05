#!/usr/bin/env bash
set -u
status=0
(cd app/android && bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64) || status=$?
adb pull /sdcard/Android/data/io.github.abdullahn521.chesspilotplus/files/plynova-evidence plynova-evidence || {
  if [ "$status" -eq 0 ]; then status=1; fi
}
mkdir -p plynova-evidence
if [ "$status" -ne 0 ]; then
  adb exec-out screencap -p > plynova-evidence/emulator-failure.png
  adb logcat -d -s AndroidRuntime flutter PlyNova > plynova-evidence/emulator-logcat.txt
fi
exit "$status"
