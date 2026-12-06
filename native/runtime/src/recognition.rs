use crate::desktop::RawObservation;
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
use crate::{
    desktop::{detect_frame, Capture, CaptureBounds},
    vision::{BoardReader, Predictor},
};
use chesspilot_core::{
    detection::{detect_board, DetectedBoard, CHESSBOARD_CLASS_ID},
    fen::flip_board,
    Color,
};
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const INITIAL: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
pub const MAX_SCAN_FAILURES: u8 = 6;

#[derive(Clone, PartialEq, Eq)]
pub enum ScanMode {
    Auto,
    Manual,
    Reload,
    Calibrate,
    ConfirmRestart,
}

impl ScanMode {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Auto => "recognition_auto",
            Self::Manual | Self::Reload | Self::Calibrate | Self::ConfirmRestart => "scan",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Observation {
    pub board: DetectedBoard,
    pub orientation: Option<Color>,
    pub source: crate::desktop::CaptureBounds,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    Unobserved,
    Confirmed,
    Context,
    Conflict,
    Restart,
    Retry,
    Cancelled,
}

impl Outcome {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unobserved => "waiting_for_frame",
            Self::Confirmed => "confirmed",
            Self::Context => "opening_required",
            Self::Conflict => "position_conflict",
            Self::Restart => "restart_confirmation_required",
            Self::Retry => "retryable_failure",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Default)]
pub struct ScanState {
    failures: u8,
    next_attempt: Option<Instant>,
    blocked: bool,
    pub status: Option<String>,
    pub outcome: Outcome,
    pub observation: Option<Observation>,
    pub dismissed_opening: bool,
}

impl ScanState {
    pub fn can_start(&self, now: Instant) -> bool {
        !self.blocked
            && !matches!(
                self.outcome,
                Outcome::Context | Outcome::Conflict | Outcome::Restart
            )
            && self.failures < MAX_SCAN_FAILURES
            && self.next_attempt.is_none_or(|deadline| now >= deadline)
    }

    pub fn failures(&self) -> u8 {
        self.failures
    }

    pub fn ready(&mut self) {
        self.failures = 0;
        self.next_attempt = Some(Instant::now() + Duration::from_secs(8));
        self.status = None;
        self.outcome = Outcome::Unobserved;
    }

    pub fn observed(&mut self, outcome: Outcome, observation: Observation, message: &str) {
        self.ready();
        self.outcome = outcome;
        self.observation = Some(observation);
        self.status = Some(message.into());
    }

    pub fn resume(&mut self) {
        self.blocked = false;
    }

    pub fn pause(&mut self) {
        self.blocked = true;
        self.status = Some("Scans paused. Rescan to resume.".into());
    }

    pub fn explicitly_paused(&self) -> bool {
        self.blocked
    }

    pub fn paused(&self) -> bool {
        self.blocked || self.failures >= MAX_SCAN_FAILURES
    }

    pub fn failed(&mut self, reason: String, now: Instant) {
        self.failures = (self.failures + 1).min(MAX_SCAN_FAILURES);
        self.next_attempt = Some(now + Duration::from_secs(3 << (self.failures - 1).min(3)));
        self.status = Some(reason);
        if !matches!(
            self.outcome,
            Outcome::Context | Outcome::Conflict | Outcome::Restart
        ) {
            self.outcome = Outcome::Retry;
        }
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "android"))]
pub fn stable_board(
    capture: &mut impl Capture,
    reader: &mut BoardReader<impl Predictor>,
    previous: Option<&str>,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<(DetectedBoard, Option<Color>, CaptureBounds), String> {
    let mut identity = None;
    let mut consensus = None;
    for _ in 0..3 {
        if cancelled.load(Ordering::Acquire) {
            return Err("Board capture cancelled".into());
        }
        let frame = capture.capture_fresh(identity, deadline, cancelled)?;
        let raw = detect_frame(frame, reader, true, cancelled)?;
        log_candidates(&raw);
        let (board, orientation) = orient(&raw, previous)?.ok_or("No board candidate found")?;
        capture.validate_board(board.geometry)?;
        if let Some((last, last_orientation, source, timestamp)) = &consensus {
            let last: &DetectedBoard = last;
            let dx = (last.geometry.x - board.geometry.x).abs();
            let dy = (last.geometry.y - board.geometry.y).abs();
            let ds = (last.geometry.square_size - board.geometry.square_size).abs();
            let failure = if identity.is_some() && identity == raw.identity {
                Some("duplicate_frame_identity")
            } else if *timestamp >= raw.captured_at {
                Some("nonincreasing_capture_time")
            } else if *source != raw.source {
                Some("capture_bounds_changed")
            } else if last.fen != board.fen {
                Some("piece_placement_changed")
            } else if *last_orientation != orientation {
                Some("orientation_changed")
            } else if dx > 6.0 || dy > 6.0 || ds > 1.0 {
                Some("board_geometry_changed")
            } else {
                None
            };
            if let Some(reason) = failure {
                log::info!(target:"recognition", "Consensus rejected reason={reason} dx={dx:.2} dy={dy:.2} ds={ds:.2} previous_source={source:?} current_source={:?} previous_orientation={last_orientation:?} current_orientation={orientation:?} previous_frame={identity:?} current_frame={:?} previous_timestamp={timestamp:?} current_timestamp={:?}",
                    raw.source, raw.identity, raw.captured_at);
                return Err(format!("{reason}: waiting for stable board frames"));
            }
        }
        identity = raw.identity;
        consensus = Some((board, orientation, raw.source, raw.captured_at));
    }
    let (board, orientation, source, _) = consensus.expect("Three observations required");
    Ok((board, orientation, source))
}

pub(crate) fn log_candidates(raw: &RawObservation) {
    let mut candidates = raw
        .boxes
        .iter()
        .filter(|d| d.class_id == CHESSBOARD_CLASS_ID);
    let first = candidates.next();
    log::debug!(target:"recognition", "Observation frame={:?} source={:?} timestamp={:?} source_timestamp_ns={:?} age_ms={} inferences={} boards={} detected_pieces={} candidate={:?}",
        raw.identity, raw.source, raw.captured_at, raw.source_timestamp, raw.captured_at.elapsed().as_millis(), raw.inference_count,
        usize::from(first.is_some()) + candidates.count(),
        raw.boxes.iter().filter(|d| d.class_id != CHESSBOARD_CLASS_ID).count(),
        first.map(|d|(d.x, d.y, d.width, d.height, d.confidence)));
}

pub fn placement(fen: &str) -> &str {
    fen.split_ascii_whitespace().next().unwrap_or_default()
}

/// Recover only an exact, unique legal successor, never infer the turn from colour choice.
pub(crate) fn single_legal_successor(before: &str, observed: &str) -> Option<String> {
    use chess::{Board, MoveGen, Piece};
    let mut fields = before.split_ascii_whitespace();
    let position = fields.next()?;
    let turn = fields.next()?;
    fields.next()?;
    fields.next()?;
    let half = fields.next()?.parse::<u32>().ok()?;
    let full = fields.next()?.parse::<u32>().ok()?;
    let observed = placement(observed);
    if position == observed {
        return None;
    }
    let board = before.parse::<Board>().ok()?;
    let mut matched = None;
    for mv in MoveGen::new_legal(&board) {
        let next = board.make_move_new(mv);
        let generated = next.to_string();
        if placement(&generated) != observed {
            continue;
        }
        if matched.is_some() {
            return None;
        }
        let pawn = board.piece_on(mv.get_source()) == Some(Piece::Pawn);
        let capture = board.piece_on(mv.get_dest()).is_some();
        let half = if pawn || capture {
            0
        } else {
            half.checked_add(1)?
        };
        let full = if turn == "b" {
            full.checked_add(1)?
        } else {
            full
        };
        // chess::Board displays the EP pawn square, while FEN uses the passed-over square.
        let mut generated = generated.split_ascii_whitespace();
        let (position, turn, rights) = (generated.next()?, generated.next()?, generated.next()?);
        let ep = next.en_passant().map_or_else(
            || "-".into(),
            |pawn| {
                let rank = if turn == "w" {
                    chess::Rank::Sixth
                } else {
                    chess::Rank::Third
                };
                chess::Square::make_square(rank, pawn.get_file()).to_string()
            },
        );
        matched = Some(format!("{position} {turn} {rights} {ep} {half} {full}"));
    }
    matched
}

/// The detector can first see the board after both players have moved.
pub(crate) fn recover_legal_context(before: &str, observed: &str) -> Option<String> {
    if let Some(fen) = single_legal_successor(before, observed) {
        return Some(fen);
    }
    if before != INITIAL {
        return None;
    }
    use chess::{Board, MoveGen};
    use std::{collections::HashMap, sync::OnceLock};
    static TWO_PLIES: OnceLock<HashMap<String, Option<String>>> = OnceLock::new();
    let openings = TWO_PLIES.get_or_init(|| {
        let opening = Board::default();
        let mut positions = HashMap::new();
        for white in MoveGen::new_legal(&opening) {
            let first = opening.make_move_new(white);
            let Some(after_white) = single_legal_successor(INITIAL, &first.to_string()) else {
                continue;
            };
            for black in MoveGen::new_legal(&first) {
                let next = first.make_move_new(black);
                let Some(fen) = single_legal_successor(&after_white, &next.to_string()) else {
                    continue;
                };
                positions
                    .entry(placement(&fen).to_string())
                    .and_modify(|candidate| *candidate = None)
                    .or_insert(Some(fen));
            }
        }
        positions
    });
    openings.get(placement(observed)).cloned().flatten()
}

fn orient(
    raw: &RawObservation,
    confirmed: Option<&str>,
) -> Result<Option<(DetectedBoard, Option<Color>)>, String> {
    let mut board = detect_board(Color::White, &raw.boxes)
        .map_err(|issue| format!("{}: {issue}", issue.code()))?;
    let rotated = flip_board(&board.fen)?;
    let baseline = confirmed
        .filter(|value| !value.is_empty())
        .unwrap_or(INITIAL);
    let trusted = |fen: &str| {
        placement(fen) == placement(INITIAL)
            || placement(baseline) == placement(fen)
            || recover_legal_context(baseline, fen).is_some()
    };
    let orientation = match (trusted(&board.fen), trusted(&rotated)) {
        (true, false) => Some(Color::White),
        (false, true) => {
            board.fen = rotated;
            Some(Color::Black)
        }
        _ => None,
    };
    Ok(Some((board, orientation)))
}

// Castling, pawn advancement and captures cannot be undone by another legal move.
pub fn irreversible(fen: &str) -> bool {
    let mut fields = fen.split_ascii_whitespace();
    let pieces = fields.next().unwrap_or_default();
    let rights = fields.nth(1).unwrap_or_default();
    if pieces.is_empty() {
        return false;
    }
    pieces.matches(|c: char| c.is_ascii_alphabetic()).count() < 32
        || rights != "KQkq"
        || pieces.split('/').nth(1) != Some("pppppppp")
        || pieces.split('/').nth(6) != Some("PPPPPPPP")
}

#[derive(PartialEq, Debug)]
pub enum Restart {
    Confirm,
    Suggest,
    SuggestRestarted,
}

pub fn restart(terminal: bool, lost_board: bool, previous: &str) -> Restart {
    if terminal {
        Restart::Confirm
    } else if lost_board && irreversible(previous) {
        // A replay can return to the starting position after a brief obstruction.
        Restart::SuggestRestarted
    } else {
        Restart::Suggest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chesspilot_core::detection::{Detection, CHESSBOARD_CLASS_ID, CLASS_TO_FEN};

    #[test]
    fn retries_are_bounded_and_only_explicit_recovery_or_success_clears_them() {
        let mut state = ScanState::default();
        let mut now = Instant::now();
        for attempt in 1..=MAX_SCAN_FAILURES {
            assert!(state.can_start(now));
            state.failed("Board is changing".into(), now);
            assert_eq!(state.failures(), attempt);
            assert!(!state.can_start(now));
            now += Duration::from_secs(25);
        }
        assert!(state.paused());
        assert!(!state.can_start(now));
        state.ready();
        assert!(state.can_start(now));
        assert_eq!(state.failures(), 0);
        assert!(state.status.is_none());
    }

    fn raw(fen: &str) -> RawObservation {
        let detection = |x, y, size, class_id| Detection {
            x,
            y,
            width: size,
            height: size,
            class_id,
            confidence: 0.98,
        };
        let mut boxes = vec![detection(0.0, 0.0, 640.0, CHESSBOARD_CLASS_ID)];
        for (row, rank) in placement(fen).split('/').enumerate() {
            let mut column = 0;
            for piece in rank.chars() {
                if let Some(empty) = piece.to_digit(10) {
                    column += empty;
                } else {
                    let class = CLASS_TO_FEN
                        .iter()
                        .position(|value| *value == piece)
                        .unwrap();
                    boxes.push(detection(
                        f64::from(column) * 80.0 + 8.0,
                        row as f64 * 80.0 + 8.0,
                        64.0,
                        class as u8,
                    ));
                    column += 1;
                }
            }
        }
        RawObservation {
            boxes,
            source: crate::desktop::CaptureBounds {
                x: 0,
                y: 0,
                width: 640,
                height: 640,
            },
            captured_at: std::time::Instant::now(),
            inference_count: 1,
            identity: None,
            source_timestamp: None,
        }
    }

    #[test]
    fn trusts_both_initial_orientations_and_requires_a_match_midgame() {
        let normal = orient(&raw(INITIAL), None).unwrap().unwrap();
        assert_eq!(normal.1, Some(Color::White));
        let flipped = orient(&raw(&flip_board(INITIAL).unwrap()), None)
            .unwrap()
            .unwrap();
        assert_eq!(flipped.1, Some(Color::Black));
        assert_eq!(placement(&normal.0.fen), placement(&flipped.0.fen));

        let middle = "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3";
        let rotated = raw(&flip_board(middle).unwrap());
        assert_eq!(orient(&rotated, None).unwrap().unwrap().1, None);
        assert_eq!(
            orient(&rotated, Some(middle)).unwrap().unwrap().1,
            Some(Color::Black)
        );
    }

    #[test]
    fn opening_reconstructed_when_both_first_moves_precede_scan() {
        let after = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
        assert_eq!(
            recover_legal_context(INITIAL, after).as_deref(),
            Some(after)
        );
        let rotated = flip_board(after).unwrap();
        assert_eq!(
            orient(&raw(&rotated), None).unwrap().unwrap().1,
            Some(Color::Black)
        );
        assert!(recover_legal_context(INITIAL, "4k3/7p/8/8/4P3/8/P7/4K3 w - - 0 1").is_none());
    }

    #[test]
    fn legal_successor_orientation_and_en_passant_metadata() {
        let first = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        for (fen, expected) in [
            (first.into(), Color::White),
            (flip_board(first).unwrap(), Color::Black),
        ] {
            let (board, side) = orient(&raw(&fen), None).unwrap().unwrap();
            assert_eq!(side, Some(expected));
            assert_eq!(placement(&board.fen), placement(first));
        }
        let before = "4k3/3p4/8/4P3/8/8/8/4K3 b - - 12 24";
        let after = "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 25";
        let derived = single_legal_successor(before, after).unwrap();
        assert_eq!(derived, after);
        assert!(single_legal_successor(&derived, "4k3/8/3P4/8/8/8/8/4K3").is_some());
    }

    #[test]
    fn scan_pipeline_accepts_distinct_identical_pixels_and_rejects_unstable_observations() {
        use crate::desktop::{CapturedFrame, FrameIdentity};
        use crate::vision::RgbFrame;
        use std::collections::VecDeque;

        struct Frames(VecDeque<CapturedFrame>);
        impl Capture for Frames {
            fn capture(&mut self) -> Result<CapturedFrame, String> {
                self.0.pop_front().ok_or_else(|| "No test frame".into())
            }
        }
        struct Detections(VecDeque<Vec<Detection>>);
        impl Predictor for Detections {
            fn predict(&mut self, _: &RgbFrame) -> Result<Vec<Detection>, String> {
                self.0
                    .pop_front()
                    .ok_or_else(|| "No test detections".into())
            }
        }
        let now = Instant::now();
        let frame = |sequence, timestamp_ms| {
            let image = RgbFrame::new(640, 640, vec![0; 640 * 640 * 3]).unwrap();
            let mut frame = CapturedFrame::new(image, 0, 0);
            frame.captured_at = now + Duration::from_millis(timestamp_ms);
            frame.identity = Some(FrameIdentity {
                epoch: 1,
                revision: 0,
                sequence,
            });
            frame.source_timestamp = Some(timestamp_ms * 1_000_000);
            frame
        };
        let scan = |frames: Vec<CapturedFrame>, detections: Vec<Vec<Detection>>| {
            stable_board(
                &mut Frames(frames.into()),
                &mut BoardReader::new(Detections(detections.into())),
                None,
                &AtomicBool::new(false),
                now + Duration::from_secs(3),
            )
        };
        let opening = raw(INITIAL).boxes;
        let mut jitter = opening.clone();
        jitter[0].x += 1.5;
        jitter[0].width += 0.5;
        let confirmed = scan(
            vec![frame(1, 1), frame(2, 2), frame(3, 3)],
            vec![opening.clone(), jitter.clone(), opening.clone()],
        )
        .unwrap();
        assert_eq!(placement(&confirmed.0.fen), placement(INITIAL));
        for (second, expected) in [
            (frame(1, 2), "duplicate_frame_identity"),
            (frame(2, 1), "nonincreasing_capture_time"),
        ] {
            let error = scan(
                vec![frame(1, 1), second],
                vec![opening.clone(), opening.clone()],
            )
            .unwrap_err();
            assert!(error.starts_with(expected), "{error}");
        }
        jitter[0].x += 8.0;
        let moved = raw("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1").boxes;
        for (second, expected) in [
            (jitter, "board_geometry_changed"),
            (moved, "piece_placement_changed"),
        ] {
            let error = scan(
                vec![frame(1, 1), frame(2, 2)],
                vec![opening.clone(), second],
            )
            .unwrap_err();
            assert!(error.starts_with(expected), "{error}");
        }
    }

    #[test]
    fn ambiguous_nonterminal_transitions_require_confirmation() {
        let progressed = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        assert_eq!(restart(false, false, progressed), Restart::Suggest);
        assert_eq!(restart(false, true, progressed), Restart::SuggestRestarted);
        assert_eq!(restart(true, false, INITIAL), Restart::Confirm);
        assert_eq!(restart(false, true, INITIAL), Restart::Suggest);
        assert_eq!(restart(false, true, ""), Restart::Suggest);
    }
}
