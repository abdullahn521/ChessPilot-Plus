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
    status: Option<&'static str>,
    cache_hits: u64,
    cache_misses: u64,
    errors: u64,
    latency_ms: Option<u64>,
}

impl Tablebase {
    pub fn configure(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.clear_position();
            self.finished.clear();
            self.cache_hits = 0;
            self.cache_misses = 0;
            self.errors = 0;
            self.latency_ms = None;
        }
    }

    pub fn snapshot(&self) -> Value {
        json!({"enabled":self.enabled,"result":self.visible,
            "status":self.status.unwrap_or("local"),"latency_ms":self.latency_ms,
            "cache_hits":self.cache_hits,"cache_misses":self.cache_misses,"errors":self.errors})
    }

    pub fn clear_position(&mut self) {
        self.pending = None;
        self.visible = None;
        self.status = None;
    }

    pub fn consider(&mut self, fen: &str, generation: u64, live: bool) -> bool {
        self.visible = None;
        if !self.enabled || !eligible(fen) {
            self.clear_position();
            return false;
        }
        let key = key(fen);
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.fen != key || p.generation != generation)
        {
            self.pending = None;
        }
        if let Some((_, result)) = self.finished.iter().find(|(position, _)| *position == key) {
            self.visible = Some(result.clone());
            self.status = Some("cached");
            self.cache_hits = self.cache_hits.saturating_add(1);
            return true;
        }
        self.cache_misses = self.cache_misses.saturating_add(1);
        let now = Instant::now();
        if self
            .pending
            .as_ref()
            .is_some_and(|job| now.duration_since(job.started) < Duration::from_secs(2))
        {
            self.status = Some("pending");
            return false;
        }
        self.pending = None;
        self.status = None;
        if !live || self.next_request.is_some_and(|time| now < time) {
            return false;
        }
        self.next_request = Some(now + Duration::from_secs(1));
        self.status = Some("pending");
        self.pending = Some(Pending {
            token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
            fen: key,
            generation,
            started: now,
            dispatched: false,
        });
        false
    }

    pub fn take(&mut self, generation: u64) -> Value {
        if self.pending.as_ref().is_some_and(|pending| {
            pending.generation != generation || pending.started.elapsed() >= Duration::from_secs(2)
        }) {
            self.pending = None;
            self.status = Some("unavailable");
            self.errors = self.errors.saturating_add(1);
        }
        self.pending
            .as_mut()
            .filter(|p| !p.dispatched)
            .map_or(Value::Null, |p| {
                p.dispatched = true;
                json!({"token":p.token,"fen":p.fen})
            })
    }

    pub fn finish(&mut self, token: u64, status: u64, data: &Value, generation: u64) -> bool {
        if status == 429 {
            self.next_request = Some(Instant::now() + Duration::from_secs(60));
        }
        if self
            .pending
            .as_ref()
            .is_none_or(|p| p.token != token || !p.dispatched)
        {
            return false;
        }
        let pending = self.pending.take().unwrap();
        if !self.enabled || pending.generation != generation {
            return false;
        }
        let elapsed = pending.started.elapsed();
        self.latency_ms = Some(elapsed.as_millis() as u64);
        if let Some(result) = (status == 200 && elapsed <= Duration::from_secs(2))
            .then(|| validated(&pending.fen, data))
            .flatten()
        {
            self.visible = Some(result.clone());
            self.status = Some("verified");
            self.finished.push_back((pending.fen, result));
            if self.finished.len() > 64 {
                self.finished.pop_front();
            }
            true
        } else {
            self.status = Some("unavailable");
            self.errors = self.errors.saturating_add(1);
            false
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

    #[test]
    fn superseded_position_in_the_same_generation_cannot_reappear() {
        let first = "4k3/6KP/8/8/8/8/7p/8 w - - 0 1";
        let second = "4k2Q/6K1/8/8/8/8/7p/8 b - - 0 1";
        let result = json!({"category":"win","moves":[{"uci":"h7h8q","category":"loss"}]});
        let mut base = Tablebase::default();
        base.configure(true);
        base.consider(first, 1, true);
        let token = base.take(1)["token"].as_u64().unwrap();
        base.consider(second, 1, true);
        base.finish(token, 200, &result, 1);
        assert!(base.snapshot()["result"].is_null());
        base.consider(first, 1, false);
        assert!(base.snapshot()["result"].is_null());
        assert!(base.take(1).is_null());
    }

    #[test]
    fn permits_a_cached_bullet_result_and_backs_off_after_a_rate_limit() {
        let fen = "4k3/6KP/8/8/8/8/7p/8 w - - 0 1";
        let result = json!({"category":"win","moves":[{"uci":"h7h8q","category":"loss"}]});
        let mut base = Tablebase::default();
        base.configure(true);
        base.consider(fen, 1, true);
        let token = base.take(1)["token"].as_u64().unwrap();
        base.finish(token, 200, &result, 1);
        assert_eq!(base.snapshot()["status"], "verified");
        base.clear_position();
        base.consider(fen, 2, false);
        assert_eq!(base.snapshot()["status"], "cached");
        assert_eq!(base.snapshot()["cache_hits"], 1);
        assert!(base.take(2).is_null());
        assert!(!eligible("4k3/6KP/8/8/8/8/7p/8 w - - 100 1"));

        let mut limited = Tablebase::default();
        limited.configure(true);
        limited.consider(fen, 1, true);
        let token = limited.take(1)["token"].as_u64().unwrap();
        limited.finish(token, 429, &Value::Null, 1);
        assert_eq!(limited.snapshot()["status"], "unavailable");
        assert_eq!(limited.snapshot()["errors"], 1);
        assert!(limited.next_request.unwrap() > Instant::now() + Duration::from_secs(55));
    }
}
