//! Deterministic explanations for disclosed sparring; no analysis or input dispatch.
use crate::{engine::Score, local_bullet::LocalPosition};
use chess::{BoardStatus, ChessMove, Color, MoveGen, Piece};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CheckState {
    Clear,
    Check,
    DoubleCheck,
    Checkmate,
    Stalemate,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CoachTopic {
    Position,
    LastMove,
    Defences,
    Threats,
    Strategy,
    Opening,
    Endgame,
    Assessment,
    Recovery,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CoachMessage {
    pub(crate) text: String,
    pub(crate) check: CheckState,
    pub(crate) legal_defences: Vec<ChessMove>,
}

pub(crate) fn explain(position: &LocalPosition, topic: CoachTopic) -> CoachMessage {
    let board = position.board();
    let who = if board.side_to_move() == Color::White {
        "White"
    } else {
        "Black"
    };
    let check = match board.status() {
        BoardStatus::Checkmate => CheckState::Checkmate,
        BoardStatus::Stalemate => CheckState::Stalemate,
        BoardStatus::Ongoing => match board.checkers().popcnt() {
            0 => CheckState::Clear,
            1 => CheckState::Check,
            _ => CheckState::DoubleCheck,
        },
    };
    let legal_defences: Vec<_> = if matches!(check, CheckState::Check | CheckState::DoubleCheck) {
        MoveGen::new_legal(board).collect()
    } else {
        Vec::new()
    };
    let text = if topic == CoachTopic::LastMove {
        position
            .history()
            .last()
            .map(|mv| format!("The latest confirmed move was {mv}."))
            .unwrap_or_else(|| "There is no confirmed move in this game history yet.".into())
    } else {
        match check {
            CheckState::Stalemate => {
                "Stalemate: there is no legal move, but the king is not in check.".into()
            }
            CheckState::Checkmate => {
                format!("Checkmate: {who} is in check and has no legal reply.")
            }
            CheckState::Check | CheckState::DoubleCheck => {
                let kind = if check == CheckState::DoubleCheck {
                    "double check"
                } else {
                    "check"
                };
                let defences = legal_defences
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{who} is in {kind}. Legal replies: {defences}.")
            }
            CheckState::Clear if topic == CoachTopic::Threats => tactical_options(position),
            CheckState::Clear
                if matches!(
                    topic,
                    CoachTopic::Strategy | CoachTopic::Opening | CoachTopic::Endgame
                ) =>
            {
                super::strategy::describe(position, topic)
            }
            CheckState::Clear => format!("{who} to move. The king is not in check."),
        }
    };
    CoachMessage {
        text,
        check,
        legal_defences,
    }
}

fn side_name(color: Color) -> &'static str {
    match color {
        Color::White => "White",
        Color::Black => "Black",
    }
}

fn square(move_: ChessMove) -> String {
    move_.get_dest().to_string()
}

/// Never infer an opponent's intentions. Only report legal opportunities
/// for the current side; for an opponent danger report, pass a verified reply
/// position. Bound all rendered lists, not the legality or mate checks.
fn tactical_options(position: &LocalPosition) -> String {
    let board = position.board();
    let side = side_name(board.side_to_move());
    let mut mates = Vec::new();
    let mut checks = Vec::new();
    let mut captures = Vec::new();
    for mv in MoveGen::new_legal(board) {
        let child = board.make_move_new(mv);
        if child.checkers().popcnt() > 0 {
            if child.status() == BoardStatus::Checkmate {
                if mates.len() < 3 {
                    mates.push(mv.to_string());
                }
            } else if checks.len() < 3 {
                checks.push(mv.to_string());
            }
        }
        if captures.len() < 3
            && (board.color_on(mv.get_dest()).is_some()
                || (board.piece_on(mv.get_source()) == Some(Piece::Pawn)
                    && mv.get_source().get_file() != mv.get_dest().get_file()))
        {
            captures.push(mv.to_string());
        }
    }
    if !mates.is_empty() {
        return format!("{side} can checkmate in one move: {}.", mates.join(", "));
    }
    if checks.is_empty() && captures.is_empty() {
        return format!("{side} has no immediate legal checks or captures. That does not rule out a longer threat.");
    }
    let mut facts = Vec::new();
    if !checks.is_empty() {
        facts.push(format!("Checks: {}.", checks.join(", ")));
    }
    if !captures.is_empty() {
        facts.push(format!("Captures: {}.", captures.join(", ")));
    }
    format!(
        "Some legal options for {side}. {} These are choices to examine, not recommendations.",
        facts.join(" ")
    )
}

/// A conditional danger report, not a prediction. In particular, never
/// flip the side-to-move flag to create an impossible position in check.
pub(crate) fn reply_tactics(position: &LocalPosition, candidate: ChessMove) -> Option<String> {
    let mut reply = position.clone();
    if !reply.play(candidate) {
        return None;
    }
    let board = reply.board();
    if board.status() != BoardStatus::Ongoing {
        return commentary(position, &reply);
    }
    Some(format!(
        "If {candidate} is played: {}",
        tactical_options(&reply)
    ))
}

/// Describe exactly one confirmed move. A current position alone cannot prove
/// a capture, castling or the identity of the player who made the move.
pub(crate) fn commentary(previous: &LocalPosition, actual: &LocalPosition) -> Option<String> {
    let &mv = actual.history().last()?;
    let mut replay = previous.clone();
    if !replay.play(mv) || &replay != actual {
        return None;
    }

    let board = previous.board();
    let side = side_name(board.side_to_move());
    let piece = board.piece_on(mv.get_source())?;
    let file_change = mv
        .get_dest()
        .get_file()
        .to_index()
        .abs_diff(mv.get_source().get_file().to_index());
    let en_passant =
        piece == Piece::Pawn && file_change == 1 && board.piece_on(mv.get_dest()).is_none();
    let phrasing = if piece == Piece::King && file_change == 2 {
        let wing = if mv.get_dest().get_file().to_index() > mv.get_source().get_file().to_index() {
            "kingside"
        } else {
            "queenside"
        };
        format!("{side} castled {wing}")
    } else if en_passant {
        format!("{side} captured en passant on {}", square(mv))
    } else if let Some(taken) = board.piece_on(mv.get_dest()) {
        format!(
            "{side}'s {} captured a {} on {}",
            name(piece),
            name(taken),
            square(mv)
        )
    } else {
        format!(
            "{side} moved the {} from {} to {}",
            name(piece),
            mv.get_source(),
            square(mv)
        )
    };
    let promotion = mv
        .get_promotion()
        .map(|p| format!(" and promoted to a {}", name(p)))
        .unwrap_or_default();
    let next = actual.board();
    let suffix = match next.status() {
        BoardStatus::Checkmate => " That is checkmate.",
        BoardStatus::Stalemate => " That is stalemate.",
        BoardStatus::Ongoing if next.checkers().popcnt() == 1 => " That gives check.",
        BoardStatus::Ongoing if next.checkers().popcnt() > 1 => " That gives double check.",
        BoardStatus::Ongoing => "",
    };
    Some(format!("{phrasing}{promotion}.{suffix}"))
}

pub(crate) fn challenge_hint(
    position: &LocalPosition,
    challenge: Option<&super::recovery::Challenge>,
) -> String {
    if let Some(challenge) = challenge {
        if challenge.position().ok().as_ref() == Some(position) {
            return format!("{} {}", challenge.disadvantage, challenge.hint);
        }
        if let (Ok(start), Ok(resource)) = (challenge.position(), challenge.resource_uci.parse()) {
            let mut featured = start;
            if featured.play(resource) && &featured == position {
                return challenge.explanation.into();
            }
        }
    }
    "There is no verified Recovery Challenge for this position. In a difficult position, start by checking for legal checks, captures and direct threats.".into()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MoveQuality {
    Best,
    Excellent,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
    CalculatedSacrifice,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CoachError {
    StalePosition,
    UnqualifiedAnalysis,
    IllegalMove,
    InvalidLine,
    InconsistentScore,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MoveAssessment {
    pub(crate) quality: MoveQuality,
    pub(crate) loss_cp: Option<u32>,
    pub(crate) text: String,
    game: u64,
    verified_before: LocalPosition,
    verified_played: ChessMove,
}

impl MoveAssessment {
    pub(crate) fn matches(&self, game: u64, before: &LocalPosition, after: &LocalPosition) -> bool {
        self.game == game && &self.verified_before == before && {
            let mut replay = before.clone();
            replay.play(self.verified_played) && &replay == after
        }
    }
}

/// Both PVs must come from a completed same-root Stockfish MultiPV iteration,
/// not two unrelated searches nor a lower/upper bound. Scores are in root
/// side-to-move perspective. The caller obtains these facts from typed trusted
/// Stockfish output, never from a language model, and supplies a matching game ID.
pub(crate) struct ObjectiveEvidence<'a> {
    pub(crate) session_id: u64,
    pub(crate) root: &'a LocalPosition,
    pub(crate) completed_depth: u32,
    pub(crate) exact_scores: bool,
    pub(crate) best_score: Score,
    pub(crate) played_score: Score,
    pub(crate) best_line: &'a [ChessMove],
    pub(crate) played_line: &'a [ChessMove],
}

fn line_is_legal(root: &LocalPosition, line: &[ChessMove]) -> bool {
    !line.is_empty() && line.len() <= 128 && {
        let mut copy = root.clone();
        line.iter().all(|&mv| copy.play(mv))
    }
}

fn material(piece: Piece) -> i32 {
    match piece {
        Piece::Pawn => 100,
        Piece::Knight | Piece::Bishop => 300,
        Piece::Rook => 500,
        Piece::Queen => 900,
        Piece::King => 0,
    }
}
fn name(piece: Piece) -> &'static str {
    match piece {
        Piece::Pawn => "pawn",
        Piece::Knight => "knight",
        Piece::Bishop => "bishop",
        Piece::Rook => "rook",
        Piece::Queen => "queen",
        Piece::King => "king",
    }
}

fn sacrifice(root: &LocalPosition, line: &[ChessMove]) -> Option<Piece> {
    let played = *line.first()?;
    let reply = *line.get(1)?;
    let board = root.board();
    let piece = board.piece_on(played.get_source())?;
    // Do not calculate a value for special exchanges in this minimum proof.
    if played.get_promotion().is_some()
        || reply.get_promotion().is_some()
        || piece == Piece::Pawn
        || reply.get_dest() != played.get_dest()
    {
        return None;
    }
    let received = board.piece_on(played.get_dest()).map_or(0, material);
    (material(piece) - received >= 200).then_some(piece)
}

pub(crate) fn assess_move(
    session_id: u64,
    position: &LocalPosition,
    played: ChessMove,
    evidence: &ObjectiveEvidence<'_>,
) -> Result<MoveAssessment, CoachError> {
    use MoveQuality::*;
    if session_id != evidence.session_id || position != evidence.root {
        return Err(CoachError::StalePosition);
    }
    if !evidence.exact_scores || evidence.completed_depth < 12 {
        return Err(CoachError::UnqualifiedAnalysis);
    }
    if !position.is_legal(played) {
        return Err(CoachError::IllegalMove);
    }
    if evidence.played_line.first() != Some(&played)
        || !line_is_legal(position, evidence.played_line)
        || !line_is_legal(position, evidence.best_line)
    {
        return Err(CoachError::InvalidLine);
    }
    let best = evidence.best_line[0];
    if best == played && evidence.best_score != evidence.played_score {
        return Err(CoachError::InconsistentScore);
    }
    let text = |quality, loss_cp, text| {
        Ok(MoveAssessment {
            quality,
            loss_cp,
            text,
            game: session_id,
            verified_before: position.clone(),
            verified_played: played,
        })
    };
    match (evidence.best_score, evidence.played_score) {
        (Score::Centipawns(a), Score::Centipawns(b)) => {
            if a < b { return Err(CoachError::InconsistentScore); }
            let loss = a.abs_diff(b);
            if loss <= 35 && b >= -25 {
                if let Some(piece) = sacrifice(position, evidence.played_line) {
                    return text(CalculatedSacrifice, Some(loss), format!(
                        "Stockfish's line gives up the {} to an immediate capture, but evaluates the move within {loss} centipawns of its best line. That's evidence of compensation, not a proven forced result.", name(piece)));
                }
            }
            let quality = if best == played { Best } else { match loss {
                0..=15 => Excellent, 16..=40 => Good, 41..=85 => Inaccuracy,
                86..=175 => Mistake, _ => Blunder,
            }};
            text(quality, Some(loss), format!(
                "At depth {}, Stockfish evaluated {played} {loss} centipawns below its top move {best}.", evidence.completed_depth))
        }
        (a, b) if a == b => text(if best == played { Best } else { Excellent }, None, format!(
            "Stockfish reports the same mating outcome and distance for {played} and {best} at depth {}.", evidence.completed_depth)),
        (Score::Mate(a), _) if a > 0 && !matches!(evidence.played_score, Score::Mate(b) if b > 0) =>
            text(Blunder, None, format!("Stockfish reports a forced mate with {best}, but not with {played} at this depth.")),
        (Score::Centipawns(_), Score::Mate(b)) if b < 0 => text(Blunder, None, format!(
            "Stockfish reports that {played} allows a forced mate. Its top line {best} did not show that outcome at this depth.")),
        _ => Err(CoachError::UnqualifiedAnalysis),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mv(uci: &str) -> ChessMove {
        uci.parse().unwrap()
    }
    fn initial() -> LocalPosition {
        LocalPosition::from_fen(crate::recognition::INITIAL).unwrap()
    }
    #[test]
    fn reports_no_invented_threat_or_move() {
        let p = initial();
        assert!(explain(&p, CoachTopic::Threats)
            .text
            .contains("no immediate legal checks or captures"));
        assert!(explain(&p, CoachTopic::LastMove)
            .text
            .contains("no confirmed move"));
    }
    #[test]
    fn exact_history_required_for_commentary_with_special_moves() {
        let before = LocalPosition::from_fen("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").unwrap();
        let mut after = before.clone();
        assert!(after.play(mv("e5d6")));
        assert_eq!(
            commentary(&before, &after).as_deref(),
            Some("White captured en passant on d6.")
        );
        assert!(commentary(&after, &after).is_none());
        assert!(commentary(&initial(), &after).is_none());

        let before = LocalPosition::from_fen("4k3/8/8/8/8/8/8/4K2R w K - 0 1").unwrap();
        let mut after = before.clone();
        assert!(after.play(mv("e1g1")));
        assert_eq!(
            commentary(&before, &after).as_deref(),
            Some("White castled kingside.")
        );
    }

    #[test]
    fn opponent_danger_requires_a_legal_contemplated_move() {
        let mut p = initial();
        for uci in ["f2f3", "e7e5"] {
            assert!(p.play(mv(uci)));
        }
        assert!(reply_tactics(&p, mv("e7e6")).is_none());
        assert_eq!(
            reply_tactics(&p, mv("g2g4")).as_deref(),
            Some("If g2g4 is played: Black can checkmate in one move: d8h4.")
        );
    }

    #[test]
    fn recovery_advice_is_bound_to_the_curated_position() {
        let c = super::super::recovery::by_id("back-rank-counterplay").unwrap();
        let mut p = c.position().unwrap();
        assert!(challenge_hint(&p, Some(c)).contains("queen and three extra pawns"));
        assert!(explain(&p, CoachTopic::Threats)
            .text
            .contains("can checkmate in one move: e1e8"));
        let before = p.clone();
        assert!(p.play(mv("e1e8")));
        assert!(commentary(&before, &p).unwrap().contains("checkmate"));
        assert!(challenge_hint(&p, Some(c)).contains("Re8 is checkmate"));
        assert!(challenge_hint(&initial(), Some(c)).contains("no verified Recovery Challenge"));
    }

    #[test]
    fn distinguishes_double_check_mate_and_stalemate() {
        let double = LocalPosition::from_fen("k3r3/8/8/8/1b6/8/8/4K3 w - - 0 1").unwrap();
        let check = explain(&double, CoachTopic::Defences);
        assert_eq!(check.check, CheckState::DoubleCheck);
        assert!(!check.legal_defences.is_empty());
        assert!(check.legal_defences.iter().all(|&mv| double.is_legal(mv)));
        let mate = LocalPosition::from_fen("7k/6Q1/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        let stale = LocalPosition::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        assert_eq!(
            explain(&mate, CoachTopic::Position).check,
            CheckState::Checkmate
        );
        assert_eq!(
            explain(&stale, CoachTopic::Position).check,
            CheckState::Stalemate
        );
    }
    #[test]
    fn thresholds_and_rejection_of_stale_or_illegal_evidence() {
        let p = initial();
        let best = [mv("e2e4")];
        let played = [mv("d2d4")];
        let invalid = [mv("d2d4"), mv("e2e4")];
        let mut e = ObjectiveEvidence {
            root: &p,
            session_id: 9,
            completed_depth: 18,
            exact_scores: true,
            best_score: Score::Centipawns(50),
            played_score: Score::Centipawns(0),
            best_line: &best,
            played_line: &played,
        };
        for (loss, quality) in [
            (15, MoveQuality::Excellent),
            (16, MoveQuality::Good),
            (40, MoveQuality::Good),
            (41, MoveQuality::Inaccuracy),
            (85, MoveQuality::Inaccuracy),
            (86, MoveQuality::Mistake),
            (175, MoveQuality::Mistake),
            (176, MoveQuality::Blunder),
        ] {
            e.played_score = Score::Centipawns(50 - loss);
            assert_eq!(assess_move(9, &p, mv("d2d4"), &e).unwrap().quality, quality);
        }
        assert_eq!(
            assess_move(8, &p, mv("d2d4"), &e),
            Err(CoachError::StalePosition)
        );
        e.played_line = &invalid;
        assert_eq!(
            assess_move(9, &p, mv("d2d4"), &e),
            Err(CoachError::InvalidLine)
        );
        e.exact_scores = false;
        assert_eq!(
            assess_move(9, &p, mv("d2d4"), &e),
            Err(CoachError::UnqualifiedAnalysis)
        );
    }
    #[test]
    fn sacrifice_requires_both_material_concession_and_matching_qualified_analysis() {
        let p = LocalPosition::from_fen("7k/8/3p4/8/8/2N5/8/4K3 w - - 0 1").unwrap();
        let best = [mv("c3a4")];
        let played = [mv("c3e4"), mv("d6d5")]; // legal, no immediate capture
        let mut e = ObjectiveEvidence {
            root: &p,
            session_id: 2,
            completed_depth: 18,
            exact_scores: true,
            best_score: Score::Centipawns(30),
            played_score: Score::Centipawns(10),
            best_line: &best,
            played_line: &played,
        };
        assert_eq!(
            assess_move(2, &p, mv("c3e4"), &e).unwrap().quality,
            MoveQuality::Good
        );
        let offered = LocalPosition::from_fen("7k/8/3p4/8/2N5/8/8/4K3 w - - 0 1").unwrap();
        let best = [mv("c4a5")];
        let line = [mv("c4e5"), mv("d6e5")];
        let e = ObjectiveEvidence {
            root: &offered,
            best_line: &best,
            played_line: &line,
            ..e
        };
        assert_eq!(
            assess_move(2, &offered, mv("c4e5"), &e).unwrap().quality,
            MoveQuality::CalculatedSacrifice
        );
    }
}
