#!/usr/bin/env python3
"""Validate the curated Rust Recovery Challenge fixtures using python-chess and Stockfish."""
import argparse
import json
import re
from pathlib import Path

import chess
import chess.engine


def extract(path):
    text = path.read_text(encoding="utf-8")
    pattern = (
        r'Challenge \{\s+id: "([^"]+)",\s+title: "[^"]+",\s+fen: "([^"]+)",'
        r'\s+disadvantage: "[^"]+",\s+goal: Goal::(\w+),\s+resource_uci: "([^"]+)",'
    )
    fixtures = re.findall(pattern, text)
    if len(fixtures) != text.count('        id: "') or not fixtures:
        raise ValueError("Unrecognised fixture format or no fixtures")
    return fixtures


def verify(engine, path, depth):
    for name, fen, kind, expected in extract(path):
        board = chess.Board(fen)
        resource = chess.Move.from_uci(expected)
        if not board.is_valid() or resource not in board.legal_moves:
            raise ValueError(f"{name}: invalid starting position or featured move")
        talk = board.san(resource)
        after = board.copy()
        after.push(resource)
        if kind == "HoldDraw":
            replies = list(after.legal_moves)
            assert after.is_check() and replies
            for reply in replies:
                branch = after.copy()
                branch.push(reply)
                take = chess.Move.from_uci("f6h7")
                assert take in branch.legal_moves
                branch.push(take)
                assert branch.is_insufficient_material()
        elif kind == "ForceMate":
            replies = []
            assert after.is_checkmate()
        else:
            raise ValueError(f"Unknown goal: {kind}")
        scores = {}
        for move in sorted(board.legal_moves, key=lambda m: m.uci()):
            san = board.san(move)
            info = engine.analyse(board, chess.engine.Limit(depth=depth),
                                  root_moves=[move], game=object())
            score = info["score"].white()
            scores[san] = {"cp": score.score(), "mate": score.mate(),
                           "depth": info.get("depth"),
                           "pv": board.variation_san(info.get("pv", []))}
        featured = scores[talk]
        if kind == "HoldDraw" and (featured["mate"] is not None or abs(featured["cp"]) > 20):
            raise ValueError(f"{name}: expected drawn featured score, got {featured}")
        if kind == "ForceMate" and featured["mate"] != 1:
            raise ValueError(f"{name}: expected mate in one, got {featured}")
        yield {"id": name, "fen": fen, "featured": talk, "all_candidate_scores": scores,
               "verified_replies": [after.san(reply) for reply in replies]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stockfish", help="Path to a UCI Stockfish binary")
    parser.add_argument("--depth", type=int, default=16)
    args = parser.parse_args()
    if not 12 <= args.depth <= 30:
        parser.error("depth must be 12–30")
    src = Path(__file__).resolve().parents[1] / "native/runtime/src/human_gm/recovery.rs"
    with chess.engine.SimpleEngine.popen_uci(args.stockfish, timeout=60) as engine:
        engine.configure({"Threads": 1, "Hash": 32})
        print(json.dumps({"engine": engine.id["name"], "requested_depth": args.depth,
                          "threads": 1, "hash_mib": 32,
                          "challenges": list(verify(engine, src, args.depth))},
                         indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
