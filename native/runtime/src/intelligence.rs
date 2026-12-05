//! Position-bound supplemental analysis. The engine never depends on this mailbox.
use chess::{Board, ChessMove, MoveGen};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const CACHE_SIZE: usize = 48;
const PROVIDERS: [&str; 2] = ["lichess_cloud", "chessdb"];
const TIMEOUT: Duration = Duration::from_secs(6);
static TOKEN: AtomicU64 = AtomicU64::new(1);

struct Job {
    token: u64,
    provider: usize,
    position: String,
    generation: u64,
    started: Instant,
}

#[derive(Default)]
pub struct Intelligence {
    pub consent: bool,
    review: Option<(u64, String)>,
    next: usize,
    active: Option<Job>,
    backoff: [Option<Instant>; 2],
    states: [Option<&'static str>; 2],
    saved: VecDeque<Value>,
    visible: Vec<Value>,
}

impl Intelligence {
    pub fn clear_position(&mut self) {
        self.review = None;
        self.active = None;
        self.states = [None; 2];
        self.visible.clear();
    }

    pub fn configure(&mut self, consent: bool) {
        self.consent = consent;
        if !consent {
            self.clear_position();
        }
    }

    pub fn restore(&mut self, cache: &Value) {
        self.saved = cache
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .take(CACHE_SIZE)
            .filter(|v| valid_cached_result(v))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
    }

    pub fn saved(&self) -> &VecDeque<Value> {
        &self.saved
    }

    pub fn clear_cache(&mut self) {
        self.saved.clear();
        self.clear_position();
    }

    pub fn begin(&mut self, generation: u64, fen: &str, remote_allowed: bool) {
        self.clear_position();
        if fen.len() > 128
            || !fen.is_ascii()
            || crate::engine::validate_fen(fen).is_err()
            || Board::from_str(fen).is_err()
        {
            return;
        }
        self.visible = self
            .saved
            .iter()
            .filter(|v| {
                v["fen"] == fen && (v["source"] == "local" || self.consent && remote_allowed)
            })
            .cloned()
            .map(|mut row| {
                row["cached"] = json!(true);
                row
            })
            .collect();
        if self.consent && remote_allowed {
            self.review = Some((generation, fen.into()));
            self.next = 0;
        }
    }

    pub fn snapshot(&self) -> Value {
        json!({"enabled":self.consent,"results":self.visible,
            "lichess_cloud":self.states[0],"chessdb":self.states[1],
            "cache_entries":self.saved.len()})
    }

    pub fn take(&mut self, generation: u64) -> Value {
        let now = Instant::now();
        if self
            .active
            .as_ref()
            .is_some_and(|j| j.started.elapsed() >= TIMEOUT)
        {
            self.states[self.active.take().unwrap().provider] = Some("unavailable");
        }
        let Some((owner, position)) = &self.review else {
            return Value::Null;
        };
        if self.active.is_some() || *owner != generation {
            return Value::Null;
        }
        while self.next < PROVIDERS.len() {
            let provider = self.next;
            self.next += 1;
            if self
                .visible
                .iter()
                .any(|v| v["source"] == PROVIDERS[provider])
            {
                self.states[provider] = Some("cached");
                continue;
            }
            if self.backoff[provider].is_some_and(|end| end > now) {
                self.states[provider] = Some("rate_limited");
                continue;
            }
            let token = TOKEN.fetch_add(1, Ordering::Relaxed);
            self.active = Some(Job {
                token,
                provider,
                position: position.clone(),
                generation,
                started: now,
            });
            self.states[provider] = Some("requesting");
            self.backoff[provider] = Some(now + Duration::from_secs(2));
            return json!({"provider":PROVIDERS[provider],"token":token,"fen":position});
        }
        Value::Null
    }

    pub fn finish(
        &mut self,
        generation: u64,
        source: &str,
        token: u64,
        status: u64,
        data: &Value,
    ) -> bool {
        let Some(job) = &self.active else {
            return false;
        };
        if !self.consent
            || job.generation != generation
            || job.token != token
            || source != PROVIDERS[job.provider]
        {
            return false;
        }
        let job = self.active.take().unwrap();
        if status == 429 {
            self.backoff[job.provider] = Some(Instant::now() + Duration::from_secs(60));
            self.states[job.provider] = Some("rate_limited");
            return false;
        }
        let result = (status == 200 && job.started.elapsed() < TIMEOUT)
            .then(|| validate(source, &job.position, data))
            .flatten();
        self.states[job.provider] = Some(if result.is_some() {
            "available"
        } else {
            "unavailable"
        });
        if let Some(mut result) = result {
            result["source"] = json!(source);
            result["fen"] = json!(job.position);
            self.visible.push(result.clone());
            self.cache(result);
            return true;
        }
        false
    }

    pub fn cache(&mut self, entry: Value) {
        self.saved
            .retain(|old| old["source"] != entry["source"] || old["fen"] != entry["fen"]);
        self.saved.push_back(entry);
        if self.saved.len() > CACHE_SIZE {
            self.saved.pop_front();
        }
    }
}

fn valid_cached_result(entry: &Value) -> bool {
    let Some(fen) = entry["fen"].as_str().filter(|fen| fen.len() <= 128) else {
        return false;
    };
    if crate::engine::validate_fen(fen).is_err() || Board::from_str(fen).is_err() {
        return false;
    }
    let Some(pv) = entry["pv"].as_array().filter(|line| line.len() <= 128) else {
        return false;
    };
    let moves: Option<Vec<_>> = pv.iter().map(Value::as_str).collect();
    let Some(moves) = moves else {
        return false;
    };
    let kind = entry["score"]["kind"].as_str();
    let perspective = entry["score"]["perspective"].as_str();
    let value = entry["score"]["value"].as_i64();
    let ordinary_score = match kind {
        Some("cp") => value.is_some_and(|v| (-31_999..=31_999).contains(&v)),
        Some("mate") => value.is_some_and(|v| (-999..=999).contains(&v)),
        _ => false,
    };
    let depth = entry["depth"].as_u64();
    match entry["source"].as_str() {
        Some("local") => {
            let engine = &entry["engine"];
            (engine.is_null() || engine.as_str().is_some_and(|name| name.len() <= 128))
                && depth.is_some_and(|d| d <= 1000)
                && (ordinary_score || entry["score"].is_null())
                && (moves.is_empty() || legal_line(fen, moves.into_iter()).is_some())
        }
        Some("lichess_cloud") => {
            ordinary_score
                && perspective == Some("white")
                && depth.is_some_and(|d| (1..=1000).contains(&d))
                && legal_line(fen, moves.into_iter()).is_some()
        }
        Some("chessdb") => {
            kind == Some("database")
                && perspective == Some("side_to_move")
                && value.is_some_and(|v| i32::try_from(v).is_ok())
                && depth.is_some_and(|d| u32::try_from(d).is_ok())
                && legal_line(fen, moves.into_iter()).is_some()
        }
        _ => false,
    }
}

fn legal_line(fen: &str, moves: impl Iterator<Item = impl AsRef<str>>) -> Option<Vec<String>> {
    let mut board = Board::from_str(fen).ok()?;
    let mut line = Vec::new();
    for (i, mv) in moves.enumerate() {
        let value = mv.as_ref();
        if i >= 128 || !(4..=5).contains(&value.len()) || !value.is_ascii() {
            return None;
        }
        let mv = ChessMove::from_str(value).ok()?;
        if !MoveGen::new_legal(&board).any(|candidate| candidate == mv) {
            return None;
        }
        board = board.make_move_new(mv);
        if i < 12 {
            line.push(value.to_owned());
        }
    }
    (!line.is_empty()).then_some(line)
}

fn validate(provider: &str, fen: &str, data: &Value) -> Option<Value> {
    if provider == "lichess_cloud" {
        let returned = data["fen"].as_str()?;
        if !returned
            .split_ascii_whitespace()
            .take(4)
            .eq(fen.split_ascii_whitespace().take(4))
        {
            return None;
        }
        let pv = data["pvs"].get(0)?;
        let line = legal_line(fen, pv["moves"].as_str()?.split_ascii_whitespace())?;
        let score = if let Some(cp) = pv["cp"].as_i64().filter(|v| (-31_999..=31_999).contains(v)) {
            json!({"kind":"cp","value":cp,"perspective":"white"})
        } else {
            let mate = pv["mate"].as_i64().filter(|v| (-999..=999).contains(v))?;
            json!({"kind":"mate","value":mate,"perspective":"white"})
        };
        let depth = data["depth"].as_u64().filter(|v| (1..=1000).contains(v))?;
        Some(json!({"pv":line,"score":score,"depth":depth}))
    } else {
        let text = data.as_str()?.trim_end_matches('\0');
        let (score, rest) = text.strip_prefix("score:")?.split_once(",depth:")?;
        let (depth, moves) = rest.split_once(",pv:")?;
        let score: i32 = score.parse().ok()?;
        let depth: u32 = depth.parse().ok()?;
        let line = legal_line(fen, moves.split('|'))?;
        Some(json!({"pv":line,"depth":depth,
            "score":{"kind":"database","value":score,"perspective":"side_to_move"}}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recognition::INITIAL;

    #[test]
    fn binds_to_review_and_drops_results_after_consent_or_position_changes() {
        let mut cloud = Intelligence::default();
        cloud.begin(1, INITIAL, true);
        assert!(cloud.take(1).is_null());
        cloud.configure(true);
        cloud.begin(2, INITIAL, true);
        let job = cloud.take(2);
        let token = job["token"].as_u64().unwrap();
        let data = json!({"fen":INITIAL,"depth":20,"pvs":[{"moves":"e2e4 e7e5","cp":31}]});
        assert!(!cloud.finish(1, "lichess_cloud", token, 200, &data));
        assert!(cloud.finish(2, "lichess_cloud", token, 200, &data));
        let job = cloud.take(2);
        let token = job["token"].as_u64().unwrap();
        cloud.begin(3, INITIAL, true);
        assert!(!cloud.finish(3, "chessdb", token, 200, &json!("score:1,depth:7,pv:e2e4")));
        assert_eq!(cloud.snapshot()["results"][0]["cached"], true);
        cloud.configure(false);
        assert_eq!(cloud.snapshot()["results"], json!([]));
    }

    #[test]
    fn cache_restore_retains_engine_identity_and_rejects_illegal_data() {
        let mut cloud = Intelligence::default();
        cloud.restore(&json!([
            {"source":"local","fen":INITIAL,"engine":"Stockfish 19","depth":17,"score":null,"pv":["e2e4"]},
            {"source":"lichess_cloud","fen":INITIAL,"depth":22,
              "score":{"kind":"cp","value":15,"perspective":"white"},"pv":["e2e5"]},
            {"source":"local","fen":"secret","engine":"Stockfish 19","depth":17,"score":null,"pv":[]}
        ]));
        cloud.begin(2, INITIAL, false);
        assert_eq!(cloud.saved.len(), 1);
        assert_eq!(cloud.snapshot()["results"][0]["engine"], "Stockfish 19");
        assert_eq!(cloud.snapshot()["results"][0]["cached"], true);
    }

    #[test]
    fn rejects_non_position_text_before_creating_a_network_job() {
        let mut cloud = Intelligence::default();
        cloud.configure(true);
        for raw in [
            format!("{INITIAL} extra"),
            INITIAL.replace(" 0 1", " note 1"),
            INITIAL.replace(" 0 1", " 0 1\nprivate"),
        ] {
            cloud.begin(2, &raw, true);
            assert!(cloud.take(2).is_null());
        }
    }

    #[test]
    fn rejects_illegal_moves_and_accepts_the_database_wire_format() {
        assert!(validate("chessdb", INITIAL, &json!("score:1,depth:7,pv:e2e5")).is_none());
        assert!(validate("chessdb", INITIAL, &json!("score:1,depth:7,pv:e2e4|e7e5\0")).is_some());
    }
}
