#!/usr/bin/env python3
"""Host harness contract tests; real Maia, Stockfish and Android are separate."""
import io
import json
from types import SimpleNamespace
import unittest

import chess

import benchmark_human_gm as bench


class ReplayReportTest(unittest.TestCase):
    def setUp(self):
        self.args = SimpleNamespace(rating=2500, opponent_rating=1800, increment_ms=1000,
                                    base_ms=60000, prediction_samples=2, prepare_ms=120)
        self.game = {"case": "sample", "fen": chess.STARTING_FEN, "maia_color": "white",
                     "preset_opening_plies": 2,
                     "history": "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 f3e5 d8e7".split()}

    def worker(self, responses):
        return SimpleNamespace(stdin=io.StringIO(),
                               stdout=io.StringIO("".join(json.dumps(r) + "\n" for r in responses)))

    def test_sample_real_post_opening_turns(self):
        turns = bench.observed_opponent_turns(self.game)
        self.assertEqual([i for i, _ in turns], [5, 3, 7])
        self.assertTrue(all(count > 1 for _, count in turns))

    def test_report_counts_and_separates_warm_order_and_hits(self):
        common = dict(preparation_ms=41, transition_ms=0.1, prepared_move="b5c6",
                      baseline_move="b5c6", baseline_decision_ms=8)
        worker = self.worker([
            dict(common, branch_count=2, prepared_hit=True, prepared_decision_ms=0.2),
            dict(common, branch_count=3, prepared_hit=False, prepared_decision_ms=8.1),
        ])
        report = bench.prediction_replay(self.args, worker, [self.game])
        self.assertEqual(report["attempts"], 2)
        self.assertEqual(report["nonforced_hit_fraction"], 0.5)
        self.assertEqual(report["hits"]["baseline_minus_prepared_ms"]["median"], 7.8)
        self.assertEqual(report["misses"]["same_move"], 1)
        req = [json.loads(line) for line in worker.stdin.getvalue().splitlines()]
        self.assertEqual([r["prepared_first"] for r in req], [True, False])
        self.assertEqual(req[0]["opponent_move"], "a7a6")
        self.assertEqual(req[0]["moves"], self.game["history"][:5])

    def test_worker_failure_is_not_counted_as_hit_or_miss(self):
        worker = self.worker([{"error": "benchmark timeout"}, {"error": "benchmark timeout"}])
        report = bench.prediction_replay(self.args, worker, [self.game])
        self.assertEqual(report["errors"], 2)
        self.assertIsNone(report["nonforced_hit_fraction"])
        self.assertEqual(report["misses"]["count"], 0)

    def test_recovery_attempt_uses_canonical_rust_fixture(self):
        canonical = {"challenge": "example", "fen": chess.STARTING_FEN, "featured_move": "e2e4"}
        worker = self.worker([[canonical], {"move": "a2a4", "decision_ms": 6}])
        results = bench.recovery_attempts(self.args, worker)
        self.assertEqual(results[0]["result"], "other_legal_move")
        req = [json.loads(line) for line in worker.stdin.getvalue().splitlines()]
        self.assertEqual(req[0], {"command": "recovery_fixtures"})
        self.assertEqual(req[1]["fen"], chess.STARTING_FEN)

    def test_percentiles_use_nearest_rank(self):
        self.assertEqual(bench.distribution(list(range(1, 21))), {"n": 20, "median": 10.5, "p95": 19})
        self.assertIsNone(bench.distribution([]))


if __name__ == "__main__":
    unittest.main()
