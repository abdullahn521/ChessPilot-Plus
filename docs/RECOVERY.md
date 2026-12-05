# PlyNova corrective release recovery

## Protected baseline

- This checkpoint belongs to `plynova-v2-overlay-fix`. Its protected 2.0.1 baseline is `c2c339b1cfd9d20ffdadbd5f75db9ad1b3a6eb76`; the documented 2.0.1 APK was built at `1471d52d7bfcd995e79922ea2c8bfa4dc43f1f90`.
- Before saving the recovered source, remote heads were `7bf4b4d39619d4e16710a0870a546870f05522b4` for `main`, `5f6687f0c996945d8f884e5f66cbb31e52bdf9d8` for `chesspilot-plus-v1`, `c2c339b1cfd9d20ffdadbd5f75db9ad1b3a6eb76` for `plynova-v2`, and `cb33f807b7da54520c5dac5e3f3c25b5633b7702` for the corrective branch.
- The V1 and 2.0.1 APKs were rechecked with `sha256sum` and `apksigner verify --print-certs`. Their respective SHA-256 digests are `4e1c765e059af9dbe0d3d4187ff4159b843cd3953043a284227ece9991590eec` and `eaa2104357dc67c7ab84524b4ea159a9fff6cc26f3177bc7999adee1badc4ab4`. Both report certificate SHA-256 `8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f`.

## Recovered source checkpoint

- `native/runtime/src/android.rs`: `AndroidCapture::wait_frame` now distinguishes general capture from fresh consensus; tracks capture epoch, overlay revision and frame sequence. `desktop/mod.rs` carries those identities in frames and observations. `ProjectionService.kt` rejects nonincreasing Android image timestamps and binds capture-end callbacks to their originating epoch.
- `recognition.rs`: `stable_board` requests three fresh observations with a shared deadline. `ScanState` owns backoff, a six-failure ceiling and explicit recovery. `session.rs`: `scan_board`, `launch` and `stop_locked` publish recognition independently from engine failures, retain ambiguous restart suggestions, pause after Stop and gate Play/Auto on authoritative state. Unit tests count failures in the worker completion path. This has not reproduced the complete physical-device warning loop.
- `PilotRuntime.kt`: pending explicit commands are bound to session, generation, capture identity and confirmed position. `PilotTouchService.kt` consumes native scan eligibility and invalidates delayed scans. `MainActivity.kt`, `CloudTablebase.kt`, `android_platform.dart`, and `pilot_controller.dart` route or bind session commands to the Android owner; `plynova_mobile.dart` awaits history reads. No Android build or startup/recreation stress test has verified these edits yet.
- `ffi.rs`, `diagnostics.rs`, `PilotRuntime.kt`, and `MainActivity.kt`: CPU detection now has an independent request path. Empty tablebase polling skips debug logs. Android automatic diagnostics initialization stops replacing the explicit directory error. Persistent logging tests on Linux passed; Android file creation and exported snapshots remain unverified.
- `engine.rs`, `controller.rs`, `session.rs`, and `history.rs`: work in progress publishes structured UCI metrics, search identities, executable/fallback identity and recent confirmed SAN. Search callback throttling currently changes an existing callback contract and fails an engine regression. Neither floating overlay source file nor Android icon assets have changed in this checkpoint. Existing Syzygy behavior remains in use. The new intelligence integrations are still pending.

## Fresh test evidence and failures

- Linux host with the pinned Rust toolchain ran the workspace suites. Native runtime unit tests passed 23/23, Android bridge host tests 15/15, controller tests 27/27, diagnostics 6/6. Both the legacy cached-frame reproduction and the new fresh-frame/cancellation test passed.
- Before the telemetry edits, the engine tests passed 15, with three real-Stockfish tests excluded by their normal explicit opt-in. The telemetry run produced 14 passes, one failure and those three exclusions. `persistent_engine_returns_move_fen_progress_and_latest_score` lost a depth-two callback after throttling inside `EngineProcess::analyze`.
- Three Wayland adapter tests failed in the earlier workspace run at the test compositor socket setup with `Operation not permitted`. Rerun with an appropriate socket-capable runner before deciding whether that is environmental. No tests were modified to bypass this.
- Both tests runs were Linux host runs. There is no verified 2.0.2 APK, new rendered Android evidence, actual S24+ test, or independent CI run at this checkpoint.

## Precise next steps

1. Preserve the restored sources in Git. After approval of the unified plan, move the telemetry throttle out of the UCI parser and into snapshot publication, preserving existing engine callbacks. Mark interrupted searches separately from completed searches. Run the failing engine test, then the full fresh native, Flutter and Android suites; review Kotlin and Dart lifecycle under real dispatcher ordering.
2. Exercise fresh frame identities, retries, suggestions, delayed commands and capture teardown together. Review delayed dashboard scan and shutdown races, epoch or overlay movement during consensus, and calibration invalidation. Confirm actual Android file logs are writable and preserve their original failure reason. Extend tests as findings require.
3. Pin and qualify the official Stockfish candidate and exact upstream network. Extend the existing Rust-owned cloud mailbox and consent design after provider protocol/rate-limit verification. Benchmark LCZero independently.
4. Implement the five-control overlay, native intelligence panel and four-screen polish. Add corrective-branch CI and a rendered Android evidence path. Build with a version code above 3, verify certificate and package against both archived APKs, and deliver the matching ARM64 artifact if release gates pass.
