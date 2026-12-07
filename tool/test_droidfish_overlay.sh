#!/usr/bin/env bash
set -euo pipefail
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell mkdir -p /data/local/tmp/plynova-evidence
adb install -g droidfish-fdroid.apk
mkdir -p plynova-evidence
recording="${PLYNOVA_EVIDENCE_RECORDING:-standard}"
case "$recording" in
  standard) video_size=720x1600; video_rate=4000000 ;;
  light)    video_size=360x800; video_rate=1000000 ;;
  *) echo "Invalid evidence recording preset" >&2; exit 2 ;;
esac
printf 'preset=%s\nsize=%s\nbitrate=%s\n' "$recording" "$video_size" "$video_rate" \
  >plynova-evidence/recording-profile.txt
# Own screenrecord from adb: UiAutomation tokenizes commands and cannot safely
# launch a quoted shell pipeline. The test triggers recording just before Reload.
adb shell rm -f /data/local/tmp/nova-start-recording /data/local/tmp/nova-recorder.pid /data/local/tmp/plynova-evidence/gameplay.mp4
adb shell "while [ ! -f /data/local/tmp/nova-start-recording ]; do sleep 0.1; done
echo \$\$ >/data/local/tmp/nova-recorder.pid
exec screenrecord --size $video_size --bit-rate $video_rate /data/local/tmp/plynova-evidence/gameplay.mp4" >plynova-evidence/recorder.log 2>&1 &
recorder_adb=$!
result=0
(cd app/android && bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64 \
  -Pandroid.testInstrumentationRunnerArguments.class=io.github.otakuweber.chesspilot.DroidFishOverlayTest) || result=$?
if adb shell test -f /data/local/tmp/nova-recorder.pid; then
  adb shell 'kill -2 "$(cat /data/local/tmp/nova-recorder.pid)"' || true
else
  kill "$recorder_adb" 2>/dev/null || true
fi
wait "$recorder_adb" || true
adb pull /data/local/tmp/plynova-evidence/. plynova-evidence || result=1
test -s plynova-evidence/session.log || result=1
adb logcat -d -s NovaPlyTiming PlyNovaCapture ActivityManager ActivityTaskManager AndroidRuntime flutter PlyNova > plynova-evidence/emulator-logcat.txt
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
