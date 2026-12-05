#!/usr/bin/env python3
"""Reproducible host comparison. Requires chess==1.11.2."""
import argparse
import itertools
import json
import platform
import statistics
import time

import chess
import chess.engine

POSITIONS = {
    "opening": chess.STARTING_FEN,
    "middlegame": "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "endgame": "8/5pk1/6p1/7p/4P2P/5PP1/6K1/8 w - - 0 1",
}
TACTICS = {
    "6k1/5ppp/8/8/8/3Q4/5PPP/6K1 w - - 0 1": "d3d8",
    "r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5Q2/PPPP1PPP/RNB1K1NR w KQkq - 2 4": "f3f7",
}
OPENINGS = (
    ("e2e4", "e7e5", "g1f3", "b8c6"),
    ("e2e4", "c7c5", "g1f3", "d7d6"),
    ("d2d4", "d7d5", "c2c4", "e7e6"),
    ("d2d4", "g8f6", "c2c4", "g7g6"),
    ("c2c4", "e7e5", "b1c3", "g8f6"),
    ("g1f3", "d7d5", "g2g3", "g8f6"),
)


def ms(start):
    return round((time.monotonic() - start) * 1_000, 2)


def compare(paths, move_ms, plies):
    engines = []
    try:
        output = {"platform": platform.platform(), "machine": platform.machine(),
                  "move_ms": move_ms, "ply_cap": plies, "engines": [], "games": []}
        for path in paths:
            start = time.monotonic()
            engine = chess.engine.SimpleEngine.popen_uci(path)
            engines.append(engine)
            engine.ping()
            entry = {"name": engine.id["name"], "ready_ms": ms(start), "profiles": [], "tactics": []}
            for threads, hash_mb in itertools.product((1, 2, 4, 6, 8), (64, 128, 256, 512)):
                engine.configure({"Threads": threads, "Hash": hash_mb, "Clear Hash": None})
                samples = []
                for name, fen in POSITIONS.items():
                    start = time.monotonic()
                    info = engine.analyse(chess.Board(fen), chess.engine.Limit(time=move_ms / 1000))
                    samples.append(dict(position=name, elapsed_ms=ms(start), depth=info.get("depth"), nps=info.get("nps")))
                entry["profiles"].append({"threads": threads, "hash_mb": hash_mb, "samples": samples,
                                          "median_ms": statistics.median(s["elapsed_ms"] for s in samples)})
            engine.configure({"Threads": 2, "Hash": 128})
            for fen, mate in TACTICS.items():
                result = engine.play(chess.Board(fen), chess.engine.Limit(time=move_ms / 1000))
                entry["tactics"].append({"fen": fen, "expected": mate, "move": result.move.uci(),
                                        "correct": result.move.uci() == mate})
            output["engines"].append(entry)
        for opening in OPENINGS:
            for white in (0, 1):
                board = chess.Board()
                for move in opening:
                    board.push_uci(move)
                game = object()
                for _ in range(plies):
                    if board.is_game_over(claim_draw=True):
                        break
                    engine = engines[white if board.turn else 1 - white]
                    result = engine.play(board, chess.engine.Limit(time=move_ms / 1000), game=game)
                    board.push(result.move)
                output["games"].append(dict(opening=opening, white=white, result=board.result(claim_draw=True),
                                            plies_after_opening=board.ply() - len(opening)))
        return output
    finally:
        for engine in engines:
            engine.quit()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("stable")
    parser.add_argument("development")
    parser.add_argument("--move-ms", type=int, default=50)
    parser.add_argument("--plies", type=int, default=80)
    args = parser.parse_args()
    print(json.dumps(compare([args.stable, args.development], args.move_ms, args.plies), indent=2))
