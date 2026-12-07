#!/usr/bin/env python3
"""Exercise native Rust/ORT IPC with synthetic logits, not a Maia strength test."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

import chess
import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper


def fixture(path):
    inputs = [
        helper.make_tensor_value_info("tokens", TensorProto.FLOAT, [1, 64, 97]),
        helper.make_tensor_value_info("elo_self", TensorProto.INT64, [1]),
        helper.make_tensor_value_info("elo_oppo", TensorProto.INT64, [1]),
    ]
    outputs = [
        helper.make_tensor_value_info("logits_move", TensorProto.FLOAT, [1, 4352]),
        helper.make_tensor_value_info("logits_value", TensorProto.FLOAT, [1, 3]),
    ]
    logits = np.zeros((1, 4352), dtype=np.float32)
    for source, target, score in [(12, 28, 15), (11, 27, 14), (10, 26, 13)]:
        logits[0, source * 64 + target] = score
    values = [logits, np.zeros((1, 3), dtype=np.float32)]
    nodes = [helper.make_node("Constant", [], [out.name], value=numpy_helper.from_array(array))
             for out, array in zip(outputs, values, strict=True)]
    graph = helper.make_graph(nodes, "synthetic-maia-qualification-test", inputs, outputs)
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)], ir_version=9)
    onnx.save(model, path)
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--runtime", required=True, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        graph = Path(directory) / "synthetic.onnx"
        digest = fixture(graph)
        common = {"command": "benchmark_prediction", "fen": chess.STARTING_FEN, "moves": [],
                  "own": 2500, "opponent": 1800, "remaining_ms": 60000, "increment_ms": 1000,
                  "prepare_ms": 450}
        requests = [
            dict(common, opponent_move="e2e4", prepared_first=True),
            dict(common, opponent_move="g1f3", prepared_first=False),
            dict(common, opponent_move="e2e5", prepared_first=False),
            {"command": "recovery_fixtures"},
        ]
        reply = subprocess.run([str(args.probe.resolve()), "--worker", str(graph), digest,
                                str(args.runtime.resolve())], timeout=30, check=True, text=True,
                               input="".join(json.dumps(item) + "\n" for item in requests),
                               stdout=subprocess.PIPE)
        hit, miss, illegal, challenges = map(json.loads, reply.stdout.splitlines())
        assert hit["prepared_hit"] and hit["branch_count"] == 3, hit
        assert not miss["prepared_hit"] and miss["branch_count"] == 3, miss
        assert "Illegal opponent transition" in illegal["error"], illegal
        for sample in (hit, miss):
            assert sample["prepared_move"] == sample["baseline_move"], sample
        assert {c["challenge"] for c in challenges} == {"knight-fork-to-draw", "back-rank-counterplay"}
        for challenge in challenges:
            board = chess.Board(challenge["fen"])
            assert chess.Move.from_uci(challenge["featured_move"]) in board.legal_moves
    print("Native worker passed synthetic ONNX hit, miss, illegal transition and recovery metadata")


if __name__ == "__main__":
    main()
