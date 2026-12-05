# Galaxy S24+ recognition incident

The installed 2.0.2 test build repeatedly asked the user to scan again.
The user's transcription reports 15 scans, including nine geometry detections,
four recognition failures and two cancellations. It lacks frame identifiers,
position context, readiness flags and the build SHA. The original 82-line
export was unavailable in the recovered workspace. The reported sequence
supports multiple causes and cannot assign a single cause to every attempt.

| ID | Severity | Source and confirmed behavior | Correction and verification |
| --- | --- | --- | --- |
| R01 | P0 | `Session::scan_board` could consume stable midgame frames while leaving the turn unconfirmed. `PhoneOverlay` and automatic recognition asked for the same scan again. | `accept_scan` publishes a stable confirmation action and pauses automatic observations while context is unresolved. A host regression reproduced the loop. |
| R02 | P1 | The worker reported the generic operation status after a scan. Loading the model said “Ready to play” even without a confirmed board. | Recognition publishes its own stage, readiness, reason and action. A manual success after Stop confirms the board without clearing the explicit pause. |
| R03 | P1 | `stable_board` used the same warning for changed placement, orientation, geometry, capture bounds and time identity. | Distinct reason codes and per-frame metadata identify each rejection. Synthetic capture tests verify identical static pixels with fresh identities, duplicate identity, equal timestamps, jitter and real movement. |
| R04 | P1 | `get_fen_from_position` chose the first board and returned the same empty result for no board and invalid king counts. | Shared detection rejects conflicting classifications and separate candidates, and reports king counts. The existing inference cap and 0.5 confidence threshold remain. Reference scenes passed genuine Linux ONNX inference. The broader model-accuracy gate remains open. |
| R05 | P1 | The diagnostic export reported a file-lock I/O error. The Rust wrapper collapsed contention and unrelated OS failures into one message and discarded the errno. | Android uses non-blocking exclusive `flock` on a retained descriptor. The original error kind and errno are included in the export. Linux tests verify exclusivity and reopening. The exact Samsung errno and Android restart persistence still require device evidence. |
| R06 | P0 | The 2.0.2 scan path wrote geometry and orientation before validating turn confirmation. | A fresh matching observation is checked and the candidate is parsed and validated before mutation. Existing history is preserved on rejection. The old partial update reproduced in a failing host test. |

## Position rules

An opening or a previously confirmed matching position can supply context.
A fresh midgame needs explicit orientation and side-to-move confirmation. The
detector does not infer castling rights, en passant, repetition or the
fifty-move count from pixels. A different tracked position requires resolution
without overwriting the existing game history. Clear capture geometry and
authorization remain mandatory for move controls.

Initial scans use three unique observations within the existing deadline.
The Android bridge carries ImageReader source time and an independently assigned
native sequence through the synchronous frame copy. The consumer still checks
capture epoch and overlay revision. Reattaching the capture surface on a static
screen remains device dependent. The diagnostics now capture the timing needed
to investigate remaining buffer failures.

## Decisions challenged against regression evidence

| Decision | Alternative evaluated and trade-off |
| --- | --- |
| Hold a stable midgame for explicit review | More automatic retries cannot provide missing turn and historical rights. Globally treating a stable placement as authoritative would accept the wrong board in the labelled Unicode-piece probe. Review displays the actual observed squares and then requires fresh matching frames. |
| Keep the original detector cutoff and geometry tolerances | A lower model cutoff could increase recall and introduce conflicting detections. Looser frame geometry could accept a moving or different board. The measured examples support clearer classification and further model qualification. |
| Retain full-frame ambiguity and keep refinement bounded | Choosing the first candidate can attach a scan to the wrong board. Rejecting every repeated candidate before refinement bypassed the existing inference-limit test. Distinct candidate geometry is rejected early and coincident candidates still face the inference cap. |
| Retain confirmed history and validate the entire proposal | Clearing or mutating history before validation leaves an erroneous confirmation visible to both interfaces. Explicit rejection preserves the confirmed state and requires a user decision. |
| Keep exclusive persistent logging and an in-memory fallback | Removing locking would expose rotations to concurrent writers. Android flock keeps ownership on a retained file descriptor, with the original OS error available when persistence fails. |
| Require real Android capture evidence separately | Injected pixels can verify mapping, retry and legality contracts. They cannot validate when Samsung ImageReader returns a new static buffer. The production instrumentation uses system consent and the same native capture and recognition path. |
