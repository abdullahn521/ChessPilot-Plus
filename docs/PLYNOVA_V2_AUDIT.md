# PlyNova 2.0 engineering audit

## 1. Baseline and branch

The implementation starts at `5f6687f0c996945d8f884e5f66cbb31e52bdf9d8`. Before creating `plynova-v2`, the remote heads matched that commit for `chesspilot-plus-v1` and `7bf4b4d39619d4e16710a0870a546870f05522b4` for `main`.

The v1.0.0 Rust suite, five targeted Stockfish and ONNX tests, Flutter analysis, 15 Flutter tests and a fresh run of the four Android JVM tests passed. The retained development certificate matched the archived APK. The certificate on the installed Samsung copy is unknown.

On the Linux host, Stockfish 19 took 941 ms from launch to ready and completed three requested 150 ms searches in 150 ms each. A separate UCI lifecycle probe exercised early Stop, a subsequent timed search, ponder hit and ponder cancellation. Three sequential Lichess tablebase HTTPS probes took 295–729 ms. These are host smoke measurements. No emulator or Samsung S24+ measurements were taken.

## 2. Engine comparison and search

The prerelease evaluated was Stockfish dev-20261130-96b1f64e. The official Linux artifact passed SHA-256 verification. The host comparison used 50 ms per move, six openings with colours swapped, two tactical positions, and the full 1/2/4/6/8-thread by 64/128/256/512-MB matrix. At two threads and 128 MB, the three sample medians were 51.29 ms for Stockfish 19 and 50.99 ms for development. Startup was 922.18 ms and 914.28 ms. Both solved both tactics. Ten paired games were unfinished at the 80-ply limit and two drew. This comparison cannot establish greater strength. Keep Stockfish 19 and the existing ARM64/dot-product fallback for this candidate. The raw host results are in [the benchmark data](plynova-engine-benchmark.json).

Rust owns profiles and telemetry. Timed search reserves 12 ms for the final UCI reply. Adaptive mode requires three increasing iterations with the same legal-move notation and a score range of at most 25 centipawns after the minimum. Bound scores, changed root moves and mate signals invalidate early completion. Move legality and board verification run independently. Cancellation drains the old search or replaces the process. Native pondering uses one validated prediction and is opt-in until its hit rate and battery cost have been measured on the device.

## 3. Capture, history and endgame lookup

The overlay scans every three seconds while idle and after the owner has confirmed a permitted capture. Three distinct frames must agree within bounded detector jitter. Exact starting layouts and matching confirmed positions establish orientation. Unknown restarts suggest a manual reset when the initial board does not have enough corroboration. The screen-sharing epoch is retained across reset. The existing capture and gesture guards remain the authority.

Local history appends only uniquely replayable legal transitions. Closing or resetting an unfinished game exports a partial PGN. Settings and completed games are written asynchronously in the app-private directory. The calibrated region is saved locally and checked against frame dimensions when capture restarts. Cloud consent defaults off and is not persisted. HTTPS lookup sends only eligible FEN positions to Lichess, with one in-flight request, bounded parsing, generation checks and 429 backoff. A result is advisory alongside independent Stockfish play. Bullet uses the existing cache. The three host network samples exceeded Bullet's 250 ms limit. The candidate contains no offline Syzygy pack.
