//! Position-scoped, opt-in Lichess Syzygy requests. Stockfish never waits on this mailbox.
use chess::{Board, ChessMove, MoveGen};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

struct Pending {
    token: u64,
    fen: String,
    generation: u64,
    started: Instant,
    dispatched: bool,
}

#[derive(Default)]
pub struct Tablebase {
    enabled: bool,
    pending: Option<Pending>,
    finished: VecDeque<(String, Value)>,
    next_request: Option<Instant>,
    visible: Option<Value>,
}

impl Tablebase {
    pub fn configure(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.pending = None;
            self.finished.clear();
            self.visible = None;
        }
    }

    pub fn snapshot(&self) -> Value {
        json!({"enabled":self.enabled,"result":self.visible})
    }

    pub fn clear_position(&mut self) {
        self.pending = None;
        self.visible = None;
    }

    pub fn consider(&mut self, fen: &str, generation: u64, live: bool) {
        self.visible = None;
        if !self.enabled || !eligible(fen) {
            return;
        }
        let key = key(fen);
        if let Some((_, result)) = self.finished.iter().find(|(position, _)| *position == key) {
            self.visible = Some(result.clone());
            return;
        }
        let now = Instant::now();
        if !live || self.next_request.is_some_and(|time| now < time) {
            return;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|job| now.duration_since(job.started) < Duration::from_secs(2))
        {
            return;
        }
        self.next_request = Some(now + Duration::from_secs(1));
        self.pending = Some(Pending {
            token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
            fen: key,
            generation,
            started: now,
            dispatched: false,
        });
    }

    pub fn take(&mut self, generation: u64) -> Value {
        self.pending
            .as_mut()
            .filter(|p| {
                p.generation == generation
                    && !p.dispatched
                    && p.started.elapsed() < Duration::from_secs(2)
            })
            .map_or(Value::Null, |p| {
                p.dispatched = true;
                json!({"token":p.token,"fen":p.fen})
            })
    }

    pub fn finish(&mut self, token: u64, status: u64, data: &Value, generation: u64) {
        if status == 429 {
            self.next_request = Some(Instant::now() + Duration::from_secs(60));
        }
        if self
            .pending
            .as_ref()
            .is_none_or(|p| p.token != token || !p.dispatched)
        {
            return;
        }
        let pending = self.pending.take().unwrap();
        if status != 200
            || !self.enabled
            || pending.generation != generation
            || pending.started.elapsed() > Duration::from_secs(2)
        {
            return;
        }
        if let Some(result) = validated(&pending.fen, data) {
            self.visible = Some(result.clone());
            self.finished.push_back((pending.fen, result));
            if self.finished.len() > 64 {
                self.finished.pop_front();
            }
        }
    }
}

fn key(fen: &str) -> String {
    // Fullmove number has no effect on Syzygy. Keep side, legal EP and rule-50 clock.
    format!(
        "{} 1",
        fen.split_ascii_whitespace()
            .take(5)
            .collect::<Vec<_>>()
            .join(" ")
    )
}

fn eligible(fen: &str) -> bool {
    let mut fields = fen.split_ascii_whitespace();
    fields
        .next()
        .is_some_and(|p| p.bytes().filter(u8::is_ascii_alphabetic).count() <= 7)
        && fields.nth(1) == Some("-")
        && fields
            .nth(1)
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|n| n < 100)
        && Board::from_str(fen).is_ok()
}

fn validated(fen: &str, data: &Value) -> Option<Value> {
    let board = Board::from_str(fen).ok()?;
    let category = data["category"].as_str()?;
    let child_category = match category {
        "win" => "loss",
        "loss" => "win",
        "draw" => "draw",
        "cursed-win" => "blessed-loss",
        "blessed-loss" => "cursed-win",
        _ => return None,
    };
    let first = data["moves"].as_array()?.first()?;
    let uci = first["uci"].as_str()?;
    let mv = ChessMove::from_str(uci).ok()?;
    if first["category"] != child_category
        || !MoveGen::new_legal(&board).any(|candidate| candidate == mv)
    {
        return None;
    }
    let dtz = data["precise_dtz"]
        .as_i64()
        .or_else(|| data["dtz"].as_i64());
    Some(json!({"fen":fen,"category":category,"dtz":dtz,"uci":uci,
        "exact_dtz":data["precise_dtz"].is_i64(),"repetition_verified":false,"source":"Lichess Syzygy"}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_top_move_and_result_perspective() {
        let fen = "4k3/6KP/8/8/8/8/7p/8 w - - 0 1";
        assert!(eligible(fen));
        assert!(validated(
            fen,
            &json!({"category":"win","moves":[{"uci":"h7h8q","category":"loss"}]})
        )
        .is_some());
        assert!(validated(
            fen,
            &json!({"category":"win","moves":[{"uci":"a1a2","category":"loss"}]})
        )
        .is_none());
        assert!(validated(
            fen,
            &json!({"category":"win","moves":[{"uci":"h7h8q","category":"win"}]})
        )
        .is_none());
    }

    #[test]
    fn consent_cache_only_and_generation_bound() {
        let fen = "4k3/6KP/8/8/8/8/7p/8 w - - 0 1";
        let mut base = Tablebase::default();
        base.consider(fen, 1, true);
        assert!(base.take(1).is_null());
        base.configure(true);
        base.consider(fen, 1, false);
        assert!(base.take(1).is_null());
        base.consider(fen, 1, true);
        let job = base.take(1);
        assert_eq!(job["fen"], fen);
        assert!(base.take(1).is_null());
        base.finish(
            job["token"].as_u64().unwrap(),
            200,
            &json!({"category":"win","moves":[{"uci":"h7h8q","category":"loss"}]}),
            2,
        );
        assert!(base.snapshot()["result"].is_null());
    }
}
