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
    ponder_hits: u32,
    ponder_misses: u32,
    cloud_results: u32,
    rule50_known: bool,
}

impl History {
    pub fn recent_moves(&self) -> Vec<Value> {
        let Some(game) = &self.current else {
            return vec![];
        };
        let start = game.plies.len().saturating_sub(3);
        game.plies[start..].iter().enumerate().map(|(index, ply)| {
            let before = if start + index == 0 { Some(game.initial.as_str()) }
                else { game.plies[start + index - 1]["fen"].as_str() };
            json!({"san": ply["san"], "uci": ply["uci"],
                "number":before.and_then(|fen|fen.split_ascii_whitespace().nth(5)).and_then(|n|n.parse::<u32>().ok()),
                "side":before.and_then(|fen|fen.split_ascii_whitespace().nth(1))})
        }).collect()
    }

    #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
    pub(crate) fn last_transition(&self, confirmed: &str) -> Option<(&str, &str)> {
        let game = self.current.as_ref()?;
        let ply = game.plies.last()?;
        if ply["fen"].as_str()? != confirmed { return None; }
        let before = if game.plies.len() > 1 {
            game.plies[game.plies.len()-2]["fen"].as_str()?
        } else { game.initial.as_str() };
        Some((before,ply["uci"].as_str()?))
    }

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
            ponder_hits: 0,
            ponder_misses: 0,
            cloud_results: 0,
            rule50_known: fen == recognition::INITIAL,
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
        let white_to_move = from.split_ascii_whitespace().nth(1) == Some("w");
        game.rule50_known |= after.split_ascii_whitespace().nth(4) == Some("0");
        game.plies.push(json!({
            "uci":uci, "san":san, "fen":after, "evaluation_cp":analysis.and_then(|a|match a.score {
                Some(crate::engine::Score::Centipawns(cp)) => Some(if white_to_move { cp } else { cp.saturating_neg() }),
                _ => None,
            }), "depth":analysis.map(|a|a.depth),
            "search_ms":analysis.map(|a|a.metrics.elapsed_ms),
            "tablebase_hits":analysis.and_then(|a|a.metrics.tablebase_hits),
            "rule50_known":game.rule50_known,
        }));
    }

    pub fn record_ponder(&mut self, hits: u32, misses: u32) {
        if let Some(game) = self.current.as_mut() {
            game.ponder_hits = game.ponder_hits.saturating_add(hits);
            game.ponder_misses = game.ponder_misses.saturating_add(misses);
        }
    }

    pub fn record_cloud_result(&mut self) {
        if let Some(game) = self.current.as_mut() {
            game.cloud_results = game.cloud_results.saturating_add(1);
        }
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
        let pgn = pgn(
            &game.initial,
            &game.plies,
            result,
            game.complete,
            game.started,
        );
        self.completed.push_back(
            json!({"id":id, "started":game.started, "engine":game.engine,
            "profile":game.profile, "side":game.side, "initial":game.initial, "plies":game.plies,
            "result":result, "complete":game.complete, "pgn":pgn,
            "evaluation_perspective":"white","ponder_hits":game.ponder_hits,
            "ponder_misses":game.ponder_misses,"cloud_results":game.cloud_results}),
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
    pub fn clear_saved(&mut self) {
        self.completed.clear();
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

    pub fn position(&self, id: u64, ply: usize) -> Option<(&str, bool)> {
        let game = self.completed.iter().find(|entry| entry["id"] == id)?;
        let entry = game.get("plies")?.get(ply)?;
        let known = entry["rule50_known"]
            .as_bool()
            .unwrap_or_else(|| game["initial"] == recognition::INITIAL);
        Some((entry["fen"].as_str()?, known))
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

fn pgn(initial: &str, plies: &[Value], result: &str, complete: bool, started: u64) -> String {
    let date = time::OffsetDateTime::from_unix_timestamp(started as i64)
        .map(|time| {
            format!(
                "{:04}.{:02}.{:02}",
                time.year(),
                u8::from(time.month()),
                time.day()
            )
        })
        .unwrap_or_else(|_| "????.??.??".into());
    let mut text = format!("[Event \"PlyNova\"]\n[Site \"Local\"]\n[Date \"{date}\"]\n[Round \"-\"]\n[White \"?\"]\n[Black \"?\"]\n[Result \"{result}\"]\n");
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

    #[test]
    fn saved_clock_requires_known_history_or_a_confirmed_zeroing_move() {
        let from = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 12";
        let after_king = "4k3/8/8/8/8/8/4P3/3K4 b - - 1 12";
        let after_reply = "3k4/8/8/8/8/8/4P3/3K4 w - - 2 13";
        let after_pawn = "3k4/8/8/8/8/4P3/8/3K4 b - - 0 13";
        let mut history = History::default();
        history.start(from, "blitz", None, Some("w".into()));
        history.observe(from, after_king, None);
        history.observe(after_king, after_reply, None);
        history.observe(after_reply, after_pawn, None);
        history.record_ponder(2, 3);
        history.record_cloud_result();
        history.finish(None);
        let game = &history.list()[0];
        let id = game["id"].as_u64().unwrap();
        assert_eq!(history.position(id, 0), Some((after_king, false)));
        assert_eq!(history.position(id, 2), Some((after_pawn, true)));
        assert_eq!(game["ponder_hits"], 2);
        assert_eq!(game["ponder_misses"], 3);
        assert_eq!(game["cloud_results"], 1);
        assert!(!game["pgn"].as_str().unwrap().contains("????.??.??"));
        history.clear_saved();
        assert!(history.position(id, 2).is_none());
    }
}
