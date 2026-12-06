#!/usr/bin/env python3
"""Host-only paired sparring qualification. Requires python-chess and a built maia_probe."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import subprocess
import time

import chess
import chess.engine

POSITIONS = (
    ("even", chess.STARTING_FEN, None),
    ("pawn-down", "rnbqkbnr/pppppppp/8/8/8/8/1PPPPPPP/RNBQKBNR w KQkq - 0 1", chess.WHITE),
    ("piece-down", "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/R1BQKBNR w KQkq - 0 1", chess.WHITE),
    ("rook-endgame", "8/6pk/7p/8/4R3/6P1/5PKP/4r3 w - - 0 1", chess.BLACK),
)


def run(a, worker, opponent, name, fen, weaker, color):
    board = chess.Board(fen)
    history = []
    clocks = {True: a.base_ms, False: a.base_ms}
    samples = []
    reason, winner = "ply_cap", None
    while len(history) < a.plies:
        if outcome := board.outcome(claim_draw=True):
            reason, winner = outcome.termination.name, outcome.winner
            break
        turn = board.turn
        started = time.monotonic()
        try:
            if turn == color:
                req = {"fen": fen, "moves": history, "own": a.rating, "opponent": a.opponent_rating,
                       "remaining_ms": max(0, int(clocks[turn])), "increment_ms": a.increment_ms}
                worker.stdin.write(json.dumps(req) + "\n")
                worker.stdin.flush()
                line = worker.stdout.readline()
                if not line:
                    raise RuntimeError("Maia worker exited")
                response = json.loads(line)
                spent = (time.monotonic() - started) * 1000
                samples.append({"wall_ms": spent, "decision_ms": response.get("decision_ms")})
                if not response.get("move"):
                    reason, winner = "maia_no_move", not color
                    break
                move = chess.Move.from_uci(response["move"])
            else:
                limit = chess.engine.Limit(depth=a.depth, time=max(0.001, clocks[turn] / 1000))
                move = opponent.play(board, limit).move
        except (OSError, ValueError, RuntimeError, chess.engine.EngineError) as exc:
            reason, winner = f"engine_error:{type(exc).__name__}", not turn
            break
        elapsed = (time.monotonic() - started) * 1000
        if elapsed >= clocks[turn]:
            reason, winner = "clock", not turn
            break
        if move not in board.legal_moves:
            reason, winner = "illegal_move", not turn
            break
        clocks[turn] += a.increment_ms - elapsed
        board.push(move)
        history.append(move.uci())
    if winner is None:
        result = "draw" if reason != "ply_cap" else "unfinished"
    else:
        result = "win" if winner == color else "loss"
    advantage = "level" if weaker is None else "inferior" if color == weaker else "superior"
    return {"case": name, "fen": fen, "maia_color": "white" if color else "black",
            "starting_advantage": advantage, "result": result, "termination": reason,
            "history": history, "samples": samples}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("probe", "graph", "runtime", "opponent", "report"):
        p.add_argument(f"--{name}", required=True, type=Path)
    p.add_argument("--sha", required=True)
    p.add_argument("--rating", type=int, default=2500)
    p.add_argument("--opponent-rating", type=int, default=1800)
    p.add_argument("--base-ms", type=int, default=60000)
    p.add_argument("--increment-ms", type=int, default=1000)
    p.add_argument("--depth", type=int, default=5)
    p.add_argument("--plies", type=int, default=160)
    p.add_argument("--case", action="append", choices=[row[0] for row in POSITIONS])
    a = p.parse_args()
    if a.report.exists():
        p.error("--report must be a new file")
    if a.base_ms <= 0 or a.increment_ms < 0 or a.depth <= 0 or a.plies <= 0:
        p.error("clock, depth and ply cap must be valid")
    with subprocess.Popen(
        [str(a.probe.resolve()), "--worker", str(a.graph.resolve()), a.sha, str(a.runtime.resolve())],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    ) as worker, chess.engine.SimpleEngine.popen_uci(str(a.opponent.resolve()), timeout=10) as opponent:
        opponent.configure({"Threads": 1, "Hash": 32})
        games = [run(a, worker, opponent, name, fen, weaker, color)
                 for name, fen, weaker in POSITIONS if not a.case or name in a.case
                 for color in (chess.WHITE, chess.BLACK)]
        worker.stdin.close()
        worker.wait(timeout=15)
    categories = defaultdict(Counter)
    for game in games:
        categories[game["starting_advantage"]][game["result"]] += 1
    digest = hashlib.file_digest(a.opponent.open("rb"), "sha256").hexdigest()
    report = {"method": "host pilot paired colors, not a strength rating", "graph_sha256": a.sha,
              "opponent_sha256": digest, "depth": a.depth, "base_ms": a.base_ms,
              "increment_ms": a.increment_ms, "ratings": [a.rating, a.opponent_rating],
              "ply_cap": a.plies, "results": categories, "games": games}
    a.report.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
