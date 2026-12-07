//! Evidence-bound overlay explanations. No touch commands, external services,
//! or inference on the realtime move path.
use super::coach::{explain, CheckState, CoachTopic};
use crate::{engine::Analysis, local_bullet::LocalPosition};
use chess::{BoardStatus, ChessMove, MoveGen, Piece};
use serde_json::{json, Value};

fn piece_name(piece: Piece) -> &'static str {
    match piece {
        Piece::Pawn => "pawn",
        Piece::Knight => "knight",
        Piece::Bishop => "bishop",
        Piece::Rook => "rook",
        Piece::Queen => "queen",
        Piece::King => "king",
    }
}

fn plain_move(position: &LocalPosition, mv: ChessMove) -> Option<String> {
    if !position.is_legal(mv) {
        return None;
    }
    let board = position.board();
    let piece = board.piece_on(mv.get_source())?;
    let target = mv.get_dest();
    if piece == Piece::King
        && mv
            .get_source()
            .get_file()
            .to_index()
            .abs_diff(target.get_file().to_index())
            == 2
    {
        return Some(
            if target.get_file().to_index() > mv.get_source().get_file().to_index() {
                "Castle kingside"
            } else {
                "Castle queenside"
            }
            .into(),
        );
    }
    let text = if let Some(captured) = board.piece_on(target) {
        format!(
            "{} takes the {} on {target}",
            piece_name(piece),
            piece_name(captured)
        )
    } else {
        format!("{} to {target}", piece_name(piece))
    };
    Some(match mv.get_promotion() {
        Some(promoted) => format!("{text}, promoting to {}", piece_name(promoted)),
        None => text,
    })
}

fn candidate_note(position: &LocalPosition, candidate: ChessMove) -> Option<String> {
    let title = plain_move(position, candidate)?;
    let mut following = position.clone();
    if !following.play(candidate) {
        return None;
    }
    if following.board().status() == BoardStatus::Checkmate {
        return Some(format!("{title} is checkmate."));
    }
    if following.board().status() == BoardStatus::Stalemate {
        return Some(format!("{title} ends the game immediately in stalemate."));
    }
    // Enumerate the legal replies, not a prediction of what anyone will play.
    if let Some(reply) = MoveGen::new_legal(following.board())
        .find(|&reply| following.board().make_move_new(reply).status() == BoardStatus::Checkmate)
    {
        return Some(format!(
            "Serious warning: {title} allows mate in one, by {} ({reply}).",
            plain_move(&following, reply)?
        ));
    }
    let reply_board = following.board();
    let heavy_capture = MoveGen::new_legal(reply_board)
        .filter_map(|reply| {
            let piece = reply_board.piece_on(reply.get_dest())?;
            matches!(piece, Piece::Queen | Piece::Rook).then_some((piece, reply))
        })
        .find(|(piece, _)| *piece == Piece::Queen)
        .or_else(|| {
            MoveGen::new_legal(reply_board).find_map(|reply| {
                (reply_board.piece_on(reply.get_dest()) == Some(Piece::Rook))
                    .then_some((Piece::Rook, reply))
            })
        });
    if let Some((victim, reply)) = heavy_capture {
        return Some(format!("After {title}, the opponent can capture the {} on {} with {} ({reply}). Check whether you can win material back; this is not a blunder grade.",
            piece_name(victim),reply.get_dest(),plain_move(&following,reply)?));
    }
    Some(format!(
        "{title} is legal. {}",
        super::coach::reply_tactics(position, candidate)?
    ))
}

fn option(position: &LocalPosition, mv: ChessMove) -> Option<Value> {
    Some(json!({"uci":mv.to_string(),"text":plain_move(position,mv)?}))
}

// Board effects are verifiable facts, not an inference about Stockfish's
// private objective or a promise about how the opponent will reply.
fn move_reason(before: &LocalPosition, mv: ChessMove) -> Option<String> {
    let board = before.board();
    let piece = board.piece_on(mv.get_source())?;
    let mut after = before.clone();
    if !after.play(mv) {
        return None;
    }
    if after.board().status() == BoardStatus::Checkmate {
        return Some("Delivers checkmate immediately.".into());
    }
    if board.checkers().popcnt() > 0 {
        return Some(
            if MoveGen::new_legal(board).len() == 1 {
                "This is the only legal way out of check."
            } else {
                "Gets your king out of check."
            }
            .into(),
        );
    }
    if let Some(promoted) = mv.get_promotion() {
        return Some(format!("Promotes your pawn to a {}.", piece_name(promoted)));
    }
    if let Some(taken) = board.piece_on(mv.get_dest()) {
        return Some(format!(
            "Captures the opponent's {} on {}.",
            piece_name(taken),
            mv.get_dest()
        ));
    }
    if piece == Piece::Pawn && mv.get_source().get_file() != mv.get_dest().get_file() {
        return Some(format!("Captures a pawn en passant on {}.", mv.get_dest()));
    }
    if after.board().checkers().popcnt() > 0 {
        return Some("Gives check, so the opponent must respond to it.".into());
    }
    let index = mv.get_dest().to_index();
    if [27, 28, 35, 36].contains(&index) {
        return Some(format!(
            "Puts your {} on a central square.",
            piece_name(piece)
        ));
    }
    if matches!(piece, Piece::Knight | Piece::Bishop)
        && mv.get_source().get_rank().to_index()
            == if board.side_to_move() == chess::Color::White {
                0
            } else {
                7
            }
        && mv.get_dest().get_rank() != mv.get_source().get_rank()
    {
        return Some(format!(
            "Develops your {} off the back rank.",
            piece_name(piece)
        ));
    }
    None
}

pub(crate) fn automatic_warning(fen: &str, recommendation: &str) -> Option<Value> {
    let position = LocalPosition::from_fen(fen)?;
    let best = recommendation.parse::<ChessMove>().ok()?;
    let mut winning = position.clone();
    // Narrow automatic rule with a proof on both sides: the recommended
    // move wins on this turn, and the warned move lets the opponent mate.
    // General mistakes still require an exact Stockfish comparison.
    if !winning.play(best) || winning.board().status() != BoardStatus::Checkmate {
        return None;
    }
    for candidate in MoveGen::new_legal(position.board())
        .filter(|mv| *mv != best)
        .take(64)
    {
        let mut after = position.clone();
        if !after.play(candidate) {
            continue;
        }
        if let Some(reply) = MoveGen::new_legal(after.board())
            .find(|&reply| after.board().make_move_new(reply).status() == BoardStatus::Checkmate)
        {
            let reason = format!(
                "Gives up an immediate win and lets the opponent mate in one with {} ({reply}).",
                plain_move(&after, reply)?
            );
            return Some(
                json!({"phase":"done", "quality":"Blunder","uci":candidate.to_string(),
                "text":reason,"reason":reason,"source":"Verified mate-in-one proof"}),
            );
        }
    }
    None
}

/// Search scores, suggestions and lines must refer to the exact current
/// confirmed root and generation, not an earlier frame or game.
pub(crate) fn scoped_analysis<'a>(
    fen: &str,
    generation: u64,
    search: Option<&(u64, String)>,
    phase: Option<&str>,
    analysis: Option<&'a Analysis>,
) -> Option<&'a Analysis> {
    let (job, root) = search?;
    (*job == generation && root == fen && matches!(phase, Some("searching" | "completed")))
        .then_some(analysis)
        .flatten()
}

pub(crate) fn response(
    fen: &str,
    analysis: Option<&Analysis>,
    candidate: Option<&str>,
    topic: &str,
) -> Result<Value, String> {
    let position = LocalPosition::from_fen(fen).ok_or("The confirmed position is unavailable")?;
    let question = match topic {
        "threats" => CoachTopic::Threats,
        "why" => CoachTopic::Strategy,
        "overview" | "candidate" => CoachTopic::Position,
        _ => return Err("Unknown Coach question".into()),
    };
    let mut checked = None;
    if let Some(text) = candidate.filter(|_| topic == "candidate") {
        if text.len() > 5 || !text.is_ascii() {
            return Err("Choose a legal move".into());
        }
        checked = candidate_note(&position, text.parse().map_err(|_| "Choose a legal move")?);
        if checked.is_none() {
            return Err("That move is not legal on the confirmed board".into());
        }
    }
    let pick = analysis.and_then(|record| {
        if record.depth == 0 { return None; }
        let notation = record.best_move.as_ref().or_else(||record.metrics.principal_variation.first())?;
        let mv = notation.parse::<ChessMove>().ok()?;
        let label = plain_move(&position,mv)?;
        let mut board = position.clone();
        let mut plain_line = Vec::new();
        if record.metrics.principal_variation.first() == Some(notation) {
            for entry in record.metrics.principal_variation.iter().take(3) {
                let step = entry.parse::<ChessMove>().ok()?;
                plain_line.push(plain_move(&board,step)?);
                if !board.play(step) { return None; }
            }
        }
        Some(json!({"uci":notation,"text":label,"depth":record.depth,
           "reason":move_reason(&position,mv),
           "line":plain_line, "note":(topic == "why").then(||candidate_note(&position,mv)).flatten(), "source":"Stockfish"}))
    });
    let summary = || {
        let base = explain(&position, question);
        if !base.legal_defences.is_empty() {
            let board = position.board();
            let turn = if board.side_to_move() == chess::Color::White {
                "White"
            } else {
                "Black"
            };
            let check = if base.check == CheckState::DoubleCheck {
                "double check"
            } else {
                "check"
            };
            let options = base
                .legal_defences
                .iter()
                .take(4)
                .filter_map(|&mv| plain_move(&position, mv))
                .collect::<Vec<_>>()
                .join(", ");
            let other = if base.legal_defences.len() > 4 {
                ", and more"
            } else {
                ""
            };
            format!("{turn} is in {check}. Legal ways out: {options}{other}.")
        } else if topic == "overview" && base.check == CheckState::Clear {
            format!(
                "{} {} {}",
                base.text,
                explain(&position, CoachTopic::Threats).text,
                explain(&position, CoachTopic::Strategy).text
            )
        } else {
            base.text
        }
    };
    Ok(json!({"message":checked.unwrap_or_else(summary),
         "pick":pick, "legal":if topic == "candidate" {MoveGen::new_legal(position.board()).filter_map(|mv|option(&position,mv)).collect::<Vec<_>>()} else {vec![]},
         "tactical_options": if topic == "candidate" {None} else {Some(explain(&position,CoachTopic::Threats).text)},
         "context":"Last confirmed board; advice only"}))
}

/// Only show a blue arrow for the completed, legal Stockfish recommendation.
pub(crate) fn verified_arrow<'a>(
    completed: bool,
    analysis: Option<&Analysis>,
    answer: &'a Value,
) -> Option<&'a str> {
    let best = analysis?.best_move.as_deref()?;
    let verified = answer["pick"]["uci"].as_str()?;
    (completed && best == verified).then_some(verified)
}

/// The orange arrow is only for an actual objective blunder grade. A move
/// that is merely unattractive or has uncertain evidence gets no warning.
pub(crate) fn warning_arrow(grade: &Value) -> Option<&str> {
    if grade["phase"] != "done" || grade["quality"] != "Blunder" {
        return None;
    }
    grade["uci"].as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::SearchMetrics;

    #[test]
    fn automatic_warning_requires_verified_win_and_loss() {
        let position = "2K5/8/k7/8/1Q1q4/4R3/8/7r w - - 0 1";
        assert!(automatic_warning(position, "c8b8").is_none());
        let model = LocalPosition::from_fen(position).expect("valid tactic FEN");
        let mut winning = model.clone();
        assert!(
            winning.play("e3a3".parse().unwrap()),
            "winning move must be legal"
        );
        assert_eq!(winning.board().status(), BoardStatus::Checkmate);
        let mut losing = model.clone();
        assert!(
            losing.play("c8b8".parse().unwrap()),
            "candidate must be legal"
        );
        assert!(
            losing.play("d4d8".parse().unwrap()),
            "opponent reply must be legal"
        );
        assert_eq!(losing.board().status(), BoardStatus::Checkmate);
        let warning = automatic_warning(position, "e3a3").unwrap();
        let move_ = warning_arrow(&warning).unwrap();
        let model = LocalPosition::from_fen(position).unwrap();
        assert!(candidate_note(&model, move_.parse().unwrap())
            .unwrap()
            .contains("mate in one"));
        assert!(automatic_warning(crate::recognition::INITIAL, "g1f3").is_none());
    }

    #[test]
    fn arrows_require_exact_completion_and_independent_blunder_grade() {
        let analysis = Analysis {
            best_move: Some("g1f3".into()),
            updated_fen: None,
            score: None,
            depth: 15,
            stopped: false,
            ponder_move: None,
            metrics: SearchMetrics::default(),
        };
        let grounded = response(
            crate::recognition::INITIAL,
            Some(&analysis),
            None,
            "overview",
        )
        .unwrap();
        assert_eq!(
            verified_arrow(true, Some(&analysis), &grounded),
            Some("g1f3")
        );
        assert!(verified_arrow(false, Some(&analysis), &grounded).is_none());
        assert!(verified_arrow(true, Some(&analysis), &json!({"pick":{"uci":"e2e4"}})).is_none());
        assert!(
            warning_arrow(&json!({"phase":"done","quality":"Inaccuracy","uci":"a2a4"})).is_none()
        );
        assert!(
            warning_arrow(&json!({"phase":"pending","quality":"Blunder","uci":"a2a4"})).is_none()
        );
        assert_eq!(
            warning_arrow(&json!({"phase":"done","quality":"Blunder","uci":"a2a4"})),
            Some("a2a4")
        );
    }

    #[test]
    fn prospective_mate_warning_uses_a_legal_reply_not_a_guessed_score() {
        let before = "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w KQkq - 0 2";
        let result = response(before, None, Some("g2g4"), "candidate").unwrap();
        assert!(result["message"].as_str().unwrap().contains("mate in one"));
        assert!(result["message"].as_str().unwrap().contains("d8h4"));
        assert!(response(before, None, Some("a1a8"), "candidate").is_err());
    }
    #[test]
    fn search_from_another_root_or_generation_is_not_explained() {
        let record = Analysis {
            best_move: Some("g1f3".into()),
            updated_fen: None,
            score: None,
            depth: 13,
            stopped: false,
            ponder_move: None,
            metrics: SearchMetrics::default(),
        };
        let root = crate::recognition::INITIAL;
        let session = (42, root.to_owned());
        assert!(
            scoped_analysis(root, 42, Some(&session), Some("searching"), Some(&record)).is_some()
        );
        assert!(
            scoped_analysis(root, 43, Some(&session), Some("searching"), Some(&record)).is_none()
        );
        assert!(
            scoped_analysis(root, 42, Some(&session), Some("interrupted"), Some(&record)).is_none()
        );
        assert!(scoped_analysis(
            "moved",
            42,
            Some(&session),
            Some("completed"),
            Some(&record)
        )
        .is_none());
    }

    #[test]
    fn explains_matching_legal_pick_and_never_shows_an_illegal_pv() {
        let analysis = Analysis {
            best_move: Some("g1f3".into()),
            updated_fen: None,
            score: None,
            depth: 13,
            stopped: false,
            ponder_move: None,
            metrics: SearchMetrics {
                principal_variation: vec!["g1f3".into(), "d7d5".into()],
                ..SearchMetrics::default()
            },
        };
        let initial = crate::recognition::INITIAL;
        let response_ = response(initial, Some(&analysis), None, "overview").unwrap();
        assert_eq!(response_["pick"]["text"], "knight to f3");
        assert_eq!(response_["pick"]["line"][1], "pawn to d5");
        let broken = Analysis {
            metrics: SearchMetrics {
                principal_variation: vec!["g1f3".into(), "a8a1".into()],
                ..SearchMetrics::default()
            },
            ..analysis
        };
        assert!(response(initial, Some(&broken), None, "overview").unwrap()["pick"].is_null());
    }
}

#[cfg(target_os = "android")]
pub(crate) mod grading {
    use super::*;
    use std::{
        path::PathBuf,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        thread,
    };

    #[derive(Clone, Eq, PartialEq)]
    pub(crate) struct GradeKey {
        pub(crate) capture: (u64, u64, u64),
        pub(crate) generation: u64,
        pub(crate) fen: String,
        pub(crate) candidate: ChessMove,
    }

    pub(crate) struct GradeJob {
        pub(crate) key: GradeKey,
        cancelled: Arc<AtomicBool>,
        result: Arc<Mutex<Option<Value>>>,
    }

    impl GradeJob {
        pub(crate) fn start(
            key: GradeKey,
            binary: PathBuf,
            directory: PathBuf,
        ) -> Result<Self, String> {
            let position = LocalPosition::from_fen(&key.fen).ok_or("Position is unavailable")?;
            if !binary.is_absolute()
                || !directory.is_absolute()
                || !position.is_legal(key.candidate)
            {
                return Err("No legal candidate or trusted review engine".into());
            }
            let job = Self {
                key: key.clone(),
                cancelled: Default::default(),
                result: Default::default(),
            };
            let cancel = job.cancelled.clone();
            let result = job.result.clone();
            thread::Builder::new().name("live-coach-review".into()).spawn(move || {
                let mut cmd = std::process::Command::new(binary);
                cmd.current_dir(directory);
                let grade = crate::engine::review_exact_pair(cmd, &position, key.candidate, &cancel)
                    .and_then(|(depth,best,played)| super::super::coach::assess_move(key.generation,&position,key.candidate,
                        &super::super::coach::ObjectiveEvidence {
                            session_id:key.generation, root:&position, completed_depth:depth,
                            exact_scores:true, best_score:best.0, played_score:played.0,
                            best_line:&best.1, played_line:&played.1,
                        }).map(|note|(depth,note)).map_err(|e|std::io::Error::other(format!("{e:?}"))));
                if cancel.load(Ordering::Acquire) { return; }
                if let Ok(mut output) = result.lock() {
                    *output = Some(match grade {
                        Ok((depth,note)) => json!({"text":format!("{:?}: {}",note.quality,note.text),"depth":depth,
                            "phase":"done","quality":format!("{:?}",note.quality),"uci":key.candidate.to_string()}),
                        Err(_) => json!({"text":"Stockfish did not produce enough exact evidence to grade this move.","phase":"unavailable"}),
                    });
                }
            }).map_err(|_|"Unable to begin Stockfish grading")?;
            Ok(job)
        }

        pub(crate) fn status(&self) -> Value {
            self.result.lock().ok().and_then(|answer|answer.clone()).unwrap_or_else(||
                json!({"text":"Stockfish is checking the selected move…", "phase":"pending"}))
        }
    }
    impl Drop for GradeJob {
        fn drop(&mut self) {
            self.cancelled.store(true, Ordering::Release);
        }
    }
}
