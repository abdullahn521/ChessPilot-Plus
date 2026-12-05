# ChessPilot+ 1.0.0 Android engineering audit

ChessPilot+ is an Android fork of ChessPilot 3.1.0. The work began at
`7bf4b4d39619d4e16710a0870a546870f05522b4` on `chesspilot-plus-v1`.
The upstream ARM64 APK was 103,922,040 bytes. GitHub release metadata and the
downloaded APK agreed on SHA-256
`5a58eb172f22feb1c05a1d55849da549c6506a45ec0d7178203e3fb5d91fcaeb`.
The checkout's overlay, Rust session, FFI and Dart controller blobs matched the brief.

## Game lifecycle

- **Investigation.** `PhoneOverlay` sends JSON through `PilotRuntime` and JNI.
  Flutter accesses the same Rust session. The baseline `configure` path clears
  FEN and terminal state only when the side changes. Running workers publish
  generation-checked results. Android can receive a gesture callback after
  its Rust worker has stopped.
- **Decision.** Use a single `new_game` command with an optional side.
  Shuttling through a null side would require two commands and expose an
  intermediate state. Queuing a deferred reset would add cancellation and
  ordering states for capture loss and service recreation. The synchronous
  command accepts only an idle session and asks the user to Stop and wait
  during work. It takes the state lock briefly and does not join a worker.
- **Adversarial check.** Busy, generation and move readiness are checked
  under the state lock. Reset rejects a pending Android gesture callback and
  discards the cached frame, preserving the projection epoch and geometry
  mask. After reset, Play and Auto still need normal recognition and validation.
  Capture loss updates readiness and error atomically, and an old worker
  cannot replace the capture-loss status during cleanup. Android's input bridge
  retains ownership of dispatched gestures until callbacks are resolved.
  Confirmed castling rights can restrict the current game without rewriting
  the stored preferences. Android trusts rights from the standard starting
  layout and follows White's first move before playing Black from that
  layout. A first observation of an unknown mid-game board has no castling
  rights. Pictures alone cannot distinguish a game that returned to the
  standard layout from a new game.
- **Files and verification.** `session.rs`, `ffi.rs`, `controller.rs` and
  `android.rs`, plus session and Android bridge tests. The tests cover terminal
  states, same-side and changed-side reset, stale events, repeated requests,
  settings, missing services, worker completion and capture loss. Bridge
  tests exercise delayed callbacks and discard of frames captured before reset.

## Android overlay

- **Decision.** Keep the accessibility overlay and reuse its safe insets,
  drag/dock preferences, capture mask and layout readiness. Use native Views,
  22 dp vector icons, ripples and short opacity animations. A simulated
  glass surface avoids cross-window blur, whose availability depends on the
  window, device and system settings. The panel uses no decorative capture or
  continuous animation.
- **Geometry.** Expanded width is 164 dp and height is 106 dp. Horizontal
  padding leaves 152 dp for three distinct controls, around 50.7 dp per target.
  There are two 48 dp rows, 8 dp vertical padding and a 2 dp gap. Collapsed
  dimensions are 48 × 48 dp. The secondary panel uses the same bounds and
  keeps Stop in the same corner. Tap the ellipsis for status, minimise and exit.
  Holding the ellipsis minimises directly. If collapsed while busy, the bubble
  remains a Stop control.
- **Files and verification.** `PhoneOverlay.kt`, `OverlayLayout.kt`, native
  drawables and `OverlayLayoutTest.kt`. Side, terminal and error cues use
  contrasting icons or letters. Status polling keeps the existing cadence
  and skips updates when the presentation state is unchanged. Overlay
  geometry does not animate. On-device colour contrast, TalkBack, drag,
  orientation and animation scale still need Samsung acceptance. CPU,
  memory and battery comparisons also require device measurement.

## Dashboard, identity and privacy

- **Decision.** Android side and reset actions go through the shared
  native command. The desktop dashboard retains its existing colour-change
  flow. Android uses `io.github.abdullahn521.chesspilotplus` and label
  `ChessPilot+`. Kotlin/JNI use the upstream namespace. Diagnostics still
  use the application-ID-derived non-exported provider authority. The
  accessibility service remains permission-protected. Screen-sharing
  consent, notification controls and shutdown retain their existing paths.
- **Files and verification.** Flutter `main.dart`, Android Gradle configuration,
  manifest, strings, notification title and Android platform tests. The
  widget test reuses a native session across dashboard recreation and reads
  a side change from that same session. Runtime gameplay remains local.
  The diff adds no permissions, telemetry or additional screen reads.

## Build, attribution and release gates

- **Decision.** Use the Ubuntu/Java 21 Android path in the checked-in upstream
  workflow, adapting its PowerShell build and verification scripts for ARM64.
  Java compilation still targets 17. The fork pins Flutter 3.38.6, Rust 1.92.0,
  Android SDK 36, NDK 28.2.13676358, CMake 3.22.1 and ONNX Runtime Android
  1.23.2. Android Gradle Plugin selects Build Tools 35 for assembly. The
  package verifier uses Build Tools 36. Version `1.0.0+1` uses the upstream
  version helper.
- **Signing.** Development-signed builds are for private compatibility
  testing. Public releases require a retained publisher signing identity and
  publisher-signed package verification. Save the maintained signing key
  and recovery material in protected storage outside Git and the build outputs.
- **Attribution.** ChessPilot code retains its upstream MIT notice. Stockfish
  19 ARM64 and ARM64 dot-product executables are built unmodified from commit
  `edb0d9db6731067ec50ce619ff372b463bc4dd5d`. The app carries the GPL text,
  exact source URL/hash, build recipe reference and network attribution.
  The public binary release also needs corresponding source to be available
  on equivalent terms. The inherited model is credited to the
  [2D chess pieces detection project](https://github.com/Zai-Kun/2d-chess-pieces-detection).
  The credited repository has no explicit licence in its root or through
  GitHub's licence endpoint. Public redistribution rights for the inherited
  model need confirmation before publishing. Keep the upstream, Pillow,
  ONNX Runtime and Stockfish attribution and applicable notices.
- **Execution evidence.** The baseline Rust suite passed 114 tests with
  10 ignored. The changed suite passed 117 with 10 ignored. Three of the
  ignored tests also passed in targeted runs with the hash-verified desktop
  ONNX Runtime and Stockfish 19, covering inference and refined search,
  real session cancellation, and fallback engine startup. Flutter analysis
  found no issues. The Flutter suite passed its 14 default tests and its
  separately enabled Stockfish integration test. All four Android JVM
  tests passed, covering overlay sizing and packaged-asset installation.
  GitHub Actions run
  [47453950522](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47453950522)
  failed before provisioning jobs. The workflow now uses a job-scope
  workspace context. The corrected run
  [47454274209](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47454274209)
  passed the Rust, Flutter and Android checks and the ARM64 package build.
  Private-repository artifacts can be uploaded by the workflow. The
  public fork runs build and verification without uploading the candidate.
- **Candidate verification.** The Ubuntu cloud checkout built commit
  `d8ed1294f1070c00511adf83888d7a4851f130b0`. The 103,924,897-byte APK
  passed the upstream-derived verifier, ZIP integrity, signing, alignment,
  and the ARM64-only payload, service and provider checks. Its SHA-256 is
  `4e1c765e059af9dbe0d3d4187ff4159b843cd3953043a284227ece9991590eec`.
  The development certificate SHA-256 is
  `8e4a604c83bbf71f12de4b4fd40aa406ad37cf7fee4d910c4c694f9c332d7b1f`.
  The ONNX model, model checksum, both ONNX Runtime libraries and NNUE asset
  are byte-identical to upstream. The two Stockfish executables were rebuilt
  from the same hash-verified source with the unchanged ARM64 build recipe
  and differ byte-for-byte from the upstream APK. Both passed ELF architecture,
  position-independent executable and 16 KB load-segment alignment checks.
