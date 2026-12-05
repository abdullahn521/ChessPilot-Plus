# Linux recognition probe

Generate offline raster scenes with python-chess 1.11.2, Pillow 13.0.0,
CairoSVG 2.9.1 and DejaVu Sans. The generator writes the exact expected board
geometry and display-order placement alongside each RGB frame. RGB files are
regenerated locally and are excluded from the repository.

From the repository root, build the runtime with the pinned Rust toolchain,
then run the probe with the Linux ONNX Runtime shared library.

```sh
python3 tool/recognition_probe/fixtures.py /tmp/plynova-fixtures
cargo build --manifest-path native/Cargo.toml --locked -p chesspilot-runtime
deps=native/target/debug/deps
core=$(find "$deps" -name 'libchesspilot_core-*.rlib' -print -quit)
rustc --edition=2021 -L "dependency=$deps" \
  --extern "chesspilot_core=$core" --extern "chesspilot_runtime=$deps/libchesspilot_runtime.rlib" \
  tool/recognition_probe/probe.rs -o /tmp/plynova-recognition-probe
/tmp/plynova-recognition-probe assets/models/chess_detection.onnx /absolute/path/libonnxruntime.so /tmp/plynova-fixtures
```

The columns are case, expected visibility, detection outcome, correct squares,
absolute left/top/size errors in physical pixels, host inference duration in
milliseconds and inference count. The test stops at the detector, before
recognition consensus or manual confirmation. The small generated set and
existing screenshot reference complement future held-out device fixtures.
