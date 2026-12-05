# PlyNova 2.0.3 Galaxy S24+ test candidate

This candidate addresses the repeated scan loop and improves capture and log
diagnostics. It retains the existing five-control overlay, both Stockfish
families, offline analysis, local history and consent-gated cloud providers.
Android package ID remains `io.github.abdullahn521.chesspilotplus`. Android
version code is 5. See the [root-cause report](../RECOGNITION_ROOT_CAUSE.md)
and [test results](../RECOGNITION_TEST_RESULTS.md).

## Galaxy S24+ acceptance

1. Export the PGNs you need from the existing PlyNova build. Keep the
   existing app and the separate ChessPilot+ Legacy installation installed.
2. Download the signed ARM64 test APK and open it in Android's installer.
   Choose **Update**. If Android rejects the update, leave your existing app
   installed and report the installation message.
3. Open PlyNova and check version 2.0.3. In **Settings → Diagnostics / logs → Share recent logs**,
   verify version code 5 and the source SHA published in the package report.
   Confirm existing settings and history remain available.
4. Open an offline chess practice board at the normal starting position.
   Authorize sharing, use the whole display, and move the floating controls
   outside the chessboard. Scan and confirm that the control strip reports a
   confirmed board. Repeat across both orientations.
5. Repeat three scans while the board and screen are static. Check that
   recognition settles and the overlay remains usable. Move a piece legally
   and check that the controller stays safe while the view changes.
6. Reset and scan a known midgame, for example the position after
   `1.e4 e5 2.Nf3 Nc6` with White to move. Select White as your side. The
   overlay should ask to confirm position context and then offer the side
   displayed at the bottom. Confirm the correct orientation. Open the native
   Intelligence panel with the chevron. Repeat with Black at the bottom.
7. Calibrate with the overlay outside the board, then move the overlay over
   the board. An obstructed or uncertain board must remain unconfirmed.
   Move it away and scan again. Repeat this check on FHD+ and QHD+ if available.
8. Press Stop during a scan. Wait on the same board, then run a manual scan.
   Verify that Stop does not automatically restart the cancelled work.
9. End screen sharing from Android. Verify capture readiness clears, then
   reconnect and repeat the starting-position scan. Close and reopen PlyNova
   and repeat the check while offline.
10. Export recent diagnostics immediately if any step fails. Send the file
    privately with the step number, board theme and orientation, and the
    display resolution. The export excludes screen images.

## Rollback

The 2.0.2 APK remains archived at SHA-256
`c2541026527e85f47a13b11b3fe817baffc362ab504015166efe89f6671fbc56`.
Android normally blocks installing a lower version code over an existing app.
Keep the installation and your exported PGNs if you encounter a problem.
Uninstalling can remove private history and settings. A compatible candidate
built from the rollback source with a higher version code can preserve
installation continuity. The separate Legacy installation stays untouched.

## Verified package

| Field | Value |
| --- | --- |
| File | `PlyNova-2.0.3-android-arm64.apk` |
| Build source | `6211559378b7e5fe1ecf0c4ac8dbed0c1b45d523` |
| APK size | 193,599,772 bytes |
| SHA-256 | `8a54545f233e925b05b2522f9f1c81726e77f94c58455f6ca13ecd8319863b51` |
| Certificate SHA-256 | `8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f` |

The APK signature verifies. Its certificate matches the archived V1, 2.0.1
and 2.0.2 candidates. The certificate of the installed Samsung copy remains
unverified until an in-place update is attempted. ZIP integrity, 16 KiB ZIP
and ELF alignment, the native ARM64 payload, Flutter AOT, both Stockfish families,
both NNUE hashes, the packaged ONNX model, services, permissions and notices
passed the local verifier. The private server streamed matching bytes.

Samsung acceptance is open. The candidate is for the checklist above.
