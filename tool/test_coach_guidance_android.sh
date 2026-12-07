#!/usr/bin/env bash
set -euo pipefail
mkdir -p coach-guidance-evidence
adb shell 'mkdir -p /data/local/tmp/plynova-guidance-evidence && rm -f /data/local/tmp/plynova-guidance-evidence/coach-guidance-white.png /data/local/tmp/plynova-guidance-evidence/coach-guidance-black.png /data/local/tmp/plynova-guidance-evidence/coach-guidance-pane.png'
adb shell 'mkdir -p /data/local/tmp/plynova-evidence && rm -f /data/local/tmp/plynova-evidence/coach-window.png'
status=0
(
  cd app/android
  bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64 \
      '-Pandroid.testInstrumentationRunnerArguments.class=io.github.otakuweber.chesspilot.CoachGuidanceRenderingTest,io.github.otakuweber.chesspilot.OverlayInteractionTest#coachReusesTheExistingFloatingPanelThroughSwitchAndDrag'
) > coach-guidance-evidence/gradle.txt 2>&1 || status=$?
cat coach-guidance-evidence/gradle.txt
for orientation in white black pane; do
  if ! adb pull "/data/local/tmp/plynova-guidance-evidence/coach-guidance-$orientation.png"       "coach-guidance-evidence/$orientation.png"; then
    status=1
  fi
done
adb pull /data/local/tmp/plynova-evidence/coach-window.png coach-guidance-evidence/window.png || status=1
# ADB may return shell errors as nonempty ASCII output. Verify binary PNG
# framing and dimensions instead of treating any nonempty file as evidence.
if ! python3 - <<'PYPNG'
from pathlib import Path
import struct
for orientation in ('white', 'black', 'pane', 'window'):
    data = Path(f'coach-guidance-evidence/{orientation}.png').read_bytes()
    assert data.startswith(b'\x89PNG\r\n\x1a\n') and data[12:16] == b'IHDR'
    width, height = struct.unpack('>II', data[16:24])
    assert width > 120 and height > 120, (width, height)
    print(f"{orientation}: verified PNG header, {width}x{height}")
PYPNG
then
  status=1
fi
exit "$status"
