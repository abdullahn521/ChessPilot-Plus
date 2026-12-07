# Human GM host prediction qualification

Exact pinned 5M and 23M true-history model graphs were reproduced privately. Both again matched the official PyTorch top legal move on all 54 parity fixtures. No ONNX or PyTorch weight file is published here.

| Graph | Replays | Prepared hits | Misses | Prep/clock errors | Median matched-branch selection | Median warm baseline | Median background prep |
|---|---:|---:|---:|---:|---:|---:|---:|
| 5M, expanded sample | 64 | 47 | 17 | 0 | 0.002584 ms | 40.716449 ms | 41.438 ms |
| 23M, smaller smoke | 24 | 17 | 5 | 2 | 0.00233 ms | 116.39 ms | 90.69 ms |

For the same 24 roots, 5M hit 18 and had no errors; 23M hit 17 with two errors. All hit choices in these runs matched the paired no-preparation choice. The 5M p95 for prepared retrieval was 0.004917 ms against a 65.646 ms baseline on matching positions. These are internal Linux test timings under shared-host load, not a comparison of full Android move time. Background work still cost time, and the experiment does not model phone battery, contention or thermals. Do not extrapolate the sample hit rate to live opposition.

The 5M 56-game run reproduced 13 wins, 7 draws, 24 losses and 12 move caps, not 12 draws. The 23M prediction smoke was 8 games limited to 24 plies; it recorded 1 win and 7 capped and is not a rating benchmark. Both models selected the featured resources in the curated recovery examples. That does not guarantee that an inferior position can be saved.

A separate opt-in Linux FFI integration test loaded the real 23M graph through the same app service, verified a staged legal candidate, confirmed that it had not prematurely updated the ledger and then acknowledged the chosen move plus a legal opponent reply.
