//! Session ownership behind the Flutter/native boundary. Heavy work stays off Dart's UI isolate.
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
use crate::controller::{MoveOutcome, Progress};
use crate::{
    controller::KnownPosition,
    desktop::CaptureBounds,
    engine::{Analysis, EngineService, PonderStatus, Score, Timeouts},
    history::History,
    intelligence::Intelligence,
    preferences::EnginePreferences,
    recognition::{Observation, Outcome, ScanMode, ScanState},
    resources,
    storage::Storage,
    tablebase::Tablebase,
    vision::{self, BoardReader, Calibration, OnnxPredictor},
};
use chesspilot_core::{
    config::{MoveMode, Settings, MAX_DEPTH, MIN_DEPTH},
    state::GameState,
    Color,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
};
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
static DESKTOP_INPUT_OWNER: Mutex<()> = Mutex::new(());

struct State {
    settings: Settings,
    engine_preferences: EnginePreferences,
    engine_name: Option<String>,
    engine_network_name: Option<String>,
    engine_variant: Option<&'static str>,
    engine_executable: Option<String>,
    engine_fallback: Option<String>,
    search_sequence: u64,
    search_identity: Option<(u64, String)>,
    #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
    live_coach_anchor: Option<(u64, u64)>,
    search_phase: Option<&'static str>,
    search_published: Option<std::time::Instant>,
    startup_ms: Option<u64>,
    ponder: PonderStatus,
    benchmark: Option<Value>,
    timing: Option<Value>,
    castling_preferences: (bool, bool),
    game: GameState,
    busy: bool,
    operation: Option<&'static str>,
    status: String,
    game_result: Option<&'static str>,
    engine_ready: bool,
    capture_ready: bool,
    analysis: Option<Analysis>,
    error: Option<String>,
    auto_mode: bool,
    history_valid: bool,
    rule50_known: bool,
    input_in_flight: bool,
    confirmed_source: Option<CaptureBounds>,
    download: Option<Value>,
    authorized_game: bool,
    bottom_convention: bool,
    manual_color: bool,
    orientation: Option<Color>,
    turn_confirmed: bool,
    recognition: ScanState,
    calibration: Option<Calibration>,
    auto_recognition: bool,
    overlay_animations: bool,
    overlay_contrast: bool,
    new_game_hint: bool,
    history: History,
    tablebase: Tablebase,
    intelligence: Intelligence,
    game_lookup: bool,
}
impl Default for State {
    fn default() -> Self {
        let settings = Settings::default();
        Self {
            castling_preferences: (settings.kingside, settings.queenside),
            settings,
            engine_preferences: EnginePreferences::default(),
            engine_name: None,
            engine_network_name: None,
            engine_variant: None,
            engine_executable: None,
            engine_fallback: None,
            search_sequence: 0,
            search_identity: None,
            #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
            live_coach_anchor: None,
            search_phase: None,
            search_published: None,
            startup_ms: None,
            ponder: PonderStatus::default(),
            benchmark: None,
            timing: None,
            game: GameState::default(),
            busy: false,
            operation: None,
            status: "Choose your color".into(),
            game_result: None,
            engine_ready: false,
            capture_ready: false,
            analysis: None,
            error: None,
            auto_mode: false,
            history_valid: false,
            rule50_known: false,
            input_in_flight: false,
            confirmed_source: None,
            download: None,
            authorized_game: !cfg!(target_os = "android"),
            bottom_convention: false,
            manual_color: false,
            orientation: None,
            turn_confirmed: false,
            recognition: ScanState::default(),
            calibration: None,
            auto_recognition: true,
            overlay_animations: true,
            overlay_contrast: false,
            new_game_hint: false,
            history: History::default(),
            tablebase: Tablebase::default(),
            intelligence: Intelligence::default(),
            game_lookup: false,
        }
    }
}
pub struct Session {
    state: Mutex<State>,
    engine: Mutex<Option<EngineService>>,
    practice: crate::practice::Practice,
    #[cfg(feature = "human-gm-preview")]
    pub(crate) human_gm: crate::human_gm::workbench::Workbench,
    #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
    live_coach_grade: Mutex<Option<crate::human_gm::live::grading::GradeJob>>,
    vision: Mutex<Option<BoardReader<OnnxPredictor>>>,
    cancelled: AtomicBool,
    closed: AtomicBool,
    generation: AtomicU64,
    snapshot_serial: AtomicU64,
    worker: Mutex<Option<JoinHandle<()>>>,
    storage: Option<Storage>,
}

enum AnalysisSource {
    Local(String),
    Saved { id: u64, ply: usize },
}
impl Default for Session {
    fn default() -> Self {
        Self {
            state: Mutex::new(State::default()),
            engine: Mutex::new(None),
            practice: crate::practice::Practice::default(),
            #[cfg(feature = "human-gm-preview")]
            human_gm: crate::human_gm::workbench::Workbench::default(),
            #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
            live_coach_grade: Mutex::new(None),
            vision: Mutex::new(None),
            cancelled: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            snapshot_serial: AtomicU64::new(0),
            worker: Mutex::new(None),
            storage: None,
        }
    }
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
fn score(value: Option<Score>) -> Value {
    match value {
        Some(Score::Centipawns(n)) => json!({"kind":"cp","value":n}),
        Some(Score::Mate(n)) => json!({"kind":"mate","value":n}),
        None => Value::Null,
    }
}
fn capture_identity() -> Value {
    #[cfg(target_os = "android")]
    if let Some((epoch, revision)) = crate::android::bridge().capture_identity() {
        return json!({"epoch":epoch,"revision":revision});
    }
    Value::Null
}
fn known_position(state: &State) -> Option<KnownPosition> {
    if !state.history_valid || state.game.last_fen.is_empty() {
        return None;
    }
    Some(KnownPosition {
        fen: state.game.last_fen.clone(),
        geometry: state.game.geometry?,
        source: state.confirmed_source?,
    })
}
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
fn reload_side(state: &State) -> Option<Color> {
    if state.authorized_game
        && state.capture_ready
        && state.engine_ready
        && state.turn_confirmed
        && !state.new_game_hint
        && state.game_result.is_none()
        && state.recognition.outcome == Outcome::Confirmed
        && known_position(state).is_some()
    {
        state.orientation
    } else {
        None
    }
}

fn can_resume_untracked(state: &State) -> bool {
    state.recognition.outcome == Outcome::Context
        && !state.history_valid
        && !state.turn_confirmed
        && !state.new_game_hint
        && state.recognition.observation.is_some()
        && state.game.color_indicator.is_some()
}

/// Like upstream, pressing Play supplies "my turn, my pieces at the bottom" when
/// joining a game. Never infer rights that are not visible on a screenshot.
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
fn resume_untracked(state: &mut State, fresh: &Observation) -> Result<KnownPosition, String> {
    use crate::recognition::placement;
    if !can_resume_untracked(state) {
        return Err("No untracked board is ready to resume".into());
    }
    let side = state
        .game
        .color_indicator
        .ok_or("Choose your color first")?;
    let previous = state
        .recognition
        .observation
        .as_ref()
        .ok_or("Show the board and scan")?;
    let a = previous.board.geometry;
    let b = fresh.board.geometry;
    if previous.source != fresh.source
        || previous.orientation != fresh.orientation
        || placement(&previous.board.fen) != placement(&fresh.board.fen)
        || (a.x - b.x).abs() > 6.0
        || (a.y - b.y).abs() > 6.0
        || (a.square_size - b.square_size).abs() > 1.0
    {
        return Err("The board changed. Tap Scan, then press Play on your turn.".into());
    }
    if fresh.orientation.is_some_and(|bottom| bottom != side) {
        return Err("Selected side is not at the bottom of the board".into());
    }
    let board = if fresh.orientation.is_none() && side == Color::Black {
        chesspilot_core::fen::flip_board(&fresh.board.fen)?
    } else {
        fresh.board.fen.clone()
    };
    let fen = format!("{} {} - - 0 1", placement(&board), side.fen());
    crate::engine::validate_fen(&fen).map_err(|e| e.to_string())?;
    fen.parse::<chess::Board>()
        .map_err(|_| "The observed position is not legal for your turn")?;
    let position = KnownPosition {
        fen,
        geometry: b,
        source: fresh.source,
    };
    // Preserve any earlier partial game without connecting it to the new board.
    confirm(state, position.clone())?;
    state.history.finish(None);
    state.orientation = Some(side);
    state.rule50_known = false;
    Ok(position)
}

fn recognition_action(state: &State) -> &'static str {
    if !state.capture_ready {
        return "capture";
    }
    match state.recognition.outcome {
        Outcome::Context if can_resume_untracked(state) => "resume_on_turn",
        Outcome::Context => "choose_resume_side",
        Outcome::Conflict => "reset_context",
        Outcome::Restart if state.new_game_hint => "confirm_restart",
        _ if state.turn_confirmed => "reset",
        _ => "scan",
    }
}

fn clear_game(state: &mut State, color: Option<Color>) {
    let result = state.game_result;
    state.history.finish(result);
    state.tablebase.clear_position();
    state.game_lookup = false;
    state.game = GameState {
        color_indicator: color,
        move_mode: state.settings.move_mode,
        ..GameState::default()
    };
    state.game_result = None;
    state.new_game_hint = false;
    state.intelligence.clear_position();
    state.search_identity = None;
    state.search_phase = None;
    state.timing = None;
    state.recognition = ScanState::default();
    state.turn_confirmed = false;
    state.history_valid = false;
    state.rule50_known = false;
    state.confirmed_source = None;
}
fn publish_search(state: &mut State, analysis: &Analysis) -> bool {
    state.ponder.active = false;
    let now = std::time::Instant::now();
    if state
        .search_published
        .is_some_and(|last| now.duration_since(last) < std::time::Duration::from_millis(65))
    {
        return false;
    }
    state.search_published = Some(now);
    let mut progress = analysis.clone();
    progress.metrics.reason = "";
    state.analysis = Some(progress);
    true
}

fn update_ponder(state: &mut State, status: PonderStatus) {
    state.history.record_ponder(
        status.hits.saturating_sub(state.ponder.hits),
        status.misses.saturating_sub(state.ponder.misses),
    );
    state.ponder = status;
}
fn sync_castling(state: &mut State) {
    if let Some(color) = state.game.color_indicator {
        if !state.game.last_fen.is_empty() {
            let rights = state.game.last_fen.split_whitespace().nth(2).unwrap_or("-");
            let (king, queen) = if color == Color::White {
                ('K', 'Q')
            } else {
                ('k', 'q')
            };
            // Confirmed FEN retains lost rights even if the king or rook returns home.
            state.settings.kingside &= rights.contains(king);
            state.settings.queenside &= rights.contains(queen);
        }
    }
}
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
fn confirm(state: &mut State, position: KnownPosition) -> Result<(), String> {
    let mut next_game = state.game.clone();
    let current_history = state.history_valid && !state.game.last_fen.is_empty();
    if !current_history {
        next_game.last_fen_by_color = [None, None];
    }
    next_game.update_last_fen_for_color(&position.fen)?;
    if current_history {
        state.history.start(
            &state.game.last_fen,
            state.engine_preferences.profile,
            state.engine_name.clone(),
            state
                .game
                .color_indicator
                .map(|color| color.fen().to_owned()),
        );
        state
            .history
            .observe(&state.game.last_fen, &position.fen, None);
    }
    state.rule50_known = position.fen == crate::recognition::INITIAL
        || current_history
            && (state.rule50_known
                || (crate::recognition::placement(&state.game.last_fen)
                    != crate::recognition::placement(&position.fen)
                    && position.fen.split_ascii_whitespace().nth(4) == Some("0")));
    state.game.last_fen_by_color = next_game.last_fen_by_color;
    state.game.last_fen = position.fen;
    sync_castling(state);
    state.game.geometry = Some(position.geometry);
    state.confirmed_source = Some(position.source);
    state.history_valid = true;
    state.recognition.ready();
    state.recognition.observation = None;
    state.recognition.outcome = Outcome::Confirmed;
    state.recognition.status = Some("Board position confirmed".into());
    state.turn_confirmed = true;
    #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
    {
        state.live_coach_anchor = crate::android::bridge().live_coach_capture()
            .map(|(epoch, _, scope)| (epoch, scope));
    }
    state.input_in_flight = false;
    Ok(())
}
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
fn played(state: &mut State, outcome: MoveOutcome) -> Result<(), String> {
    if let Some(position) = outcome.position() {
        if !state.game.last_fen.is_empty() {
            state.history.start(
                &state.game.last_fen,
                state.engine_preferences.profile,
                state.engine_name.clone(),
                state
                    .game
                    .color_indicator
                    .map(|color| color.fen().to_owned()),
            );
            // A fast opponent can reply before the first post-input frame.
            // Verification allows that exact legal successor of our own move.
            let own_fen = outcome.intermediate_fen.as_deref().unwrap_or(&position.fen);
            state
                .history
                .observe(&state.game.last_fen, own_fen, Some(&outcome.analysis));
            if own_fen != position.fen {
                state.history.observe(own_fen, &position.fen, None);
            }
        }
        confirm(state, position)?;
        let value = outcome.analysis.best_move.as_deref().unwrap_or("");
        state.status = format!("Best Move: {value}\nMove Played: {value}");
        // A verified mate-in-one is checkmate; a negative mate score is still a future threat.
        if outcome.analysis.score == Some(Score::Mate(1)) {
            state.game_result = Some("checkmate");
            state.status = format!("Checkmate!\nMove played: {value}");
        }
    } else {
        state.history_valid = false;
        let score = outcome
            .analysis
            .score
            .or_else(|| state.analysis.as_ref().and_then(|analysis| analysis.score));
        finish_game(state, score);
    }
    state.analysis = Some(outcome.analysis);
    Ok(())
}
fn finish_game(state: &mut State, score: Option<Score>) {
    state.game_result = state.game_result.or(Some(match score {
        Some(Score::Mate(0 | 1)) => "checkmate",
        Some(Score::Centipawns(_)) => "stalemate",
        _ => "game_over",
    }));
    state.auto_mode = false;
    state.status = match state.game_result {
        Some("checkmate") => "Checkmate!",
        Some("stalemate") => "Draw by stalemate",
        _ => "Game over",
    }
    .into();
}
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
fn move_failed(state: &mut State, error: &crate::controller::PlayError) {
    use crate::controller::PlayError;
    // EngineService restarts a failed process on the next request; this is not a setup failure.
    if state.input_in_flight
        || matches!(
            error,
            PlayError::GeometryChanged | PlayError::PositionChanged | PlayError::HistoryMismatch
        )
    {
        state.history_valid = false;
        state.turn_confirmed = false;
    }
}
impl Session {
    pub fn open(storage: Option<PathBuf>) -> Self {
        let mut session = Self::default();
        if let Some(path) = storage.filter(|p| p.is_absolute()) {
            let (store, data) = Storage::open(path);
            if data["schema"] == 1 {
                if data["preferences"].is_object() {
                    let _ = session.configure(&data["preferences"]);
                }
                let mut state = lock(&session.state);
                state.history.restore(&data["history"]);
                state.intelligence.restore(&data["analysis_cache"]);
                state.calibration = serde_json::from_value(data["calibration"].clone())
                    .ok()
                    .filter(|(r, w, h): &Calibration| {
                        r[0] < r[2]
                            && r[1] < r[3]
                            && r[2] <= *w
                            && r[3] <= *h
                            && *w <= 8192
                            && *h <= 8192
                    });
            }
            session.storage = Some(store);
        }
        session
    }

    fn save(&self, state: &State) {
        if let Some(storage) = &self.storage {
            let mut preferences = state.engine_preferences.snapshot();
            preferences["depth"] = json!(state.settings.depth);
            preferences["delay"] = json!(state.settings.screenshot_delay);
            preferences["mode"] = json!(if state.settings.move_mode == MoveMode::Drag {
                "drag"
            } else {
                "click"
            });
            preferences["kingside"] = json!(state.castling_preferences.0);
            preferences["queenside"] = json!(state.castling_preferences.1);
            preferences["bottom_convention"] = json!(state.bottom_convention);
            preferences["auto_recognition"] = json!(state.auto_recognition);
            preferences["overlay_animations"] = json!(state.overlay_animations);
            preferences["overlay_contrast"] = json!(state.overlay_contrast);
            preferences["cloud_tablebase"] = state.tablebase.snapshot()["enabled"].clone();
            preferences["cloud_analysis"] = json!(state.intelligence.consent);
            storage.save(json!({"schema":1,"preferences":preferences,"analysis_cache":state.intelligence.saved(),
                "calibration":state.calibration,"history":state.history.list()}));
        }
    }

    pub fn history_index(&self) -> Value {
        lock(&self.state).history.index()
    }
    pub fn game(&self, id: u64) -> Result<Value, String> {
        lock(&self.state)
            .history
            .get(id)
            .ok_or_else(|| "Saved game not found".into())
    }
    pub fn delete_game(&self, id: u64) {
        let mut state = lock(&self.state);
        state.history.delete(id);
        self.save(&state);
    }
    pub fn clear_history(&self) {
        let mut state = lock(&self.state);
        state.history.clear_saved();
        self.save(&state);
    }

    pub fn clear_analysis_cache(&self) {
        let mut state = lock(&self.state);
        state.intelligence.clear_cache();
        self.save(&state);
    }

    pub fn take_intelligence(&self) -> Value {
        let mut state = lock(&self.state);
        let generation = self.generation.load(Ordering::Acquire);
        let mut job = state.tablebase.take(generation);
        if job.is_object() {
            job["provider"] = json!("syzygy");
            job
        } else {
            state.intelligence.take(generation)
        }
    }
    pub fn complete_intelligence(&self, provider: &str, token: u64, status: u64, response: &Value) {
        let mut state = lock(&self.state);
        let generation = self.generation.load(Ordering::Acquire);
        if provider == "syzygy" {
            let accepted = state.tablebase.finish(token, status, response, generation);
            if accepted && state.game_lookup {
                state.history.record_cloud_result();
            }
        } else if state
            .intelligence
            .finish(generation, provider, token, status, response)
        {
            self.save(&state);
        }
    }

    pub fn snapshot(&self) -> Value {
        let s = lock(&self.state);
        let mut value = json!({"depth":s.settings.depth,"delay":s.settings.screenshot_delay,
            "mode":if s.settings.move_mode==MoveMode::Drag {"drag"} else {"click"},
            "kingside":s.settings.kingside,"queenside":s.settings.queenside,
            "color":s.game.color_indicator.map(Color::fen),"busy":s.busy,"operation":s.operation,"status":s.status,
            "game_result":s.game_result,
            "engine_ready":s.engine_ready,"capture_ready":s.capture_ready,"automation_ready":s.capture_ready && crate::desktop::SUPPORTED,
            "confirmed_fen":if s.game.last_fen.is_empty(){None}else{Some(&s.game.last_fen)},
            "auto_mode":s.auto_mode,"auto_available":s.game_result.is_none() && s.engine_ready && s.capture_ready && s.game.color_indicator.is_some() && s.authorized_game && (!cfg!(target_os = "android") || (s.turn_confirmed && !s.new_game_hint)),
            "generation":self.generation.load(Ordering::Acquire),"error":s.error,"download":s.download});
        let extra = json!({
            "search":s.engine_preferences.snapshot(), "tablebase":s.tablebase.snapshot(),
            "intelligence":s.intelligence.snapshot(),
            "authorized_game":s.authorized_game, "orientation":s.orientation.map(Color::fen),
            "bottom_convention":s.bottom_convention, "turn_confirmed":s.turn_confirmed,
            "manual_color":s.manual_color, "new_game_hint":s.new_game_hint,
            "calibrated":s.calibration.is_some(), "auto_recognition":s.auto_recognition,
            "capture_identity":capture_identity(),
            "overlay_animations":s.overlay_animations, "overlay_contrast":s.overlay_contrast,
            "engine_name":s.engine_name, "engine_network_name":s.engine_network_name, "startup_ms":s.startup_ms, "benchmark":s.benchmark,"timing":s.timing,
            "engine_variant":s.engine_variant,"engine_executable":s.engine_executable,
            "engine_fallback":s.engine_fallback,
            "recent_moves":if s.capture_ready && s.history_valid { s.history.recent_moves() } else { vec![] },
            "search_identity":s.search_identity.as_ref().map(|(generation,fen)|json!({
                "generation":generation,"sequence":s.search_sequence,"fen":fen,"phase":s.search_phase,"live":s.search_phase == Some("searching")
                    && *generation==self.generation.load(Ordering::Acquire) && s.busy
            })),
            "ponder_hits":s.ponder.hits, "ponder_misses":s.ponder.misses,
            "ponder_active":s.ponder.active,
            "board":s.recognition.observation.as_ref().map(|o|(o.board.geometry,o.source))
                .or_else(||s.game.geometry.zip(s.confirmed_source)).filter(|_|s.capture_ready).map(|(g,c)|json!({"left":g.x + f64::from(c.x),"top":g.y + f64::from(c.y),"size":g.square_size*8.0})),
            "analysis":s.analysis.as_ref().map(|a|json!({"best_move":a.best_move,"updated_fen":a.updated_fen,"depth":a.depth,"score":score(a.score),"stopped":a.stopped,"ponder_move":a.ponder_move,"metrics":a.metrics.snapshot()}))
        });
        let recognition = json!({
            "missed_scans":s.recognition.failures(),
            "recognition_status":s.recognition.status,
            "recognition_action":recognition_action(&s),
            "resume_available":cfg!(target_os = "android") && !s.busy && s.capture_ready
                && s.engine_ready && s.authorized_game && s.game_result.is_none() && can_resume_untracked(&s),
            "recognition_stage":match (s.capture_ready, s.operation) {
                (_, Some("initialize_capture" | "initialize")) => "capture_initialising",
                (false, _) => "capture_unavailable",
                (_, Some("scan" | "recognition_auto")) => "scanning",
                _ if matches!(s.recognition.outcome, Outcome::Context | Outcome::Conflict | Outcome::Restart | Outcome::Confirmed) => s.recognition.outcome.code(),
                _ if s.recognition.explicitly_paused() => "paused",
                _ if s.recognition.paused() => "retry_exhausted",
                _ => s.recognition.outcome.code(),
            },
            "recognition_explicitly_paused":s.recognition.explicitly_paused(),
            "recognition_paused":s.recognition.paused(),
            "auto_scan_available":!s.busy && s.capture_ready && s.authorized_game
                && s.auto_recognition && !s.new_game_hint
                && s.recognition.can_start(std::time::Instant::now()),
        });
        if let (Value::Object(values), Value::Object(recognition)) = (&mut value, recognition) {
            values.extend(recognition);
        }
        if let (Value::Object(values), Value::Object(extra)) = (&mut value, extra) {
            values.extend(extra);
        }
        #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
        {
            if s.capture_ready && s.authorized_game && s.history_valid && s.turn_confirmed && !s.new_game_hint && !s.input_in_flight {
                value["live_coach_scope"] = json!(crate::android::bridge().live_coach_capture()
                    .filter(|&(epoch, _, scope)| s.live_coach_anchor == Some((epoch, scope)))
                    .map(|(_, _, scope)| scope));
            }
        }
        if let Some(storage) = &self.storage {
            value["storage_status"] = json!(storage.status());
        }
        if cfg!(target_os = "android") {
            value["snapshot_serial"] =
                json!(self.snapshot_serial.fetch_add(1, Ordering::Relaxed) + 1);
        }
        value
    }
    #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
    pub(crate) fn live_coach(&self, args: &Value) -> Result<Value, String> {
        let mut grade = lock(&self.live_coach_grade);
        if args["cancel_grade"] == true {
            *grade = None;
            return Ok(json!({}));
        }
        let target = match crate::android::bridge().live_coach_capture() {
            Some(target) => target,
            None => {
                *grade = None;
                return Err("Coach is unavailable outside the verified practice board".into());
            }
        };
        let generation = self.generation.load(Ordering::Acquire);
        let fen = args["fen"].as_str().ok_or("No confirmed board")?;
        if args["epoch"].as_u64() != Some(target.0) || args["revision"].as_u64() != Some(target.1)
            || args["scope"].as_u64() != Some(target.2) || args["generation"].as_u64() != Some(generation) {
            *grade = None;
            return Err("Coach position changed".into());
        }
        let verified = |s: &State| s.authorized_game && s.capture_ready && s.history_valid
            && s.turn_confirmed && !s.new_game_hint && !s.input_in_flight && s.game.last_fen == fen
            && s.live_coach_anchor == Some((target.0, target.2));
        let (analysis, idle, completed, orientation, confirmed_move, auto_mode, selected_side, last_transition) = {
            let s = lock(&self.state);
            if !verified(&s) {
                *grade = None;
                return Err("Waiting for a confirmed practice position".into());
            }
            (crate::human_gm::live::scoped_analysis(
                fen, generation, s.search_identity.as_ref(), s.search_phase, s.analysis.as_ref()
            ).cloned(), !s.auto_mode && !s.busy, s.search_phase == Some("completed"),
              s.orientation.map(Color::fen), s.history.recent_moves().pop(), s.auto_mode, s.game.color_indicator.map(Color::fen), s.history.last_transition(fen).map(|(before,uci)|(before.to_owned(),uci.to_owned())))
        };
        let topic = args["topic"].as_str().unwrap_or("overview");
        let candidate = args["candidate"].as_str();
        let mut answer = crate::human_gm::live::response(fen, analysis.as_ref(), candidate, topic)?;
        let key = candidate.filter(|_| idle && topic == "candidate")
            .and_then(|text| text.parse().ok()).map(|mv| crate::human_gm::live::grading::GradeKey {
                capture:target,generation,fen:fen.into(),candidate:mv,
            });
        let feedback = grade.as_ref().and_then(|previous| {
            let (before, played_uci) = last_transition.as_ref()?;
            if previous.key.capture != target || previous.key.fen != *before
                || previous.key.candidate.to_string() != *played_uci { return None; }
            let report = previous.status();
            (report["phase"] == "done").then(||report["text"].as_str().map(str::to_owned)).flatten()
        });
        if grade.as_ref().is_some_and(|running| Some(&running.key) != key.as_ref())
            && (feedback.is_none() || args["start_grade"] == true) { *grade = None; }
        if args["start_grade"] == true && grade.is_none() {
            let key = key.clone().ok_or("Pause Auto and choose a move before grading it")?;
            let binary = args["stockfish_path"].as_str().ok_or("Stockfish is unavailable")?;
            let directory = args["stockfish_directory"].as_str().ok_or("Stockfish is unavailable")?;
            *grade = Some(crate::human_gm::live::grading::GradeJob::start(key, binary.into(), directory.into())?);
        }
        answer["can_grade"] = json!(idle && topic == "candidate" && candidate.is_some());
        if let Some(job) = grade.as_ref().filter(|running| Some(&running.key) == key.as_ref()) {
            answer["grade"] = job.status();
        }
        if let Some(last) = feedback {
            answer["latest_move_feedback"] = json!(format!("Last confirmed move, graded by Stockfish: {last}"));
        }
        let best_arrow = crate::human_gm::live::verified_arrow(completed, analysis.as_ref(), &answer).map(str::to_owned);
        let forced_warning = if idle {
            best_arrow.as_deref().and_then(|uci|crate::human_gm::live::automatic_warning(fen,uci))
        } else { None };
        let warning_arrow = crate::human_gm::live::warning_arrow(&answer["grade"]).map(str::to_owned)
            .or_else(|| forced_warning.as_ref().and_then(crate::human_gm::live::warning_arrow).map(str::to_owned));
        if let Some(warning) = forced_warning { answer["warning"] = warning; }
        answer["guidance"] = json!({"fen":fen, "orientation":orientation,
            "best":best_arrow,"warning":warning_arrow});
        if selected_side.is_some() && fen.split_ascii_whitespace().nth(1) != selected_side {
            answer["opponent_threat"] = answer["tactical_options"].clone();
        }
        answer["confirmed_move"] = confirmed_move.unwrap_or(Value::Null);
        answer["engine_activity"] = if auto_mode {
            if best_arrow.is_some() { json!("Stockfish Auto selected a move on the confirmed board. It is not played until confirmed.") }
            else if analysis.is_some() { json!("Stockfish Auto is comparing legal moves.") }
            else { json!("Stockfish Auto is waiting for the next verified position.") }
        } else { Value::Null };
        if crate::android::bridge().live_coach_capture() != Some(target)
            || self.generation.load(Ordering::Acquire) != generation || !verified(&lock(&self.state)) {
            *grade = None;
            return Err("Coach position changed".into());
        }
        Ok(answer)
    }

    pub fn configure(&self, args: &Value) -> Result<(), String> {
        let mut s = lock(&self.state);
        if self.closed.load(Ordering::Acquire) {
            return Err("Session is closed".into());
        }
        let mut settings = s.settings.clone();
        let engine_preferences = s.engine_preferences.update(args)?;
        let cloud = args
            .get("cloud_tablebase")
            .map(|v| v.as_bool().ok_or("Expected cloud boolean"))
            .transpose()?;
        let cloud_analysis = args
            .get("cloud_analysis")
            .map(|v| v.as_bool().ok_or("Expected cloud consent boolean"))
            .transpose()?;
        let mut castling_preferences = s.castling_preferences;
        let mut color = s.game.color_indicator;
        let bottom = args
            .get("bottom_convention")
            .map(|v| v.as_bool().ok_or("Expected bottom convention boolean"))
            .transpose()?;
        let turn = args
            .get("turn_confirmed")
            .map(|v| v.as_bool().ok_or("Expected turn boolean"))
            .transpose()?;
        let auto_recognition = args
            .get("auto_recognition")
            .map(|v| v.as_bool().ok_or("Expected automatic recognition boolean"))
            .transpose()?;
        let animations = args
            .get("overlay_animations")
            .map(|v| v.as_bool().ok_or("Expected overlay animation boolean"))
            .transpose()?;
        let contrast = args
            .get("overlay_contrast")
            .map(|v| v.as_bool().ok_or("Expected overlay contrast boolean"))
            .transpose()?;
        if cfg!(target_os = "android") && turn == Some(true) {
            return Err("Confirm the turn using a fresh board scan".into());
        }
        if (bottom.is_some() || turn.is_some()) && s.busy {
            return Err("Stop before changing recognition settings".into());
        }

        if let Some(value) = args.get("depth") {
            settings.depth = value
                .as_u64()
                .filter(|n| (u64::from(MIN_DEPTH)..=u64::from(MAX_DEPTH)).contains(n))
                .ok_or_else(|| format!("Depth must be between {MIN_DEPTH} and {MAX_DEPTH}"))?
                as u32;
        }
        if let Some(value) = args.get("delay") {
            settings.screenshot_delay = value
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
                .ok_or("Delay must be between 0 and 1")?;
        }
        if let Some(value) = args.get("mode") {
            settings.move_mode = match value.as_str() {
                Some("drag") => MoveMode::Drag,
                Some("click") => MoveMode::Click,
                _ => return Err("Expected drag or click mode".into()),
            };
        }
        if let Some(value) = args.get("kingside") {
            settings.kingside = value.as_bool().ok_or("Expected kingside boolean")?;
            castling_preferences.0 = settings.kingside;
        }
        if let Some(value) = args.get("queenside") {
            settings.queenside = value.as_bool().ok_or("Expected queenside boolean")?;
            castling_preferences.1 = settings.queenside;
        }
        if let Some(value) = args.get("color") {
            color = if value.is_null() {
                None
            } else {
                Some(Color::parse(
                    value.as_str().ok_or("Expected color w or b")?,
                )?)
            };
        }
        if color != s.game.color_indicator
            || settings != s.settings
            || engine_preferences != s.engine_preferences
        {
            s.auto_mode = false;
            if s.input_in_flight {
                s.history_valid = false;
            }
            // Startup services are independent of the selected side/settings.
            if !s
                .operation
                .is_some_and(|name| name.starts_with("initialize"))
            {
                self.generation.fetch_add(1, Ordering::AcqRel);
                self.cancel();
                s.tablebase.clear_position();
                s.intelligence.clear_position();
            }
            s.analysis = None;
        }
        if color != s.game.color_indicator {
            clear_game(&mut s, color);
        }
        if let Some(bottom) = bottom {
            s.bottom_convention = bottom;
            if bottom {
                s.manual_color = false;
            }
            if !s.manual_color {
                s.game.color_indicator = if bottom { s.orientation } else { None };
            }
            color = s.game.color_indicator;
        }
        if args.get("color").is_some() {
            s.manual_color = color.is_some();
        }
        if let Some(turn) = turn {
            s.turn_confirmed = turn;
        }
        if let Some(enabled) = auto_recognition {
            if enabled && !s.auto_recognition {
                s.recognition.resume();
            }
            s.auto_recognition = enabled;
        }
        if let Some(enabled) = animations {
            s.overlay_animations = enabled;
        }
        if let Some(enabled) = contrast {
            s.overlay_contrast = enabled;
        }
        s.settings = settings;
        s.engine_preferences = engine_preferences;
        if let Some(cloud) = cloud {
            s.tablebase.configure(cloud);
        }
        if let Some(consent) = cloud_analysis {
            s.intelligence.configure(consent);
        }
        s.castling_preferences = castling_preferences;
        s.error = None;
        s.game.color_indicator = color;
        sync_castling(&mut s);
        s.game.move_mode = s.settings.move_mode;
        if !s.busy {
            s.status = match color {
                Some(Color::White) => "Playing as White",
                Some(Color::Black) => "Playing as Black",
                None => "Choose your color",
            }
            .into();
        }
        self.save(&s);
        Ok(())
    }
    pub fn new_game(&self, args: &Value) -> Result<(), String> {
        let mut state = lock(&self.state);
        if self.closed.load(Ordering::Acquire) {
            return Err("Session is closed".into());
        }
        let color = match args.get("color") {
            None => state.game.color_indicator,
            Some(Value::Null) => None,
            Some(Value::String(color)) if color == "w" => Some(Color::White),
            Some(Value::String(color)) if color == "b" => Some(Color::Black),
            _ => return Err("Expected color w, b or null".into()),
        };
        if state.busy || state.input_in_flight {
            return Err("Stop the current operation and wait before starting a new game".into());
        }
        #[cfg(target_os = "android")]
        crate::android::bridge().reset_game()?;
        self.generation.fetch_add(1, Ordering::AcqRel);
        let was_suggested = state.new_game_hint;
        clear_game(&mut state, color);
        if args.get("color").is_some() {
            state.manual_color = color.is_some();
        }
        if was_suggested {
            state.orientation = None;
        }
        (state.settings.kingside, state.settings.queenside) = state.castling_preferences;
        state.analysis = None;
        state.error = None;
        state.auto_mode = false;
        state.status = if color.is_some() {
            "New game ready"
        } else {
            "Choose your color"
        }
        .into();
        self.save(&state);
        Ok(())
    }
    pub fn authorize_game(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        if matches!(
            state.operation,
            Some("play" | "auto" | "reload_auto" | "bullet_practice")
        ) {
            return Err("Stop before authorizing a new shared board".into());
        }
        state.authorized_game = true;
        Ok(())
    }

    pub fn clear_calibration(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        if self.closed.load(Ordering::Acquire) || state.busy {
            return Err("Wait for the current operation before resetting calibration".into());
        }
        state.calibration = None;
        self.save(&state);
        Ok(())
    }

    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    fn invalidate_calibration(
        &self,
        state: &mut State,
        board: chesspilot_core::board::BoardGeometry,
        source: CaptureBounds,
    ) {
        if state.calibration.is_some_and(|saved| {
            !vision::calibration_matches(saved, board, source.width, source.height)
        }) {
            state.calibration = None;
            self.save(state);
        }
    }

    pub fn dismiss_restart(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        if self.closed.load(Ordering::Acquire) || state.busy || !state.new_game_hint {
            return Err("There is no pending new game to dismiss".into());
        }
        state.new_game_hint = false;
        state.turn_confirmed = false;
        state.recognition.dismissed_opening = true;
        state.recognition.pause();
        Ok(())
    }

    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    pub fn scan_board(self: &Arc<Self>, mode: ScanMode) -> Result<(), String> {
        self.launch(mode.operation(), move |session, id| {
            use crate::desktop;
            use std::time::{Duration, Instant};

            let (previous, saved) = {
                let state = lock(&session.state);
                if mode == ScanMode::ConfirmRestart && !state.new_game_hint {
                    return Err("There is no pending new game to confirm".into());
                }
                (
                    state.history_valid.then(|| state.game.last_fen.clone()),
                    state.calibration,
                )
            };
            let mut vision = lock(&session.vision);
            let reader = vision.as_mut().ok_or("Board detector is unavailable")?;
            let (mut capture, _) = desktop::open()?;
            reader.calibrate(if mode == ScanMode::Calibrate {
                None
            } else {
                saved
            });
            let (board, orientation, source) = crate::recognition::stable_board(
                &mut capture,
                reader,
                previous.as_deref(),
                &session.cancelled,
                Instant::now() + Duration::from_secs(3),
            )?;
            use desktop::Capture;
            let mut state = lock(&session.state);
            if session.generation.load(Ordering::Acquire) != id {
                return Ok(());
            }
            capture.validate_board(board.geometry)?;
            session.accept_scan(
                &mut state,
                mode,
                Observation {
                    board,
                    orientation,
                    source,
                },
            )?;
            Ok(())
        })
    }

    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    fn reload_prepare(&self, id: u64) -> Result<bool, String> {
        use crate::desktop::{self, Capture};
        use std::time::{Duration, Instant};
        let (previous, calibration) = {
            let state = lock(&self.state);
            (
                state.history_valid.then(|| state.game.last_fen.clone()),
                state.calibration,
            )
        };
        let (mut capture, _) = desktop::open()?;
        let mut detector = lock(&self.vision);
        let reader = detector.as_mut().ok_or("Board detector is unavailable")?;
        reader.calibrate(calibration);
        let (board, orientation, source) = crate::recognition::stable_board(
            &mut capture,
            reader,
            previous.as_deref(),
            &self.cancelled,
            Instant::now() + Duration::from_secs(3),
        )?;
        capture.validate_board(board.geometry)?;
        let mut state = lock(&self.state);
        if self.generation.load(Ordering::Acquire) != id
            || self.cancelled.load(Ordering::Acquire)
            || !state.authorized_game
            || !state.capture_ready
        {
            return Ok(false);
        }
        self.accept_scan(
            &mut state,
            ScanMode::Reload,
            Observation {
                board,
                orientation,
                source,
            },
        )?;
        if self.generation.load(Ordering::Acquire) != id {
            // An implicit new-game reset can change the capture generation. Do not
            // carry a start request across that boundary.
            return Ok(false);
        }
        if let Some(bottom) = reload_side(&state) {
            state.game.color_indicator = Some(bottom);
            state.manual_color = false;
            state.auto_mode = true;
            state.status = "Board and side confirmed; starting Auto".into();
            return Ok(true);
        }
        state.status = "Reload paused: turn or orientation not confirmed".into();
        Ok(false)
    }

    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    fn accept_scan(
        &self,
        state: &mut State,
        mode: ScanMode,
        observation: Observation,
    ) -> Result<(), String> {
        use crate::recognition::{self, placement, INITIAL};
        let Observation {
            board,
            orientation,
            source,
        } = &observation;
        let geometry = board.geometry;
        let source = *source;
        let bottom = *orientation;
        let initial = orientation.is_some() && placement(&board.fen) == placement(INITIAL);
        let previous = state.game.last_fen.clone();
        let restart = initial
            && !previous.is_empty()
            && (!state.history_valid || placement(&previous) != placement(&board.fen));

        if mode == ScanMode::ConfirmRestart && !initial {
            return Err("Show the opening position to confirm the new game".into());
        }
        let proposed_fen = if restart {
            let decision = recognition::restart(
                state.game_result.is_some(),
                state.recognition.failures() >= 2,
                &previous,
            );
            if mode == ScanMode::ConfirmRestart || decision == recognition::Restart::Confirm {
                #[cfg(target_os = "android")]
                crate::android::bridge().reset_game()?;
                let color = if state.bottom_convention && !state.manual_color {
                    None
                } else {
                    state.game.color_indicator
                };
                clear_game(state, color);
                (state.settings.kingside, state.settings.queenside) = state.castling_preferences;
                state.analysis = None;
                self.generation.fetch_add(1, Ordering::AcqRel);
                self.save(state);
                Some(INITIAL.into())
            } else {
                state.turn_confirmed = false;
                state.new_game_hint = !state.recognition.dismissed_opening;
                let message = if state.new_game_hint {
                    "Opening found. Confirm or dismiss the new game."
                } else {
                    "New game dismissed. Reset to start a different game."
                };
                state
                    .recognition
                    .observed(Outcome::Restart, observation, message);
                return Ok(());
            }
        } else if initial {
            Some(
                if state.history_valid && placement(&previous) == placement(INITIAL) {
                    previous.clone()
                } else {
                    INITIAL.into()
                },
            )
        } else if bottom.is_some()
            && (mode == ScanMode::Reload
                || state.orientation.is_none_or(|known| Some(known) == bottom))
        {
            if state.history_valid && !previous.is_empty() {
                if placement(&previous) == placement(&board.fen) {
                    Some(previous.clone())
                } else {
                    recognition::recover_legal_context(&previous, &board.fen)
                }
            } else if previous.is_empty() {
                recognition::recover_legal_context(INITIAL, &board.fen)
            } else {
                // An interrupted or invalidated session is not a fresh opening.
                None
            }
        } else {
            None
        };

        if let Some(fen) = proposed_fen {
            confirm(
                state,
                KnownPosition {
                    fen,
                    geometry,
                    source,
                },
            )?;
            if previous.is_empty() && !initial {
                state.rule50_known = true;
            }
            state.orientation = bottom;
            if state.bottom_convention
                && !state.manual_color
                && state.game.color_indicator.is_none()
            {
                state.game.color_indicator = bottom;
            }
            state
                .recognition
                .observed(Outcome::Confirmed, observation, "Board position confirmed");
        } else {
            let (outcome, message) = if state.history_valid && !previous.is_empty() {
                (
                    Outcome::Conflict,
                    "Position differs from confirmed game. Reset to start a new game.",
                )
            } else {
                (
                    Outcome::Context,
                    "Choose your side. Press Play only on your turn with your pieces at the bottom.",
                )
            };
            state.recognition.observed(outcome, observation, message);
            state.turn_confirmed = false;
        }
        state.new_game_hint = false;
        state.recognition.dismissed_opening = false;

        if mode == ScanMode::Calibrate {
            state.calibration = Some(vision::calibrated_region(
                geometry,
                source.width,
                source.height,
            ));
            self.save(state);
        } else {
            self.invalidate_calibration(state, geometry, source);
        }
        Ok(())
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    pub fn scan_board(self: &Arc<Self>, _mode: ScanMode) -> Result<(), String> {
        Err("Board capture is unavailable on this platform".into())
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        #[cfg(target_os = "android")]
        crate::android::bridge().cancel_pending();
    }
    pub fn stop(&self) {
        let mut s = lock(&self.state);
        self.stop_locked(&mut s);
    }
    fn stop_locked(&self, s: &mut State) {
        s.tablebase.clear_position();
        s.intelligence.clear_position();
        self.cancel();
        self.practice.stop();
        self.generation.fetch_add(1, Ordering::AcqRel);
        s.auto_mode = false;
        if s.search_phase == Some("searching") {
            s.search_phase = Some("interrupted");
        }
        s.ponder.active = false;
        s.recognition.pause();
        if s.input_in_flight {
            s.history_valid = false;
        }
        s.status = if s.busy { "Stopping..." } else { "Stopped" }.into();
    }
    pub fn capture_lost(&self, reason: &str) {
        log::warn!(target:"capture","Capture lost: {reason}");
        let mut s = lock(&self.state);
        self.stop_locked(&mut s);
        s.capture_ready = false;
        s.analysis = None;
        s.search_identity = None;
        s.tablebase.clear_position();
        s.authorized_game = !cfg!(target_os = "android");
        s.orientation = None;
        s.turn_confirmed = false;
        s.recognition = ScanState::default();
        if reason.contains("changed") {
            s.calibration = None;
            self.save(&s);
        }
        s.history_valid = false;
        s.status = "Capture stopped; reconnect to continue".into();
        s.error = Some(reason.chars().take(512).collect());
    }
    fn launch(
        self: &Arc<Self>,
        operation: &'static str,
        task: impl FnOnce(&Arc<Self>, u64) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let scanning = matches!(operation, "scan" | "recognition_auto");
        let mut slot = lock(&self.worker);
        let id;
        {
            let mut state = lock(&self.state);
            if self.closed.load(Ordering::Acquire) {
                return Err("Session is closed".into());
            }
            if state.busy {
                return Err("A native operation is already running".into());
            }
            if operation == "bullet_practice" && (!state.engine_ready || state.capture_ready) {
                return Err(
                    "Initialize Stockfish and turn off screen sharing to use local practice".into(),
                );
            }
            if scanning && (!state.capture_ready || !state.authorized_game) {
                return Err("Share a permitted board before scanning".into());
            }
            if operation == "recognition_auto"
                && (!state.auto_recognition
                    || state.new_game_hint
                    || !state.recognition.can_start(std::time::Instant::now()))
            {
                return Err("Automatic recognition is not due".into());
            }
            if matches!(operation, "play" | "auto" | "reload_auto") {
                if !state.authorized_game {
                    return Err(
                        "Confirm this is a local or engine-permitted game before sharing".into(),
                    );
                }
                if cfg!(target_os = "android")
                    && operation != "reload_auto"
                    && !state.turn_confirmed
                    && !can_resume_untracked(&state)
                {
                    return Err("Show a known board and scan before playing".into());
                }
                if cfg!(target_os = "android") && state.new_game_hint {
                    return Err("Confirm the new game on the overlay before playing".into());
                }
                if !state.engine_ready || !state.capture_ready {
                    return Err("Initialize the engine and board capture first".into());
                }
                if state.game_result.is_some() {
                    return Err("This game is over. Choose New game to play again".into());
                }
                if operation != "reload_auto" && state.game.color_indicator.is_none() {
                    return Err("Choose your color first".into());
                }
            }
            state.busy = true;
            state.auto_mode = operation == "auto";
            state.input_in_flight = false;
            state.operation = Some(operation);
            state.tablebase.clear_position();
            state.game_lookup = matches!(operation, "play" | "auto" | "reload_auto");
            if !scanning {
                state.intelligence.clear_position();
            }
            if !scanning {
                state.error = None;
            }
            state.download = None;
            self.cancelled.store(false, Ordering::Release);
            id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        }
        if let Some(old) = slot.take() {
            let _ = old.join();
        }
        let session = self.clone();
        log::info!(target:"session","Starting {operation} generation {id}");
        match thread::Builder::new()
            .name("chesspilot-session".into())
            .spawn(move || {
                let started=std::time::Instant::now();
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&session, id)))
                        .unwrap_or_else(|_| Err("Native operation panicked".into()));
                let scan_failed = result.is_err();
                let mut state = lock(&session.state);
                if session.generation.load(Ordering::Acquire) == id {
                    if let Err(error) = result {
                        if scanning {
                            state.turn_confirmed = false;
                            state.recognition.failed(error.clone(), std::time::Instant::now());
                            log::warn!(target:"recognition","Scan generation {id}, failure {}: {error}", state.recognition.failures());
                        } else {
                        log::error!(target:"session","{operation} generation {id} failed: {error}");
                        state.status = error.clone();
                        state.error = Some(error);
                        }
                    }
                } else if state.status == "Stopping..."
                {
                    state.status = "Stopped".into();
                }
                state.busy = false;
                if state.search_phase == Some("searching") {
                    state.search_phase = Some("interrupted");
                }
                if scanning {
                    let superseded = session.generation.load(Ordering::Acquire) != id
                        && session.cancelled.load(Ordering::Acquire);
                    let outcome = if superseded {
                        Outcome::Cancelled.code()
                    } else if scan_failed {
                        Outcome::Retry.code()
                    } else {
                        state.recognition.outcome.code()
                    };
                    log::info!(target:"recognition","{operation} generation {id}: outcome={outcome} elapsed_ms={} turn_confirmed={} failures={} explicitly_paused={} action={} reason={}",
                        started.elapsed().as_millis(),state.turn_confirmed,state.recognition.failures(),
                        state.recognition.explicitly_paused(),recognition_action(&state),state.recognition.status.as_deref().unwrap_or("none"));
                } else {
                    log::info!(target:"session","{operation} generation {id} ended after {:?}: {}",started.elapsed(),state.status);
                }
                state.auto_mode = false;
                if state.input_in_flight {
                    state.history_valid = false;
                    state.input_in_flight = false;
                }
                state.operation = None;
            }) {
            Ok(worker) => {
                *slot = Some(worker);
                Ok(())
            }
            Err(error) => {
                let mut state = lock(&self.state);
                state.busy = false;
                state.auto_mode = false;
                state.operation = None;
                if scanning {
                    state.recognition.failed("Could not start board scan".into(), std::time::Instant::now());
                }
                Err(error.to_string())
            }
        }
    }
    pub(crate) fn practice_status(&self) -> Value {
        self.practice.status()
    }

    pub(crate) fn practice_stop(&self) {
        let mut state = lock(&self.state);
        if state.operation == Some("bullet_practice") {
            self.stop_locked(&mut state);
        }
    }

    pub(crate) fn practice_play(&self, game_id: u64, ply: u64, uci: &str) -> Result<(), String> {
        if !uci.is_ascii() || !(4..=5).contains(&uci.len()) {
            return Err("Invalid move".into());
        }
        let mv = uci
            .parse::<chess::ChessMove>()
            .map_err(|_| "Invalid move")?;
        let mut slot = self.practice.lock();
        let game = slot.as_mut().ok_or("Start a local game first")?;
        if self.cancelled.load(Ordering::Acquire)
            || game.id != game_id
            || game.side() != game.human
            || game.position.history().len() as u64 != ply
            || !game.apply(mv, std::time::Instant::now())
        {
            return Err("Not a legal move in the current position".into());
        }
        self.practice.moved.notify_one();
        Ok(())
    }

    pub(crate) fn practice_start(
        self: &Arc<Self>,
        black: bool,
        base: u64,
        increment: u64,
    ) -> Result<u64, String> {
        if !matches!((base, increment), (60, 0) | (60, 1) | (120, 1)) {
            return Err("Unsupported Bullet clock".into());
        }
        let game_id = self.practice.serial.fetch_add(1, Ordering::Relaxed) + 1;
        self.launch("bullet_practice", move |session, id| {
            use std::time::Instant;
            {
                let mut slot = session.practice.lock();
                if session.cancelled.load(Ordering::Acquire) {
                    return Ok(());
                }
                *slot = Some(crate::practice::Game::new(
                    game_id,
                    if black {
                        chess::Color::Black
                    } else {
                        chess::Color::White
                    },
                    base,
                    increment,
                ));
            }
            loop {
                let (position, started, budget) = {
                    let mut slot = session.practice.lock();
                    loop {
                        let Some(game) = slot.as_mut() else {
                            return Ok(());
                        };
                        game.check_clock();
                        if game.result.is_some() || session.cancelled.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        if game.side() != game.human {
                            break (game.position.clone(), game.turn_started, game.budget());
                        }
                        let remaining = game.remaining();
                        slot = session
                            .practice
                            .moved
                            .wait_timeout(slot, remaining)
                            .unwrap_or_else(|error| error.into_inner())
                            .0;
                    }
                };
                let analysed = {
                    let mut engine = lock(&session.engine);
                    let dispatched = Instant::now();
                    let engine = engine.as_mut().ok_or("Stockfish is unavailable")?;
                    let analysis = if budget.search.is_zero() {
                        Err(std::io::Error::other("No time left to search"))
                    } else {
                        engine.practice_reply(&position, budget.search, &session.cancelled)
                    };
                    (dispatched, Instant::now(), analysis)
                };
                let (dispatched, finished, analysis) = analysed;
                let mut slot = session.practice.lock();
                let game = slot.as_mut().ok_or("Local game ended")?;
                if session.cancelled.load(Ordering::Acquire)
                    || session.generation.load(Ordering::Acquire) != id
                    || game.position != position
                {
                    return Ok(());
                }
                game.check_clock();
                if game.result.is_some() {
                    return Ok(());
                }
                let (analysis, cached) = match analysis {
                    Ok(result) => result,
                    Err(err) => {
                        game.end("Stockfish could not complete a reply");
                        return Err(err.to_string());
                    }
                };
                let mv = analysis.best_move.as_deref().and_then(|mv| mv.parse().ok());
                if !mv.is_some_and(|mv| game.apply(mv, Instant::now())) {
                    game.end("Stockfish did not return a legal reply");
                    return Ok(());
                }
                game.reply = Some(json!({
                    "dispatch_us":dispatched.duration_since(started).as_micros(),
                    "search_us":if cached { 0 } else { finished.duration_since(dispatched).as_micros() },
                    "lookup_us":cached.then(|| finished.duration_since(dispatched).as_micros()),
                    "total_us":started.elapsed().as_micros(),
                    "depth":analysis.depth,
                    "score":score(analysis.score),
                    "source":if cached { "Exact opening cache" } else { "Stockfish local" },
                    "pondering":false,
                }));
            }
        })?;
        Ok(game_id)
    }

    pub fn initialize_engine(self: &Arc<Self>, args: &Value) -> Result<(), String> {
        self.initialize(args, false)
    }
    pub fn initialize(self: &Arc<Self>, args: &Value, with_capture: bool) -> Result<(), String> {
        let path = args
            .get("engine_path")
            .map(|v| v.as_str().map(PathBuf::from).ok_or("Expected engine path"))
            .transpose()?;
        let config = args
            .get("config_path")
            .map(|v| v.as_str().map(PathBuf::from).ok_or("Expected config path"))
            .transpose()?;
        let fallback = args
            .get("fallback_engine_path")
            .map(|v| {
                v.as_str()
                    .map(PathBuf::from)
                    .ok_or("Expected fallback engine path")
            })
            .transpose()?;
        let working_directory = args
            .get("engine_working_directory")
            .map(|v| {
                v.as_str()
                    .map(PathBuf::from)
                    .ok_or("Expected engine working directory")
            })
            .transpose()?;
        if working_directory.as_ref().is_some_and(|p| !p.is_absolute()) {
            return Err("Engine working directory must be absolute".into());
        }
        let args = args.clone();
        self.launch(
            if with_capture {
                "initialize"
            } else {
                "initialize_engine"
            },
            move |session, id| {
                let config = config
                    .map(Ok)
                    .unwrap_or_else(resources::default_config_path)
                    .map_err(|e| e.to_string())?;
                let options = resources::load_options(&config).map_err(|e| e.to_string())?;
                let path = match path {
                    Some(path) => path,
                    None => crate::installer::ensure_stockfish(&session.cancelled, |progress| {
                        let mut state = lock(&session.state);
                        if session.generation.load(Ordering::Acquire) == id {
                            state.status = progress["stage"]
                                .as_str()
                                .unwrap_or("Preparing engine")
                                .into();
                            state.download = Some(progress);
                        }
                    })?,
                };
                if session.cancelled.load(Ordering::Acquire) {
                    return Err("Engine setup cancelled".into());
                }
                {
                    let mut state = lock(&session.state);
                    if session.generation.load(Ordering::Acquire) != id {
                        return Ok(());
                    }
                    state.status = "Initializing Stockfish...".into();
                    state.engine_ready = false;
                }
                let old = lock(&session.engine).take();
                drop(old);
                let preferences = lock(&session.state).engine_preferences.clone();
                let start = |path: &std::path::Path| -> Result<EngineService, String> {
                    let mut command=Command::new(path);
                    if let Some(directory)=&working_directory { command.current_dir(directory); }
                    let mut engine=EngineService::new(command,options.clone(),Timeouts::default()).map_err(|e|e.to_string())?;
                    if cfg!(target_os = "android") {
                        engine.tune(preferences.threads, preferences.hash, &session.cancelled).map_err(|e|e.to_string())?;
                    }
                    engine.initialize(&session.cancelled).map_err(|e|e.to_string())?;
                    if path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("libstockfish_dev")) {
                        // Stockfish lazily verifies and loads its full network on the first search.
                        let verified = engine.get_best_move(1, crate::recognition::INITIAL, &session.cancelled, |_, _| {})
                            .map_err(|e|e.to_string())?;
                        if verified.best_move.is_none() {
                            return Err("Development NNUE probe produced no legal move".into());
                        }
                    }
                    Ok(engine)
                };
                let (engine, used_path, fallback_reason)=match start(&path) {
                    Ok(engine)=>(engine, path, None),
                    Err(error)=> {
                        if session.cancelled.load(Ordering::Acquire) { return Err("Engine setup cancelled".into()); }
                        match fallback.filter(|p|p!=&path) {
                            Some(fallback)=> {
                                log::warn!(target:"setup","Optimized engine startup failed: {error}; trying {}",fallback.display());
                                let engine = start(&fallback).map_err(|e|format!("Engine startup failed: {error}; baseline fallback: {e}"))?;
                                (engine, fallback, Some(error))
                            },
                            None=>return Err(error),
                        }
                    }
                };
                {
                    let mut state = lock(&session.state);
                    if session.generation.load(Ordering::Acquire) != id {
                        return Ok(());
                    }
                    state.engine_name = engine.identity.clone();
                    state.engine_network_name = engine.network_name.clone();
                    state.engine_variant = match used_path.file_name().and_then(|name| name.to_str()) {
                        Some("libstockfish_dotprod.so" | "libstockfish_dev_dotprod.so") => Some("ARM64 dot product"),
                        Some("libstockfish.so" | "libstockfish_dev.so") => match std::env::consts::ARCH {
                            "aarch64" => Some("ARM64 baseline"),
                            "arm" => Some("ARMv7 baseline"),
                            "x86_64" => Some("x86-64 baseline"),
                            _ => None,
                        },
                        _ => None,
                    };
                    state.engine_executable = used_path.file_name().map(|name| name.to_string_lossy().into_owned());
                    state.engine_fallback = fallback_reason.or_else(|| {
                        args["engine_selection_note"].as_str().map(str::to_owned)
                    });
                    state.ponder = PonderStatus::default();
                    state.startup_ms = engine.startup_ms;
                    *lock(&session.engine) = Some(engine);
                    state.engine_ready = true;
                    state.status = "Stockfish ready".into();
                    state.download = None;
                }
                if with_capture {
                    session.load_capture(id, &args)?;
                }
                Ok(())
            },
        )
    }
    fn load_capture(&self, id: u64, args: &Value) -> Result<(), String> {
        {
            let mut state = lock(&self.state);
            if self.generation.load(Ordering::Acquire) != id {
                return Ok(());
            }
            state.capture_ready = false;
            state.status = "Initializing board detection...".into();
        }
        *lock(&self.vision) = None;
        let path = |key| -> Result<Option<&str>, String> {
            args.get(key)
                .map(|v| v.as_str().ok_or_else(|| format!("Expected {key} string")))
                .transpose()
        };
        let (model, runtime) = resources::vision_paths(path("model_path")?, path("runtime_path")?)
            .map_err(|e| e.to_string())?;
        let mut reader = BoardReader::new(OnnxPredictor::load(&model, &runtime)?);
        reader.calibrate(lock(&self.state).calibration);
        #[cfg(any(windows, target_os = "linux", target_os = "android"))]
        {
            use crate::desktop::Capture;
            let (mut capture, _input) = crate::desktop::open()?;
            capture.capture()?;
        }
        if !crate::desktop::SUPPORTED {
            return Err("Native capture/input for this platform is not connected yet".into());
        }
        let mut state = lock(&self.state);
        if self.generation.load(Ordering::Acquire) != id {
            return Ok(());
        }
        *lock(&self.vision) = Some(reader);
        state.capture_ready = true;
        state.status = "Screen capture ready".into();
        Ok(())
    }
    pub fn initialize_capture(self: &Arc<Self>, args: &Value) -> Result<(), String> {
        let args = args.clone();
        self.launch("initialize_capture", move |session, id| {
            session.load_capture(id, &args)
        })
    }
    pub fn play(self: &Arc<Self>, args: &Value) -> Result<(), String> {
        let target = args
            .get("return_target")
            .map(crate::desktop::return_target::ReturnTarget::parse)
            .transpose()?;
        if cfg!(target_os = "android") && target.is_some() {
            return Err("Android has no desktop pointer".into());
        }
        self.run_moves(false, target, false)
    }
    pub fn start_auto(self: &Arc<Self>) -> Result<(), String> {
        self.run_moves(true, None, false)
    }
    pub fn reload_auto(self: &Arc<Self>) -> Result<(), String> {
        self.run_moves(true, None, true)
    }
    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    fn record_outcome(
        &self,
        state: &mut State,
        outcome: MoveOutcome,
        id: u64,
    ) -> Result<(), String> {
        played(state, outcome)?;
        if state.game_result.is_some() {
            state.tablebase.clear_position();
            let result = state.game_result;
            state.history.finish(result);
            self.save(state);
        } else if state.authorized_game && state.history_valid && state.rule50_known {
            let live = !matches!(
                state.engine_preferences.profile,
                "bullet" | "bullet_extreme"
            );
            if state.tablebase.consider(&state.game.last_fen, id, live) {
                state.history.record_cloud_result();
            }
        }
        Ok(())
    }
    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    fn progress(&self, id: u64, target_depth: u32, progress: Progress) -> Result<(), String> {
        let mut state = lock(&self.state);
        if self.generation.load(Ordering::Acquire) != id {
            return Ok(());
        }
        match progress {
            Progress::Ponder(status) => update_ponder(&mut state, status),
            Progress::Status(status) => {
                log::debug!(target:"session", "Generation {id}: {status}");
                state.status = status.into();
            }
            Progress::Dispatching => {
                state.tablebase.clear_position();
                state.input_in_flight = true;
                state.status = "Playing move...".into();
            }
            Progress::Analysis(analysis) => {
                if publish_search(&mut state, &analysis) {
                    state.status = format!("Processing... Depth {}/{target_depth}", analysis.depth);
                }
            }
            Progress::Candidate(analysis) => {
                log::debug!(target:"timing","engine_decision generation={id} search={} move={:?}", state.search_sequence, analysis.best_move);
                state.search_phase = Some("completed");
                state.ponder.active = false;
                state.analysis = Some(analysis);
            }
            Progress::Observed(position) => {
                state.tablebase.clear_position();
                confirm(&mut state, position)?;
            }
            Progress::Position(position) => {
                self.invalidate_calibration(&mut state, position.geometry, position.source);
                state.analysis = None;
                state.search_sequence = state.search_sequence.wrapping_add(1);
                state.search_identity = Some((id, position.fen.clone()));
                state.search_phase = Some("searching");
                state.search_published = None;
                state.timing = None;
                let live = !matches!(
                    state.engine_preferences.profile,
                    "bullet" | "bullet_extreme"
                );
                if state.authorized_game && state.history_valid && state.rule50_known {
                    if state.tablebase.consider(&position.fen, id, live) {
                        state.history.record_cloud_result();
                    }
                }
                if !state.history_valid || state.game.last_fen.is_empty() {
                    if !state.game.last_fen.is_empty() {
                        state.history.finish(None);
                        self.save(&state);
                    }
                    confirm(&mut state, position)?;
                }
            }
            Progress::Played(outcome) => {
                self.record_outcome(&mut state, outcome, id)?;
            }
            Progress::Timing {
                recognition_ms,
                validation_ms,
                confirmed_ms,
            } => {
                state.timing = Some(
                    json!({"recognition_ms":recognition_ms,"validation_ms":validation_ms,
                    "confirmed_ms":confirmed_ms,"generation":id}),
                );
            }
            Progress::Terminal => {
                state.tablebase.clear_position();
                state.history_valid = false;
                let score = state.analysis.as_ref().and_then(|analysis| analysis.score);
                finish_game(&mut state, score);
                let result = state.game_result;
                state.history.finish(result);
                self.save(&state);
            }
        }
        Ok(())
    }
    fn run_moves(
        self: &Arc<Self>,
        automatic: bool,
        return_target: Option<crate::desktop::return_target::ReturnTarget>,
        reload: bool,
    ) -> Result<(), String> {
        #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
        {
            let _ = (automatic, return_target, reload);
            Err("Native capture/input for this platform is not connected yet".into())
        }
        #[cfg(any(windows, target_os = "linux", target_os = "android"))]
        {
            self.launch(
                if reload { "reload_auto" } else if automatic { "auto" } else { "play" },
                move |session, id| {
                    let _owner =
                        match DESKTOP_INPUT_OWNER.try_lock() {
                            Ok(owner) => owner,
                            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
                            Err(std::sync::TryLockError::WouldBlock) => return Err(
                                "Another session is controlling the desktop; wait for it to finish"
                                    .into(),
                            ),
                        };
                    use crate::controller::{self, Automation, Perception};
                    if reload && !session.reload_prepare(id)? {
                        return Ok(());
                    }
                    let (settings, color, mut position, preferences, mut bottom, calibration) = {
                        let state = lock(&session.state);
                        if session.generation.load(Ordering::Acquire) != id {
                            return Ok(());
                        }
                        (
                            state.settings.clone(),
                            state
                                .game
                                .color_indicator
                                .ok_or("Choose your color first")?,
                            known_position(&state),
                            state.engine_preferences.clone(),
                            state.orientation,
                            state.calibration,
                        )
                    };
                    let mut vision = lock(&session.vision);
                    let (mut capture, mut input) = crate::desktop::open()?;
                    use crate::desktop::Capture as _;
                    let fresh_replies = automatic && capture.enable_fresh_replies();
                    let extreme = fresh_replies && preferences.profile == "bullet_extreme";
                    capture.set_fast_execution(extreme);
                    if fresh_replies {
                        log::info!(target:"recognition","Using verified offline fresh-frame mode; Extreme gesture profile={extreme}");
                    }
                    let reader = vision.as_mut().ok_or("Board detector is unavailable")?;
                    reader.calibrate(calibration);
                    if cfg!(target_os = "android") && position.is_none() {
                        use crate::desktop::Capture;
                        use std::time::{Duration, Instant};
                        let (board, orientation, source) = crate::recognition::stable_board(
                            &mut capture, reader, None, &session.cancelled,
                            Instant::now() + Duration::from_secs(3),
                        )?;
                        capture.validate_board(board.geometry)?;
                        let mut state = lock(&session.state);
                        if session.generation.load(Ordering::Acquire) != id
                            || session.cancelled.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        position = Some(resume_untracked(&mut state, &Observation { board, orientation, source })?);
                        bottom = state.orientation;
                    }
                    let mut source = Perception {
                        capture,
                        reader,
                        bottom,
                        confirmed: None,
                    };
                    let mut engine = lock(&session.engine);
                    let mut progress_error = None;
                    let mut progress = |event| {
                        if let Err(error) = session.progress(id, settings.depth, event) {
                            progress_error = Some(error);
                            session.cancel();
                        }
                    };
                    let engine = engine.as_mut().ok_or("Engine is unavailable")?;
                    engine.mode = if extreme && matches!(preferences.mode, crate::engine::SearchMode::Adaptive { .. }) {
                        crate::engine::SearchMode::Time(250)
                    } else {
                        preferences.mode
                    };
                    engine.pondering_enabled = preferences.ponder && !matches!(preferences.mode, crate::engine::SearchMode::Depth);
                    if cfg!(target_os = "android") {
                        engine.tune(preferences.threads, preferences.hash, &session.cancelled).map_err(|e| e.to_string())?;
                    }
                    let result = if automatic {
                        controller::auto_play(
                            &mut source,
                            &mut input,
                            engine,
                            controller::AutoRequest {
                                settings: &settings,
                                color,
                                position,
                            },
                            &session.cancelled,
                            &mut progress,
                        )
                        .map(|_| None)
                    } else {
                        controller::play_position(
                            &mut source,
                            &mut input,
                            engine,
                            controller::PlayRequest {
                                settings: &settings,
                                color,
                                known_position: position.as_ref(),
                            },
                            &session.cancelled,
                            &mut progress,
                        )
                        .map(Some)
                    };
                    let _ = engine.clear_ponder();
                    update_ponder(&mut lock(&session.state), engine.ponder_status());
                    if let (Ok(Some(outcome)),Some(target))=(&result,return_target) {
                        if outcome.confirmed_fen.is_some() && !session.cancelled.load(Ordering::Acquire) {
                            if let Err(error)=input.return_pointer(target,&session.cancelled) {
                                log::warn!(target:"input","Move verified; pointer return skipped: {error}");
                            }
                        }
                    }
                    let mut state = lock(&session.state);
                    if session.generation.load(Ordering::Acquire) != id {
                        return Ok(());
                    }
                    if let Some(error) = progress_error {
                        return Err(error);
                    }
                    match result {
                        Ok(Some(outcome)) => session.record_outcome(&mut state, outcome, id),
                        Ok(None) => Ok(()),
                        Err(error) => {
                            move_failed(&mut state, &error);
                            Err(error.to_string())
                        }
                    }
                },
            )
        }
    }
    pub fn benchmark_engine(self: &Arc<Self>, compare_threads: bool) -> Result<(), String> {
        if !lock(&self.state).engine_ready {
            return Err("Initialize Stockfish first".into());
        }
        self.launch("benchmark", move |session, id| {
            let preferences = lock(&session.state).engine_preferences.clone();
            let mut owner = lock(&session.engine);
            let engine = owner.as_mut().ok_or("Engine is unavailable")?;
            let previous = engine.mode;
            engine.mode = crate::engine::SearchMode::Time(250);
            let positions = [
                ("Opening", crate::recognition::INITIAL),
                (
                    "Middlegame",
                    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
                ),
                ("Endgame", "8/5pk1/6p1/7p/4P2P/5PP1/6K1/8 w - - 0 1"),
            ];
            let current = [preferences.threads];
            let threads = if compare_threads {
                &[1, 2, 4, 6, 8][..]
            } else {
                &current[..]
            };
            let result = (|| -> std::io::Result<Vec<Value>> {
                let mut samples = Vec::with_capacity(positions.len() * threads.len());
                for &count in threads {
                    engine.tune(count, preferences.hash, &session.cancelled)?;
                    for (position, fen) in positions {
                        engine.clear_hash(&session.cancelled)?;
                        let mut sample = json!({"position":position,"threads":count,
                            "hash_mb":preferences.hash,"budget_ms":250});
                        match engine.get_best_move(15, fen, &session.cancelled, |_, _| {}) {
                            Ok(analysis) => {
                                sample["elapsed_ms"] = json!(analysis.metrics.elapsed_ms);
                                sample["depth"] = json!(analysis.depth);
                                sample["nodes"] = json!(analysis.metrics.nodes);
                                sample["nps"] = json!(analysis.metrics.nps);
                            }
                            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                                sample["status"] = json!("deadline");
                            }
                            Err(error) => return Err(error),
                        }
                        samples.push(sample);
                    }
                }
                Ok(samples)
            })();
            engine.mode = previous;
            let restored = engine.tune(preferences.threads, preferences.hash, &session.cancelled);
            let mut state = lock(&session.state);
            if session.generation.load(Ordering::Acquire) == id {
                state.benchmark = Some(json!(result.map_err(|error| error.to_string())?));
                restored.map_err(|error| error.to_string())?;
                state.status = "Benchmark complete".into();
            }
            Ok(())
        })
    }

    pub fn analyze(self: &Arc<Self>, fen: String) -> Result<(), String> {
        self.analyze_position(AnalysisSource::Local(fen))
    }

    pub fn review_position(self: &Arc<Self>, id: u64, ply: usize) -> Result<(), String> {
        self.analyze_position(AnalysisSource::Saved { id, ply })
    }

    fn analyze_position(self: &Arc<Self>, source: AnalysisSource) -> Result<(), String> {
        if !lock(&self.state).engine_ready {
            return Err("Initialize Stockfish first".into());
        }
        self.launch("analyze", move |session, id| {
            let (fen, depth, preferences) = {
                let mut state = lock(&session.state);
                if session.generation.load(Ordering::Acquire) != id {
                    return Ok(());
                }
                state.analysis = None;
                state.tablebase.clear_position();
                let fen = match source {
                    AnalysisSource::Local(fen) => fen,
                    AnalysisSource::Saved { id: game, ply } => {
                        let (fen, rule50_known) = state
                            .history
                            .position(game, ply)
                            .ok_or("Saved move not found")?;
                        let fen = fen.to_owned();
                        // Review has no live move deadline. Rust still owns consent and
                        // eligibility, and the engine proceeds independently.
                        if rule50_known {
                            state.tablebase.consider(&fen, id, true);
                        }
                        fen
                    }
                };
                let remote_allowed = !state.capture_ready || state.authorized_game;
                state.intelligence.begin(id, &fen, remote_allowed);
                state.search_sequence = state.search_sequence.wrapping_add(1);
                state.search_identity = Some((id, fen.clone()));
                state.search_phase = Some("searching");
                state.search_published = None;
                (fen, state.settings.depth, state.engine_preferences.clone())
            };
            let mut engine = lock(&session.engine);
            let engine = engine.as_mut().ok_or("Engine is unavailable")?;
            engine.mode = preferences.mode;
            if cfg!(target_os = "android") {
                engine
                    .tune_analysis(
                        preferences.threads,
                        preferences.hash,
                        preferences.analysis_lines,
                        &session.cancelled,
                    )
                    .map_err(|e| e.to_string())?;
            }
            let result =
                engine.get_best_move_with_info(depth, &fen, &session.cancelled, |analysis| {
                    let mut state = lock(&session.state);
                    if session.generation.load(Ordering::Acquire) == id {
                        if publish_search(&mut state, analysis) {
                            state.status = format!("Processing... Depth {}", analysis.depth);
                        }
                    }
                });
            match result {
                Ok(analysis) => {
                    let mut state = lock(&session.state);
                    if session.generation.load(Ordering::Acquire) != id {
                        return Ok(());
                    }
                    if let Some(mv) = &analysis.best_move {
                        state.status = format!("Best move found: {mv}");
                    } else {
                        state.status = "No legal moves in this position".into();
                    }
                    let sample = json!({
                        "source":"local","fen":fen,"engine":state.engine_name,
                        "depth":analysis.depth,"score":score(analysis.score),
                        "pv":analysis.metrics.principal_variation,
                    });
                    state.intelligence.cache(sample);
                    session.save(&state);
                    state.search_phase = Some("completed");
                    state.analysis = Some(analysis);
                    Ok(())
                }
                Err(error) => Err(error.to_string()),
            }
        })
    }
    pub fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.stop();
        {
            let mut state = lock(&self.state);
            let result = state.game_result;
            state.history.finish(result);
            self.save(&state);
        }
        if let Some(worker) = lock(&self.worker).take() {
            let _ = worker.join();
        }
        *lock(&self.engine) = None;
        *lock(&self.vision) = None;
        let mut state = lock(&self.state);
        state.engine_ready = false;
        state.capture_ready = false;
    }
}

#[cfg(all(test, any(windows, target_os = "linux", target_os = "android")))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn castling_checkboxes_follow_confirmed_rights_for_both_colors() {
        for (color, rights, king, queen) in [
            ("w", "Qkq", false, true),
            ("w", "Kkq", true, false),
            ("w", "kq", false, false),
            ("w", "KQq", true, true),
            ("b", "KQq", false, true),
            ("b", "KQk", true, false),
            ("b", "KQ", false, false),
            ("b", "Qkq", true, true),
        ] {
            let session = Session::default();
            session
                .configure(&json!({"color":color,"kingside":true,"queenside":true}))
                .unwrap();
            let position = KnownPosition {
                // Returning to the original squares must not restore lost rights.
                fen: format!("r3k2r/8/8/8/8/8/8/R3K2R w {rights} - 0 1"),
                geometry: chesspilot_core::board::BoardGeometry::new(0., 0., 80.).unwrap(),
                source: CaptureBounds {
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 800,
                },
            };
            confirm(&mut lock(&session.state), position.clone()).unwrap();
            assert_eq!(session.snapshot()["kingside"], king, "{color} {rights}");
            assert_eq!(session.snapshot()["queenside"], queen, "{color} {rights}");
            session
                .configure(&json!({"kingside":true,"queenside":true}))
                .unwrap();
            assert_eq!(session.snapshot()["kingside"], king);
            assert_eq!(session.snapshot()["queenside"], queen);
            session
                .configure(&json!({"kingside":false,"queenside":false}))
                .unwrap();
            confirm(&mut lock(&session.state), position).unwrap();
            assert_eq!(session.snapshot()["kingside"], false);
            assert_eq!(session.snapshot()["queenside"], false);
            session.configure(&json!({"color":null})).unwrap();
            session
                .configure(&json!({"color":color,"kingside":true,"queenside":true}))
                .unwrap();
            assert_eq!(session.snapshot()["kingside"], true);
            assert_eq!(session.snapshot()["queenside"], true);
        }
    }
    #[test]
    fn quick_verified_opponent_reply_preserves_both_plies() {
        let mut state = State::default();
        let geometry = chesspilot_core::board::BoardGeometry::new(0., 0., 80.).unwrap();
        let source = CaptureBounds {
            x: 0,
            y: 0,
            width: 800,
            height: 800,
        };
        confirm(
            &mut state,
            KnownPosition {
                fen: crate::recognition::INITIAL.into(),
                geometry,
                source,
            },
        )
        .unwrap();
        let after_own = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        let after_reply = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
        let analysis = Analysis {
            best_move: Some("e2e4".into()),
            updated_fen: Some(after_own.into()),
            score: None,
            depth: 12,
            stopped: false,
            metrics: Default::default(),
            ponder_move: None,
        };
        played(
            &mut state,
            MoveOutcome {
                analysis,
                confirmed_fen: Some(after_reply.into()),
                intermediate_fen: Some(after_own.into()),
                geometry,
                source,
            },
        )
        .unwrap();
        let moves = state.history.recent_moves();
        assert_eq!(
            moves
                .iter()
                .map(|m| m["san"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["e4", "e5"]
        );
        assert_eq!(state.game.last_fen, after_reply);
    }
    #[test]
    fn game_results_preserve_readiness_and_only_reset_for_a_new_game() {
        for (score, confirmed, expected) in [
            (Some(Score::Mate(1)), true, Some("checkmate")),
            (Some(Score::Mate(-1)), true, None),
            (Some(Score::Mate(3)), true, None),
            (Some(Score::Mate(0)), false, Some("checkmate")),
            (Some(Score::Centipawns(0)), false, Some("stalemate")),
            (None, false, Some("game_over")),
            (None, false, Some("stalemate")),
        ] {
            let session = Arc::new(Session::default());
            session.configure(&json!({"color":"w"})).unwrap();
            {
                let mut state = lock(&session.state);
                state.engine_ready = true;
                state.capture_ready = true;
                if score.is_none() && expected == Some("stalemate") {
                    state.analysis = Some(Analysis {
                        best_move: Some("b6a6".into()),
                        updated_fen: None,
                        score: Some(Score::Centipawns(0)),
                        depth: 10,
                        stopped: false,
                        metrics: Default::default(),
                        ponder_move: None,
                    });
                }
                played(
                    &mut state,
                    MoveOutcome {
                        analysis: Analysis {
                            best_move: confirmed.then(|| "b6b7".into()),
                            updated_fen: None,
                            score,
                            depth: 10,
                            stopped: false,
                            metrics: Default::default(),
                            ponder_move: None,
                        },
                        intermediate_fen: None,
                        confirmed_fen: confirmed.then(|| "k7/1Q6/2K5/8/8/8/8/8 b - - 1 1".into()),
                        geometry: chesspilot_core::board::BoardGeometry::new(0., 0., 80.).unwrap(),
                        source: CaptureBounds {
                            x: 0,
                            y: 0,
                            width: 800,
                            height: 800,
                        },
                    },
                )
                .unwrap();
            }
            assert_eq!(session.snapshot()["game_result"], json!(expected));
            assert_eq!(session.snapshot()["error"], Value::Null);
            if expected.is_some() {
                assert!(session.play(&json!({})).unwrap_err().contains("New game"));
                assert_eq!(session.snapshot()["busy"], false);
                assert_eq!(session.snapshot()["auto_available"], false);
                session
                    .progress(
                        session.generation.load(Ordering::Acquire),
                        10,
                        Progress::Terminal,
                    )
                    .unwrap();
                assert_eq!(session.snapshot()["game_result"], json!(expected));
                session.configure(&json!({"depth":16})).unwrap();
                assert_eq!(session.snapshot()["game_result"], json!(expected));
            }
            session.new_game(&json!({})).unwrap();
            assert_eq!(session.snapshot()["game_result"], Value::Null);
            assert_eq!(session.snapshot()["confirmed_fen"], Value::Null);
            assert_eq!(session.snapshot()["color"], "w");
            assert_eq!(session.snapshot()["engine_ready"], true);
            assert_eq!(session.snapshot()["capture_ready"], true);
        }
    }
    #[test]
    fn repeated_reset_clears_game_history_and_keeps_user_castling_preferences() {
        for (side, next) in [("w", "b"), ("b", "w")] {
            let session = Session::default();
            session
                .configure(&json!({
                    "color":side,"depth":19,"delay":0.6,"mode":"click","kingside":true
                }))
                .unwrap();
            let position = KnownPosition {
                fen: "r3k2r/8/8/8/8/8/8/R3K2R w - - 0 1".into(),
                geometry: chesspilot_core::board::BoardGeometry::new(0., 0., 80.).unwrap(),
                source: CaptureBounds {
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 800,
                },
            };
            let before;
            {
                let mut state = lock(&session.state);
                confirm(&mut state, position.clone()).unwrap();
                state.game.last_fen_by_color[1] = Some("old Black position".into());
                state.error = Some("Board detection failed".into());
                state.auto_mode = true;
                state.analysis = Some(Analysis {
                    best_move: None,
                    updated_fen: None,
                    depth: 10,
                    score: None,
                    stopped: false,
                    metrics: Default::default(),
                    ponder_move: None,
                });
                before = session.generation.load(Ordering::Acquire);
            }
            assert_eq!(session.snapshot()["kingside"], false);
            for args in [json!({}), json!({"color":side}), json!({"color":next})] {
                session.new_game(&args).unwrap();
                session
                    .progress(before, 19, Progress::Observed(position.clone()))
                    .unwrap();
                let next_state = session.snapshot();
                assert_eq!(
                    next_state["color"],
                    args.get("color").cloned().unwrap_or(json!(side))
                );
                assert_eq!(next_state["depth"], 19);
                assert_eq!(next_state["delay"], 0.6);
                assert_eq!(next_state["mode"], "click");
                assert_eq!(next_state["kingside"], true);
                assert_eq!(next_state["queenside"], false);
                for field in [
                    "confirmed_fen",
                    "analysis",
                    "error",
                    "game_result",
                    "operation",
                ] {
                    assert!(next_state[field].is_null(), "{field}");
                }
                for field in ["busy", "auto_mode", "engine_ready", "capture_ready"] {
                    assert_eq!(next_state[field], false, "{field}");
                }
                let state = lock(&session.state);
                assert_eq!(state.game.last_fen_by_color, [None, None]);
                assert!(state.game.geometry.is_none());
                assert!(state.confirmed_source.is_none());
                assert!(!state.history_valid);
            }
        }
    }
    #[test]
    fn calibration_and_recognition_preferences_survive_restart_and_clear() {
        let directory =
            std::env::temp_dir().join(format!("plynova-calibration-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        let calibration = ([50, 60, 460, 470], 540, 720);
        {
            let session = Session::open(Some(path.clone()));
            lock(&session.state).calibration = Some(calibration);
            session
                .configure(&json!({"auto_recognition": false}))
                .unwrap();
        }
        {
            let session = Session::open(Some(path.clone()));
            assert_eq!(lock(&session.state).calibration, Some(calibration));
            assert_eq!(session.snapshot()["auto_recognition"], false);
            session.clear_calibration().unwrap();
        }
        assert_eq!(Session::open(Some(path)).snapshot()["calibrated"], false);
        std::fs::remove_dir_all(directory).unwrap();
    }
    fn midgame_observation() -> (chesspilot_core::detection::DetectedBoard, CaptureBounds) {
        let board = chesspilot_core::detection::DetectedBoard {
            geometry: chesspilot_core::board::BoardGeometry::new(32.0, 64.0, 70.0).unwrap(),
            fen: "4k3/7p/8/8/4P3/8/P7/4K3 w - - 0 1".into(),
        };
        let source = CaptureBounds {
            x: 0,
            y: 0,
            width: 1080,
            height: 2400,
        };
        (board, source)
    }

    #[test]
    fn reload_selects_the_detected_bottom_only_after_authorized_confirmation() {
        let session = Session::default();
        let (mut board, source) = midgame_observation();
        let mut state = lock(&session.state);
        state.authorized_game = true;
        state.capture_ready = true;
        state.engine_ready = true;
        assert_eq!(reload_side(&state), None);
        board.fen = crate::recognition::INITIAL.into();
        session
            .accept_scan(
                &mut state,
                ScanMode::Reload,
                Observation {
                    board,
                    source,
                    orientation: Some(Color::Black),
                },
            )
            .unwrap();
        assert_eq!(reload_side(&state), Some(Color::Black));
        assert!(state.game.last_fen.contains(" w "));
        state.authorized_game = false;
        assert_eq!(reload_side(&state), None);
        state.authorized_game = true;
        state.orientation = None;
        assert_eq!(reload_side(&state), None);
        state.orientation = Some(Color::Black);
        state.turn_confirmed = false;
        assert_eq!(reload_side(&state), None);
    }

    #[test]
    fn reload_does_not_convert_unknown_midgame_into_turn_confirmation() {
        let session = Session::default();
        let (board, source) = midgame_observation();
        let mut state = lock(&session.state);
        state.authorized_game = true;
        state.capture_ready = true;
        state.engine_ready = true;
        session
            .accept_scan(
                &mut state,
                ScanMode::Reload,
                Observation {
                    board,
                    source,
                    orientation: None,
                },
            )
            .unwrap();
        assert!(state.recognition.outcome == Outcome::Context);
        assert_eq!(reload_side(&state), None);
        assert!(state.game.last_fen.is_empty());
    }

    #[test]
    fn first_move_and_legal_reply_preserve_confirmation_without_review() {
        const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        const AFTER_E5: &str = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
        for from_opening in [true, false] {
            let session = Session::default();
            let (board, source) = midgame_observation();
            let mut state = lock(&session.state);
            state.capture_ready = true;
            state.game.color_indicator = Some(Color::White);
            let observation = |fen: &str| Observation {
                board: chesspilot_core::detection::DetectedBoard {
                    geometry: board.geometry,
                    // The detector's remaining FEN fields are not authoritative.
                    fen: format!("{} w - - 0 1", crate::recognition::placement(fen)),
                },
                source,
                orientation: Some(Color::White),
            };
            if from_opening {
                session
                    .accept_scan(
                        &mut state,
                        ScanMode::Manual,
                        observation(crate::recognition::INITIAL),
                    )
                    .unwrap();
            }
            session
                .accept_scan(&mut state, ScanMode::Manual, observation(AFTER_E4))
                .unwrap();
            assert!(state.turn_confirmed);
            assert!(state.rule50_known);
            assert_eq!(recognition_action(&state), "reset");
            assert!(state.game.last_fen.ends_with("b KQkq - 0 1"));
            session
                .accept_scan(&mut state, ScanMode::Auto, observation(AFTER_E5))
                .unwrap();
            assert!(state.turn_confirmed);
            assert_eq!(recognition_action(&state), "reset");
            assert!(state.game.last_fen.ends_with("w KQkq - 0 2"));
            let previous = state.game.last_fen.clone();
            session
                .accept_scan(
                    &mut state,
                    ScanMode::Manual,
                    observation("4k3/7p/8/8/4P3/8/P7/4K3 w - - 0 1"),
                )
                .unwrap();
            assert_eq!(recognition_action(&state), "reset_context");
            assert!(!state.turn_confirmed);
            assert_eq!(state.game.last_fen, previous);
        }
    }

    #[test]
    fn unknown_midgame_stays_unready_without_review_or_automatic_retry() {
        let session = Session::default();
        let (board, source) = midgame_observation();
        {
            let mut state = lock(&session.state);
            state.capture_ready = true;
            state.game.color_indicator = Some(Color::White);
            for _ in 0..2 {
                session
                    .accept_scan(
                        &mut state,
                        ScanMode::Manual,
                        Observation {
                            board: board.clone(),
                            orientation: None,
                            source,
                        },
                    )
                    .unwrap();
            }
            assert!(!state.turn_confirmed);
            assert!(!state.recognition.can_start(std::time::Instant::now() + Duration::from_secs(60)),
                "Once a stable midgame has been detected, another automatic observation cannot establish the turn");
        }
        let snapshot = session.snapshot();
        assert_eq!(snapshot["recognition_action"], "resume_on_turn");
        assert_eq!(snapshot["auto_available"], false);
        assert!(snapshot.get("recognition_preview").is_none());
    }

    #[test]
    fn start_in_endgame_in_place_but_never_accept_a_changed_board() {
        let session = Session::default();
        let (board, source) = midgame_observation();
        let mut state = lock(&session.state);
        state.capture_ready = true;
        state.game.color_indicator = Some(Color::White);
        let observation = Observation {
            board,
            source,
            orientation: None,
        };
        session
            .accept_scan(&mut state, ScanMode::Manual, observation.clone())
            .unwrap();
        let mut changed = observation.clone();
        changed.board.fen = crate::recognition::INITIAL.into();
        assert!(resume_untracked(&mut state, &changed).is_err());
        assert!(!state.turn_confirmed && state.game.last_fen.is_empty());
        assert!(resume_untracked(&mut state, &observation).is_ok());
        assert!(state.turn_confirmed && state.history_valid && !state.rule50_known);
        assert!(state.game.last_fen.ends_with("w - - 0 1"));
    }

    #[test]
    fn automatic_scan_worker_counts_each_failure_once_and_stop_preserves_pause() {
        for cause in [
            "No frame",
            "Invalid geometry",
            "Board is changing",
            "Board not visible",
            "Bad frame timestamp",
        ] {
            let session = Arc::new(Session::default());
            lock(&session.state).capture_ready = true;
            session
                .launch("recognition_auto", move |_, _| Err(cause.into()))
                .unwrap();
            lock(&session.worker).take().unwrap().join().unwrap();
            let snapshot = session.snapshot();
            assert_eq!(snapshot["missed_scans"], 1);
            assert_eq!(snapshot["recognition_status"], cause);
            assert_eq!(snapshot["error"], Value::Null);
            assert_eq!(snapshot["auto_scan_available"], false);
            assert!(session.launch("recognition_auto", |_, _| Ok(())).is_err());
            session.stop();
            assert_eq!(session.snapshot()["recognition_paused"], true);
            assert_eq!(session.snapshot()["missed_scans"], 1);
        }
    }

    #[test]
    fn completed_recognition_reset_preserves_the_new_generation_status() {
        let session = Arc::new(Session::default());
        lock(&session.state).capture_ready = true;
        session
            .launch("scan", |session, _| {
                let mut state = lock(&session.state);
                clear_game(&mut state, Some(Color::White));
                session.generation.fetch_add(1, Ordering::AcqRel);
                state.status = "Board orientation verified".into();
                Ok(())
            })
            .unwrap();
        lock(&session.worker).take().unwrap().join().unwrap();
        assert_eq!(session.snapshot()["status"], "Board orientation verified");
        assert_eq!(session.snapshot()["busy"], false);
    }
    #[test]
    fn reset_waits_for_stopped_workers_and_preserves_a_concurrent_capture_loss() {
        for operation in ["auto", "analyze", "initialize_capture"] {
            let session = Arc::new(Session::default());
            let (release, gate) = std::sync::mpsc::channel();
            {
                let mut state = lock(&session.state);
                state.engine_ready = true;
                state.capture_ready = true;
                state.game.color_indicator = Some(Color::White);
            }
            session
                .launch(operation, move |session, generation| {
                    gate.recv_timeout(Duration::from_secs(2)).unwrap();
                    session.progress(generation, 18, Progress::Terminal)?;
                    Err("Old operation finished".into())
                })
                .unwrap();
            assert!(session.new_game(&json!({"color":"b"})).is_err());
            assert_eq!(session.snapshot()["color"], "w");
            session.stop();
            assert!(session.new_game(&json!({})).is_err());
            assert!(session.play(&json!({})).is_err());
            session.capture_lost("Lost display");
            release.send(()).unwrap();
            lock(&session.worker).take().unwrap().join().unwrap();
            let stopped = session.snapshot();
            assert_eq!(stopped["error"], "Lost display");
            assert_eq!(stopped["status"], "Capture stopped; reconnect to continue");
            assert!(stopped["game_result"].is_null());
            session.new_game(&json!({"color":"b"})).unwrap();
            assert_eq!(session.snapshot()["capture_ready"], false);
            assert_eq!(session.snapshot()["engine_ready"], true);
            assert_eq!(session.snapshot()["auto_mode"], false);
            assert!(session.play(&json!({})).is_err());
            session.close();
            assert!(session.new_game(&json!({})).is_err());
        }
    }
    #[test]
    fn a_position_error_does_not_turn_a_ready_engine_into_a_setup_failure() {
        let mut state = State {
            engine_ready: true,
            capture_ready: true,
            ..State::default()
        };
        move_failed(
            &mut state,
            &crate::controller::PlayError::Engine(
                "Unsupported position. King can be captured".into(),
            ),
        );
        assert!(state.engine_ready);
        assert!(state.capture_ready);
        assert!(state.game_result.is_none());
    }
    #[test]
    fn a_rejected_baseline_is_discarded_so_the_next_play_can_resynchronize() {
        use crate::controller::PlayError;
        for error in [
            PlayError::PositionChanged,
            PlayError::HistoryMismatch,
            PlayError::GeometryChanged,
        ] {
            let mut state = State::default();
            let position = KnownPosition {
                fen: "4k3/8/8/8/4P3/8/8/4K3 b - e3 0 1".into(),
                geometry: chesspilot_core::board::BoardGeometry::new(0., 0., 80.).unwrap(),
                source: CaptureBounds {
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 800,
                },
            };
            confirm(&mut state, position.clone()).unwrap();
            assert!(known_position(&state).is_some());
            move_failed(&mut state, &error);
            assert!(known_position(&state).is_none(), "{error}");
            assert_eq!(state.game.last_fen, position.fen);
            confirm(&mut state, position).unwrap();
            assert!(known_position(&state).is_some());
        }
    }
    #[test]
    fn auto_is_available_before_the_first_manual_move_when_services_and_color_are_ready() {
        let session = Session::default();
        assert_eq!(session.snapshot()["auto_available"], false);
        {
            let mut state = lock(&session.state);
            state.engine_ready = true;
            state.capture_ready = true;
        }
        assert_eq!(session.snapshot()["auto_available"], false);
        session.configure(&json!({"color":"w"})).unwrap();
        assert_eq!(session.snapshot()["auto_available"], true);
        assert_eq!(session.snapshot()["confirmed_fen"], Value::Null);
        session.configure(&json!({"color":null})).unwrap();
        assert_eq!(session.snapshot()["auto_available"], false);
    }
    #[test]
    fn capture_loss_stops_work_and_invalidates_auto_history() {
        let session = Session::default();
        {
            let mut s = lock(&session.state);
            s.engine_ready = true;
            s.capture_ready = true;
            s.auto_mode = true;
            s.history_valid = true;
            s.busy = true;
            s.input_in_flight = true;
        }
        session.capture_lost("Display rotated");
        let snapshot = session.snapshot();
        assert_eq!(snapshot["engine_ready"], true);
        assert_eq!(snapshot["capture_ready"], false);
        assert_eq!(snapshot["auto_mode"], false);
        assert_eq!(snapshot["auto_available"], false);
        assert_eq!(snapshot["error"], "Display rotated");
        assert!(!lock(&session.state).history_valid);
        assert!(session.cancelled.load(Ordering::Acquire));
    }
    #[test]
    fn stop_preserves_waiting_history_but_invalidates_uncertain_input_and_ignores_late_events() {
        for dispatched in [false, true] {
            let session = Session::default();
            let position = KnownPosition {
                fen: "4k3/8/8/8/4P3/8/8/4K3 b - e3 0 1".into(),
                geometry: chesspilot_core::board::BoardGeometry::new(0., 0., 80.).unwrap(),
                source: CaptureBounds {
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 800,
                },
            };
            {
                let mut state = lock(&session.state);
                state.engine_ready = true;
                state.capture_ready = true;
                state.game.color_indicator = Some(Color::White);
                confirm(&mut state, position.clone()).unwrap();
                state.auto_mode = true;
            }
            assert_eq!(session.snapshot()["auto_available"], true);
            if dispatched {
                session.progress(0, 15, Progress::Dispatching).unwrap();
            }
            session.stop();
            assert_eq!(session.snapshot()["auto_mode"], false);
            assert_eq!(session.snapshot()["auto_available"], true);
            assert_eq!(lock(&session.state).history_valid, !dispatched);
            session
                .progress(
                    0,
                    15,
                    Progress::Observed(KnownPosition {
                        fen: "4k3/8/8/8/4P3/8/8/4K3 w - - 0 2".into(),
                        ..position.clone()
                    }),
                )
                .unwrap();
            assert_eq!(session.snapshot()["confirmed_fen"], position.fen);
        }
    }
    #[test]
    fn another_session_cannot_start_desktop_work_while_a_move_owns_input() {
        let owner = lock(&DESKTOP_INPUT_OWNER);
        let session = Arc::new(Session::default());
        {
            let mut state = lock(&session.state);
            state.engine_ready = true;
            state.capture_ready = true;
            state.game.color_indicator = Some(Color::White);
        }
        session.play(&json!({})).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while session.snapshot()["busy"] == true {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(session.snapshot()["error"]
            .as_str()
            .unwrap()
            .contains("Another session"));
        drop(owner);
        session.close();
    }
}
