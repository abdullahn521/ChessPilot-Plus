import sys
import unittest
from pathlib import Path

import chess

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from qualify_bullet_turbo import PreparedMoves, clock_budget, stats


class BulletQualificationTests(unittest.TestCase):
    def test_literal_history_and_profile_must_match(self):
        board = chess.Board()
        cache = PreparedMoves()
        move = chess.Move.from_uci("e2e4")
        cache.remember(board, "A", move)
        self.assertEqual(cache.lookup(board, "A"), move)
        self.assertIsNone(cache.lookup(board, "B"))
        for uci in ("g1f3", "g8f6", "f3g1", "f6g8"):
            board.push_uci(uci)
        self.assertEqual(board.board_fen(), chess.Board().board_fen())
        self.assertIsNone(cache.lookup(board, "A"))
        self.assertIsNone(cache.lookup(chess.Board(board.fen()), "A"))

    def test_eviction_and_illegal_move(self):
        board = chess.Board()
        cache = PreparedMoves(1)
        with self.assertRaises(ValueError):
            cache.remember(board, "A", chess.Move.from_uci("e2e5"))
        cache.remember(board, "A", chess.Move.from_uci("e2e4"))
        cache.remember(board, "B", chess.Move.from_uci("d2d4"))
        self.assertIsNone(cache.lookup(board, "A"))

    def test_budget_reserves_time_without_exceeding_cap(self):
        self.assertEqual(clock_budget(60, 1, .10), .10)
        self.assertLess(clock_budget(.025, 0, .10), .025)
        self.assertGreater(clock_budget(1, 1, .10), clock_budget(1, 0, .10))

    def test_percentiles(self):
        self.assertEqual(stats(list(range(1, 101))),
                         dict(n=100, median=50.5, p95=95, p99=99, maximum=100))


if __name__ == "__main__":
    unittest.main()
