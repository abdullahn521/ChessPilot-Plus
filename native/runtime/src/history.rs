//! Confirmed positions only. SAN and PGN are reconstructed with legal move generation.
use chess::{Board, BoardStatus, ChessMove, Color, MoveGen, Piece};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    str::FromStr,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{engine::Analysis, recognition};

const LIMIT: usize = 50;
const MAX_PLIES: usize = 512;

#[derive(Default)]
pub struct History {
    current: Option<Game>,
    completed: VecDeque<Value>,
}

struct Game {
    started: u64,
    engine: Option<String>,
    profile: &'static str,
    initial: String,
    side: Option<String>,
    plies: Vec<Value>,
    complete: bool,
}

impl History {
    pub fn restore(&mut self, data: &Value) {
        self.completed = data
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .take(LIMIT)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
    }

    pub fn start(
        &mut self,
        fen: &str,
        profile: &'static str,
        engine: Option<String>,
        side: Option<String>,
    ) {
        if self.current.is_some() {
            return;
        }
        self.current = Some(Game {
            started: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            engine,
            profile,
            initial: fen.to_owned(),
            side,
            plies: vec![],
            complete: fen == recognition::INITIAL,
        });
    }

    pub fn observe(&mut self, from: &str, to: &str, analysis: Option<&Analysis>) {
        let Some(game) = &mut self.current else {
            return;
        };
        if recognition::placement(from) == recognition::placement(to) {
            return;
        }
        if game.plies.last().and_then(|entry| entry["fen"].as_str()) == Some(to) {
            return;
        }
        if game.plies.len() >= MAX_PLIES {
            game.complete = false;
            return;
        }
        let Some((uci, san, after)) = transition(from, to) else {
            game.complete = false;
            return;
        };
        if game
            .plies
            .last()
            .and_then(|entry| entry["fen"].as_str())
            .unwrap_or(&game.initial)
            != from
        {
            game.complete = false;
            return; // Keep a contiguous legal PGN prefix when a move is missing.
        }
        game.plies.push(json!({
            "uci":uci, "san":san, "fen":after, "evaluation_cp":analysis.and_then(|a|match a.score {
                Some(crate::engine::Score::Centipawns(cp)) => Some(cp),
                _ => None,
            }), "depth":analysis.map(|a|a.depth),
            "search_ms":analysis.map(|a|a.metrics.elapsed_ms),
        }));
    }

    pub fn finish(&mut self, result: Option<&str>) {
        let Some(mut game) = self.current.take() else {
            return;
        };
        if game.plies.is_empty() {
            return;
        }
        let id = game.started.saturating_mul(1_000).max(
            self.completed
                .back()
                .and_then(|value| value["id"].as_u64())
                .unwrap_or(0)
                .saturating_add(1),
        );
        let last = game.plies.last().and_then(|entry| entry["fen"].as_str());
        let result = last
            .and_then(|fen| Board::from_str(fen).ok())
            .map_or("*", |board| {
                match (result, board.status(), board.side_to_move()) {
                    (Some("checkmate"), BoardStatus::Checkmate, Color::Black) => "1-0",
                    (Some("checkmate"), BoardStatus::Checkmate, Color::White) => "0-1",
                    (Some("stalemate"), BoardStatus::Stalemate, _) => "1/2-1/2",
                    _ => "*",
                }
            });
        if result == "*" {
            game.complete = false;
        }
        let pgn = pgn(&game.initial, &game.plies, result, game.complete);
        self.completed.push_back(
            json!({"id":id, "started":game.started, "engine":game.engine,
            "profile":game.profile, "side":game.side, "initial":game.initial, "plies":game.plies,
            "result":result, "complete":game.complete, "pgn":pgn}),
        );
        if self.completed.len() > LIMIT {
            self.completed.pop_front();
        }
    }

    pub fn list(&self) -> Value {
        json!(self.completed)
    }
    pub fn delete(&mut self, id: u64) {
        self.completed.retain(|entry| entry["id"] != id);
    }
    pub fn index(&self) -> Value {
        Value::Array(
            self.completed
                .iter()
                .rev()
                .map(|entry| {
                    json!({
                        "id":entry["id"],"started":entry["started"],"result":entry["result"],
                        "profile":entry["profile"],"complete":entry["complete"],
                        "length":entry["plies"].as_array().map_or(0, Vec::len),
                    })
                })
                .collect(),
        )
    }
    pub fn get(&self, id: u64) -> Option<Value> {
        self.completed
            .iter()
            .find(|entry| entry["id"] == id)
            .cloned()
    }
}

fn transition(from: &str, to: &str) -> Option<(String, String, String)> {
    let board = Board::from_str(from).ok()?;
    let mut found = None;
    for mv in MoveGen::new_legal(&board) {
        let next = board.make_move_new(mv);
        if recognition::placement(&next.to_string()) != recognition::placement(to) {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some((mv.to_string(), san(&board, mv, &next)?, to.to_owned()));
    }
    found
}

fn san(board: &Board, mv: ChessMove, next: &Board) -> Option<String> {
    let origin = mv.get_source();
    let destination = mv.get_dest();
    let piece = board.piece_on(origin)?;
    let from = origin.to_string().into_bytes();
    let to = destination.to_string().into_bytes();
    let mut value = String::new();
    if piece == Piece::King && from[0].abs_diff(to[0]) == 2 {
        value.push_str(if to[0] > from[0] { "O-O" } else { "O-O-O" });
    } else {
        let capture =
            board.piece_on(destination).is_some() || piece == Piece::Pawn && from[0] != to[0];
        if piece != Piece::Pawn {
            value.push(piece.to_string(chess::Color::White).chars().next()?);
            let alternatives: Vec<_> = MoveGen::new_legal(board)
                .filter(|other| {
                    *other != mv
                        && other.get_dest() == destination
                        && board.piece_on(other.get_source()) == Some(piece)
                })
                .collect();
            if !alternatives.is_empty() {
                let file_conflict = alternatives
                    .iter()
                    .any(|other| other.get_source().get_file() == origin.get_file());
                let rank_conflict = alternatives
                    .iter()
                    .any(|other| other.get_source().get_rank() == origin.get_rank());
                if !file_conflict || rank_conflict {
                    value.push(char::from(from[0]));
                }
                if file_conflict {
                    value.push(char::from(from[1]));
                }
            }
        } else if capture {
            value.push(char::from(from[0]));
        }
        if capture {
            value.push('x');
        }
        value.push_str(&destination.to_string());
        if let Some(promotion) = mv.get_promotion() {
            value.push('=');
            value.push(promotion.to_string(chess::Color::White).chars().next()?);
        }
    }
    if next.status() == BoardStatus::Checkmate {
        value.push('#');
    } else if *next.checkers() != chess::EMPTY {
        value.push('+');
    }
    Some(value)
}

fn pgn(initial: &str, plies: &[Value], result: &str, complete: bool) -> String {
    let mut text = format!("[Event \"PlyNova\"]\n[Site \"Local\"]\n[Date \"????.??.??\"]\n[Round \"-\"]\n[White \"?\"]\n[Black \"?\"]\n[Result \"{result}\"]\n");
    if initial != recognition::INITIAL {
        text.push_str(&format!("[SetUp \"1\"]\n[FEN \"{initial}\"]\n"));
    }
    text.push('\n');
    let mut fields = initial.split_ascii_whitespace();
    let black = fields.nth(1) == Some("b");
    let first = fields
        .nth(3)
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(1);
    for (index, ply) in plies.iter().enumerate() {
        let half = index + usize::from(black);
        if half % 2 == 0 {
            text.push_str(&format!("{}. ", first + half as u32 / 2));
        } else if index == 0 {
            text.push_str(&format!("{first}... "));
        }
        text.push_str(ply["san"].as_str().unwrap_or_default());
        text.push(' ');
    }
    if !complete {
        text.push_str("{Incomplete history} ");
    }
    text.push_str(result);
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_transition_and_partial_export() {
        let start = recognition::INITIAL;
        let end = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        let (uci, san, _) = transition(start, end).unwrap();
        assert_eq!((uci.as_str(), san.as_str()), ("e2e4", "e4"));
        let mut history = History::default();
        history.start(start, "blitz", None, None);
        history.observe(start, end, None);
        history.finish(None);
        assert!(history.list()[0]["pgn"]
            .as_str()
            .unwrap()
            .contains("1. e4 {Incomplete history} *"));
    }
}
