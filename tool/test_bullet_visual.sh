#!/usr/bin/env bash
set -u
status=0
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell mkdir -p /data/local/tmp/plynova-evidence
(cd app/android && bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64 \
  '-Pandroid.testInstrumentationRunnerArguments.class=io.github.otakuweber.chesspilot.OverlayInteractionTest#localBulletBoardMovesAndStopsWithRealStockfish') || status=$?
mkdir -p plynova-evidence
adb pull /data/local/tmp/plynova-evidence/. plynova-evidence || status=1
for view in bullet-start bullet-reply bullet-stopped; do
  if [ ! -s "plynova-evidence/$view.png" ]; then
    echo "Missing required evidence: $view" >&2
    status=1
  fi
done
if [ "$status" -ne 0 ]; then
  adb exec-out screencap -p > plynova-evidence/emulator-failure.png
  adb logcat -d -s ActivityManager ActivityTaskManager AndroidRuntime flutter PlyNova > plynova-evidence/emulator-logcat.txt
fi
exit "$status"
