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
