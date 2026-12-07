# Optional local Gemma Coach

The normal preview retains a deterministic, position-bound Coach. An explicitly
opted-in private ARM64 preview can add the **LiteRT-LM Android 0.16.1** provider
using Gradle properties `plynovaHumanGmPreview=true`, `plynovaLocalCoach=true`
and `plynovaGemmaSha256=<trusted official artifact digest>`. Other architectures
and unsigned/unpinned provisioning are not silently selected. Do not use a
checksum from an unknown mirror or merely hash an untrusted file and call it
official; the expected digest is separate verification metadata.

The candidate is [Gemma3-1B-IT INT4 from the LiteRT community repository](https://huggingface.co/litert-community/Gemma3-1B-IT/tree/main),
`gemma3-1b-it-int4.litertlm` (584,417,280 bytes, independently confirmed size).
The account holder reviews and accepts the provider's [Gemma terms](https://ai.google.dev/gemma/terms) on that site before accessing the model.
PlyNova does not download it or accept terms for anyone. In the explicitly
configured preview, select the authorised private file under **Advanced Coach
settings**. The importer validates exact bytes and digest in private no-backup
storage. The optional [LiteRT-LM runtime](https://github.com/google-ai-edge/LiteRT-LM/tree/v0.16.1)
uses a bounded background CPU worker. No Gemma or Maia weights are bundled.

The private ledger sends only bounded, already verified chess facts and its
current-game Coach context to the local model. It may select fact IDs, not
publish new moves, evaluations or chess prose. Rust checks the originating
game/position and request and formats the answer; timeout and invalid indices
use the deterministic answer. Existing external-board Coach keeps its scoped
guided controls, not a live free-text or network connection.

The ARM64 preview workflow now separately compiles the optional dependency
with an all-zero build-only digest, checks for `liblitertlm_jni.so` and checks
that no private model is present. No build-only APK is uploaded or installable
as a qualified candidate. A real test still needs the licensed official model
and its independent SHA-256; public file metadata hides that digest.

In an authorized private build, open **Coach conversation** in Human GM.
Send a new question and then a follow-up. The completed answer shows whether
Gemma selected verified facts, or the chess rules provided the answer instead.
Under **Advanced Coach settings → Last Coach request**, record the outcome,
total, queue, worker and decode times, plus initialization time if supplied.
Ask once after restarting the process and then again warm. A timeout or
fallback is not real successful inference. Record it separately. The timings
do not contain the prompt, model path, private weights, or fact content.
Repeat with a question pending and tap **Stop Human GM**; no stale answer should
appear and the stop action must not wait for the model.

Component API compilation and host behavior are not a real Gemma session.
Actual privately provisioned inference, cold/warm timing, startup, RAM, battery,
thermal behavior, rendering and voice acceptance on the Samsung Galaxy S24+
are outstanding. The 3n E2B option is not selected or distributed. Maia weight
redistribution is a distinct unresolved issue.
