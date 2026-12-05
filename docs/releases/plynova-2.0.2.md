# PlyNova 2.0.2 ARM64 test candidate

The native five-control overlay adds a confirmed-move strip and expands live
intelligence directly on the shared display. The compact panel can page through
real search metrics when space is limited. The status can distinguish a
background scan, an unresolved restart, a confirmed board and active pondering.

Recognition consumes fresh capture frames and accounts for unsuccessful attempts
with a bounded retry budget. Stop and capture teardown invalidate queued work.
The diagnostics export reports the native logging state, while CPU detection
selects supported Stockfish executable variants independently.

The package includes the pinned Stockfish development build and its full NNUE,
with Stockfish 19 retained as the compatible local fallback. Optional, consented
analysis combines the existing Syzygy integration with Lichess Cloud evaluations,
Chess Cloud Database and a bounded persistent cache. Stockfish remains usable
offline. The host comparison did not demonstrate better playing strength or
response latency on the Galaxy S24+.

## Verified package

| Field | Value |
| --- | --- |
| File | `PlyNova-2.0.2-android-arm64.apk` |
| Build source | `8e81c8dfdcccbafcede90a46b3e62bc317b18341` |
| Android ID | `io.github.abdullahn521.chesspilotplus` |
| Android version code | 4 |
| APK size | 193,574,064 bytes |
| ABI | `arm64-v8a` |
| SHA-256 | `c2541026527e85f47a13b11b3fe817baffc362ab504015166efe89f6671fbc56` |
| Certificate SHA-256 | `8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f` |

The APK signature verifies and the certificate matches the archived V1 and
2.0.1 candidates. Archive integrity, native 16 KiB alignment, required services,
permissions, sources and both NNUE assets passed verification. Both copies
of the stable ARM64 engine and the packaged board detection assets match V1.
The private download stream was checked against the local SHA-256.

The fresh local checks passed 136 ordinary native Linux tests, six opt-in
real UCI checks across Stockfish 19 and development, all 15 Flutter tests,
and six Android release JVM tests. Twelve opt-in native test cases were
excluded from the ordinary workspace run. The [previous independent ARM64 run](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47548961247) passed. Follow the [hardened source run](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47550365235) for the latest independent result.
See the [engineering audit](../PLYNOVA_V2_AUDIT.md#plynova-202-corrective-release)
for the benchmark results and remaining validation.

## Install and roll back

Keep the existing installation and export any PGNs you want to retain.
Download the APK and open it on the phone. Android should offer an in-place
update if the installed certificate matches the archive. If Android rejects the
update, leave the existing app installed. The certificate on the APK actually
installed on the Galaxy S24+ was unavailable for direct inspection.

Keep the archived 2.0.1 APK and any exports. Android normally blocks a lower
version code, so returning to 2.0.1 can require uninstalling the newer app.
Uninstalling can remove private history and settings. Screen sharing, recognition,
overlay motion, persistent log export and update behavior still require a
physical Samsung acceptance pass.
