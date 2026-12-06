//! Experimental helpers for the built-in practice board, not screen recognition or external input.
use chess::{Board, ChessMove, MoveGen};
use std::{collections::VecDeque, str::FromStr, time::Duration};

const MAX_CACHE: usize = 128;
const MAX_PLIES: usize = 4_096;

/// A position proven by replay on the built-in board, including repetition history.
/// Keep the starting FEN's counters, rights and en-passant field in the cache identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalPosition {
    starting_fen: String,
    history: Vec<ChessMove>,
    board: Board,
}

impl LocalPosition {
    pub fn from_fen(fen: &str) -> Option<Self> {
        let mut fields = fen.split_ascii_whitespace();
        let placement = fields.next()?;
        let ranks = placement.split('/');
        if ranks.clone().count() != 8
            || !ranks.into_iter().all(|rank| {
                rank.bytes().try_fold(0_u8, |squares, byte| {
                    let width = match byte {
                        b'p' | b'P' | b'n' | b'N' | b'b' | b'B' | b'r' | b'R' | b'q' | b'Q'
                        | b'k' | b'K' => 1,
                        b'1'..=b'8' => byte - b'0',
                        _ => return None,
                    };
                    squares.checked_add(width).filter(|total| *total <= 8)
                }) == Some(8)
            })
            || !matches!(fields.next()?, "w" | "b")
        {
            return None;
        }
        let rights = fields.next()?;
        if rights != "-"
            && (rights.len() > 4
                || !rights.bytes().all(|piece| b"KQkq".contains(&piece))
                || rights
                    .bytes()
                    .any(|piece| rights.bytes().filter(|c| *c == piece).count() != 1))
        {
            return None;
        }
        if !matches!(fields.next()?.as_bytes(), b"-" | [b'a'..=b'h', b'3' | b'6']) {
            return None;
        }
        fields.next()?.parse::<u32>().ok()?;
        if fields.next()?.parse::<u32>().ok()? == 0 || fields.next().is_some() {
            return None;
        }
        let starting_fen = fen.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        let board = Board::from_str(&starting_fen).ok()?;
        Some(Self {
            starting_fen,
            history: Vec::new(),
            board,
        })
    }

    pub fn play(&mut self, candidate: ChessMove) -> bool {
        if self.history.len() >= MAX_PLIES || !self.is_legal(candidate) {
            return false;
        }
        self.board = self.board.make_move_new(candidate);
        self.history.push(candidate);
        true
    }

    pub fn is_legal(&self, candidate: ChessMove) -> bool {
        MoveGen::new_legal(&self.board).any(|legal| legal == candidate)
    }

    pub fn starting_fen(&self) -> &str {
        &self.starting_fen
    }

    pub(crate) fn board(&self) -> &Board {
        &self.board
    }

    pub fn history(&self) -> &[ChessMove] {
        &self.history
    }
}

/// Heuristic initial budget, not calibrated on a device. The caller must pass the
/// live remaining clock before dispatch and still enforce the hard deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClockBudget {
    pub search: Duration,
    pub reserve: Duration,
}

impl ClockBudget {
    pub fn calculate(remaining: Duration, increment: Duration, overhead: Duration) -> Self {
        // EngineService's existing soft stop uses a 12 ms transport reserve.
        let reserve = overhead.max(Duration::from_millis(13));
        let available = remaining.saturating_sub(reserve);
        let desired = remaining / 30 + increment.min(Duration::from_secs(1)) / 2;
        Self {
            search: desired
                .max(Duration::from_millis(20))
                .min(Duration::from_millis(250))
                .min(available),
            reserve,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SearchTicket {
    generation: u64,
    revision: u64,
}

#[derive(Default)]
pub struct LocalBullet {
    generation: u64,
    revision: u64,
    current: Option<LocalPosition>,
    cache: VecDeque<(LocalPosition, ChessMove)>,
}

impl LocalBullet {
    pub fn start(&mut self, position: LocalPosition) {
        self.stop();
        self.current = Some(position);
    }

    pub fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.revision = 0;
        self.current = None;
        self.cache.clear();
    }

    /// Apply to this helper only after the authoritative practice board commits.
    pub fn advance(&mut self, mv: ChessMove) -> bool {
        if !self
            .current
            .as_mut()
            .is_some_and(|position| position.play(mv))
        {
            return false;
        }
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn position(&self) -> Option<&LocalPosition> {
        self.current.as_ref()
    }

    pub fn ticket(&self) -> Option<SearchTicket> {
        self.current.as_ref().map(|_| SearchTicket {
            generation: self.generation,
            revision: self.revision,
        })
    }

    /// Capture exact history on dispatch; call this only on the session owner after
    /// a live, local analysis result returns. A late result changes nothing.
    pub fn accept(&mut self, ticket: SearchTicket, mv: ChessMove) -> bool {
        if self.ticket() != Some(ticket) {
            return false;
        }
        let Some(position) = self.current.as_ref() else {
            return false;
        };
        if !position.is_legal(mv) {
            return false;
        }
        if let Some(index) = self.cache.iter().position(|(pos, _)| pos == position) {
            self.cache.remove(index);
        }
        if self.cache.len() >= MAX_CACHE {
            self.cache.pop_front();
        }
        self.cache.push_back((position.clone(), mv));
        true
    }

    /// A predictive result is associated with one legal opponent reply and the
    /// resulting exact position; prediction does not itself update the board.
    pub fn accept_prediction(
        &mut self,
        ticket: SearchTicket,
        opponent: ChessMove,
        response: ChessMove,
    ) -> bool {
        if self.ticket() != Some(ticket) {
            return false;
        }
        let Some(mut position) = self.current.clone() else {
            return false;
        };
        if !position.play(opponent) || !position.is_legal(response) {
            return false;
        }
        if let Some(index) = self.cache.iter().position(|(pos, _)| pos == &position) {
            self.cache.remove(index);
        }
        if self.cache.len() >= MAX_CACHE {
            self.cache.pop_front();
        }
        self.cache.push_back((position, response));
        true
    }

    /// Use the existing serialized engine owner. Never commits a move here;
    /// the caller must verify its local session is still current before advancing.
    pub fn select(
        &mut self,
        engine: &mut crate::engine::EngineService,
        budget: ClockBudget,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> std::io::Result<Option<(ChessMove, bool)>> {
        use std::sync::atomic::Ordering;
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        if let Some(mv) = self.cached_move() {
            return Ok(Some((mv, true)));
        }
        let Some(ticket) = self.ticket() else {
            return Ok(None);
        };
        if budget.search.is_zero() {
            return Ok(None);
        }
        let result = engine.search_local(
            self.current.as_ref().expect("ticket has a position"),
            budget.search,
            cancelled,
        )?;
        let Some(mv) = result
            .best_move
            .and_then(|best| best.parse::<ChessMove>().ok())
        else {
            return Ok(None);
        };
        if cancelled.load(Ordering::Acquire) || !self.accept(ticket, mv) {
            return Ok(None);
        }
        Ok(Some((mv, false)))
    }

    /// Prepare up to three caller-ranked replies on the one local engine.
    /// Each branch inherits the full move history and never touches the live board.
    /// Use only idle time: the caller cancels this on a real move or session stop.
    pub fn prepare(
        &mut self,
        engine: &mut crate::engine::EngineService,
        candidates: &[ChessMove],
        maximum: Duration,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> std::io::Result<usize> {
        use std::sync::atomic::Ordering;
        let Some(ticket) = self.ticket() else {
            return Ok(0);
        };
        let root = self
            .current
            .as_ref()
            .expect("ticket has a position")
            .clone();
        let mut chosen = Vec::with_capacity(3);
        for &reply in candidates.iter().take(24) {
            if root.is_legal(reply) && !chosen.contains(&reply) {
                chosen.push(reply);
                if chosen.len() == 3 {
                    break;
                }
            }
        }
        let deadline = std::time::Instant::now() + maximum.min(Duration::from_millis(180));
        let mut stored = 0;
        let count = chosen.len();
        for (i, reply) in chosen.into_iter().enumerate() {
            if cancelled.load(Ordering::Acquire) || self.ticket() != Some(ticket) {
                break;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let slice = (remaining / (count - i) as u32).min(Duration::from_millis(65));
            if slice < Duration::from_millis(16) {
                break;
            }
            let mut branch = root.clone();
            if !branch.play(reply) {
                continue;
            }
            let result = engine.search_local(&branch, slice, cancelled)?;
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            if let Some(mv) = result.best_move.and_then(|value| value.parse().ok()) {
                if self.accept_prediction(ticket, reply, mv) {
                    stored += 1;
                }
            }
        }
        Ok(stored)
    }

    pub fn cached_move(&self) -> Option<ChessMove> {
        let current = self.current.as_ref()?;
        let (_, mv) = self.cache.iter().rev().find(|(pos, _)| pos == current)?;
        current.is_legal(*mv).then_some(*mv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    fn mov(value: &str) -> ChessMove {
        value.parse().unwrap()
    }

    #[test]
    fn exact_prediction_and_late_result_rejection() {
        let mut b = LocalBullet::default();
        b.start(LocalPosition::from_fen(START).unwrap());
        let ticket = b.ticket().unwrap();
        assert!(!b.accept(ticket, mov("e2e5")));
        assert!(b.accept_prediction(ticket, mov("e2e4"), mov("e7e5")));
        assert!(b.accept_prediction(ticket, mov("d2d4"), mov("d7d5")));
        assert!(b.advance(mov("d2d4")));
        assert_eq!(b.cached_move(), Some(mov("d7d5")));
        assert!(!b.accept(ticket, mov("e7e5")));
        let stale = b.ticket().unwrap();
        b.stop();
        assert_eq!(b.cached_move(), None);
        b.start(LocalPosition::from_fen(START).unwrap());
        assert!(!b.accept(stale, mov("e2e4")));
        assert_eq!(b.cached_move(), None);
    }

    #[test]
    fn missed_prediction_never_commits() {
        let mut b = LocalBullet::default();
        b.start(LocalPosition::from_fen(START).unwrap());
        assert!(b.accept_prediction(b.ticket().unwrap(), mov("e2e4"), mov("e7e5")));
        assert!(b.advance(mov("d2d4")));
        assert_eq!(b.cached_move(), None);
    }

    #[test]
    fn history_and_fen_counters_remain_distinct() {
        let mut first = LocalPosition::from_fen(START).unwrap();
        let different = LocalPosition::from_fen(&START.replace("- 0 1", "- 4 3")).unwrap();
        for value in ["g1f3", "g8f6", "f3g1", "f6g8"] {
            assert!(first.play(mov(value)));
        }
        assert_eq!(first.board, different.board);
        assert_ne!(first, different);
        assert_eq!(first.history().len(), 4);
    }

    #[test]
    fn invalid_fen_fields_do_not_enter_the_session() {
        assert!(LocalPosition::from_fen(&START.replace("KQkq", "KQQ")).is_none());
        assert!(LocalPosition::from_fen(&START.replace("KQkq -", "KQkq x9")).is_none());
        assert!(LocalPosition::from_fen(&START.replace("/8/", "/9/")).is_none());
    }

    #[test]
    fn budget_caps_search_without_consuming_transaction_reserve() {
        assert_eq!(
            ClockBudget::calculate(Duration::from_millis(9), Duration::ZERO, Duration::ZERO).search,
            Duration::ZERO
        );
        assert_eq!(
            ClockBudget::calculate(
                Duration::from_millis(31),
                Duration::from_secs(1),
                Duration::from_millis(20)
            )
            .search,
            Duration::from_millis(11)
        );
        assert_eq!(
            ClockBudget::calculate(Duration::from_secs(60), Duration::ZERO, Duration::ZERO).search,
            Duration::from_millis(250)
        );
    }
}
