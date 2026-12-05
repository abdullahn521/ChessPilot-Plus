# Recognition verification

## Reproductions and host evidence

- Two Linux regressions failed against the reproduced baseline behavior.
  The stable midgame attempted another scan, and rejected turn confirmation
  wrote geometry. Both passed after the recognition patch.
- The fresh release-source Linux workspace suite passed 145 tests, with
  12 opt-in cases excluded from that invocation. Native tests exercise both board orientations, retained position history,
  retry exhaustion, cancellation, geometry, stale observations, Android
  bridge lifecycle, padded rows, overlay exclusion and failure classification.
- The actual packaged ONNX model passed the reference inference and refined
  crop test with the pinned Linux ONNX Runtime in 14.52 seconds.
  These scenes reuse one source image. They do not qualify unseen themes,
  production capture or a held-out dataset.
- Six opt-in Linux session tests passed, three each with Stockfish 19 and
  development 96b1f64e. They cover fallback, cancellation and the existing
  thread-sweep lifecycle. These are reliability
  tests without new speed or strength claims.
- Flutter static analysis and all 15 tests passed on the release source
  after enabling the existing real-engine integration test.
- Hosted visual run 47551341358 failed at the Home selector and produced no
  screenshots. The consolidated candidate needs its own hosted visual result.
- Hosted ARM64 run 47581052000 reproduced the existing 64-inference regression
  while processing coincident candidates. The subsequent source preserves the
  guard, and the unchanged test passed locally.

## Acceptance still required

Full representative model accuracy, real Android MediaProjection integration,
visual acceptance and Galaxy S24+ acceptance remain distinct gates. Linux
bridge tests cannot verify static display refresh on an actual Samsung device.

## Android candidate evidence

- All six Android release JVM tests passed on the APK source revision.
- The package and checksum are recorded in the [release notes](releases/plynova-2.0.3.md#verified-package).
- The exact source revisions are recorded in the workflow results.
  [ARM64](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47581717408)
  · [Visual](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47581717393)
- Retrieved the earlier 47581052065 artifact and reviewed its screenshot.
  It shows a Pixel Launcher ANR after the test could not locate Home.
  The in-test screenshots were lost when Gradle removed the tested package.
  The follow-up saves instrumentation evidence via the emulator shell so it
  survives package removal. The diagnostic image does not establish how
  PlyNova rendered or whether the chevron worked.

## Additional labelled model probe

Ran the packaged ONNX model on nine generated offline scenes using the
[reproducible Linux probe](../tool/recognition_probe/README.md). It includes
opening, midgame and endgame positions, portrait and landscape, up to QHD+
capture resolution, two piece renderers, both board directions and three
negative cases. This measures the detector before session confirmation.

- Board candidate recall was 6/6 on unobstructed scenes. Exactly 5/6 had the
  correct full placement. Across those six, 378 of 384 squares were correct.
- The violet, Black-at-bottom midgame with Unicode pieces was wrong on six
  squares despite a board candidate. Treat that board style as unqualified.
- No negative scene returned a usable board. The obstructed king, two-board
  and blank cases reported missing king, multiple boards and board absent.
- Across accepted candidates, maximum left and top error were 3 px and 4 px,
  and maximum size error was 7 px. The six positive cases took 1,055 to
  1,818 ms on this Linux host. The three negative cases took 1,818 to 5,600 ms
  before any outer session deadline.
- The probe does not establish Samsung orientation accuracy, universal theme
  support, or a zero false-confirm rate. Keep the physical gates open.

The exact-release ARM64 workflow passed. [GitHub Actions run 47581717408](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47581717408)

## 2.0.4 review gate and lifecycle stress

The release-source Linux suite passed 145 checks. The packaged ONNX
reference test passed again in 18.01 seconds. Flutter static analysis
passed, and all 16 Flutter tests passed. The new 360 dp test verifies that
both a piece-by-piece acknowledgement and a chosen orientation are
required. It also exposed an overflow on the Home readiness label, which
now wraps. The native test rejects a stale or different reviewed placement
without committing the confirmed board.

A Linux host FFI stress check reused the same private settings path across
60 open, configure, stop and close cycles. Of 480 status calls submitted
concurrently, all successful requests retained their originating session
identity. All 60 status requests made after close were rejected. Settings
survived reopening. The process held six file descriptors before and after;
RSS was 15,524 KiB before and 16,128 KiB after. This does not measure
on-device graphics, engine, capture or Android process lifetime.

Independent 2.0.4 runs use source
`cb94b0b5e76811881b05677805fea10d4ab7a91b`.
[ARM64](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47582937018)
· [Android visual](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47582937028)

The exact cb94b0b ARM64 workflow completed successfully.
[Independent ARM64 CI](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47582937018)
The six Android release JVM tests and signed-package checks passed locally.
An opt-in Stockfish 19 thread-sweep run timed out while the APK was building.
Without the concurrent build, the unchanged suite passed 3/3 for Stockfish 19
and 3/3 for the development engine.

Real UCI engine regressions also passed on both pinned engine families.
They cover legal special moves, checkmate, pondering, stop and reuse.
In a separate Linux process test, six complete Stockfish starts and six
startup cancellations left zero child processes. File descriptors were
six before and after. RSS was 15,748 KiB before and 15,812 KiB after.

The exact 2.0.4 visual run failed before reaching the app assertions when
the emulator test could not find Home. No app screenshots from that run
qualify as evidence. The debug instrumentation with the normal production
capture path compiled locally. Follow the hosted retries for rendered and
capture evidence. [Visual on APK source](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47582937028) · [Production capture fixture](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47583904941)

## Rendered Android evidence

Reviewed the real API 35 emulator screenshots from both follow-up runs.
The chevron test passed its expansion, collapse, minimum 48 dp touch
target and paginated fallback assertions. Engine, History and Settings
are visible in their own captures and Home is visible behind the overlay.
The separate initial Home capture shows startup. Overlay engine metrics
are synthetic in this visual fixture. The Engine screen in these samples
shows the inherited incorrect ARM64 label on x86-64. A follow-up source
change corrects that non-ARM64 label.

The closed controls occupy about 378 × 284 pixels in the 1080 × 2400
emulator screenshot. The configured layout is 144 × 108 dp with 33 dp
visible capsules and 48 dp touch targets. Against the 2.0.1 configured
156 × 102 dp layout, that is approximately 2.3% less overall area and
25% smaller visible tile dimensions. The 2.0.1 comparison uses its declared
layout and tile sizes.

The production capture fixture reached Android's normal whole-display
consent dialog before its selector timed out. The emulator labels the
button Start. The selector was corrected. Neither prior run established
on-device board recognition.
[Rendered evidence and consent outcome](https://github.com/abdullahn521/ChessPilot-Plus/actions/runs/47583904941)
