#!/usr/bin/env bash
set -u
status=0
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell mkdir -p /data/local/tmp/plynova-evidence
(cd app/android && bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64 \
  -Pandroid.testInstrumentationRunnerArguments.class=io.github.otakuweber.chesspilot.OverlayInteractionTest) || status=$?
(cd app/android && bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64 \
  -Pandroid.testInstrumentationRunnerArguments.class=io.github.otakuweber.chesspilot.ProductionCaptureTest \
  -Pandroid.testInstrumentationRunnerArguments.productionCapture=true) || status=$?
adb pull /data/local/tmp/plynova-evidence plynova-evidence || {
  if [ "$status" -eq 0 ]; then status=1; fi
}
mkdir -p plynova-evidence
for view in home engine history settings overlay-closed overlay-expanded overlay-compact capture-board-confirmed; do
  if [ ! -s "plynova-evidence/$view.png" ]; then
    printf 'Required Android capture missing: %s\n' "$view" >&2
    status=1
  fi
done
if [ "$status" -ne 0 ]; then
  adb exec-out screencap -p > plynova-evidence/emulator-failure.png
  adb logcat -d -s ActivityManager ActivityTaskManager AndroidRuntime flutter PlyNova > plynova-evidence/emulator-logcat.txt
fi
exit "$status"
