# PlyNova 2.0 engineering audit

## 1. Baseline and branch

The implementation starts at `5f6687f0c996945d8f884e5f66cbb31e52bdf9d8`. Before creating `plynova-v2`, the remote heads matched that commit for `chesspilot-plus-v1` and `7bf4b4d39619d4e16710a0870a546870f05522b4` for `main`.

The v1.0.0 Rust suite, five targeted Stockfish and ONNX tests, Flutter analysis, 15 Flutter tests and a fresh run of the four Android JVM tests passed. The retained development certificate matched the archived APK. The certificate on the installed Samsung copy is unknown.

On the Linux host, Stockfish 19 took 941 ms from launch to ready and completed three requested 150 ms searches in 150 ms each. A separate UCI lifecycle probe exercised early Stop, a subsequent timed search, ponder hit and ponder cancellation. Three sequential Lichess tablebase HTTPS probes took 295–729 ms. These are host smoke measurements. No emulator or Samsung S24+ measurements were taken.
