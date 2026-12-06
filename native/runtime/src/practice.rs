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

#[cfg(test)]
mod paired_qualification {
    use super::*;
    use crate::engine::{EngineService, SearchMode, Timeouts};
    use std::{fs::File, io::Write, process::Command, sync::atomic::AtomicBool};
    const OPENINGS: &[&str] = &[
        "e2e4 e7e5 g1f3 b8c6",
        "e2e4 e7e5 g1f3 g8f6",
        "e2e4 c7c5 g1f3 d7d6",
        "e2e4 c7c5 g1f3 b8c6",
        "e2e4 e7e6 d2d4 d7d5",
        "e2e4 c7c6 d2d4 d7d5",
        "e2e4 d7d5 e4d5 d8d5",
        "e2e4 d7d6 d2d4 g8f6",
        "e2e4 g8f6 e4e5 f6d5",
        "e2e4 g7g6 d2d4 f8g7",
        "e2e4 e7e5 f2f4 e5f4",
        "e2e4 e7e5 d2d4 e5d4",
        "d2d4 d7d5 c2c4 e7e6",
        "d2d4 d7d5 c2c4 c7c6",
        "d2d4 g8f6 c2c4 e7e6",
        "d2d4 g8f6 c2c4 g7g6",
        "d2d4 g8f6 c2c4 c7c5",
        "d2d4 f7f5 g2g3 g8f6",
        "d2d4 d7d5 c1f4 g8f6",
        "d2d4 d7d5 g1f3 g8f6",
        "c2c4 e7e5 b1c3 g8f6",
        "c2c4 c7c5 g1f3 g8f6",
        "c2c4 e7e6 b1c3 d7d5",
        "c2c4 g8f6 b1c3 e7e5",
        "g1f3 d7d5 g2g3 g8f6",
        "g1f3 g8f6 g2g3 g7g6",
        "g1f3 c7c5 c2c4 g8f6",
        "g1f3 d7d5 d2d4 g8f6",
        "b2b3 e7e5 c1b2 b8c6",
        "b2b3 d7d5 c1b2 g8f6",
        "b1c3 d7d5 d2d4 g8f6",
        "b1c3 e7e5 e2e4 g8f6",
        "g2g3 d7d5 f1g2 g8f6",
        "g2g3 e7e5 f1g2 d7d5",
        "f2f4 d7d5 g1f3 g8f6",
        "f2f4 e7e5 f4e5 d7d6",
        "e2e3 d7d5 d2d4 g8f6",
        "d2d3 d7d5 g1f3 g8f6",
        "c2c3 d7d5 d2d4 g8f6",
        "g1h3 d7d5 d2d4 g8f6",
    ];

    fn stat(values: &mut [u64]) -> Value {
        values.sort_unstable();
        if values.is_empty() {
            return Value::Null;
        }
        let n = values.len();
        let p = |pct: usize| values[(pct * n).div_ceil(100) - 1];
        json!({"n":n,"p50_us":p(50),"p95_us":p(95),"p99_us":p(99),"max_us":values[n-1]})
    }

    #[test]
    #[ignore = "Long offline benchmark; requires pinned dev Stockfish and configured clock/shard"]
    fn paired_bullet_extreme_strength() {
        let path = std::env::var("CHESSPILOT_STOCKFISH").unwrap();
        let shard: usize = std::env::var("BULLET_SHARD").unwrap().parse().unwrap();
        let clock = std::env::var("BULLET_CLOCK").unwrap();
        let (base, inc) = match clock.as_str() {
            "1+0" => (60, 0),
            "1+1" => (60, 1),
            "2+1" => (120, 1),
            _ => panic!("Unknown clock"),
        };
        let only: usize = std::env::var("BULLET_PAIRS")
            .ok()
            .map_or(10, |n| n.parse().unwrap());
        let ply_cap: usize = std::env::var("BULLET_PLY_CAP")
            .ok()
            .map_or(400, |n| n.parse().unwrap());
        let cancel = AtomicBool::new(false);
        let mut baseline =
            EngineService::new(Command::new(&path), vec![], Timeouts::default()).unwrap();
        let mut extreme =
            EngineService::new(Command::new(&path), vec![], Timeouts::default()).unwrap();
        for engine in [&mut baseline, &mut extreme] {
            engine.tune(1, 64, &cancel).unwrap();
            engine
                .get_best_move(2, crate::recognition::INITIAL, &cancel, |_, _| {})
                .unwrap();
        }
        baseline.mode = SearchMode::for_profile("bullet").unwrap();
        let path = std::env::var("BULLET_REPORT").unwrap();
        let mut report = File::create(path).unwrap();
        for (i, opening) in OPENINGS[shard * 10..shard * 10 + only].iter().enumerate() {
            for extreme_side in [Color::White, Color::Black] {
                baseline.clear_hash(&cancel).unwrap();
                extreme.clear_hash(&cancel).unwrap();
                let mut game = Game::new(i as u64, extreme_side, base, inc);
                for mv in opening.split_ascii_whitespace() {
                    assert!(
                        game.apply(mv.parse().unwrap(), Instant::now()),
                        "Bad book: {opening}"
                    );
                }
                game.clocks = [Duration::from_secs(base); 2];
                game.turn_started = Instant::now();
                let mut latency = [Vec::new(), Vec::new(), Vec::new()];
                let mut misses = [0, 0];
                for _ in 0..ply_cap {
                    let who = usize::from(game.side() == extreme_side);
                    let budget = game.budget().search;
                    let began = Instant::now();
                    let search = if who == 1 {
                        if budget.is_zero() {
                            game.end(if game.side() == Color::White {
                                "Black wins on time"
                            } else {
                                "White wins on time"
                            });
                            break;
                        }
                        extreme.practice_reply(&game.position, budget, &cancel)
                    } else {
                        let board = game.position.board();
                        let fen = board.to_string();
                        let field: Vec<_> = fen.split_ascii_whitespace().take(3).collect();
                        // The chess crate's Display uses the pawn square. Standard FEN
                        // and the legacy UCI validator require the passed-over square.
                        let ep = board.en_passant().map_or_else(
                            || "-".to_owned(),
                            |pawn| {
                                let rank = if board.side_to_move() == Color::White {
                                    chess::Rank::Sixth
                                } else {
                                    chess::Rank::Third
                                };
                                chess::Square::make_square(rank, pawn.get_file()).to_string()
                            },
                        );
                        let fen = format!(
                            "{} {} {} {}",
                            field.join(" "),
                            ep,
                            game.halfmoves,
                            1 + game.position.history().len() / 2
                        );
                        baseline
                            .get_best_move(15, &fen, &cancel, |_, _| {})
                            .map(|a| (a, false))
                    };
                    let (analysis, cache) = match search {
                        Ok(value) => value,
                        Err(error) => {
                            misses[who] += 1;
                            writeln!(report, "{}", json!({"tech_error":error.to_string(),"clock":clock,"shard":shard,"opening":opening,"extreme_side":format!("{extreme_side:?}"),"engine":who})).unwrap();
                            game.check_clock();
                            break;
                        }
                    };
                    let Some(mv) = analysis
                        .best_move
                        .and_then(|mv| mv.parse::<ChessMove>().ok())
                    else {
                        break;
                    };
                    let ok = game.apply(mv, Instant::now());
                    latency[if cache { 2 } else { who }].push(began.elapsed().as_micros() as u64);
                    if !ok || game.result.is_some() {
                        break;
                    }
                }
                let result = game.result.unwrap_or("Unfinished");
                let row = json!({"clock":clock,"shard":shard,"opening":opening,
                    "extreme_side":format!("{extreme_side:?}"),"result":result,"ply":game.position.history().len(),
                    "deadline_misses":misses,"baseline":stat(&mut latency[0]),"extreme_search":stat(&mut latency[1]),
                    "extreme_cache":stat(&mut latency[2]),
                });
                writeln!(report, "{row}").unwrap();
                report.flush().unwrap();
            }
        }
    }
}
