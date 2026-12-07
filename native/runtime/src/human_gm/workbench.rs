//! Opt-in disclosed sparring preview. Moves are suggestions, never input
//! events. A separate match ledger only advances when a move is confirmed.
use super::{
    assets,
    model::MaiaModel,
    recovery,
    sparring::{Choice, Ratings, Sparring},
    timeline::{MatchTimeline, Observation},
};
use crate::local_bullet::LocalPosition;
use chess::{BoardStatus, ChessMove, Color, MoveGen, Piece};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

const DISCLOSURE: &str =
    "Human GM is a disclosed Maia-3 engine. Use it only in supported practice or review.";
const RATINGS: Ratings = Ratings {
    own: 2200,
    opponent: 2200,
};

#[derive(Default)]
pub(crate) struct Workbench {
    state: Arc<Mutex<State>>,
    engine: Arc<Mutex<Option<(assets::Variant, MaiaModel)>>>,
}

#[derive(Default)]
struct State {
    game: u64,
    revision: u64,
    position: Option<LocalPosition>,
    sparring: Option<Sparring>,
    timeline: MatchTimeline,
    side: Option<Color>,
    variant: Option<assets::Variant>,
    loading: bool,
    busy: bool,
    suggested: Option<Value>,
    staged_maia: Option<Choice>,
    maia_explanation: Option<Value>,
    maia_explanation_pending: bool,
    last_error: Option<String>,
    prepared: usize,
    hits: u64,
    misses: u64,
    challenge: Option<&'static recovery::Challenge>,
    challenge_attempts: u32,
    review: bool,
    dialogue: super::dialogue::CoachDialogue,
    local_coach_ticket: Option<(u64, super::dialogue::CoachTicket)>,
    local_coach_next: u64,
    commentary: Option<String>,
    previous: Option<LocalPosition>,
    assessment: Option<Value>,
    assessment_busy: bool,
    assessment_status: Option<String>,
    coach_cancel: Arc<AtomicBool>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Workbench {
    pub(crate) fn stop(&self) {
        let mut state = lock(&self.state);
        state.coach_cancel.store(true, Ordering::Release);
        let game = state.game.wrapping_add(1);
        *state = State {
            game,
            ..State::default()
        };
    }

    pub(crate) fn request(&self, command: &str, args: &Value) -> Result<Value, String> {
        match command {
            "human_gm_status" => {}
            "human_gm_stop" => self.stop(),
            "human_gm_start" => self.start(args)?,
            "human_gm_suggest" => self.suggest(args)?,
            "human_gm_confirm" => self.confirm(args)?,
            "human_gm_ask" => return self.ask(args),
            "human_gm_coach_prepare" => return self.prepare_question(args),
            "human_gm_coach_complete" => return self.finish_question(args),
            "human_gm_assess" => self.assess(args)?,
            "human_gm_challenge_attempt" => return self.challenge_attempt(args),
            _ => return Err("Unknown Human GM command".into()),
        }
        Ok(self.status())
    }

    fn start(&self, args: &Value) -> Result<(), String> {
        if args["disclosed"] != true {
            return Err("Confirm disclosure before opening Human GM".into());
        }
        let challenge = args["challenge"]
            .as_str()
            .map(|id| recovery::by_id(id).ok_or("Unknown Recovery Challenge"))
            .transpose()?;
        let review = args["review"].as_bool().unwrap_or(false);
        let side = match args["side"].as_str() {
            Some("white") => Color::White,
            Some("black") => Color::Black,
            _ => return Err("Choose the engine side".into()),
        };
        let mut position = if let Some(c) = challenge {
            c.position()?
        } else {
            let fen = args["fen"].as_str().unwrap_or(crate::recognition::INITIAL);
            if fen.len() > 160 {
                return Err("Invalid FEN length".into());
            }
            LocalPosition::from_fen(fen).ok_or("Invalid starting FEN")?
        };
        if !args["history"].is_null() {
            let history = args["history"]
                .as_array()
                .ok_or("History must contain UCI moves")?;
            if challenge.is_some() || history.len() > 1024 {
                return Err("Invalid starting history".into());
            }
            for m in history {
                if !position.play(parse_move(m)?) {
                    return Err("Starting history contains an illegal move".into());
                }
            }
        }
        let load = challenge.is_none() && !review;
        let directory = path_arg(args, "model_directory", load)?;
        let runtime = path_arg(args, "runtime_path", load)?;
        let mut state = lock(&self.state);
        if state.loading || state.busy {
            return Err("Stop the current engine job before starting another".into());
        }
        state.coach_cancel.store(true, Ordering::Release);
        let game = state.game.wrapping_add(1);
        let mut dialogue = super::dialogue::CoachDialogue::default();
        dialogue.bind_grounded(game, &position, None, None, challenge);
        let mut timeline = MatchTimeline::default();
        timeline.start(position.clone(), side);
        *state = State {
            game,
            timeline,
            dialogue,
            side: Some(side),
            position: Some(position.clone()),
            challenge,
            review,
            sparring: Some(Sparring::start(game, position, side, RATINGS)),
            loading: load,
            ..State::default()
        };
        drop(state);
        if !load {
            return Ok(());
        }
        let state = self.state.clone();
        let worker = self.engine.clone();
        let launch = std::thread::Builder::new()
            .name("human-gm-load".into())
            .spawn(move || {
                // Lock order: never hold state across model I/O or inference.
                let Ok(mut engine) = worker.try_lock() else {
                    let mut s = lock(&state);
                    if s.game == game {
                        s.loading = false;
                        s.last_error = Some(
                            "The prior model operation is still finishing. Stop and retry shortly."
                                .into(),
                        );
                    }
                    return;
                };
                if lock(&state).game != game {
                    return;
                }
                let result = assets::locate(&directory).and_then(|asset| {
                    if engine
                        .as_ref()
                        .is_some_and(|(variant, _)| *variant == asset.variant)
                    {
                        return Ok((asset.variant, None));
                    }
                    MaiaModel::load(&asset.path, &runtime, 2).map(|m| (asset.variant, Some(m)))
                });
                let mut state = lock(&state);
                if state.game != game {
                    return;
                }
                state.loading = false;
                match result {
                    Ok((variant, model)) => {
                        if let Some(model) = model {
                            *engine = Some((variant, model));
                        }
                        state.variant = Some(variant);
                    }
                    Err(e) => {
                        *engine = None;
                        state.last_error = Some(e);
                    }
                }
            });
        if launch.is_err() {
            let mut s = lock(&self.state);
            if s.game == game {
                s.loading = false;
                s.last_error = Some("Model worker unavailable".into());
            }
        }
        Ok(())
    }

    fn suggest(&self, args: &Value) -> Result<(), String> {
        let requested = args["remaining_ms"]
            .as_u64()
            .filter(|v| *v <= 7_200_000)
            .ok_or("Provide the actual remaining clock in milliseconds")?;
        let increment = args["increment_ms"].as_u64().unwrap_or(0).min(60_000);
        let initiated = Instant::now();
        let clock = Duration::from_millis(requested);
        let deadline = initiated + clock;
        let (game, revision, ticket, input, mut sparring) = {
            let mut state = lock(&self.state);
            check_identity(&state, args)?;
            if state.loading || state.busy || state.variant.is_none() || clock.is_zero() {
                return Err("No ready Maia model or clock for this turn".into());
            }
            let sparring = state
                .sparring
                .take()
                .ok_or("Start disclosed sparring first")?;
            if sparring.terminal() {
                state.sparring = Some(sparring);
                return Err("The match has ended".into());
            }
            let Some((ticket, input)) = state.timeline.begin() else {
                state.sparring = Some(sparring);
                return Err("Not the engine's turn, or a suggestion is still pending".into());
            };
            state.busy = true;
            (state.game, state.revision, ticket, input, sparring)
        };
        let state = self.state.clone();
        let worker = self.engine.clone();
        let result = std::thread::Builder::new()
            .name("human-gm-move".into())
            .spawn(move || {
                let mut engine = lock(&worker);
                if lock(&state).game != game {
                    return;
                }
                let began = Instant::now();
                let result = engine
                    .as_mut()
                    .ok_or_else(|| "No verified Maia model".to_owned())
                    .and_then(|(_, m)| {
                        sparring.choose(
                            game,
                            &input,
                            deadline.saturating_duration_since(began),
                            Duration::from_millis(increment),
                            m,
                        )
                    });
                let mut state = lock(&state);
                if state.game != game || state.revision != revision {
                    return;
                }
                state.busy = false;
                match result {
                    Ok(Some(choice))
                        if state.timeline.stage(
                            ticket,
                            &input,
                            choice.mv,
                            deadline,
                            Instant::now(),
                        ) =>
                    {
                        if choice.prepared {
                            state.hits += 1;
                        } else {
                            state.misses += 1;
                        }
                        state.staged_maia = Some(choice);
                        state.suggested =
                            Some(json!({"uci":choice.mv.to_string(),"wdl":choice.wdl,
                        "source":"Maia-3", "prepared":choice.prepared,
                        "decision_ms":initiated.elapsed().as_secs_f64()*1000.0,
                        "inference_and_policy_ms":began.elapsed().as_secs_f64()*1000.0}));
                        state.last_error = None;
                    }
                    Ok(_) => {
                        state.timeline.abandon(ticket);
                        state.last_error = Some("No move before the live deadline".into());
                    }
                    Err(e) => {
                        state.timeline.abandon(ticket);
                        state.last_error = Some(e);
                    }
                }
                state.sparring = Some(sparring);
            });
        if result.is_err() {
            self.stop();
            return Err("Could not start the engine worker; restart the match ledger".into());
        }
        Ok(())
    }

    fn confirm(&self, args: &Value) -> Result<(), String> {
        let mv = parse_move(&args["uci"])?;
        let (game, revision, next, mut sparring) = {
            let mut s = lock(&self.state);
            check_identity(&s, args)?;
            if s.challenge.is_some() {
                return Err("Use the separate Recovery Challenge controls".into());
            }
            if s.loading || s.busy {
                return Err("Wait for the engine or stop this match".into());
            }
            let mut next = s.position.clone().ok_or("Start a match first")?;
            let mut sparring = s.sparring.take().ok_or("No active match")?;
            if sparring.terminal() || !next.play(mv) {
                s.sparring = Some(sparring);
                return Err("Move is illegal or the match has ended".into());
            }
            if !matches!(s.timeline.observe(&next), Observation::Confirmed(_))
                || !sparring.observe(s.game, &next)
            {
                let game = s.game.wrapping_add(1);
                s.coach_cancel.store(true, Ordering::Release);
                *s = State { game, last_error: Some("Confirmed move differed from the staged move. Restart from verified history.".into()), ..State::default() };
                return Err("Confirmed move differed from the staged move".into());
            }
            s.revision = s.revision.wrapping_add(1);
            s.maia_explanation = None;
            s.maia_explanation_pending = false;
            s.prepared = 0;
            s.coach_cancel.store(true, Ordering::Release);
            s.coach_cancel = Arc::new(AtomicBool::new(false));
            s.assessment = None;
            s.assessment_status = None;
            s.assessment_busy = false;
            let previous = s.position.replace(next.clone());
            s.previous = previous.clone();
            s.local_coach_ticket = None;
            let current_game = s.game;
            s.commentary = previous
                .as_ref()
                .and_then(|before| super::coach::commentary(before, &next));
            s.dialogue
                .bind_grounded(current_game, &next, previous.as_ref(), None, None);
            s.suggested = None;
            s.last_error = None;
            if let Some(choice) = s.staged_maia.take().filter(|choice| {
                choice.mv == mv
                    && previous
                        .as_ref()
                        .is_some_and(|root| s.side == Some(root.board().side_to_move()))
            }) {
                if let Some(root) = previous {
                    s.maia_explanation_pending = self.explain_acknowledged(
                        current_game,
                        s.revision,
                        root,
                        next.clone(),
                        choice,
                    );
                }
            }
            let prepare = s.variant.is_some()
                && !sparring.terminal()
                && s.side != Some(next.board().side_to_move());
            if !prepare {
                s.sparring = Some(sparring);
                return Ok(());
            }
            // Allow incoming moves while background preparation is running.
            // The prepared copy will be installed only on an exact match.
            s.sparring = Some(sparring.clone());
            (s.game, s.revision, next, sparring)
        };
        let state = self.state.clone();
        let worker = self.engine.clone();
        let _ = std::thread::Builder::new()
            .name("human-gm-prepare".into())
            .spawn(move || {
                let Ok(mut engine) = worker.try_lock() else {
                    return;
                };
                {
                    let s = lock(&state);
                    if s.game != game || s.revision != revision || s.busy {
                        return;
                    }
                }
                let count = engine
                    .as_mut()
                    .and_then(|(_, m)| {
                        sparring
                            .prepare(game, &next, Duration::from_millis(140), m)
                            .ok()
                    })
                    .unwrap_or(0);
                let mut s = lock(&state);
                if s.game == game && s.revision == revision && !s.busy {
                    s.prepared = count;
                    s.sparring = Some(sparring);
                }
            });
        Ok(())
    }

    // Never run explanatory work under the engine lock or inside a move deadline.
    fn explain_acknowledged(
        &self,
        game: u64,
        revision: u64,
        root: LocalPosition,
        next: LocalPosition,
        choice: Choice,
    ) -> bool {
        let state = self.state.clone();
        let spawn = std::thread::Builder::new()
            .name("human-gm-coach".into())
            .spawn(move || {
                let explanation = maia_explanation(game, revision, &root, &next, choice);
                let mut s = lock(&state);
                if s.game == game && s.revision == revision && s.position.as_ref() == Some(&next) {
                    s.maia_explanation = explanation;
                    s.maia_explanation_pending = false;
                }
            });
        spawn.is_ok()
    }

    fn assess(&self, args: &Value) -> Result<(), String> {
        let binary = path_arg(args, "stockfish_path", true)?;
        let directory = path_arg(args, "stockfish_directory", true)?;
        let (game, revision, root, next, played, cancelled) = {
            let mut s = lock(&self.state);
            check_identity(&s, args)?;
            if !s.review || s.assessment_busy {
                return Err("Stockfish move grading is available only in the review ledger".into());
            }
            let next = s.position.clone().ok_or("No current position")?;
            let root = s.previous.clone().ok_or("Confirm a move in review first")?;
            let played = *next
                .history()
                .last()
                .ok_or("Confirm a move in review first")?;
            s.assessment = None;
            s.assessment_status = None;
            s.assessment_busy = true;
            (
                s.game,
                s.revision,
                root,
                next,
                played,
                s.coach_cancel.clone(),
            )
        };
        let state = self.state.clone();
        let worker = std::thread::Builder::new()
            .name("human-gm-review".into())
            .spawn(move || {
                let mut command = std::process::Command::new(binary);
                command.current_dir(directory);
                let result = crate::engine::review_exact_pair(command, &root, played, &cancelled)
                    .and_then(|(depth, best, chosen)| {
                        super::coach::assess_move(
                            game,
                            &root,
                            played,
                            &super::coach::ObjectiveEvidence {
                                session_id: game,
                                root: &root,
                                completed_depth: depth,
                                exact_scores: true,
                                best_score: best.0,
                                played_score: chosen.0,
                                best_line: &best.1,
                                played_line: &chosen.1,
                            },
                        )
                        .map(|assessment| (assessment, depth, best, chosen))
                        .map_err(|e| std::io::Error::other(format!("{e:?}")))
                    });
                let mut s = lock(&state);
                if s.game != game || s.revision != revision || cancelled.load(Ordering::Acquire) {
                    return;
                }
                s.assessment_busy = false;
                match result {
                    Ok((assessment, depth, best, chosen)) => {
                        let format_score = |score| match score {
                            crate::engine::Score::Centipawns(cp) => json!({"centipawns":cp}),
                            crate::engine::Score::Mate(mate) => json!({"mate":mate}),
                        };
                        s.assessment = Some(json!({"label":format!("{:?}",assessment.quality),
                        "description":assessment.text,"loss_cp":assessment.loss_cp,"depth":depth,
                        "best_line":best.1.iter().map(ToString::to_string).collect::<Vec<_>>(),
                        "played_line":chosen.1.iter().map(ToString::to_string).collect::<Vec<_>>(),
                        "best_score":format_score(best.0),"played_score":format_score(chosen.0),
                        "source":"Stockfish, prior side-to-move perspective"}));
                        s.dialogue
                            .bind_grounded(game, &next, Some(&root), Some(&assessment), None);
                    }
                    Err(e) => s.assessment_status = Some(format!("No verified move grade: {e}")),
                }
            });
        if worker.is_err() {
            let mut s = lock(&self.state);
            if s.game == game && s.revision == revision {
                s.assessment_busy = false;
            }
            return Err("Stockfish review worker could not start".into());
        }
        Ok(())
    }

    fn prepare_question(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        check_identity(&state, args)?;
        let question = args["question"].as_str().ok_or("Enter a Coach question")?;
        if is_maia_question(question) {
            // A confirmed Maia decision has direct evidence and does not need a language model.
            return Ok(json!({"use_deterministic":true}));
        }
        let game = state.game;
        let position = state
            .position
            .clone()
            .ok_or("Start a Human GM session first")?;
        let ticket = state
            .dialogue
            .ask(game, &position, question)
            .ok_or("Enter a shorter, non-empty question")?;
        let (query, facts, turns) = state
            .dialogue
            .context(ticket)
            .ok_or("The Coach position changed")?;
        let mut packet = json!({"question":query, "facts":facts, "history":turns.iter().map(|turn|json!({
            "question":turn.question,"answer":turn.answer,
        })).collect::<Vec<_>>()});
        state.local_coach_next = state.local_coach_next.wrapping_add(1);
        let id = state.local_coach_next;
        state.local_coach_ticket = Some((id, ticket));
        packet["id"] = json!(id);
        Ok(packet)
    }

    fn finish_question(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        check_identity(&state, args)?;
        let (_, ticket) = state
            .local_coach_ticket
            .filter(|(id, _)| args["id"].as_u64() == Some(*id))
            .ok_or("That Coach request is no longer current")?;
        state.local_coach_ticket = None;
        let report = &args["coach_diagnostic"];
        let claimed = report["state"].as_str().unwrap_or("rejected_output");
        // Provenance is meaningful only for a current ticket, a completed decode and
        // a fresh native check of the exact fact IDs received from the worker.
        let indexes = args["fact_json"].as_str().filter(|s| s.len() <= 80);
        let count = state
            .dialogue
            .context(ticket)
            .ok_or("The Coach position changed")?
            .1
            .len();
        let selected = claimed == "selected"
            && ["queue_ms", "worker_ms", "decode_ms", "elapsed_ms"]
                .iter()
                .all(|&key| valid_coach_duration(report, key).is_some())
            && indexes
                .and_then(|indexes| serde_json::from_str::<Vec<usize>>(indexes).ok())
                .is_some_and(|ids| {
                    !ids.is_empty()
                        && ids.len() <= 4
                        && ids
                            .iter()
                            .enumerate()
                            .all(|(i, id)| *id < count && !ids[..i].contains(id))
                });
        let outcome = if selected {
            "gemma_selected"
        } else {
            match claimed {
                "timed_out" => "timed_out",
                "model_unavailable" => "model_unavailable",
                "inference_failed" => "inference_failed",
                _ => "rejected_output",
            }
        };
        let mut diagnostic = json!({"state":outcome});
        for key in [
            "queue_ms",
            "worker_ms",
            "decode_ms",
            "elapsed_ms",
            "init_ms",
        ] {
            if let Some(ms) = valid_coach_duration(report, key) {
                diagnostic[key] = json!(ms);
            }
        }
        let answer = state
            .dialogue
            .complete(
                ticket,
                if selected {
                    indexes.unwrap_or("[]")
                } else {
                    "[]"
                },
            )
            .ok_or("The Coach position changed")?;
        let source = if selected {
            "Gemma fact selection; confirmed position and verified chess facts"
        } else {
            "confirmed position; verified chess facts"
        };
        Ok(
            json!({"answer":answer,"source":source,"coach_diagnostic":diagnostic,
            "game":state.game,"revision":state.revision}),
        )
    }

    fn ask(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        check_identity(&state, args)?;
        let question = args["question"].as_str().ok_or("Enter a Coach question")?;
        let game = state.game;
        if is_maia_question(question) {
            let reason = state
                .maia_explanation
                .as_ref()
                .and_then(|note| note["text"].as_str());
            return Ok(json!({
                "answer":reason.unwrap_or("There is no confirmed Maia decision to explain on this position. A pending suggestion is not a played move."),
                "source":if reason.is_some() { "Maia-3 and verified board changes" } else { "confirmed ledger" },
                "game":game,"revision":state.revision,"coach_diagnostic":{"state":"direct_evidence"}
            }));
        }
        let position = state
            .position
            .clone()
            .ok_or("Start a Human GM session first")?;
        let ticket = state
            .dialogue
            .ask(game, &position, question)
            .ok_or("Enter a shorter, non-empty question")?;
        let answer = state
            .dialogue
            .complete(ticket, "[]")
            .ok_or("This Coach answer became stale")?;
        let outcome = match args["coach_fallback"].as_str() {
            Some("disabled") => "disabled",
            Some("model_unavailable") => "model_unavailable",
            _ => "deterministic",
        };
        Ok(
            json!({"answer":answer,"source":"confirmed position and legal chess rules",
            "game":game,"revision":state.revision,"coach_diagnostic":{"state":outcome}}),
        )
    }

    fn challenge_attempt(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        check_identity(&state, args)?;
        let challenge = state.challenge.ok_or("No Recovery Challenge selected")?;
        let position = state.position.as_ref().ok_or("No starting position")?;
        let mv = parse_move(&args["uci"])?;
        let result = match challenge.evaluate(position, mv) {
            recovery::Attempt::FeaturedResource { explanation } => {
                json!({"correct":true,"explanation":explanation})
            }
            recovery::Attempt::OtherLegal { hint } => json!({"correct":false,"hint":hint}),
            _ => return Err("Illegal move for this challenge".into()),
        };
        state.challenge_attempts = state.challenge_attempts.saturating_add(1);
        Ok(json!({"attempt":state.challenge_attempts, "result":result}))
    }

    fn status(&self) -> Value {
        let s = lock(&self.state);
        let p = s.position.as_ref();
        let board = p.map(LocalPosition::board);
        let mode = if p.is_none() {
            None
        } else if s.challenge.is_some() {
            Some("recovery_challenge")
        } else if s.review {
            Some("review")
        } else {
            Some("disclosed_sparring")
        };
        let activity = match mode {
            None => None,
            Some("review") => {
                Some("Reviewing confirmed moves. Stockfish grades are separate from Maia.")
            }
            Some("recovery_challenge") => {
                Some("Recovery Challenge. Waiting for a legal move attempt.")
            }
            _ if s.loading => Some("Loading the Maia model for disclosed sparring."),
            _ if s.busy => Some("Maia is choosing a legal move from the confirmed position."),
            _ if s.suggested.is_some() => {
                Some("Maia chose a move. It is waiting for your confirmation, not played yet.")
            }
            _ if s.sparring.as_ref().is_some_and(Sparring::terminal) => {
                Some("The sparring position is terminal.")
            }
            _ if s.last_error.is_some() => {
                Some("Maia cannot continue from this state. Check the status message.")
            }
            _ if board.is_some_and(|b| Some(b.side_to_move()) == s.side) => {
                Some("It is Maia's side to move. Ask Maia for a move when ready.")
            }
            _ => Some("Waiting for the opponent's confirmed move."),
        };
        json!({"available":true,"disclosure":DISCLOSURE,"game":s.game,"revision":s.revision,
            "coach_mode":mode,"coach_activity":activity,"auto_dispatch":false,
            "maia_explanation":s.maia_explanation,"maia_explanation_pending":s.maia_explanation_pending,
            "side":s.side.map(side_name), "turn":board.map(|b|side_name(b.side_to_move())),
            "checks":board.map_or(0,|b|b.checkers().popcnt()),
            "board_status":board.map(|b|format!("{:?}",b.status())),
            "terminal":s.sparring.as_ref().is_some_and(Sparring::terminal),
            "legal_moves":board.map(|b|MoveGen::new_legal(b).map(|mv|mv.to_string()).collect::<Vec<_>>()),
            "history":p.map(|p|p.history().iter().map(ToString::to_string).collect::<Vec<_>>()),
            "starting_fen":p.map(LocalPosition::starting_fen),
            "model":s.variant.map(assets::Variant::filename), "loading":s.loading,"busy":s.busy,
            "commentary":s.commentary,"assessment":s.assessment,"assessment_busy":s.assessment_busy,"assessment_status":s.assessment_status,"suggested":s.suggested, "error":s.last_error, "prepared":s.prepared,
            "prediction_hits":s.hits,"prediction_misses":s.misses,"review":s.review,
            "challenge":s.challenge.map(|c|c.id),"challenges":recovery::CHALLENGES.iter().map(|c|
                json!({"id":c.id,"title":c.title,"fen":c.fen,"disadvantage":c.disadvantage})).collect::<Vec<_>>(),
            "challenge_disclosure":recovery::DISCLOSURE})
    }
}

/// Attribute the exact recorded choice, not a later analysis of a lookalike
/// board or a guessed private intent. WDL describes the pre-move position.
fn is_maia_question(question: &str) -> bool {
    if question.len() > 512 {
        return false;
    }
    let request = question.to_ascii_lowercase();
    request.contains("maia")
        && ["why", "decision", "explain"]
            .iter()
            .any(|word| request.contains(word))
}

fn valid_coach_duration(report: &Value, key: &str) -> Option<u64> {
    report[key].as_u64().filter(|&ms| ms <= 300_000)
}

fn maia_explanation(
    game: u64,
    revision: u64,
    before: &LocalPosition,
    after: &LocalPosition,
    choice: Choice,
) -> Option<Value> {
    if after.history().last() != Some(&choice.mv) {
        return None;
    }
    let movement = super::coach::commentary(before, after)?;
    let prior = super::strategy::inspect(before);
    let current = super::strategy::inspect(after);
    let (own, opponent, own_after, opponent_after) =
        if before.board().side_to_move() == Color::White {
            (prior.white, prior.black, current.white, current.black)
        } else {
            (prior.black, prior.white, current.black, current.white)
        };
    let mut effects = Vec::new();
    let home_rank = if before.board().side_to_move() == Color::White {
        0
    } else {
        7
    };
    if matches!(
        before.board().piece_on(choice.mv.get_source()),
        Some(Piece::Knight | Piece::Bishop)
    ) && choice.mv.get_source().get_rank().to_index() == home_rank
        && choice.mv.get_dest().get_rank().to_index() != home_rank
    {
        effects.push("It brings a knight or bishop off the back rank.");
    }
    if own_after.centre_occupancy > own.centre_occupancy {
        effects.push("It puts another piece on one of the four centre squares.");
    }
    if own_after.passed_pawns > own.passed_pawns {
        effects.push("The move leaves this side with another passed pawn.");
    }
    if own_after.shield_pawns < own.shield_pawns {
        effects.push("There are fewer pawns immediately shielding this king.");
    }
    if own_after.open_rook_files > own.open_rook_files {
        effects.push("A rook now sits on a file with no pawns.");
    }
    let deficit = opponent.material.saturating_sub(own.material);
    let deficit_after = opponent_after.material.saturating_sub(own_after.material);
    let recovery = if after.board().status() == BoardStatus::Checkmate && deficit > 0 {
        Some("This side was behind in material, but the move wins immediately by checkmate.")
    } else if before.board().checkers().popcnt() > 0 {
        if MoveGen::new_legal(before.board()).len() == 1 {
            Some("This was the only legal way out of check.")
        } else {
            Some("The move gets this king out of check. That does not prove it saves the game.")
        }
    } else if deficit > 0 && deficit_after < deficit {
        Some("It reduces the material deficit. That is practical recovery, not proof of a draw or win.")
    } else {
        recovery::CHALLENGES.iter().find_map(|challenge| {
            match challenge.evaluate(before, choice.mv) {
                recovery::Attempt::FeaturedResource { explanation } => Some(explanation),
                _ => None,
            }
        })
    };
    let mut text = format!("Maia's confirmed move: {movement}");
    if let Some(recovery) = recovery {
        text.push_str(&format!(" {recovery}"));
    } else if !effects.is_empty() {
        text.push(' ');
        text.push_str(&effects.join(" "));
    }
    if choice.prepared {
        text.push_str(" Maia reused a prepared move for this exact position.");
    }
    if let Some([win, draw, loss]) = choice.wdl {
        text.push_str(&format!(" Before the move, Maia estimated {:.0}% win, {:.0}% draw, {:.0}% loss for the moving side. This is not a grade for the move.", win * 100.0, draw * 100.0, loss * 100.0));
    }
    Some(json!({
        "source":"Maia-3","status":"confirmed","uci":choice.mv.to_string(),"game":game,"revision":revision,
        "text":text,"board_effects":effects,"recovery_opportunity":recovery,"prepared":choice.prepared,
        "wdl":choice.wdl,"wdl_basis":"pre-move position, moving-side perspective"
    }))
}

fn check_identity(s: &State, args: &Value) -> Result<(), String> {
    if args["game"].as_u64() != Some(s.game) || args["revision"].as_u64() != Some(s.revision) {
        return Err("This action is for a different game or position".into());
    }
    Ok(())
}
fn side_name(color: Color) -> &'static str {
    if color == Color::White {
        "white"
    } else {
        "black"
    }
}
fn parse_move(v: &Value) -> Result<ChessMove, String> {
    v.as_str()
        .filter(|s| s.is_ascii() && matches!(s.len(), 4 | 5))
        .ok_or("Enter a UCI move, e.g. e2e4")?
        .parse()
        .map_err(|_| "Invalid UCI move".into())
}
fn path_arg(args: &Value, field: &str, required: bool) -> Result<PathBuf, String> {
    if !required {
        return Ok(PathBuf::new());
    }
    args[field]
        .as_str()
        .filter(|s| s.len() <= 4096)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| format!("Missing app-private {field}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_language_provider_can_only_retell_current_verified_facts() {
        let w = Workbench::default();
        let root = w
            .request(
                "human_gm_start",
                &json!({"disclosed":true,"review":true,"side":"white"}),
            )
            .unwrap();
        let game = root["game"].clone();
        let first = w
            .request(
                "human_gm_coach_prepare",
                &json!({"game":game,"revision":0,"question":"What can I do?"}),
            )
            .unwrap();
        let second = w
            .request(
                "human_gm_coach_prepare",
                &json!({"game":game,"revision":0,"question":"Is my king in check?"}),
            )
            .unwrap();
        assert!(w
            .request(
                "human_gm_coach_complete",
                &json!({"game":game,"revision":0,"id":first["id"],"fact_json":"[0]"})
            )
            .is_err());
        let answer = w
            .request(
                "human_gm_coach_complete",
                &json!({"game":game,"revision":0,"id":second["id"],"fact_json":"<fake score>"}),
            )
            .unwrap();
        assert!(!answer["answer"].as_str().unwrap().contains("fake score"));
        let pending = w
            .request(
                "human_gm_coach_prepare",
                &json!({"game":game,"revision":0,"question":"What now?"}),
            )
            .unwrap();
        w.request(
            "human_gm_confirm",
            &json!({"game":game,"revision":0,"uci":"e2e4"}),
        )
        .unwrap();
        assert!(w
            .request(
                "human_gm_coach_complete",
                &json!({"game":game,"revision":0,"id":pending["id"],"fact_json":"[1]"})
            )
            .is_err());
    }

    #[test]
    fn gemma_provenance_requires_completed_decode_and_distinct_valid_facts() {
        let w = Workbench::default();
        let initial = w
            .request(
                "human_gm_start",
                &json!({"disclosed":true,"review":true,"side":"white"}),
            )
            .unwrap();
        let game = initial["game"].clone();
        let prepare = || {
            w.request(
                "human_gm_coach_prepare",
                &json!({
                    "game":game,"revision":0,"question":"What can I do?"
                }),
            )
            .unwrap()
        };
        let complete = |packet: &Value, facts: &str, report: Value| {
            w.request("human_gm_coach_complete", &json!({
            "game":game,"revision":0,"id":packet["id"],"fact_json":facts,"coach_diagnostic":report
        }))
        };
        let timing = json!({"state":"selected","queue_ms":1,"worker_ms":30,"decode_ms":9,
            "elapsed_ms":32,"init_ms":14,"private":"must not escape"});
        let verified = prepare();
        let reply = complete(&verified, "[1, 0]", timing.clone()).unwrap();
        assert_eq!(reply["coach_diagnostic"]["state"], "gemma_selected");
        assert_eq!(reply["coach_diagnostic"]["init_ms"], 14);
        assert!(reply["coach_diagnostic"]["private"].is_null());
        assert!(reply["answer"]
            .as_str()
            .unwrap()
            .starts_with(verified["facts"][1].as_str().unwrap()));
        assert!(complete(&verified, "[0]", timing.clone()).is_err());
        for bad in ["[]", "[0,0]", "[999]", "[1] arbitrary text"] {
            let reply = complete(&prepare(), bad, timing.clone()).unwrap();
            assert_eq!(reply["coach_diagnostic"]["state"], "rejected_output");
            assert!(!reply["source"].as_str().unwrap().contains("Gemma"));
        }
        let no_decode = complete(&prepare(), "[0]", json!({"state":"selected"})).unwrap();
        assert_eq!(no_decode["coach_diagnostic"]["state"], "rejected_output");
        let timeout = complete(
            &prepare(),
            "[0]",
            json!({"state":"timed_out","elapsed_ms":1702}),
        )
        .unwrap();
        assert_eq!(timeout["coach_diagnostic"]["state"], "timed_out");
        let disabled = w
            .request(
                "human_gm_ask",
                &json!({
                    "game":game,"revision":0,"question":"What can I do?","coach_fallback":"disabled"
                }),
            )
            .unwrap();
        assert_eq!(disabled["coach_diagnostic"]["state"], "disabled");
        let maia = w
            .request(
                "human_gm_coach_prepare",
                &json!({
                    "game":game,"revision":0,"question":"Why did Maia make that decision?"
                }),
            )
            .unwrap();
        assert_eq!(maia["use_deterministic"], true);
        assert!(maia["id"].is_null());
    }

    #[test]
    fn review_replays_legally_rejects_stale_submissions_and_stops() {
        let w = Workbench::default();
        assert!(w
            .request("human_gm_start", &json!({"review":true,"side":"white"}))
            .is_err());
        let root = w
            .request(
                "human_gm_start",
                &json!({"disclosed":true,"review":true,"side":"white","history":["e2e4"]}),
            )
            .unwrap();
        assert_eq!(root["turn"], "black");
        assert!(w
            .request(
                "human_gm_confirm",
                &json!({"game":root["game"],"revision":0,"uci":"e2e4"})
            )
            .is_err());
        let updated = w
            .request(
                "human_gm_confirm",
                &json!({"game":root["game"],"revision":0,"uci":"e7e5"}),
            )
            .unwrap();
        assert_eq!(updated["history"], json!(["e2e4", "e7e5"]));
        assert!(w
            .request(
                "human_gm_confirm",
                &json!({"game":root["game"],"revision":0,"uci":"g1f3"})
            )
            .is_err());
        assert!(updated["commentary"].as_str().unwrap().contains("e5"));
        let answer = w
            .request(
                "human_gm_ask",
                &json!({"game":root["game"],"revision":1,"question":"What did black play?"}),
            )
            .unwrap();
        assert!(answer["answer"].is_string());
        assert!(w
            .request(
                "human_gm_ask",
                &json!({"game":root["game"],"revision":0,"question":"What now?"})
            )
            .is_err());
        let stopped = w.request("human_gm_stop", &json!({})).unwrap();
        assert!(stopped["turn"].is_null());
    }

    fn choice(uci: &str, prepared: bool) -> Choice {
        Choice {
            mv: uci.parse().unwrap(),
            in_check: false,
            prepared,
            wdl: Some([0.35, 0.25, 0.4]),
        }
    }

    #[test]
    fn maia_explanation_requires_staging_and_exact_acknowledgement() {
        let w = Workbench::default();
        let root = w
            .request(
                "human_gm_start",
                &json!({"disclosed":true,"side":"white","review":true}),
            )
            .unwrap();
        let game = &root["game"];
        let choice = choice("g1f3", true);
        {
            let mut state = lock(&w.state);
            state.review = false;
            let (ticket, position) = state.timeline.begin().unwrap();
            let now = Instant::now();
            assert!(state.timeline.stage(
                ticket,
                &position,
                choice.mv,
                now + Duration::from_secs(1),
                now
            ));
            state.staged_maia = Some(choice);
            state.suggested = Some(json!({"uci":"g1f3"}));
        }
        assert!(w.status()["maia_explanation"].is_null());
        assert_eq!(w.status()["auto_dispatch"], false);
        assert!(w.status()["coach_activity"]
            .as_str()
            .unwrap()
            .contains("not played yet"));
        w.request(
            "human_gm_confirm",
            &json!({"game":game,"revision":0,"uci":"g1f3"}),
        )
        .unwrap();
        let until = Instant::now() + Duration::from_secs(1);
        let note = loop {
            let note = w.status()["maia_explanation"].clone();
            if !note.is_null() {
                break note;
            }
            assert!(Instant::now() < until, "worker did not publish");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(note["revision"], 1);
        assert_eq!(note["source"], "Maia-3");
        assert_eq!(note["prepared"], true);
        assert_eq!(note["uci"], "g1f3");
        let text = note["text"].as_str().unwrap();
        assert!(text.contains("knight off") || text.contains("knight or bishop"));
        assert!(text.contains("Before the move"));
        assert!(!text.contains("Stockfish"));
        let ask = w
            .request(
                "human_gm_ask",
                &json!({"game":game,"revision":1,"question":"Why did Maia move there?"}),
            )
            .unwrap();
        assert_eq!(ask["answer"], text);
        let enemy = w
            .request(
                "human_gm_confirm",
                &json!({"game":game,"revision":1,"uci":"e7e5"}),
            )
            .unwrap();
        assert!(enemy["maia_explanation"].is_null());
        let stopped = w.request("human_gm_stop", &json!({})).unwrap();
        assert!(stopped["coach_activity"].is_null());
        assert!(stopped["maia_explanation"].is_null());
    }

    #[test]
    fn maia_recovery_uses_legal_board_effects_not_model_intent() {
        let root = recovery::by_id("back-rank-counterplay")
            .unwrap()
            .position()
            .unwrap();
        let selected = choice("e1e8", false);
        let mut after = root.clone();
        assert!(after.play(selected.mv));
        let note = maia_explanation(7, 1, &root, &after, selected).unwrap();
        assert!(note["recovery_opportunity"]
            .as_str()
            .unwrap()
            .contains("behind in material"));
        assert!(note["text"].as_str().unwrap().contains("checkmate"));
        assert!(maia_explanation(7, 1, &root, &after, choice("e1e2", false)).is_none());
    }

    #[test]
    fn challenges_require_opt_in_and_do_not_modify_match_history() {
        let w = Workbench::default();
        let root = w
            .request(
                "human_gm_start",
                &json!({"disclosed":true,"side":"white","challenge":"knight-fork-to-draw"}),
            )
            .unwrap();
        let try_move = json!({"game":root["game"],"revision":root["revision"],"uci":"d5f6"});
        let a = w.request("human_gm_challenge_attempt", &try_move).unwrap();
        assert_eq!(a["result"]["correct"], true);
        assert_eq!(a["attempt"], 1);
        assert_eq!(w.status()["history"], json!([]));
        assert!(w.request("human_gm_confirm", &try_move).is_err());
    }
}
