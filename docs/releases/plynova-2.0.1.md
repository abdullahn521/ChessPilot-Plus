# PlyNova 2.0.1 ARM64 test candidate

- Board calibration now survives restarts. Settings can scan the visible
  board, save its region, or clear it. Recognition slows down after missed
  scans and eventually pauses until the next manual scan.
- An ambiguous restart suggests a new game. Confirm the suggestion or use
  the floating Reset button. A confirmed previous game result and a stable
  opening position can trigger a reset while sharing remains active.
- History exports PGN files through Android sharing and displays the date,
  engine, search time, evaluation, and available ponder and tablebase
  statistics. Post-game analysis always runs local Stockfish. Eligible saved
  positions can also use Lichess when cloud lookup is enabled.
- Engine can compare 1, 2, 4, 6 and 8 threads at the current hash size. The
  benchmark reports missed deadlines and keeps the selected configuration.
- Settings includes overlay animation and contrast controls and can reset
  the floating control position. The Android startup splash and launcher
  use the PlyNova mark, and the floating controls have new motion.

## Verified APK

| Field | Value |
| --- | --- |
| File | `PlyNova-2.0.1-android-arm64.apk` |
| Build commit | `1471d52d7bfcd995e79922ea2c8bfa4dc43f1f90` |
| Size | 104,142,776 bytes |
| ABI | `arm64-v8a` |
| SHA-256 | `eaa2104357dc67c7ab84524b4ea159a9fff6cc26f3177bc7999adee1badc4ab4` |
| Signing certificate SHA-256 | `8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f` |

The certificate matches the archived ChessPilot+ 1.0.0 and PlyNova 2.0.0
APKs. The downloaded bytes, APK signature, ARM64 binaries and 16 KiB
alignment passed verification. A physical Galaxy S24+ update remains
unverified.

## Installation and rollback

Keep your working installation. Open the private ARM64 APK and follow
Android's normal update prompt. The version code is 3 and the application ID
is `io.github.abdullahn521.chesspilotplus`. If Android reports an incompatible
signature, close the installer and leave the working app installed.

For on-device acceptance, use a local or explicitly engine-permitted game.
Check that screen sharing, Play, immediate Stop, the notification, and
manual and automatic board scans work. Use **History → Share PGN file** to
export any games you want to retain. Android generally blocks a lower
version code, so keep the previous APK and back up data before considering
an uninstall. Uninstalling can remove the private history and settings.

See the [engineering audit](../PLYNOVA_V2_AUDIT.md) for the host results,
deployment limits and remaining Galaxy S24+ checks.
