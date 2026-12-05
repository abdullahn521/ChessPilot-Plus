# PlyNova 2.0 engineering audit

## 1. Baseline and branch

The implementation starts at `5f6687f0c996945d8f884e5f66cbb31e52bdf9d8`. Before creating `plynova-v2`, the remote heads matched that commit for `chesspilot-plus-v1` and `7bf4b4d39619d4e16710a0870a546870f05522b4` for `main`.

The v1.0.0 Rust suite, five targeted Stockfish and ONNX tests, Flutter analysis, 15 Flutter tests and a fresh run of the four Android JVM tests passed. The retained development certificate matched the archived APK. The certificate on the installed Samsung copy is unknown.

On the Linux host, Stockfish 19 took 941 ms from launch to ready and completed three requested 150 ms searches in 150 ms each. A separate UCI lifecycle probe exercised early Stop, a subsequent timed search, ponder hit and ponder cancellation. Three sequential Lichess tablebase HTTPS probes took 295–729 ms. These are host smoke measurements. No emulator or Samsung S24+ measurements were taken.

## 2. Engine comparison and search

The official release list on December 5 showed Stockfish 19 as the latest
stable and dev-20261130-96b1f64e as the latest development release.
The official Linux development artifact passed SHA-256 verification.
The host comparison used 50 ms per move, six openings with colours swapped,
two tactical positions, and the full 1/2/4/6/8-thread by
64/128/256/512-MB matrix. At two threads and 128 MB, the three-position
medians were 51.29 ms for Stockfish 19 and 50.99 ms for development. Startup
was 922.18 ms and 914.28 ms. Both solved both tactics. Ten paired games
were unfinished at the 80-ply limit and two drew. This comparison cannot
establish greater strength. Keep Stockfish 19 and the existing
ARM64/dot-product fallback for this candidate. See the [official releases](https://github.com/official-stockfish/Stockfish/releases),
[benchmark runner](../tool/benchmark_engines.py) and [raw host results](plynova-engine-benchmark.json).

Rust owns profiles and telemetry. Timed search reserves 12 ms for the final UCI reply. Adaptive mode requires three increasing iterations with the same legal-move notation and a score range of at most 25 centipawns after the minimum. Bound scores, changed root moves and mate signals invalidate early completion. Move legality and board verification run independently. Cancellation drains the old search or replaces the process. Native pondering uses one validated prediction and is opt-in until its hit rate and battery cost have been measured on the device.

## 3. Capture, history and endgame lookup

The overlay scans every three seconds while idle and after the owner has confirmed a permitted capture. Three distinct frames must agree within bounded detector jitter. Exact starting layouts and matching confirmed positions establish orientation. Unknown restarts suggest a manual reset when the initial board does not have enough corroboration. The screen-sharing epoch is retained across reset. The existing capture and gesture guards remain the authority.

Local history appends only uniquely replayable legal transitions. Closing or resetting an unfinished game exports a partial PGN. Settings and completed games are written asynchronously in the app-private directory. The calibrated region is saved locally and checked against frame dimensions when capture restarts. Cloud consent defaults off and is not persisted. HTTPS lookup sends only eligible FEN positions to Lichess, with one in-flight request, bounded parsing, generation checks and 429 backoff. A result is advisory alongside independent Stockfish play. Bullet uses the existing cache. The three host network samples exceeded Bullet's 250 ms limit. The candidate contains no offline Syzygy pack.

The [provider API](https://github.com/lichess-org/lila-tablebase#http-api)
documents the current-position category, child-position perspective, and
nullable rounded DTZ, precise DTZ and DTM. PlyNova checks the first move against
the legal move list and accepts only a compatible child category. It preserves
en passant and the reconstructed halfmove clock in the cache key, rejects
castling-rights positions and leaves repetition unverified. DTZ represents
distance to a zeroing move under the Syzygy convention. The advisory display
makes no mate distance claim. The transport follows the
[Lichess API guidance](https://lichess.org/page/api-tips) with serial requests
and a 60-second pause after HTTP 429. Service access is subject to
[Lichess terms and rate limits](https://lichess.org/terms-of-service).
Android adds the normal INTERNET permission for this endpoint. The app sends
FEN only, over HTTPS with redirects disabled. The service still sees ordinary
network metadata such as the connecting IP.

Final review found a stale-response race when an automatic worker visited
multiple positions under the same generation. Clear the mailbox before
dispatch and on confirmed board changes, and bind responses to the pending
position token as well as the generation. Retain the transport deadline and
single owner so an expired response cannot delay the engine. Added tests for
same-generation rejection, Bullet cache reuse, the rule-50 cutoff, and 429
backoff. Final review also found that a successful recognition reset could
display a misleading “Stopped” status. Cleanup now changes that status only
after cancellation, covered by a worker-generation regression test.

The Linux ponder warm-up probe measured eight depth-12 trials per arm with
a 200 ms lookahead window across four opening positions and two legal replies
each. Median reply times were 27.12 ms without lookahead, 11.91 ms with one
continuation and 6.53 ms with two independent processes. This was a small
cache-warming probe on a shared host. It did not measure exact Android
`ponderhit` benefit, memory or battery cost. The candidate uses at most one
native continuation, only when enabled.

## 4. Dashboard and overlay

The Flutter Home screen keeps adaptive presets and session controls visible.
Engine holds tuning, benchmark and response timing. History reads saved
games from Rust and Settings handles permissions and calibration. Each
capture starts with a permitted-game confirmation. Game history is stored in
Android's app-private no-backup directory. Local review and export remain
available with cloud lookup off.

The Android panel targets 156 × 102 dp and the bubble 48 dp. The revised
bridge masks both rectangles independently and checks its revision before
Android accepts a gesture. Placement tests cover a blocked region and a
fully obstructed display. When a performance panel cannot fit, the dashboard
shows the Engine screen. Search and Stop commands precede animations. The
glass surface is simulated. Resource layout and animation on a physical
Galaxy S24+ remain acceptance checks.

A public name search found no obvious exact chess-app match. It surfaced an
existing domain and unrelated business use. PlyNova is a working name.
Comprehensive trademark clearance has not been performed. The design retains
upstream attribution and does not claim endorsement by Stockfish or Lichess.

## 5. Release verification

Release checks use the same ARM64 build and package verifier as v1.0.0. The
original build caught a Kotlin string assembly error. The next hosted run
caught four Flutter lint errors. The branch fixes both. A local full Rust
rerun exhausted the Cloud disk during linking. The rerun uses an isolated
target directory, disables debug symbols and incremental compilation, and
retains the same test selection and validations. Tests that require physical
capture are left for device acceptance. The development certificate is
compared against the archived v1.0.0 APK.

Fresh Linux-host verification for `61077cb76a3586f820a80fc094966828009ef77f`
passed 125 regular Rust tests. Five additional integration tests passed
with real Stockfish, engine fallback, cancellation and real ONNX inference.
Flutter analysis passed, and all 15 Flutter tests passed, including the
Dart-to-Rust-to-Stockfish path. There were no emulator tests.

Fresh Android release JVM execution passed five tests. The separate
[GitHub Actions run](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47467426630)
passed the native, Flutter, ARM64 assembly, package and Android JVM checks
on the same source commit. The hosted runner uses a temporary development
certificate and skips artifact upload on the public fork. The privately
delivered candidate is the separately verified, locally signed Cloud build.

The delivered APK is 104,146,300 bytes. Its SHA-256 is
`4bd2046638990a41ec6755543bf7695c28c76225d78692c4adb576bfdcbbb3af`.
The archive and the streamed download matched. Package verification found
`io.github.abdullahn521.chesspilotplus`, version 2.0.0, version code 2,
the PlyNova label, and only `arm64-v8a`. The APK archive, required services
and permissions, license notices, v2 signature, ARM64 ELF and 16 KiB
alignment all passed. Both Stockfish variants, the NNUE network, ONNX model
and ONNX runtime libraries matched the archived v1.0.0 bytes.

The development signing certificate SHA-256 is
`8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f`
for both APKs. This verifies the package and signer match against the
archive. Installation and data retention on the actual Galaxy S24+ remain
unverified. See [installation and rollback](releases/plynova-2.0.0.md).

The host engine comparison does not warrant changing the installed engine.
The candidate keeps the verified stable payload. Compiler and PGO
performance on the S24+, long-session heat and battery use, and the value
of live lookups on the phone remain unmeasured. The in-app calibration
benchmark measures the selected thread and hash settings. Automatic tuning
and Samsung-specific instruction variants beyond standard ARM64 dot product
are deferred pending device evidence. The lookup is advisory and the
candidate contains no optional offline tables. The application stores
Stockfish analysis and recognized moves. Overlay touch handling, capture
permissions, storage after installation, memory and animation smoothness
still need device checks. No release artifact has been published to the
public fork.
