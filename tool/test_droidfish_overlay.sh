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
# Only this disposable emulator's debug package is captured.
adb exec-out run-as io.github.abdullahn521.chesspilotplus cat files/logs/chesspilot-native.log > plynova-evidence/session.log || result=1
adb logcat -d -s NovaPlyTiming ActivityManager ActivityTaskManager AndroidRuntime flutter PlyNova > plynova-evidence/emulator-logcat.txt
if [ "$result" -ne 0 ]; then
  adb exec-out screencap -p > plynova-evidence/emulator-failure.png
fi
test -s plynova-evidence/droidfish-fresh.png || result=1
if test -s plynova-evidence/gameplay.mp4; then
  python3 tool/android_recording_times.py plynova-evidence/gameplay.mp4 > plynova-evidence/frame-times.csv || result=1
else
  result=1
fi
exit "$result"
