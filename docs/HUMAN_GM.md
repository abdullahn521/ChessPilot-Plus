# Human GM qualification checkpoint

Human GM is a disclosed sparring opponent under development. "GM" is a mode
name, not a rating claim. Maia-3 is trained to predict human choices and outcomes,
not to prove best play. No Stockfish moves are injected during Maia play.

## Model contract

Use the official 23M checkpoint as primary and 5M as a separate, attributable
fallback candidate. Both require real eight-position history, self/opponent
rating, legal-move filtering and the original outcome head. The third-party
23M/5M exports replicate a single position eight times and cannot qualify.
The pinned exporter and parity run are in `tool/maia`. Do not commit weights,
unverified graphs, signing material, third-party notices from unknown sources,
or benchmark output from an unverified graph.

The Rust qualification executable loads one model in a separate ONNX session
using the existing dynamic ONNX Runtime; models never share chess state with
Stockfish, capture, overlay or tablebases. It verifies the supplied graph SHA-256,
replays every move from a trusted initial FEN, and outputs a legal choice with
timing. Black inputs mirror ranks and colour independently for each historical
position. Predictions are bound to a session and exact position with history.

```sh
cargo test --locked --manifest-path native/Cargo.toml -p chesspilot-runtime --lib
cargo run --release --locked --manifest-path native/Cargo.toml \
  -p chesspilot-runtime --features human-gm-qualification --bin maia_probe -- \
  /path/to/qualified.onnx GRAPH_SHA256 /path/to/libonnxruntime.so \
  'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1' 2500 1800 e2e4 e7e5
```

This is a host qualification entry point, not an Android release. A synchronous
inference call may overrun a soft deadline; a late result is not a move. A
production coordinator still needs a non-UI worker plus cancellation and
revalidation at commit, a persistent model owner and a separately timed UI.

## Release gates

- Fix and reproduce the existing Android recognition regression before
  merging. Last exact base is `a5c70fa`; run 47688495002 timed out verifying an
  attempted move, so no production integration or APK delivery at this stage.
- Confirm benchmark reproducibility using supplied per-model parity digests,
  and collect separate cold/warm load, inference and thread measurements.
- Integrate the disclosed Human GM mode without changing Standard Chess,
  Stockfish, tablebase, overlay, recognition or existing session state. Make
  active model identity visible; do not reuse 23M preparations after switching
  to 5M. Benchmark replies, strength and tactical/defensive/strategic play
  before choosing a single personality calibration.
- Run paired, seeded strength and conversion/recovery games from published
  normal and material-imbalanced starting positions. Break out losses on clock
  and invalid predictions. Measure memory, sustained thermals, frame timing,
  responsiveness and legal moves on Samsung Galaxy S24+ ARM64, not just x86.
- Preserve signing compatibility on a release update or use a distinct
  application ID for a preview. Preserve rollback APKs. Do not claim phone
  results, playing strength or a functioning Android mode until measured.

## Upstream and distribution

[CSSLAb Maia-3](https://github.com/CSSLab/maia3) is AGPL-3.0. Attribute the authors
and Chessformer paper. Before distributing an export or a build containing it,
include the applicable license and notices and provide the corresponding source
for the covered parts, including the exact pinned conversion/build tooling and
modifications. Verify obligations for the combined release rather than
assuming the original project's MIT notice covers Maia-3. This source-only
checkpoint does not distribute a converted model or an APK.

## Recorded host evidence

Both history-aware FP32 exports matched the official PyTorch legal top move on
54/54 reference cases each. Worst absolute move-logit error was 0.00002861 for
both. Two-thread warm CPU medians were 21.99 ms (23M) and 7.05 ms (5M); p95
35.95 ms and 7.51 ms. These are model-only Linux measurements, not Android or
move-to-screen latency. See the reproducible commands and digests in
`tool/maia/README.md`. The pinned model cards do not declare the weight license;
do not distribute either graph until that is resolved.

The native library suite passed 56 tests in the host checkout, including nine
new encoding, evaluation and sparring tests. The separate
`tool/benchmark_human_gm.py` runner uses a persistent probe and paired colors
from equal and materially imbalanced positions, labels clock/engine failures
and counts ply-capped games separately. It is a reproducible benchmark harness,
not itself a competitive rating or a phone qualification.

## Paired host pilot

Stockfish 18 x86-64 AVX2, depth at most 5, one thread and 32 MiB hash;
1+1 clock; 100-ply cap; paired colours on four starting positions. Both
variants used the verified FP32 graphs and a persistent native debug probe.
The 54-position parity suite above is separate from these games.

| Model | Games | Win / draw / loss / unfinished | Decisions | Median native decision |
|---|---:|---:|---:|---:|
| 23M | 8 | 2 / 2 / 0 / 4 | 304 | 112.51 ms |
| 5M | 8 | 1 / 1 / 3 / 3 | 297 | 32.42 ms |

No illegal choice or clock failure was observed in this pilot. From inferior
positions the 23M drew two games and one hit the ply cap; the 5M lost one
and two hit the cap. From superior positions the 23M won twice with one at
the cap; the 5M had one win, one draw and one loss. These small, capped samples
are not recovery or conversion estimates, and debug native decision times
include optional candidate outcome inference, so they differ from one-model-call
latency. The full Rust workspace passed 174 tests (13 optional cases ignored).

The recording from recognition run 47688495002 shows both e4 and ...e6.
The verifier still stopped: of the three post-input detections, their frame ages
were 907/435/579 ms after inference, leaving just one under the 500 ms freshness
limit. Keep the freshness check. Next measure capture transfer and recognition
cost independently on the known board region without relaxing stale-frame
rejection. This belongs on the recognition branch before any Human GM merge.
