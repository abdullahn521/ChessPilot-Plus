#!/usr/bin/env bash
set -euo pipefail
mkdir -p coach-guidance-evidence
status=0
(
  cd app/android
  bash ./gradlew :app:connectedDebugAndroidTest -Ptarget-platform=android-x64 \
      -Pandroid.testInstrumentationRunnerArguments.class=io.github.otakuweber.chesspilot.CoachGuidanceRenderingTest
) > coach-guidance-evidence/gradle.txt 2>&1 || status=$?
cat coach-guidance-evidence/gradle.txt
for orientation in white black; do
  if adb exec-out run-as io.github.abdullahn521.chesspilotplus.humangmpreview cat \
      "files/coach-guidance-$orientation.png" > "coach-guidance-evidence/$orientation.png"; then
    test -s "coach-guidance-evidence/$orientation.png" || status=1
  else
    rm -f "coach-guidance-evidence/$orientation.png"
    status=1
  fi
done
exit "$status"
