#!/usr/bin/env python3
"""Host-only paired sparring qualification. Requires python-chess and a built maia_probe."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
import math
import statistics
from pathlib import Path
import subprocess
import time
from itertools import zip_longest

import chess
import chess.engine

POSITIONS = (
    ("even", chess.STARTING_FEN, None),
    ("pawn-down", "rnbqkbnr/pppppppp/8/8/8/8/1PPPPPPP/RNBQKBNR w KQkq - 0 1", chess.WHITE),
    ("piece-down", "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/R1BQKBNR w KQkq - 0 1", chess.WHITE),
    ("rook-endgame", "8/6pk/7p/8/4R3/6P1/5PKP/4r3 w - - 0 1", chess.BLACK),
)


OPENINGS = {
    "ruy-lopez": "e4 e5 Nf3 Nc6 Bb5 a6",
    "italian": "e4 e5 Nf3 Nc6 Bc4 Bc5",
    "sicilian": "e4 c5 Nf3 d6 d4 cxd4",
    "french": "e4 e6 d4 d5 Nc3 Nf6",
    "caro-kann": "e4 c6 d4 d5 Nc3 dxe4",
    "queens-gambit": "d4 d5 c4 e6 Nc3 Nf6",
    "slav": "d4 d5 c4 c6 Nf3 Nf6",
    "kings-indian": "d4 Nf6 c4 g6 Nc3 Bg7",
    "nimzo-indian": "d4 Nf6 c4 e6 Nc3 Bb4",
    "english": "c4 e5 Nc3 Nf6 g3 d5",
    "scandinavian": "e4 d5 exd5 Qxd5 Nc3 Qd8",
    "pirc": "e4 d6 d4 Nf6 Nc3 g6",
}

def expanded_positions():
    for name, san in OPENINGS.items():
        board = chess.Board()
        for move in san.split():
            board.push_san(move)
        # Keep unmodified real opening histories for the Maia input.
        yield name, chess.STARTING_FEN, None, tuple(move.uci() for move in board.move_stack)
        # A separate labelled material-odds fixture, not a scripted blunder.
        disadvantaged = board.copy(stack=False)
        for square in disadvantaged.pieces(chess.KNIGHT, chess.WHITE):
            disadvantaged.remove_piece_at(square)
            if disadvantaged.is_valid() and not disadvantaged.is_game_over():
                yield f"{name}-knight-odds", disadvantaged.fen(), chess.WHITE, ()
                break
            disadvantaged.set_piece_at(square, chess.Piece(chess.KNIGHT, chess.WHITE))


def ask(worker, request):
    worker.stdin.write(json.dumps(request) + "\n")
    worker.stdin.flush()
    line = worker.stdout.readline()
    if not line:
        raise RuntimeError("Maia worker exited")
    response = json.loads(line)
    if isinstance(response, dict) and (error := response.get("error")):
        raise RuntimeError(error)
    return response


def request(a, fen, history, remaining):
    return {"fen": fen, "moves": history, "own": a.rating, "opponent": a.opponent_rating,
            "remaining_ms": max(0, int(remaining)), "increment_ms": a.increment_ms}


def distribution(values):
    if not values:
        return None
    ordered = sorted(values)
    return {"n": len(ordered), "median": statistics.median(ordered),
            "p95": ordered[math.ceil(0.95 * len(ordered)) - 1]}


def observed_opponent_turns(game):
    """Replay actual post-opening moves; no hypothetical move labels."""
    board = chess.Board(game["fen"])
    maia = game["maia_color"] == "white"
    history = game["history"]
    possibilities = []
    for i, uci in enumerate(history):
        opponent_turn = board.turn != maia
        legal_choices = board.legal_moves.count()
        board.push_uci(uci)
        if opponent_turn and i >= game["preset_opening_plies"] and not board.is_game_over(claim_draw=True):
            possibilities.append((i, legal_choices))
    # Sample different depths, rather than testing only the first opening reply.
    if not possibilities:
        return []
    indices = (len(possibilities) // 2, 0, len(possibilities) - 1)
    return [possibilities[i] for i in dict.fromkeys(indices)]


def prediction_replay(a, worker, games):
    samples = []
    turns_by_game = [observed_opponent_turns(game) for game in games]
    if a.prediction_samples:
        # Round robin over games so paired colours and distinct seeds both contribute.
        for round_of_turns in zip_longest(*turns_by_game):
            for game, turn in zip(games, round_of_turns):
                if turn is None:
                    continue
                i, legal_choices = turn
                data = request(a, game["fen"], game["history"][:i], a.base_ms)
                data.update(command="benchmark_prediction", opponent_move=game["history"][i],
                            prepare_ms=a.prepare_ms, prepared_first=len(samples) % 2 == 0)
                try:
                    evidence = ask(worker, data)
                except (OSError, ValueError, RuntimeError) as exc:
                    evidence = {"error": f"{type(exc).__name__}: {exc}"}
                samples.append({"case": game["case"], "maia_color": game["maia_color"],
                                "opponent_history_index": i, "opponent_move": data["opponent_move"],
                                "opponent_legal_choices": legal_choices, **evidence})
                if len(samples) >= a.prediction_samples:
                    break
            if len(samples) >= a.prediction_samples:
                break
    valid = [row for row in samples if "error" not in row]
    # A prepared hit is evidence of an exact matching, reusable legal position,
    # not just that the next opposing move appeared in the raw model ranking.
    informative = [row for row in valid if row["opponent_legal_choices"] > 1]
    grouped = {}
    for key, rows in (("hits", [row for row in valid if row["prepared_hit"]]),
                      ("misses", [row for row in valid if not row["prepared_hit"]])):
        comparable = [row for row in rows if row["baseline_move"] and row["prepared_move"]]
        grouped[key] = {
            "count": len(rows), "comparable_decisions": len(comparable),
            "same_move": sum(r["prepared_move"] == r["baseline_move"] for r in comparable),
            "prepared_ms": distribution([r["prepared_decision_ms"] for r in comparable]),
            "baseline_ms": distribution([r["baseline_decision_ms"] for r in comparable]),
            "baseline_minus_prepared_ms": distribution([
                r["baseline_decision_ms"] - r["prepared_decision_ms"] for r in comparable]),
        }
    return {
        "method": ("post-game replay of real Stockfish replies; alternate foreground decision order, "
                   "fixed clock and host model, no claim about actual overlapping savings or human opponents"),
        "budget_ms": a.prepare_ms, "attempts": len(samples), "errors": len(samples) - len(valid),
        "nonforced_attempts": len(informative),
        "nonforced_hit_fraction": (sum(r["prepared_hit"] for r in informative) / len(informative)
                                   if informative else None),
        "prepared_branch_count": dict(Counter(r["branch_count"] for r in valid)),
        "background_ms": distribution([r["preparation_ms"] for r in valid]),
        "transition_ms": distribution([r["transition_ms"] for r in valid]),
        **grouped, "samples": samples,
    }


def recovery_attempts(a, worker):
    attempts = []
    for fixture in ask(worker, {"command": "recovery_fixtures"}):
        attempt = dict(fixture)
        fen, featured = fixture["fen"], fixture["featured_move"]
        try:
            row = ask(worker, request(a, fen, [], a.base_ms))
            uci = row.get("move")
            if uci is None:
                status = "no_move"
            elif chess.Move.from_uci(uci) not in chess.Board(fen).legal_moves:
                status = "illegal"
            elif uci == featured:
                status = "found_featured_resource"
            else:
                status = "other_legal_move"
            attempt.update(result=status, move=uci, decision_ms=row.get("decision_ms"))
        except (OSError, ValueError, RuntimeError) as exc:
            attempt.update(result="error", error=f"{type(exc).__name__}: {exc}")
        attempts.append(attempt)
    return attempts


def run(a, worker, opponent, name, fen, weaker, color, opening=()):
    board = chess.Board(fen)
    history = list(opening)
    game_identity = object()
    for move in opening:
        board.push_uci(move)
    clocks = {True: a.base_ms, False: a.base_ms}
    samples = []
    reason, winner = "ply_cap", None
    while len(history) - len(opening) < a.plies:
        if outcome := board.outcome(claim_draw=True):
            reason, winner = outcome.termination.name, outcome.winner
            break
        turn = board.turn
        started = time.monotonic()
        try:
            if turn == color:
                response = ask(worker, request(a, fen, history, clocks[turn]))
                spent = (time.monotonic() - started) * 1000
                samples.append({"wall_ms": spent, "decision_ms": response.get("decision_ms")})
                if not response.get("move"):
                    reason, winner = "maia_no_move", not color
                    break
                move = chess.Move.from_uci(response["move"])
            else:
                limit = chess.engine.Limit(depth=a.depth, time=max(0.001, clocks[turn] / 1000))
                move = opponent.play(board, limit, game=game_identity).move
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
    if reason == "ply_cap" and (outcome := board.outcome(claim_draw=True)):
        reason, winner = outcome.termination.name, outcome.winner
    if winner is None:
        result = "draw" if reason != "ply_cap" else "unfinished"
    else:
        result = "win" if winner == color else "loss"
    advantage = "level" if weaker is None else "inferior" if color == weaker else "superior"
    return {"case": name, "fen": fen, "maia_color": "white" if color else "black",
            "starting_advantage": advantage, "result": result, "termination": reason,
            "preset_opening_plies": len(opening), "history": history, "samples": samples}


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
    p.add_argument("--prediction-samples", type=int, default=64, help="0 skips prediction replay")
    p.add_argument("--prepare-ms", type=int, default=120)
    p.add_argument("--expanded", action="store_true", help="48+ paired games across independent openings and odds")
    p.add_argument("--case", action="append", choices=[row[0] for row in POSITIONS])
    a = p.parse_args()
    if a.report.exists():
        p.error("--report must be a new file")
    if a.base_ms <= 0 or a.increment_ms < 0 or a.depth <= 0 or a.plies <= 0:
        p.error("clock, depth and ply cap must be valid")
    if not 0 <= a.prediction_samples <= 1000 or not 12 <= a.prepare_ms <= 450:
        p.error("prediction samples must be 0–1000 and preparation budget 12–450 ms")
    with subprocess.Popen(
        [str(a.probe.resolve()), "--worker", str(a.graph.resolve()), a.sha, str(a.runtime.resolve())],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    ) as worker, chess.engine.SimpleEngine.popen_uci(str(a.opponent.resolve()), timeout=10) as opponent:
        opponent.configure({"Threads": 1, "Hash": 32})
        cases = [(*row, ()) for row in POSITIONS if not a.case or row[0] in a.case]
        if a.expanded and not a.case:
            cases.extend(expanded_positions())
        games = [run(a, worker, opponent, name, fen, weaker, color, opening)
                 for name, fen, weaker, opening in cases
                 for color in (chess.WHITE, chess.BLACK)]
        predictions = prediction_replay(a, worker, games) if a.prediction_samples else None
        recovery = recovery_attempts(a, worker)
        worker.stdin.close()
        worker.wait(timeout=15)
    categories = defaultdict(Counter)
    for game in games:
        categories[game["starting_advantage"]][game["result"]] += 1
    with a.opponent.open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    report = {"method": "host paired colors and independent opening seeds, not a strength rating", "graph_sha256": a.sha,
              "opponent_sha256": digest, "depth": a.depth, "base_ms": a.base_ms,
              "increment_ms": a.increment_ms, "ratings": [a.rating, a.opponent_rating],
              "ply_cap": a.plies, "results": categories, "games": games,
              "prediction_replay": predictions, "recovery_challenge_attempts": recovery}
    a.report.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
