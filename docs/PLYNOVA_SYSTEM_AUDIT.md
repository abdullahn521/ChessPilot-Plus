# Recognition-focused system audit

The inventory below maps the tracked components and the evidence available
for the recognition candidate. See the linked incident and test reports for
defect-level findings. The older audit contains the original V2 traceability
and performance work. [V2 engineering audit](PLYNOVA_V2_AUDIT.md)

| Component | Ownership and inputs | Verification and remaining gaps |
| --- | --- | --- |
| `native/core` | Chess transformations, legality, geometry and model detection conversion | Detection candidate and kings tests, FEN, configuration and validation regressions |
| `native/runtime/src/session.rs`, `recognition.rs`, `controller.rs` | Authoritative settings, worker generation, scan proposal, history and confirmed position | Reproduced R01 and R06. Host scan, Stop, late updates and controller tests. Direct Samsung capture remains open. |
| `native/runtime/src/desktop`, `android.rs`, `android/jni_bridge.rs`, `vision` | Acquisition, coordinate transforms, overlay exclusion, frame age and inference | Host bridge and real model reference tests. Production MediaProjection, theme coverage, rotation and scale need device qualification. |
| `native/runtime/src/engine.rs`, `cpu.rs`, preferences and Android runtime | Stockfish process, UCI, variant selection, cancellation and resource preferences | Stockfish fallback and cancellation with real Linux UCI. ARM64 packaging checks cover both engine families and networks. Physical engine runtime and thermal measurements are open. |
| `storage.rs`, `history.rs`, `intelligence.rs`, `tablebase.rs` | Bounded private storage, PGN, provider consent, position IDs and validation | Existing malformed and stale provider tests, storage preservation and cache restore tests. Low-storage fault injection, process death and Samsung upgrade persistence are open. |
| Android source, manifest and resources | Activity, screen-sharing consent, foreground service, accessibility support, overlay windows, icons and native Intelligence panel | Kotlin JVM and package checks. Native presentation screenshots and actual interaction depend on hosted visual and physical tests. |
| Flutter `app/lib` and `app/test` | Home, Engine, History and Settings. Native state consumption and user actions | Flutter analysis and tests. Android renderer and enlarged text remain separate gates. |
| `assets`, `tool`, `packaging`, `.github/workflows` | Model, verification fixtures, pinned engine versions, package/signing checks, workflows and desktop release tools | Model hash, license and archive checks. Independent acceptance runs are tracked in the result report. |
| `docs`, `README.md` and root metadata | Recovery, release and upstream licensing records | Protected branch heads and rollback hash verified. |

## Reliability findings beyond recognition

| ID | Severity | Source evidence and impact | Correction or verification gap |
| --- | --- | --- | --- |
| L01 | P1 | Delayed scan and queued-action dispatch could disappear on changed identity with little explanation. A same-generation Flutter status response could overwrite later state. | Session/generation and capture identity checks remain. Superseded dispatch is reported. Android Rust snapshots carry a serial for Flutter response ordering. |
| L02 | P1 | Flutter gated detector initialization on engine readiness. Model extraction failure could prevent connecting to a session. | Capture setup can run independently and offers an explicit retry. Full startup failure injection on Android remains open. |
| ST01 | P1 | `Storage::open` treated unreadable data as an empty store and could overwrite it on the next save. | Preserves the original file and pauses writes when restore fails. Safe replacement syncs the file before rename. A corrupt-file and reopen regression checks the change. |
| CL01 | P1 | `Intelligence::restore` accepted cache data based on source name and FEN length alone. | Restored positions, score perspective and legal continuations are validated. Preserves the engine name from the saved result, with a regression test. |
| CL02 | P2 | The Android network worker swallowed exceptions. | Records a bounded error class and duration without URLs or positions. Future provider isolation may reduce advisory queuing. Local search does not await the network executor. |
| V01 | P1 | Visual run 47551341358 failed in the Flutter Home selector and uploaded no screenshots. | Test now captures artifacts even on failure, accepts merged multiline accessibility labels and checks the real native chevron. Physical visual/capture acceptance remains separate. |

## Release gates

System-wide completion remains conditional on direct Samsung evidence, a
representative held-out model fixture set, a production-path emulator capture
test, Android file-lock persistence across restarts, and inspection of the
current hosted Android evidence. Dependency advisories, memory and descriptor
stress, and full storage and network fault injection still need qualification.
Bullet Turbo and speed experimentation remain suspended.

## Dependency advisory check

Queried OSV for 89 Cargo registry versions, 30 hosted Dart packages and the
pinned Android ONNX Runtime and JUnit Maven coordinates. No entries were
returned for the queried Dart or Maven coordinates. This was a pinned-coordinate
check and does not cover every transitive Android or native dependency.

| ID | Severity | Evidence and impact | Disposition |
| --- | --- | --- | --- |
| DEP01 | P2 | `chess 3.2.0` depends on the deprecated `failure 0.1.8`, whose downcast can be unsound with an overridden private type ID. The audited app source has no such downcasts or overrides. | Retain for the candidate. Qualify a maintained chess-library migration separately. [Type confusion](https://rustsec.org/advisories/RUSTSEC-2019-0036.html) · [Deprecation](https://rustsec.org/advisories/RUSTSEC-2020-0036.html) |
| DEP02 | P2 | `rand 0.7.3` appears only in the chess build dependency tree. The advisory concerns a custom logger reentering Rand thread-local RNG. The application does not directly call Rand. | No runtime propagation identified. Review during chess-library migration. [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0097.html) |
