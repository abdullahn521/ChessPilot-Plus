# Maia-3 export and verification

This host-only tool produces full-history **FP32 ONNX** artifacts from the official Maia-3
23M and 5M checkpoints. It does not install an app, publish model binaries, or alter any
Stockfish or recognition settings.

## Reproduce

Use Python 3.11/3.12 and a new environment:

```bash
git clone https://github.com/CSSLab/maia3.git /tmp/plynova-maia-source
git -C /tmp/plynova-maia-source checkout --detach 1e13597c42d4858b7cfd7cfdae01e297263364b2
python -m venv /tmp/plynova-maia-venv
source /tmp/plynova-maia-venv/bin/activate
python -m pip install --index-url https://download.pytorch.org/whl/cpu torch==2.6.0
python -m pip install "numpy==2.5.5" "onnx==1.17.0" "onnxruntime==1.20.1" "python-chess==1.999"
python tool/maia/verify_export.py --source /tmp/plynova-maia-source --output /tmp/plynova-maia-models
```

The checkpoint URLs use immutable Hugging Face revisions and the local download is
checked against the pinned LFS SHA-256 before loading. PyTorch loads tensor weights with
unsafe pickle deserialization disabled. Use a clean official source checkout at the
expected revision. Never commit cache files or model binaries to the source tree.

Parity compares every raw logit against official PyTorch, compares probabilities after
legal move masking and WDL softmax, and requires top legal move agreement across
fixture positions with real history and distinct player/opponent ratings. It checks
that both Elo inputs and actual history affect predictions, that batch one works, and
that promotion, castling, en passant, checking positions and both board orientations
are represented. Reports include the generated graph digest and host warm CPU
inference sample. This does not qualify Android or assert playing strength.

## Android contract

- `tokens`: FP32 `[B,64,97]`. Squares ascend a1, b1, ... h8. Per-square channels
  contain eight 12-channel frames (oldest first, current last), then a scalar
  pondering feature (zero for the upstream UCI interface). Pad missing frames on
  the left by repeating the earliest known frame. Orient each frame independently
  so the side about to move in **that frame** appears white. For black to move,
  mirror ranks and exchange colours. The 12 channels are white P,N,B,R,Q,K
  followed by black P,N,B,R,Q,K.
- `elo_self` and `elo_oppo`: I64 `[B]`, ratings relative to the current side to move.
- `logits_move`: FP32 `[B,4352]`. Mask with the legal move generator before scoring.
  Number normal moves by `64*from + to`; for promotions multiply the source file by
  eight, add the destination file, multiply by four, add the index in Q,R,B,N,
  then add 4096. Mirror black move ranks before computing the index.
- `logits_value`: FP32 `[B,3]`, ordered loss/draw/win from the side-to-move perspective.
- `logits_ponder`: FP32 `[B]`. This auxiliary output is not itself a calculated reply.
- The third-party `bqrio/maia3-onnx` 5M/23M reference files take just the current
  frame and omit the ponder head. Do not substitute them for these exports.

## Distribution gate

Reference code: [CSSLab/maia3](https://github.com/CSSLab/maia3/tree/1e13597c42d4858b7cfd7cfdae01e297263364b2)
([AGPLv3 license](https://github.com/CSSLab/maia3/blob/1e13597c42d4858b7cfd7cfdae01e297263364b2/LICENSE)).
Original weights: [Maia3-23M](https://huggingface.co/UofTCSSLab/Maia3-23M) and
[Maia3-5M](https://huggingface.co/UofTCSSLab/Maia3-5M).
Research citation: Monroe, Eilender, Chalmers, Tang and Anderson,
[Chessformer: A Unified Architecture for Chess Modeling](https://openreview.net/forum?id=2ltBRzEHyd).

Keep the license, upstream attribution, exact source/model revisions, export script
and generation instructions with any distributed package. Before shipping the
combined product, confirm the applicable checkpoint license and distribution terms,
provide corresponding source as required, and verify the combined license notices
and source offer. This host tool does not approve app distribution.

## Host qualification result

Measured on the Linux x86-64 qualification host (ONNX Runtime 1.20.1, PyTorch
2.6.0+cpu, NumPy 2.5.5, two inference threads). Timing is for 30 warmed
batch-one ONNX calls on the starting position; input preparation, chess move
selection, screen capture and rendering are not included.

| Export | Size | Legal top move agreement | Maximum legal-policy probability difference | Maximum WDL probability difference | Warm median / p95 |
|---|---:|---:|---:|---:|---:|
| 23M FP32 | 92,179,551 B | 54/54 | 5.74e-6 | 4.24e-7 | 21.99 / 35.95 ms |
| 5M FP32 | 21,344,594 B | 54/54 | 3.12e-6 | 1.01e-6 | 7.05 / 7.51 ms |

Maximum absolute move-logit difference was 2.87e-5 for both; the evaluation
and ponder heads passed all raw-logit checks. Reference tensor semantics are
unchanged. The portable opset 17 exporter lowers only RMSNorm to equivalent
FP32 primitives on a copy of the model, not on the official reference model.

Graph SHA-256 for the tested bytes:

```
6ca0f6c8753f75848b42723d8481cfcebb58a13278524cc0a1034a2c61777a21  maia3-23m.history.fp32.onnx
1dcb18be81f72abbdbfdcb6bfe614ee024e7255e28cead561e74734d19f092bf  maia3-5m.history.fp32.onnx
```

The pinned official checkpoint metadata lacks a license field for each model.
The upstream code license alone is not a declaration about the weight artifacts.
Android, Galaxy S24+ thermal performance, and playing strength were not tested
by this tool.
