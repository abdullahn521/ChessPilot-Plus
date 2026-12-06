//! Isolated built-in board: the actual legal move, not a screenshot, wakes the UCI owner.
use crate::local_bullet::{ClockBudget, LocalPosition};
use chess::{BoardStatus, ChessMove, Color, MoveGen};
use serde_json::{json, Value};
use std::{
    sync::{atomic::AtomicU64, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Practice {
    pub(crate) game: Mutex<Option<Game>>,
    pub(crate) moved: Condvar,
    pub(crate) serial: AtomicU64,
}

impl Practice {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Option<Game>> {
        self.game.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn stop(&self) {
        if let Some(game) = self.lock().as_mut() {
            game.end("Stopped");
        }
        self.moved.notify_all();
    }

    pub(crate) fn status(&self) -> Value {
        self.lock().as_mut().map_or(Value::Null, |game| {
            game.check_clock();
            game.snapshot()
        })
    }
}

pub(crate) struct Game {
    pub(crate) position: LocalPosition,
    pub(crate) id: u64,
    pub(crate) human: Color,
    pub(crate) turn_started: Instant,
    pub(crate) result: Option<&'static str>,
    clocks: [Duration; 2],
    increment: Duration,
    halfmoves: u16,
    boards: Vec<chess::Board>,
    pub(crate) reply: Option<Value>,
}

fn color_index(color: Color) -> usize {
    usize::from(color == Color::Black)
}

impl Game {
    pub(crate) fn new(id: u64, human: Color, base: u64, increment: u64) -> Self {
        let position = LocalPosition::from_fen(crate::recognition::INITIAL).expect("initial FEN");
        Self {
            boards: vec![*position.board()],
            position,
            human,
            id,
            turn_started: Instant::now(),
            result: None,
            clocks: [Duration::from_secs(base); 2],
            increment: Duration::from_secs(increment),
            halfmoves: 0,
            reply: None,
        }
    }

    pub(crate) fn side(&self) -> Color {
        self.position.board().side_to_move()
    }

    pub(crate) fn remaining(&self) -> Duration {
        self.clocks[color_index(self.side())].saturating_sub(self.turn_started.elapsed())
    }

    pub(crate) fn budget(&self) -> ClockBudget {
        ClockBudget::calculate(self.remaining(), self.increment, Duration::from_millis(13))
    }

    pub(crate) fn check_clock(&mut self) {
        if self.result.is_none() && self.remaining().is_zero() {
            self.end(if self.side() == Color::White {
                "Black wins on time"
            } else {
                "White wins on time"
            });
        }
    }

    pub(crate) fn end(&mut self, reason: &'static str) {
        if self.result.is_none() {
            self.clocks[color_index(self.side())] = self.remaining();
            self.result = Some(reason);
        }
    }

    pub(crate) fn apply(&mut self, mv: ChessMove, now: Instant) -> bool {
        let side = self.side();
        let index = color_index(side);
        if self.result.is_some() {
            return false;
        }
        let clock =
            self.clocks[index].saturating_sub(now.saturating_duration_since(self.turn_started));
        if clock.is_zero() {
            self.check_clock();
            return false;
        }

        let board = self.position.board();
        let reset = board.piece_on(mv.get_source()) == Some(chess::Piece::Pawn)
            || board.piece_on(mv.get_dest()).is_some();
        if !self.position.play(mv) {
            return false;
        }
        self.clocks[index] = clock + self.increment;
        self.turn_started = now;
        self.halfmoves = if reset { 0 } else { self.halfmoves + 1 };
        let board = *self.position.board();
        self.boards.push(board);
        match board.status() {
            BoardStatus::Checkmate => self.end(if side == Color::White {
                "White wins by checkmate"
            } else {
                "Black wins by checkmate"
            }),
            BoardStatus::Stalemate => self.end("Draw by stalemate"),
            BoardStatus::Ongoing => {
                if self
                    .boards
                    .iter()
                    .filter(|prior| **prior == board)
                    .take(3)
                    .count()
                    == 3
                {
                    self.end("Draw by threefold repetition (local rule)");
                } else if self.halfmoves >= 100 {
                    self.end("Draw by fifty-move rule (local rule)");
                } else if insufficient_material(&board) {
                    self.end("Draw by insufficient material");
                }
            }
        }
        true
    }

    fn snapshot(&self) -> Value {
        let mut clocks = self.clocks;
        if self.result.is_none() {
            clocks[color_index(self.side())] = self.remaining();
        }
        let board = self.position.board();
        let fen = board.to_string();
        let legal: Vec<String> = if self.result.is_none() && self.side() == self.human {
            MoveGen::new_legal(board).map(|mv| mv.to_string()).collect()
        } else {
            Vec::new()
        };
        json!({
            "id":self.id,
            "placement":fen.split_ascii_whitespace().next(),
            "human":if self.human == Color::White {"w"} else {"b"},
            "turn":if self.side() == Color::White {"w"} else {"b"},
            "history":self.position.history().iter().map(ToString::to_string).collect::<Vec<_>>(),
            "legal":legal,
            "white_ms":clocks[0].as_millis(),
            "black_ms":clocks[1].as_millis(),
            "result":self.result,
            "reply":self.reply,
        })
    }
}

fn insufficient_material(board: &chess::Board) -> bool {
    use chess::Piece::*;
    let occupied = board.combined().popcnt();
    if occupied == 2 {
        return true;
    }
    if [Pawn, Rook, Queen]
        .iter()
        .any(|piece| board.pieces(*piece).popcnt() != 0)
    {
        return false;
    }
    if occupied == 3 {
        return true;
    }
    if board.pieces(Knight).popcnt() != 0 {
        return false;
    }
    // Any number of bishops on the same square colour cannot give mate.
    let mut colours = 0_u8;
    for square in *board.pieces(Bishop) {
        let parity = (square.get_rank().to_index() + square.get_file().to_index()) % 2;
        colours |= 1 << parity;
    }
    colours.count_ones() == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commit_changes_turn_and_preserves_history() {
        let mut game = Game::new(1, Color::White, 60, 1);
        assert!(!game.apply("e2e5".parse().unwrap(), Instant::now()));
        assert!(game.apply("e2e4".parse().unwrap(), Instant::now()));
        assert_eq!(game.side(), Color::Black);
        assert_eq!(game.snapshot()["history"][0], "e2e4");
        assert!(game.snapshot()["legal"].as_array().unwrap().is_empty());
        game.end("Stopped");
        assert!(!game.apply("e7e5".parse().unwrap(), Instant::now()));
    }

    #[test]
    fn repetition_ends_game_with_exact_move_history() {
        let mut game = Game::new(1, Color::White, 60, 0);
        for mv in ["g1f3", "g8f6", "f3g1", "f6g8"].repeat(2) {
            assert!(game.apply(mv.parse().unwrap(), Instant::now()));
        }
        assert_eq!(
            game.result,
            Some("Draw by threefold repetition (local rule)")
        );
        assert_eq!(game.position.history().len(), 8);
    }
}
