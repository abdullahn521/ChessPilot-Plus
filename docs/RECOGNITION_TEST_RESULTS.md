# Recognition verification

## Reproductions and host evidence

- Two Linux regressions failed against the reproduced baseline behavior.
  The stable midgame attempted another scan, and rejected turn confirmation
  wrote geometry. Both passed after the recognition patch.
- Native tests exercise both board orientations, retained position history,
  retry exhaustion, cancellation, geometry, stale observations, Android
  bridge lifecycle, padded rows, overlay exclusion and failure classification.
- The actual packaged ONNX model passed the reference inference and refined
  crop test with the pinned Linux ONNX Runtime in 14.52 seconds.
  These scenes reuse one source image. They do not qualify unseen themes,
  production capture or a held-out dataset.
- Three opt-in Stockfish 19 Linux session tests passed, covering fallback,
  cancellation and the existing thread-sweep lifecycle. These are reliability
  tests without new speed or strength claims.
- Flutter static analysis passed and 14 Flutter tests passed, with one
  requiring a separate environment setting.
- Hosted visual run 47551341358 failed at the Home selector and produced no
  screenshots. The consolidated candidate needs its own hosted visual result.
- Hosted ARM64 run 47581052000 reproduced the existing 64-inference regression
  while processing coincident candidates. The subsequent source preserves the
  guard, and the unchanged test passed locally.

## Acceptance still required

Full representative model accuracy, real Android MediaProjection integration,
visual acceptance and Galaxy S24+ acceptance remain distinct gates. Linux
bridge tests cannot verify static display refresh on an actual Samsung device.
