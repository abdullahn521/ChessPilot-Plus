//! Human GM move selection for a disclosed sparring session with authoritative
//! chess state. No screen observation, input dispatch or Stockfish dependency.

use crate::local_bullet::LocalPosition;
use chess::{Board, BoardStatus, ChessMove, Color, MoveGen, Piece};
use std::time::{Duration, Instant};

const MAX_CONTINUATIONS: usize = 3;
const DECISION_RESERVE: Duration = Duration::from_millis(8);
const MIN_EXTRA_INFERENCE: Duration = Duration::from_millis(12);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Ratings {
    pub(crate) own: u16,
    pub(crate) opponent: u16,
}

impl Ratings {
    fn swapped(self) -> Self {
        Self {
            own: self.opponent,
            opponent: self.own,
        }
    }
}

/// Scores are legal move probabilities and [win, draw, loss] probabilities
/// from the side-to-move perspective, not centipawns or guaranteed outcomes.
pub(crate) struct Prediction {
    pub(crate) policy: Vec<(ChessMove, f32)>,
    pub(crate) wdl: [f32; 3],
}

pub(crate) trait Predictor {
    /// The implementation should observe the deadline when possible. The
    /// scheduler also discards calls that complete after it. A synchronous
    /// backend that cannot be interrupted must run off the rendering thread.
    fn predict(
        &mut self,
        position: &LocalPosition,
        ratings: Ratings,
        deadline: Instant,
    ) -> Result<Prediction, String>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Choice {
    pub(crate) mv: ChessMove,
    pub(crate) in_check: bool,
    pub(crate) prepared: bool,
    /// Model assessment of the root position, not confidence in the chosen move.
    pub(crate) wdl: Option<[f32; 3]>,
}

#[derive(Clone)]
struct Prepared {
    position: LocalPosition,
    choice: Choice,
}

#[derive(Clone)]
pub(crate) struct Sparring {
    session: u64,
    position: LocalPosition,
    human_gm: Color,
    ratings: Ratings,
    prepared: Vec<Prepared>,
    stopped: bool,
    previous_boards: Vec<Board>,
    halfmoves: u32,
}

impl Sparring {
    /// Start with a trusted initial FEN and replayed move history. A new game,
    /// explicit restart or seek gets a fresh session ID and a new Sparring.
    pub(crate) fn start(
        session: u64,
        position: LocalPosition,
        human_gm: Color,
        ratings: Ratings,
    ) -> Self {
        let mut board = LocalPosition::from_fen(position.starting_fen())
            .expect("LocalPosition validates its starting FEN");
        let mut halfmoves = position
            .starting_fen()
            .split_ascii_whitespace()
            .nth(4)
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let mut previous_boards = vec![*board.board()];
        for &mv in position.history() {
            halfmoves = next_halfmoves(board.board(), halfmoves, mv);
            assert!(
                board.play(mv),
                "LocalPosition must contain only legal history"
            );
            previous_boards.push(*board.board());
        }
        Self {
            session,
            position,
            human_gm,
            ratings,
            prepared: Vec::new(),
            stopped: false,
            previous_boards,
            halfmoves,
        }
    }

    pub(crate) fn position(&self) -> &LocalPosition {
        &self.position
    }

    pub(crate) fn in_check(&self) -> bool {
        self.position.board().checkers().popcnt() != 0
    }

    pub(crate) fn stop(&mut self) {
        self.stopped = true;
        self.prepared.clear();
    }

    /// Apply only a real, validated one-ply transition, independent of what
    /// the engine prepared. A mismatch invalidates all predictions.
    pub(crate) fn observe(&mut self, session: u64, actual: &LocalPosition) -> bool {
        if self.stopped || session != self.session || self.terminal() {
            self.prepared.clear();
            return false;
        }
        if self.position == *actual {
            return true;
        }
        let Some(&mv) = actual.history().last() else {
            self.prepared.clear();
            return false;
        };
        let mut expected = self.position.clone();
        if !expected.play(mv) || expected != *actual {
            self.prepared.clear();
            return false;
        }
        self.halfmoves = next_halfmoves(self.position.board(), self.halfmoves, mv);
        self.position = expected;
        self.previous_boards.push(*actual.board());
        self.prepared
            .retain(|branch| branch.position == self.position);
        true
    }

    /// Choose for a validated current position. The game coordinator must
    /// still enforce its live clock and authoritative state before commit.
    pub(crate) fn choose(
        &mut self,
        session: u64,
        actual: &LocalPosition,
        remaining: Duration,
        increment: Duration,
        model: &mut (impl Predictor + ?Sized),
    ) -> Result<Option<Choice>, String> {
        if !self.current(session, actual)
            || self.terminal()
            || self.position.board().side_to_move() != self.human_gm
        {
            return Ok(None);
        }
        let allowance = remaining.saturating_sub(DECISION_RESERVE);
        if allowance.is_zero() {
            if remaining.is_zero() {
                return Ok(None);
            }
            // A forced move needs no inference. Only the coordinator can
            // decide whether there is enough live clock left to commit it.
            let mut moves = MoveGen::new_legal(self.position.board());
            return Ok((moves.len() == 1).then(|| Choice {
                mv: moves.next().expect("one legal move"),
                in_check: self.in_check(),
                prepared: false,
                wdl: None,
            }));
        }
        if let Some(branch) = self.prepared.iter().find(|branch| {
            branch.position == self.position && self.position.is_legal(branch.choice.mv)
        }) {
            return Ok(Some(Choice {
                prepared: true,
                ..branch.choice
            }));
        }
        let effort = remaining / 28 + increment.min(Duration::from_secs(1)) / 3;
        let budget =
            allowance.min(effort.clamp(Duration::from_millis(20), Duration::from_millis(240)));
        select(
            &self.position,
            self.ratings,
            Instant::now() + budget,
            model,
            true,
        )
    }

    /// Prepare up to three likely replies while the opponent is to move.
    /// Budget is background time chosen by the sparring coordinator; callers
    /// should invalidate this work as soon as the authoritative turn changes.
    pub(crate) fn prepare(
        &mut self,
        session: u64,
        actual: &LocalPosition,
        budget: Duration,
        model: &mut (impl Predictor + ?Sized),
    ) -> Result<usize, String> {
        self.prepared.clear();
        if !self.current(session, actual)
            || self.terminal()
            || self.position.board().side_to_move() == self.human_gm
            || budget < MIN_EXTRA_INFERENCE
        {
            return Ok(0);
        }
        let deadline = Instant::now() + budget.min(Duration::from_millis(450));
        let moves = MoveGen::new_legal(self.position.board()).collect::<Vec<_>>();
        let branches = if moves.len() == 1 {
            vec![(moves[0], 1.0)]
        } else {
            let before = Instant::now();
            let prediction = model.predict(&self.position, self.ratings.swapped(), deadline)?;
            if Instant::now() >= deadline {
                return Ok(0);
            }
            let mut legal = legal_policy(prediction, &moves)?;
            // Use measured first-pass cost to avoid starting speculative work
            // that probably will not fit.
            let estimated = before.elapsed().max(MIN_EXTRA_INFERENCE);
            let room = deadline
                .saturating_duration_since(Instant::now())
                .as_nanos();
            let capacity = (room / estimated.as_nanos()).min(MAX_CONTINUATIONS as u128) as usize;
            legal.truncate(capacity);
            legal
        };
        for (mv, _) in branches.into_iter().take(MAX_CONTINUATIONS) {
            if Instant::now() >= deadline {
                break;
            }
            let mut next = self.position.clone();
            if next.play(mv) && !self.hypothetical_terminal(&next, mv) {
                if let Some(choice) = select(&next, self.ratings, deadline, model, false)? {
                    self.prepared.push(Prepared {
                        position: next,
                        choice,
                    });
                }
            }
        }
        Ok(self.prepared.len())
    }

    fn current(&mut self, session: u64, actual: &LocalPosition) -> bool {
        let valid = !self.stopped && session == self.session && self.position == *actual;
        if !valid {
            self.prepared.clear();
        }
        valid
    }

    pub(crate) fn terminal(&self) -> bool {
        self.position.board().status() != BoardStatus::Ongoing
            || self.halfmoves >= 100
            || self
                .previous_boards
                .iter()
                .filter(|b| *b == self.position.board())
                .take(3)
                .count()
                >= 3
            || insufficient(self.position.board())
    }

    fn hypothetical_terminal(&self, next: &LocalPosition, mv: ChessMove) -> bool {
        next.board().status() != BoardStatus::Ongoing
            || next_halfmoves(self.position.board(), self.halfmoves, mv) >= 100
            || self
                .previous_boards
                .iter()
                .filter(|b| *b == next.board())
                .take(2)
                .count()
                >= 2
            || insufficient(next.board())
    }
}

fn next_halfmoves(board: &Board, count: u32, mv: ChessMove) -> u32 {
    if board.piece_on(mv.get_source()) == Some(Piece::Pawn)
        || board.piece_on(mv.get_dest()).is_some()
    {
        0
    } else {
        count.saturating_add(1)
    }
}

fn insufficient(board: &Board) -> bool {
    if [Piece::Pawn, Piece::Rook, Piece::Queen]
        .iter()
        .any(|piece| board.pieces(*piece).popcnt() != 0)
    {
        return false;
    }
    if board.combined().popcnt() <= 3 {
        return true;
    }
    if board.pieces(Piece::Knight).popcnt() != 0 {
        return false;
    }
    let mut colours = 0_u8;
    for square in *board.pieces(Piece::Bishop) {
        colours |= 1 << ((square.get_rank().to_index() + square.get_file().to_index()) % 2);
    }
    colours.count_ones() <= 1
}

fn select(
    position: &LocalPosition,
    ratings: Ratings,
    deadline: Instant,
    model: &mut (impl Predictor + ?Sized),
    deepen: bool,
) -> Result<Option<Choice>, String> {
    let in_check = position.board().checkers().popcnt() != 0;
    let moves = MoveGen::new_legal(position.board()).collect::<Vec<_>>();
    let choice = |mv, wdl| Choice {
        mv,
        in_check,
        prepared: false,
        wdl,
    };
    if Instant::now() >= deadline || moves.is_empty() {
        return Ok(None);
    }
    if moves.len() == 1 {
        return Ok(Some(choice(moves[0], None)));
    }
    let started = Instant::now();
    let prediction = model.predict(position, ratings, deadline)?;
    let cost = started.elapsed().max(MIN_EXTRA_INFERENCE);
    if Instant::now() >= deadline {
        return Ok(None);
    }
    let wdl = normalise_wdl(prediction.wdl).ok_or("Maia returned invalid outcome probabilities")?;
    let legal = legal_policy(prediction, &moves)?;
    let baseline = legal[0].0;
    // A calibrated classifier predicts human moves; the value head helps
    // prioritize practical counterplay within its plausible choices. Don't
    // compare enriched candidates against an unscored candidate.
    let shortlist = &legal[..legal.len().min(if in_check { 2 } else { 3 })];
    if !deepen
        || shortlist.len() < 2
        || deadline.saturating_duration_since(Instant::now()) < cost * shortlist.len() as u32
    {
        return Ok(Some(choice(baseline, Some(wdl))));
    }
    let mut best = (f32::NEG_INFINITY, baseline);
    for &(mv, policy) in shortlist {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        let mut after = position.clone();
        if !after.play(mv) {
            return Err("Maia candidate failed legal replay".into());
        }
        let utility = match after.board().status() {
            BoardStatus::Checkmate => 1.0,
            BoardStatus::Stalemate => 0.5,
            BoardStatus::Ongoing if insufficient(after.board()) => 0.5,
            BoardStatus::Ongoing => {
                let reply = match model.predict(&after, ratings.swapped(), deadline) {
                    Ok(reply) => reply,
                    Err(_) if Instant::now() < deadline => {
                        return Ok(Some(choice(baseline, Some(wdl))))
                    }
                    Err(_) => return Ok(None),
                };
                if Instant::now() >= deadline {
                    return Ok(None);
                }
                let Some([_win, draw, loss]) = normalise_wdl(reply.wdl) else {
                    return Ok(Some(choice(baseline, Some(wdl))));
                };
                loss + draw / 2.0
            }
        };
        let weight = if in_check || wdl[2] > 0.55 { 1.75 } else { 1.0 };
        let score = policy.max(1e-8).ln() + weight * utility;
        if score > best.0 {
            best = (score, mv);
        }
    }
    Ok(Some(choice(best.1, Some(wdl))))
}

fn legal_policy(
    prediction: Prediction,
    legal: &[ChessMove],
) -> Result<Vec<(ChessMove, f32)>, String> {
    let mut filtered = Vec::<(ChessMove, f32)>::new();
    for (mv, score) in prediction.policy {
        if score.is_finite() && score > 0.0 && score <= 1.0 && legal.contains(&mv) {
            if let Some(existing) = filtered.iter_mut().find(|entry| entry.0 == mv) {
                existing.1 = existing.1.max(score);
            } else {
                filtered.push((mv, score));
            }
        }
    }
    filtered.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| a.0.to_string().cmp(&b.0.to_string()))
    });
    if filtered.is_empty() {
        return Err("Maia returned no legal move with a valid probability".into());
    }
    Ok(filtered)
}

fn normalise_wdl(wdl: [f32; 3]) -> Option<[f32; 3]> {
    let sum: f32 = wdl.iter().sum();
    if wdl.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)) && sum > 0.0 {
        Some(wdl.map(|v| v / sum))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATING: Ratings = Ratings {
        own: 2500,
        opponent: 1800,
    };
    const CLOCK: Duration = Duration::from_secs(30);

    #[derive(Default)]
    struct Model {
        calls: Vec<(LocalPosition, Ratings)>,
    }

    impl Predictor for Model {
        fn predict(
            &mut self,
            position: &LocalPosition,
            ratings: Ratings,
            _: Instant,
        ) -> Result<Prediction, String> {
            self.calls.push((position.clone(), ratings));
            let mut legal = MoveGen::new_legal(position.board()).collect::<Vec<_>>();
            let preferred = match position
                .history()
                .last()
                .map(ToString::to_string)
                .as_deref()
            {
                None if position.board().side_to_move() == Color::White => "e2e4",
                Some("e2e4") => "e7e5",
                Some("e7e5") => "g1f3",
                _ => "",
            };
            legal.sort_by_key(|mv| mv.to_string() != preferred);
            let mut policy = legal
                .into_iter()
                .enumerate()
                .map(|(index, mv)| (mv, if index == 0 { 0.8 } else { 0.05 }))
                .collect::<Vec<_>>();
            // Even a higher-scored illegal output cannot get chosen.
            policy.push(("a1a8".parse().unwrap(), 0.99));
            Ok(Prediction {
                policy,
                wdl: [0.3, 0.4, 0.3],
            })
        }
    }

    fn initial() -> LocalPosition {
        LocalPosition::from_fen(crate::recognition::INITIAL).unwrap()
    }

    fn after(mut p: LocalPosition, moves: &[&str]) -> LocalPosition {
        for mv in moves {
            assert!(p.play(mv.parse().unwrap()), "{mv}");
        }
        p
    }

    #[test]
    fn preparation_only_hits_exact_observed_legal_transition() {
        let mut model = Model::default();
        let position = after(initial(), &["e2e4"]);
        let mut game = Sparring::start(4, position.clone(), Color::White, RATING);
        assert!(game.prepare(4, &position, CLOCK, &mut model).unwrap() >= 1);
        assert_eq!(model.calls[0], (position.clone(), RATING.swapped()));
        let actual = after(position, &["e7e5"]);
        assert!(game.observe(4, &actual));
        let count = model.calls.len();
        let hit = game
            .choose(4, &actual, CLOCK, Duration::ZERO, &mut model)
            .unwrap()
            .unwrap();
        assert!(hit.prepared);
        assert_eq!(hit.mv.to_string(), "g1f3");
        assert_eq!(model.calls.len(), count);
        assert!(actual.is_legal(hit.mv));
    }

    #[test]
    fn transposed_history_cannot_consume_a_prepared_reply() {
        let mut model = Model::default();
        let origin = initial();
        let start = after(origin.clone(), &["g1f3", "b8c6", "b1c3"]);
        let actual = after(start.clone(), &["g8f6"]);
        let transposed = after(origin, &["b1c3", "b8c6", "g1f3", "g8f6"]);
        assert_eq!(actual.board(), transposed.board());
        assert_ne!(actual, transposed);
        let mut game = Sparring::start(8, start.clone(), Color::White, RATING);
        game.prepare(8, &start, CLOCK, &mut model).unwrap();
        assert!(!game.observe(8, &transposed));
        assert!(game.prepared.is_empty());
        assert!(game.observe(8, &actual));
        assert!(game
            .choose(8, &actual, CLOCK, Duration::ZERO, &mut model)
            .unwrap()
            .is_some_and(|choice| !choice.prepared));
    }

    #[test]
    fn game_id_stop_and_clock_are_validated_before_search() {
        let mut model = Model::default();
        let p = initial();
        let mut game = Sparring::start(7, p.clone(), Color::White, RATING);
        for (id, remaining) in [(8, CLOCK), (7, Duration::ZERO)] {
            assert!(game
                .choose(id, &p, remaining, Duration::ZERO, &mut model)
                .unwrap()
                .is_none());
        }
        game.stop();
        assert!(game
            .choose(7, &p, CLOCK, Duration::ZERO, &mut model)
            .unwrap()
            .is_none());
        assert!(model.calls.is_empty());
    }

    #[test]
    fn check_is_reported_and_forced_legal_defence_needs_no_inference() {
        // Ka8 in rook check. The knight on d7 defends the checking rook;
        // the only legal defence is to capture the knight on a7.
        let p = LocalPosition::from_fen("kR6/N2N4/8/8/8/8/8/7K b - - 0 1").unwrap();
        assert_eq!(MoveGen::new_legal(p.board()).len(), 1);
        let mut model = Model::default();
        let mut game = Sparring::start(1, p.clone(), Color::Black, RATING);
        let choice = game
            .choose(1, &p, CLOCK, Duration::ZERO, &mut model)
            .unwrap()
            .unwrap();
        assert!(choice.in_check);
        assert!(p.is_legal(choice.mv));
        assert!(model.calls.is_empty());
    }

    #[test]
    fn terminal_rules_dont_request_an_engine_move() {
        let mut model = Model::default();
        for fen in [
            "7k/6Q1/6K1/8/8/8/8/8 b - - 0 1",
            "7k/8/6K1/8/8/8/8/8 b - - 0 1",
            "7k/8/6K1/8/8/8/1R6/8 b - - 100 150",
        ] {
            let p = LocalPosition::from_fen(fen).unwrap();
            let mut game = Sparring::start(1, p.clone(), Color::Black, RATING);
            assert!(game
                .choose(1, &p, CLOCK, Duration::ZERO, &mut model)
                .unwrap()
                .is_none());
        }
        let p = after(initial(), &["g1f3", "g8f6", "f3g1", "f6g8"].repeat(2));
        let mut game = Sparring::start(1, p.clone(), Color::White, RATING);
        assert!(game
            .choose(1, &p, CLOCK, Duration::ZERO, &mut model)
            .unwrap()
            .is_none());
        assert!(model.calls.is_empty());
    }

    #[test]
    fn practical_counterplay_uses_opponent_side_wdl_not_a_scripted_blunder() {
        struct Losing;
        impl Predictor for Losing {
            fn predict(
                &mut self,
                p: &LocalPosition,
                rating: Ratings,
                _: Instant,
            ) -> Result<Prediction, String> {
                let first: ChessMove = "e2e4".parse().unwrap();
                let counterplay: ChessMove = "d2d4".parse().unwrap();
                if p.history().is_empty() {
                    assert_eq!(rating, RATING);
                    Ok(Prediction {
                        policy: vec![(first, 0.56), (counterplay, 0.44)],
                        wdl: [0.1, 0.1, 0.8],
                    })
                } else {
                    assert_eq!(rating, RATING.swapped());
                    Ok(Prediction {
                        policy: vec![],
                        wdl: if p.history() == [first] {
                            [0.92, 0.06, 0.02]
                        } else {
                            [0.32, 0.30, 0.38]
                        },
                    })
                }
            }
        }
        let p = initial();
        let mut game = Sparring::start(21, p.clone(), Color::White, RATING);
        let result = game
            .choose(21, &p, CLOCK, Duration::ZERO, &mut Losing)
            .unwrap()
            .unwrap();
        assert_eq!(result.mv.to_string(), "d2d4");
        assert!(!result.prepared);
    }
}
