#!/usr/bin/env python3
"""Export history-capable Maia-3 FP32 graphs and check against the official CPU model."""

import argparse
from collections import deque
from copy import deepcopy
from hashlib import file_digest
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from time import perf_counter

import chess
import numpy as np
import onnx
import onnxruntime as ort
import torch

SOURCE = "1e13597c42d4858b7cfd7cfdae01e297263364b2"
INPUT = ("tokens", "elo_self", "elo_oppo")
OUTPUT = ("logits_move", "logits_value", "logits_ponder")
LICENSE = "AGPL-3.0"

SCENARIOS = [
    ("opening", chess.STARTING_FEN, ""),
    ("black-to-move", chess.STARTING_FEN, "e2e4"),
    ("en-passant", chess.STARTING_FEN, "e2e4 a7a6 e4e5 d7d5"),
    ("castling", "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1", ""),
    ("black-promotion", "n3k3/8/8/8/8/8/1p6/4K3 b - - 0 1", ""),
    ("white-promotion", "4k3/1P6/8/8/8/8/8/N3K3 w - - 0 1", ""),
    ("in-check", "rnb1kbnr/pppp1ppp/8/8/4P2q/5P2/PPPP2PP/RNBQKBNR w KQkq - 1 3", ""),
    ("endgame", "8/8/4k3/8/2K1P3/8/8/8 w - - 0 1", ""),
    ("repetition", chess.STARTING_FEN, "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8"),
    ("middlegame", chess.STARTING_FEN, "e2e4 c7c5 g1f3 d7d6 d2d4 c5d4 f3d4 g8f6 b1c3 a7a6"),
]
RATINGS = [(800, 800), (1500, 1500), (2300, 1500), (1500, 2300), (2500, 2500)]


def sha(path):
    with path.open("rb") as handle:
        return file_digest(handle, "sha256").hexdigest()


def write_json(path, payload):
    path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")


def fetch_artifact(variant, dest, manifest):
    artifact = manifest[variant]
    path = dest / artifact["filename"]
    if path.exists():
        if sha(path) != artifact["sha256"]:
            raise ValueError(f"Checkpoint hash mismatch: {path}. Remove it before retrying.")
        return path
    url = f'https://huggingface.co/{artifact["repo"]}/resolve/{artifact["revision"]}/{artifact["filename"]}'
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        downloaded = Path(tmp) / path.name
        subprocess.run(
            ["curl", "--fail", "--silent", "--show-error", "--location",
             "--proto", "=https", "--proto-redir", "=https", "--retry", "2",
             "--max-time", "180", url, "-o", str(downloaded)],
            check=True,
        )
        if sha(downloaded) != artifact["sha256"]:
            raise ValueError(f"Downloaded checkpoint hash mismatch: {downloaded.name}")
        downloaded.replace(path)
    return path


def fixtures(cfg):
    from maia3.dataset import get_historical_tokens, get_legal_moves_mask, tokenize_board
    from maia3.utils import get_all_possible_moves, mirror_move

    vocab = {move: i for i, move in enumerate(get_all_possible_moves())}
    for label, fen, moves in SCENARIOS:
        board = chess.Board(fen)
        assert board.is_valid(), label
        history = deque([tokenize_board(board)], maxlen=cfg.history)
        for move in moves.split():
            board.push_uci(move)
            history.append(tokenize_board(board))
        assert board.is_valid(), label
        mask = get_legal_moves_mask(board, vocab).numpy()
        legal = list(board.legal_moves)
        assert mask.sum() == len(legal) and legal, label
        for move in legal:
            assert mask[vocab[move.uci() if board.turn else mirror_move(move.uci())]]
        # The official UCI implementation sets this clock feature to zero.
        full = get_historical_tokens(history, cfg, 0.0, 0.0, 0.0, 0.0)
        for self_elo, oppo_elo in RATINGS:
            yield (f"{label}-{self_elo}-{oppo_elo}", full, self_elo, oppo_elo, mask)
        if len(history) > 1:
            padded = get_historical_tokens(deque([history[-1]]), cfg, 0.0, 0.0, 0.0, 0.0)
            yield (f"{label}-padded-1500-1500", padded, 1500, 1500, mask)


def reference_model(variant, weights):
    from maia3.models import MAIA3Model
    from maia3.uci import parse_args

    cfg = parse_args(["--model", f"maia3-{variant}", "--checkpoint-path", str(weights),
                      "--device", "cpu", "--use-uci-history"])
    assert cfg.history == 8 and not cfg.include_time_info
    model = MAIA3Model(cfg).eval()
    state = torch.load(weights, map_location="cpu", weights_only=True)
    if isinstance(state, dict) and "model_state_dict" in state:
        state = state["model_state_dict"]
    state = {key.replace("smolgen", "gab"): val for key, val in state.items()}
    model.load_state_dict(state, strict=True)
    return cfg, model


class ExportRmsNorm(torch.nn.Module):
    """Opset-17 lowering for aten::rms_norm; reference model remains unmodified."""

    def __init__(self, original):
        super().__init__()
        assert len(original.normalized_shape) == 1 and original.elementwise_affine
        self.weight = original.weight
        self.eps = original.eps if original.eps is not None else torch.finfo(torch.float32).eps

    def forward(self, value):
        return value * torch.rsqrt((value * value).mean(dim=-1, keepdim=True) + self.eps) * self.weight


def portable_export_copy(reference):
    copy = deepcopy(reference)
    for parent in copy.modules():
        for name, child in list(parent.named_children()):
            if isinstance(child, torch.nn.RMSNorm):
                setattr(parent, name, ExportRmsNorm(child))
    return copy


def softmax(values):
    vals = np.exp(values.astype(np.float64) - float(np.max(values)))
    return vals / vals.sum()


def check_outputs(expected, actual, cases):
    permitted_rtol, permitted_atol = 2e-4, 3e-4
    max_abs = {}
    for name, want, got, shape in zip(OUTPUT, expected, actual, ((len(cases), 4352), (len(cases), 3), (len(cases),)), strict=True):
        assert got.shape == want.shape == shape and got.dtype == np.float32, name
        if not np.isfinite(want).all() or not np.isfinite(got).all():
            raise ValueError(f"{name}: non-finite outputs")
        np.testing.assert_allclose(got, want, rtol=permitted_rtol, atol=permitted_atol, err_msg=name)
        max_abs[name] = float(np.max(np.abs(got - want)))
    policy_error = outcome_error = 0.0
    for i, (label, _, _, _, mask) in enumerate(cases):
        want_moves = expected[0][i, mask]
        got_moves = actual[0][i, mask]
        if np.argmax(want_moves) != np.argmax(got_moves):
            raise ValueError(f"{label}: different highest-scoring legal move")
        policy_error = max(policy_error, float(np.max(np.abs(softmax(want_moves) - softmax(got_moves)))))
        outcome_error = max(outcome_error, float(np.max(np.abs(softmax(expected[1][i]) - softmax(actual[1][i])))))
    if max(policy_error, outcome_error) > 3e-4:
        raise ValueError("Legal policy or outcome probability exceeds parity tolerance")
    return {"max_absolute_logit_error": max_abs, "max_legal_policy_probability_error": policy_error,
            "max_wdl_probability_error": outcome_error, "legal_top1_matches": len(cases),
            "logit_rtol": permitted_rtol, "logit_atol": permitted_atol}


def run(variant, directory, manifest):
    weights = fetch_artifact(variant, directory, manifest)
    cfg, model = reference_model(variant, weights)
    cases = list(fixtures(cfg))
    inputs = (torch.stack([row[1] for row in cases]),
              torch.tensor([row[2] for row in cases], dtype=torch.int64),
              torch.tensor([row[3] for row in cases], dtype=torch.int64))
    assert inputs[0].shape == (len(cases), 64, 97)
    sample = tuple(t[:2] for t in inputs)
    path = directory / f"maia3-{variant}.history.fp32.onnx"
    if path.exists():
        raise FileExistsError(f"Will not overwrite existing export: {path}")
    with tempfile.TemporaryDirectory(dir=directory) as tmp, torch.inference_mode():
        staged = Path(tmp) / path.name
        torch.onnx.export(portable_export_copy(model), sample, str(staged), opset_version=17, input_names=list(INPUT),
                          output_names=list(OUTPUT), dynamic_axes={name: {0: "batch"} for name in (*INPUT, *OUTPUT)},
                          dynamo=False)
        onnx.checker.check_model(str(staged))
        opts = ort.SessionOptions()
        opts.intra_op_num_threads = torch.get_num_threads()
        opts.inter_op_num_threads = 1
        session = ort.InferenceSession(str(staged), sess_options=opts, providers=["CPUExecutionProvider"])
        feed = dict(zip(INPUT, [x.numpy() for x in inputs], strict=True))
        expected = [out.numpy() for out in model(*inputs)]
        labels = {row[0]: idx for idx, row in enumerate(cases)}
        for left, right in (("middlegame-1500-1500", "middlegame-padded-1500-1500"),
                            ("middlegame-1500-1500", "middlegame-2300-1500"),
                            ("middlegame-1500-1500", "middlegame-1500-2300")):
            assert not np.allclose(expected[0][labels[left]], expected[0][labels[right]]), (left, right)
        actual = session.run(list(OUTPUT), feed)
        metrics = check_outputs(expected, actual, cases)
        one_feed = {name: value[4:5] for name, value in feed.items()}
        # Batch=1 is the Android hot path. Test it separately from the parity batch.
        output = session.run(list(OUTPUT), one_feed)
        check_outputs([x[4:5] for x in expected], output, cases[4:5])
        sample_ms = []
        for _ in range(30):
            start = perf_counter()
            session.run(list(OUTPUT), one_feed)
            sample_ms.append((perf_counter() - start) * 1e3)
        staged.replace(path)
    result = {"model": variant, "checkpoint_sha256": sha(weights), "onnx_sha256": sha(path),
              "onnx_bytes": path.stat().st_size, "opset": 17, "precision": "float32",
              "upstream_commit": SOURCE, "upstream_code_license": LICENSE, "checkpoint_license": "not declared in pinned Hugging Face metadata",
              "fixture_count": len(cases),
              "host_ort": ort.__version__, "host_torch": torch.__version__,
              "host_cpu_threads": torch.get_num_threads(),
              "host_warm_inference_ms": {"median": float(np.median(sample_ms)), "p95": float(np.percentile(sample_ms, 95))},
              **metrics}
    write_json(path.with_suffix(".parity.json"), result)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", required=True, type=Path, help=f"clean official CSSLab/maia3 checkout at {SOURCE}")
    parser.add_argument("--output", required=True, type=Path, help="external directory for verified checkpoints and output models")
    parser.add_argument("--model", action="append", choices=("5m", "23m"), help="default: verify both sizes")
    parser.add_argument("--threads", type=int, default=2)
    args = parser.parse_args()
    if args.threads < 1:
        parser.error("--threads must be at least 1")
    source = args.source.resolve(strict=True)
    commit = subprocess.check_output(["git", "-C", str(source), "rev-parse", "HEAD"], text=True).strip()
    dirty = subprocess.check_output(["git", "-C", str(source), "status", "--porcelain"], text=True).strip()
    if commit != SOURCE or dirty:
        parser.error(f"Maia source must be a clean checkout of {SOURCE}")
    sys.path.insert(0, str(source))
    torch.set_num_threads(args.threads)
    args.output.mkdir(parents=True, exist_ok=True)
    manifest = json.loads(Path(__file__).with_name("checkpoints.json").read_text(encoding="utf-8"))
    for variant in args.model or ["5m", "23m"]:
        print(json.dumps(run(variant, args.output, manifest), indent=2), flush=True)


if __name__ == "__main__":
    main()
