#!/usr/bin/env python3
"""Offline-only Bullet Turbo qualification. Requires chess==1.11.2."""
from argparse import ArgumentParser
from collections import Counter, OrderedDict
import json
import math
from pathlib import Path
import platform
from statistics import median
from time import perf_counter_ns

import chess
import chess.engine

from benchmark_engine_candidates import OPENINGS

CLOCKS = {"1+0": (60, 0), "1+1": (60, 1), "2+1": (120, 1)}


def stats(values):
    values = sorted(values)
    if not values:
        return None
    def nearest(p):
        return values[max(0, math.ceil(p * len(values)) - 1)]
    return dict(n=len(values), median=median(values), p95=nearest(.95),
                p99=nearest(.99), maximum=values[-1])


class PreparedMoves:
    """Local experimental cache; identity includes exact initial FEN and move history."""
    def __init__(self, capacity=128):
        self.capacity = capacity
        self.items = OrderedDict()

    @staticmethod
    def identity(board):
        return (board.root().fen(en_passant="fen"),
                tuple(m.uci() for m in board.move_stack), board.chess960)

    def remember(self, board, profile, move):
        if move not in board.legal_moves:
            raise ValueError("Refusing an illegal prepared move")
        key = (profile, self.identity(board))
        self.items[key] = move
        self.items.move_to_end(key)
        if len(self.items) > self.capacity:
            self.items.popitem(last=False)

    def lookup(self, board, profile):
        key = (profile, self.identity(board))
        move = self.items.get(key)
        if move is not None and move in board.legal_moves:
            self.items.move_to_end(key)
            return move
        return None


def clock_budget(remaining, increment, cap):
    # Keep a reserve for local engine IPC and legal commitment, even on low time.
    reserve = min(.05, remaining * .25)
    return max(.001, min(cap, remaining - reserve, remaining / 32 + .65 * increment))


def measured(engine, board, limit, game):
    started = perf_counter_ns()
    result = engine.play(board, limit, game=game, info=chess.engine.INFO_BASIC)
    received = perf_counter_ns()
    if result.move is None or result.move not in board.legal_moves:
        raise RuntimeError(f"Engine returned no legal move at {board.fen()}")
    return result.move, received - started, perf_counter_ns() - received


def probe(engine, profile, cap, repetitions):
    a = chess.Board()
    b = chess.Board()
    b.push_uci("e2e4")
    move, cold, _ = measured(engine, a, chess.engine.Limit(time=cap), object())
    cache = PreparedMoves()
    cache.remember(a, profile, move)
    hits, misses, commits = [], [], []
    for _ in range(repetitions):
        started = perf_counter_ns()
        observed = cache.lookup(a, profile)
        hits.append(perf_counter_ns() - started)
        if observed != move:
            raise RuntimeError("Wrong prepared move")
        started = perf_counter_ns()
        absent = cache.lookup(b, profile)
        misses.append(perf_counter_ns() - started)
        if absent is not None:
            raise RuntimeError("Stale prepared move")
        local = a.copy()
        started = perf_counter_ns()
        local.push(observed)
        commits.append(perf_counter_ns() - started)
    return dict(first_request_ns=cold, hit_lookup_with_legality_ns=stats(hits),
                miss_lookup_ns=stats(misses), direct_board_push_ns=stats(commits))


def match(engines, labels, opening, white, initial, increment, cap, ply_cap):
    board = chess.Board()
    for san in opening.split():
        board.push_san(san)
    clocks = [float(initial), float(initial)]
    by_side = [[], []]
    game = object()
    black = 1 - white
    outcome = None
    flags = [0, 0]
    misses = [0, 0]
    for _ in range(ply_cap):
        ended = board.outcome(claim_draw=True)
        if ended:
            outcome = ended.result()
            break
        player = white if board.turn else black
        if player == 0:
            limit = chess.engine.Limit(white_clock=clocks[white], black_clock=clocks[black],
                                       white_inc=increment, black_inc=increment)
        else:
            budget = clock_budget(clocks[player], increment, cap)
            limit = chess.engine.Limit(time=budget)
        began = perf_counter_ns()
        move, uci, legal = measured(engines[player], board, limit, game)
        commit = perf_counter_ns()
        board.push(move)
        board_ns = perf_counter_ns() - commit
        elapsed = perf_counter_ns() - began
        by_side[player].append((uci, legal, board_ns, elapsed))
        if player == 1 and elapsed > (budget + .020) * 1e9:
            misses[player] += 1
        clocks[player] -= elapsed / 1e9
        if clocks[player] <= 0:
            flags[player] += 1
            outcome = "0-1" if player == white else "1-0"
            break
        clocks[player] += increment
    if outcome is None:
        ended = board.outcome(claim_draw=True)
        outcome = ended.result() if ended else "*"
    return dict(white=labels[white], black=labels[black], outcome=outcome,
                opening=opening, clocks=clocks, flags=flags, deadline_misses=misses), by_side


def main():
    p = ArgumentParser(description=__doc__)
    p.add_argument("baseline", type=Path)
    p.add_argument("candidate", type=Path)
    p.add_argument("--pairs-per-clock", type=int, default=34)
    p.add_argument("--ply-cap", type=int, default=200)
    p.add_argument("--cap-ms", type=int, default=100)
    p.add_argument("--probe-only", action="store_true")
    p.add_argument("--lookup-samples", type=int, default=1000)
    args = p.parse_args()
    if min(args.pairs_per_clock, args.ply_cap, args.cap_ms, args.lookup_samples) < 1:
        p.error("Sample counts, ply cap and time cap must be positive")
    labels = ["baseline", "candidate"]
    paths = [args.baseline, args.candidate]
    cap = args.cap_ms / 1000
    engines = []
    try:
        profile = []
        for path in paths:
            began = perf_counter_ns()
            engine = chess.engine.SimpleEngine.popen_uci(str(path.resolve()), timeout=20, cwd=path.resolve().parent)
            engines.append(engine)
            engine.configure({"Threads": 1, "Hash": 64})
            engine.ping()
            ready = perf_counter_ns() - began
            with path.open("rb") as f:
                digest = __import__("hashlib").file_digest(f, "sha256").hexdigest()
            profile.append(dict(engine=engine.id.get("name"), executable_sha256=digest, ready_ns=ready))
        probe_result = {label: probe(engine, profile[index]["executable_sha256"], cap, args.lookup_samples)
                        for index, (label, engine) in enumerate(zip(labels, engines))}
        games = []
        samples = [[], []]
        if not args.probe_only:
            for mode, (initial, increment) in CLOCKS.items():
                for pair in range(args.pairs_per_clock):
                    for white in (0, 1):
                        game, elapsed = match(engines, labels, OPENINGS[pair % len(OPENINGS)],
                                              white, initial, increment, cap, args.ply_cap)
                        games.append(dict(game, clock=mode, pair=pair))
                        for player in (0, 1):
                            samples[player].extend(elapsed[player])
        scores = Counter()
        for g in games:
            r = g["outcome"]
            scores["unfinished" if r == "*" else "draw" if r == "1/2-1/2"
                   else (g["white"] if r == "1-0" else g["black"]) + "_win"] += 1
        phases = ["uci_response_ns", "legal_validation_ns", "board_commit_ns", "local_pipeline_ns"]
        print(json.dumps(dict(environment=platform.platform(), machine=platform.machine(), profiles=profile,
                              candidate_cap_ms=args.cap_ms, probes=probe_result, results=scores, games=games,
                              local_latency={name: {phase: stats([x[i] for x in samples[j]])
                                                    for i, phase in enumerate(phases)}
                                             for j, name in enumerate(labels)},
                              completed_game_count=len(games)-scores["unfinished"], minimum_200_completed=len(games)-scores["unfinished"] >= 200,
                              limits=["Host only, no Android rendering, thermal or screen capture metrics",
                                      "Cache retrieval probe is separate from cold-search clock matches",
                                      "Repeated openings are paired but are not independent strength samples"]),
                         indent=2))
    finally:
        for engine in engines:
            engine.quit()


if __name__ == "__main__":
    main()
