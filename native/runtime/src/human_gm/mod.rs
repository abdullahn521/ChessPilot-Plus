//! Isolated Maia-3 decision engine for disclosed sparring, not overlay input.
mod assets;
#[cfg(any(test, all(target_os = "android", feature = "human-gm-preview")))]
pub(crate) mod live;
#[cfg(any(test, feature = "human-gm-preview"))]
pub(crate) mod workbench;
pub(crate) mod dialogue;
pub(crate) mod coach;
mod model;
pub(crate) mod recovery;
pub(crate) mod sparring;
pub(crate) mod strategy;
pub(crate) mod timeline;

use crate::local_bullet::LocalPosition;
use chess::{ChessMove, Color};
use model::MaiaModel;
use sha2::{Digest, Sha256};
use sparring::{Ratings, Sparring};
use std::{
    fs::File,
    io::{self, BufReader, Read},
    path::Path,
    time::{Duration, Instant},
};

/// Qualification tooling only until the Android release gate passes.
/// The operator supplies the parity-verified digest out of band.
pub fn probe(
    graph: &Path,
    expected_sha256: &str,
    runtime: &Path,
    fen: &str,
    history: &[String],
    ratings: [u16; 2],
    remaining: Duration,
) -> Result<serde_json::Value, String> {
    ProbeEngine::load(graph, expected_sha256, runtime)?.choose(
        fen,
        history,
        ratings,
        remaining,
        Duration::ZERO,
    )
}

/// One warmed model process for benchmark games; never used by the overlay.
pub struct ProbeEngine {
    model: MaiaModel,
    digest: String,
    load_ms: f64,
}

impl ProbeEngine {
    /// Host qualification of a privately provisioned model directory.
    pub fn load_private(directory: &Path, runtime: &Path) -> Result<(Self, &'static str), String> {
        let asset = assets::locate(directory)?;
        let engine = Self::load(&asset.path, asset.variant.sha256(), runtime)?;
        Ok((engine, asset.variant.filename()))
    }


    pub fn load(graph: &Path, digest: &str, runtime: &Path) -> Result<Self, String> {
        validate_asset(graph, digest)?;
        let load = Instant::now();
        let model = MaiaModel::load(graph, runtime, 2)?;
        Ok(Self {
            model,
            digest: digest.into(),
            load_ms: load.elapsed().as_secs_f64() * 1000.0,
        })
    }

    pub fn choose(
        &mut self,
        fen: &str,
        history: &[String],
        ratings: [u16; 2],
        remaining: Duration,
        increment: Duration,
    ) -> Result<serde_json::Value, String> {
        let position = replay_position(fen, history)?;
        let color = position.board().side_to_move();
        let mut session = Sparring::start(
            1,
            position.clone(),
            color,
            Ratings {
                own: ratings[0],
                opponent: ratings[1],
            },
        );
        let decision = Instant::now();
        let choice = session.choose(1, &position, remaining, increment, &mut self.model)?;
        let decision_ms = decision.elapsed().as_secs_f64() * 1000.0;
        Ok(serde_json::json!({
            "engine": "Human GM / Maia-3 qualification",
            "sha256": self.digest,
            "side_to_move": if color == Color::White { "white" } else { "black" },
            "history_plies": history.len(),
            "load_ms": self.load_ms,
            "decision_ms": decision_ms,
            "move": choice.map(|c| c.mv.to_string()),
            "in_check": position.board().checkers().popcnt() > 0,
            "prepared": choice.is_some_and(|c| c.prepared),
            "wdl": choice.and_then(|c| c.wdl),
        }))
    }

    /// List the canonical opt-in challenge starts for host qualification.
    pub fn recovery_fixtures() -> serde_json::Value {
        serde_json::json!(recovery::CHALLENGES.iter().map(|challenge| serde_json::json!({
            "challenge": challenge.id,
            "fen": challenge.fen,
            "featured_move": challenge.resource_uci,
        })).collect::<Vec<_>>())
    }

    /// Host-only controlled comparison of foreground decisions from identical
    /// positions. The real opponent move is applied only after preparation.
    pub fn benchmark_prediction(
        &mut self,
        fen: &str,
        history: &[String],
        ratings: [u16; 2],
        opponent_move: &str,
        remaining: Duration,
        increment: Duration,
        budget: Duration,
        prepared_first: bool,
    ) -> Result<serde_json::Value, String> {
        let before = replay_position(fen, history)?;
        let color = !before.board().side_to_move();
        let ratings = Ratings { own: ratings[0], opponent: ratings[1] };
        let mut prepared = Sparring::start(1, before.clone(), color, ratings);
        let start = Instant::now();
        let branch_count = prepared.prepare(1, &before, budget, &mut self.model)?;
        let preparation_ms = start.elapsed().as_secs_f64() * 1000.0;

        let mut actual = before;
        if !actual.play(opponent_move.parse::<ChessMove>().map_err(|_| "Invalid UCI move")?) {
            return Err("Illegal opponent transition supplied to benchmark".into());
        }
        let start = Instant::now();
        if !prepared.observe(1, &actual) {
            return Err("Prediction session rejected authoritative transition".into());
        }
        let transition_ms = start.elapsed().as_secs_f64() * 1000.0;
        let mut baseline = Sparring::start(2, actual.clone(), color, ratings);
        let mut timed = |session: &mut Sparring, id| -> Result<_, String> {
            let start = Instant::now();
            let selected = session.choose(id, &actual, remaining, increment, &mut self.model)?;
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            if let Some(choice) = selected {
                if !actual.is_legal(choice.mv) {
                    return Err("Benchmark session emitted an illegal move".into());
                }
            }
            Ok((selected, ms))
        };
        // Alternate ordering in the harness to reduce model warmth/order bias.
        let ((prepared_choice, prepared_ms), (baseline_choice, baseline_ms)) = if prepared_first {
            let p = timed(&mut prepared, 1)?;
            (p, timed(&mut baseline, 2)?)
        } else {
            let b = timed(&mut baseline, 2)?;
            (timed(&mut prepared, 1)?, b)
        };
        Ok(serde_json::json!({
            "branch_count": branch_count,
            "preparation_ms": preparation_ms,
            "transition_ms": transition_ms,
            "prepared_hit": prepared_choice.is_some_and(|c| c.prepared),
            "prepared_move": prepared_choice.map(|c| c.mv.to_string()),
            "baseline_move": baseline_choice.map(|c| c.mv.to_string()),
            "prepared_decision_ms": prepared_ms,
            "baseline_decision_ms": baseline_ms,
        }))
    }

}

fn replay_position(fen: &str, history: &[String]) -> Result<LocalPosition, String> {
    let mut position = LocalPosition::from_fen(fen).ok_or("Invalid initial FEN")?;
    for mv in history {
        if !position.play(mv.parse::<ChessMove>().map_err(|_| "Invalid UCI move")?) {
            return Err(format!("Illegal move in supplied history: {mv}"));
        }
    }
    Ok(position)
}

fn validate_asset(path: &Path, expected: &str) -> Result<(), String> {
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Provide the SHA-256 from the qualified model manifest".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Maia model must be a regular file".into());
    }
    let mut input = BufReader::new(file).take(128 * 1024 * 1024 + 1);
    let mut hasher = Sha256::new();
    let length = io::copy(&mut input, &mut hasher).map_err(|e| e.to_string())?;
    if length == 0 || length > 128 * 1024 * 1024 {
        return Err("Unexpected Maia graph size".into());
    }
    if !format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected) {
        return Err("Maia graph SHA-256 mismatch".into());
    }
    Ok(())
}
