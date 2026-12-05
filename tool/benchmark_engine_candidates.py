"""Run a fixed-time host comparison. Install python-chess 1.999 to run this tool."""

import argparse
import json
import statistics
import time
from pathlib import Path

import chess
import chess.engine


OPENINGS = (
    "e4 e5 Nf3 Nc6 Bb5 a6",
    "d4 d5 c4 e6 Nc3 Nf6",
    "e4 c5 Nf3 d6 d4 cxd4",
    "d4 Nf6 c4 g6 Nc3 Bg7",
    "c4 e5 Nc3 Nf6 g3 d5",
    "Nf3 d5 g3 c5 Bg2 Nc6",
)
TACTICS = (
    "7k/5Q2/7K/8/8/8/8/8 w - - 0 1",
    "6k1/5ppp/8/8/8/8/5PPP/4R1K1 w - - 0 1",
)


def tactics(engine):
    checks = []
    for fen in TACTICS:
        board = chess.Board(fen)
        solutions = []
        for move in list(board.legal_moves):
            board.push(move)
            if board.is_checkmate():
                solutions.append(move)
            board.pop()
        assert solutions
        played = engine.play(board, chess.engine.Limit(time=0.06), game=object()).move
        checks.append({"fen": fen, "played": played.uci(), "solved": played in solutions})
    return checks


def paired_games(engines, budget, max_plies):
    durations = {name: [] for name in engines}
    games = []
    for opening in OPENINGS:
        for white, black in (("19", "dev"), ("dev", "19")):
            board = chess.Board()
            for move in opening.split():
                board.push_san(move)
            game = object()
            count = 0
            for _ in range(max_plies):
                if board.is_game_over(claim_draw=True):
                    break
                name = white if board.turn else black
                started = time.monotonic()
                result = engines[name].play(board, chess.engine.Limit(time=budget), game=game)
                durations[name].append((time.monotonic() - started) * 1000)
                board.push(result.move)
                count += 1
            games.append({"white": white, "opening": opening, "plies": count, "result": board.result(claim_draw=True)})
    return games, {
        name: {
            "sample_count": len(samples),
            "median_ms": statistics.median(samples),
            "p95_ms": sorted(samples)[int(len(samples) * 0.95)],
            "over_budget_plus_20_ms": sum(value > budget * 1000 + 20 for value in samples),
        }
        for name, samples in durations.items()
    }


def matrix(engines):
    positions = [chess.Board(fen) for fen in TACTICS]
    opening = chess.Board()
    for san in OPENINGS[1].split():
        opening.push_san(san)
    positions.append(opening)
    rows = []
    for name, engine in engines.items():
        for threads in (1, 2, 4, 6, 8):
            for hash_mb in (64, 128, 256, 512):
                engine.configure({"Threads": threads, "Hash": hash_mb})
                engine.ping()
                for position in positions:
                    start = time.monotonic()
                    answer = engine.play(position, chess.engine.Limit(time=0.1), game=object())
                    rows.append({
                        "engine": name, "threads": threads, "hash_mb": hash_mb,
                        "fen": position.fen(), "elapsed_ms": round((time.monotonic() - start) * 1000, 2),
                        "move": answer.move.uci(),
                    })
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stable", type=Path)
    parser.add_argument("development", type=Path)
    parser.add_argument("--development-cwd", type=Path)
    parser.add_argument("--move-ms", type=int, default=40)
    parser.add_argument("--max-plies", type=int, default=100)
    parser.add_argument("--matrix", action="store_true")
    args = parser.parse_args()
    engines = {}
    try:
        startup = {}
        for name, path, cwd in (
            ("19", args.stable, None),
            ("dev", args.development, args.development_cwd),
        ):
            started = time.monotonic()
            engine = chess.engine.SimpleEngine.popen_uci(str(path.resolve()), cwd=cwd)
            engines[name] = engine
            engine.configure({"Threads": 1, "Hash": 64})
            engine.ping()
            startup[name] = round((time.monotonic() - started) * 1000, 2)
        if args.matrix:
            print(json.dumps(matrix(engines), indent=2))
        else:
            tactical = {name: tactics(engine) for name, engine in engines.items()}
            games, responsiveness = paired_games(engines, args.move_ms / 1000, args.max_plies)
            print(json.dumps({"startup_ms": startup, "tactics": tactical, "games": games, "responsiveness": responsiveness}, indent=2))
    finally:
        for engine in engines.values():
            engine.quit()


if __name__ == "__main__":
    main()
