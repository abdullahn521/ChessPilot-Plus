# PlyNova 2.0.0 ARM64 test candidate

PlyNova adds adaptive search profiles, measured engine statistics, optional
pondering, board scans, history and PGN export, and an Android overlay that
places its performance panel around the detected board. The candidate uses
Stockfish 19. The host comparison of the development build did not establish
a strength gain.

## Verified build

| Field | Value |
| --- | --- |
| APK | `PlyNova-2.0.0-android-arm64.apk` |
| Build source | `61077cb76a3586f820a80fc094966828009ef77f` |
| Application ID | `io.github.abdullahn521.chesspilotplus` |
| Version | 2.0.0 (2) |
| ABI | `arm64-v8a` |
| APK size | 104,146,300 bytes |
| APK SHA-256 | `4bd2046638990a41ec6755543bf7695c28c76225d78692c4adb576bfdcbbb3af` |
| Signing certificate SHA-256 | `8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f` |

The signing certificate and application ID match the archived v1.0.0 APK.
If your installed copy came from that archive, Android should accept it as
an in-place update. Device installation has not been verified.

## Galaxy S24+ acceptance

1. Keep the working v1.0.0 installation. Open the private ARM64 APK and let
   Android check the package and signature. If Android rejects the update,
   close the installer and keep v1.0.0 installed.
2. Open PlyNova and enable touch control only if Android asks. Share a local
   or explicitly engine-permitted game. Start with Blitz. If the board is
   unconfirmed, choose your side or enable the bottom-side convention in
   Settings and show the initial position. For an untracked mid-game position,
   use the turn confirmation only when it is your turn.
3. Show the floating controls. With a local test opponent, verify Play,
   immediate Stop, the notification controls, manual reset and a restarted
   game. Check that the performance panel clears the board and that the bubble
   is reachable at your preferred font size.
4. Open Engine and run the device benchmark with sharing stopped or moves
   paused. Compare the current thread and hash settings before changing them.
   Use Settings to opt in separately if you want Lichess endgame lookups.

## Rollback and scope

Export any wanted PlyNova games as PGN before changing installations.
Android normally prevents installing a lower version code over a newer one.
If a rollback is needed, keep the archived v1.0.0 APK and check any
device-specific backup options before removing anything. Uninstalling can
remove local settings and history. Leave v1.0.0 installed if you see a
signature mismatch.

The lookup result is advisory and the move engine is local. Bullet uses the
cache, and cloud consent is off by default. This candidate includes no offline
Syzygy files. The overlay uses simulated glass. The device benchmark is a
short responsiveness measurement at the current settings. Pondering is
opt-in. Review the engineering audit for host measurements and device tests
still to run.

This is a privately delivered test candidate. A public release requires
publisher signing, established model redistribution rights and device
acceptance.
