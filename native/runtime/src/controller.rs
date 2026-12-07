//! Serialized capture, analysis, execution and visual verification.
use crate::{
    desktop::{
        self, input::InputError, Capture, CaptureBounds, FrameIdentity, Observation, RawObservation,
    },
    engine::{Analysis, EngineService, Score},
    vision::{BoardReader, Predictor},
};
use chesspilot_core::{
    board::{fen_to_list, BoardGeometry, Point},
    config::{self, MoveMode, Settings},
    detection::get_fen_from_position,
    fen::{is_two_square_king_move, rook_move, update_fen_castling_rights, CastleSide},
    notation::Move,
    promotion::detect_promotion_pieces,
    validation::{did_castling_move, did_my_piece_move},
    Color,
};
use std::{
    fmt,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub trait BoardSource {
    fn orientation(&self, color: Color) -> Color {
        color
    }

    fn has_fresh_replies(&self) -> bool {
        false
    }
    fn keep_confirmed(&mut self, _observation: Observation) {}
    fn take_confirmed(&mut self) -> Option<Observation> {
        None
    }

    fn observe_fresh(
        &mut self,
        _color: Color,
        _cursor: &mut Option<FrameIdentity>,
        _deadline: Instant,
        _cancelled: &AtomicBool,
    ) -> Result<(Observation, u64), String> {
        Err("Source has no scoped fresh-frame support".into())
    }

    fn observe(&mut self, color: Color, cancelled: &AtomicBool) -> Result<Observation, String>;
    fn raw(&mut self, cancelled: &AtomicBool) -> Result<RawObservation, String>;
}
pub struct Perception<'a, C, P> {
    pub capture: C,
    pub reader: &'a mut BoardReader<P>,
    pub bottom: Option<Color>,
    pub(crate) confirmed: Option<Observation>,
}
impl<C: Capture, P: Predictor> BoardSource for Perception<'_, C, P> {
    fn orientation(&self, color: Color) -> Color {
        self.bottom.unwrap_or(color)
    }
    fn has_fresh_replies(&self) -> bool {
        self.capture.has_fresh_replies()
    }
    fn keep_confirmed(&mut self, observation: Observation) {
        self.confirmed = Some(observation);
    }
    fn take_confirmed(&mut self) -> Option<Observation> {
        self.confirmed
            .take()
            .filter(|f| f.captured_at.elapsed() < Duration::from_millis(150))
    }
    fn observe_fresh(
        &mut self,
        color: Color,
        cursor: &mut Option<FrameIdentity>,
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Result<(Observation, u64), String> {
        let frame = self.capture.capture_fresh(*cursor, deadline, cancelled)?;
        let identity = frame.identity.ok_or("Missing Android frame identity")?;
        let timestamp = frame
            .source_timestamp
            .ok_or("Missing Android frame timestamp")?;
        if cursor.is_some_and(|old| {
            old.epoch != identity.epoch
                || old.revision != identity.revision
                || old.sequence >= identity.sequence
        }) {
            return Err("Frame identity changed or repeated".into());
        }
        *cursor = Some(identity);
        let raw = desktop::detect_frame(frame, self.reader, true, cancelled)?;
        let observed = desktop::observed_board(&self.capture, raw, self.bottom.unwrap_or(color))?;
        Ok((observed, timestamp))
    }
    fn observe(&mut self, color: Color, cancelled: &AtomicBool) -> Result<Observation, String> {
        desktop::observe(
            &mut self.capture,
            self.reader,
            self.bottom.unwrap_or(color),
            cancelled,
        )
    }
    fn raw(&mut self, cancelled: &AtomicBool) -> Result<RawObservation, String> {
        desktop::capture_positions(&mut self.capture, self.reader, false, cancelled)
    }
}
pub trait Automation {
    fn fast_execution(&self) -> bool {
        false
    }
    fn return_pointer(
        &mut self,
        _target: desktop::return_target::ReturnTarget,
        _cancelled: &AtomicBool,
    ) -> Result<(), String> {
        Err("Pointer return is unavailable on this platform".into())
    }
    fn humanize(&mut self, point: Point, square_size: f64, limit: f64) -> Result<Point, String> {
        desktop::input::offset_point(
            point,
            square_size,
            limit,
            [desktop::input::random_unit(), desktop::input::random_unit()],
        )
    }
    fn move_piece(
        &mut self,
        start: Point,
        end: Point,
        mode: MoveMode,
        cancelled: &AtomicBool,
    ) -> Result<(), InputError>;
    fn tap(&mut self, point: Point, cancelled: &AtomicBool) -> Result<(), InputError>;
    fn wait(&mut self, duration: Duration, cancelled: &AtomicBool) -> Result<(), InputError> {
        let deadline = Instant::now() + duration;
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(InputError::Cancelled { dispatched: false });
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            thread::sleep(remaining.min(Duration::from_millis(5)));
        }
    }
}
#[cfg(windows)]
impl Automation for desktop::windows::WindowsPointer {
    fn return_pointer(
        &mut self,
        target: desktop::return_target::ReturnTarget,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        self.return_to_window(target, cancelled)
    }
    fn move_piece(
        &mut self,
        start: Point,
        end: Point,
        mode: MoveMode,
        cancelled: &AtomicBool,
    ) -> Result<(), InputError> {
        desktop::input::windows_move(self, start, end, mode, cancelled)
    }
    fn tap(&mut self, point: Point, cancelled: &AtomicBool) -> Result<(), InputError> {
        desktop::input::windows_tap(self, point, cancelled)
    }
}
pub trait Analyzer {
    fn analyze(
        &mut self,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(&Analysis),
    ) -> Result<Analysis, String>;
    fn reconcile_reply(
        &mut self,
        _before: &str,
        _observed: &str,
        _cancelled: &AtomicBool,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }
}
impl Analyzer for EngineService {
    fn reconcile_reply(
        &mut self,
        before: &str,
        observed: &str,
        cancelled: &AtomicBool,
    ) -> Result<Option<String>, String> {
        EngineService::reconcile_reply(self, before, observed, cancelled).map_err(|e| e.to_string())
    }
    fn analyze(
        &mut self,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(&Analysis),
    ) -> Result<Analysis, String> {
        self.get_best_move_with_info(depth, fen, cancelled, progress)
            .map_err(|e| e.to_string())
    }
}
pub trait History: Analyzer {
    fn ponder_status(&self) -> crate::engine::PonderStatus {
        crate::engine::PonderStatus::default()
    }
    fn begin_ponder(
        &mut self,
        _before: &str,
        _prediction: &str,
        _cancelled: &AtomicBool,
    ) -> Result<(), String> {
        Ok(())
    }
    fn poll_ponder(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn has_legal_moves(&mut self, fen: &str, cancelled: &AtomicBool) -> Result<bool, String>;
}
impl History for EngineService {
    fn ponder_status(&self) -> crate::engine::PonderStatus {
        EngineService::ponder_status(self)
    }
    fn begin_ponder(
        &mut self,
        before: &str,
        prediction: &str,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        EngineService::begin_ponder(self, before, prediction, cancelled).map_err(|e| e.to_string())
    }

    fn poll_ponder(&mut self) -> Result<(), String> {
        EngineService::poll_ponder(self).map_err(|e| e.to_string())
    }

    fn has_legal_moves(&mut self, fen: &str, cancelled: &AtomicBool) -> Result<bool, String> {
        self.legal_moves(fen, cancelled)
            .map(|moves| !moves.is_empty())
            .map_err(|e| e.to_string())
    }
}
#[derive(Debug)]
pub enum PlayError {
    Stopped,
    Detection(String),
    GeometryChanged,
    PositionChanged,
    StaleCapture,
    Engine(String),
    Input(InputError),
    VerificationFailed,
    HistoryMismatch,
}
impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped => write!(f, "Stopped"),
            Self::Detection(e) => write!(f, "Board detection failed: {e}"),
            Self::GeometryChanged => write!(
                f,
                "Board or capture geometry changed; rescan before playing"
            ),
            Self::PositionChanged => {
                write!(f, "Board changed during analysis; analyze the new position")
            }
            Self::StaleCapture => write!(f, "Board capture is too old to dispatch input; rescan"),
            Self::Engine(e) => write!(f, "Engine error: {e}"),
            Self::Input(e) => e.fmt(f),
            Self::VerificationFailed => write!(
                f,
                "Move could not be verified; check the board before retrying"
            ),
            Self::HistoryMismatch => write!(
                f,
                "Board does not match one legal reply; resynchronize before Auto"
            ),
        }
    }
}
impl std::error::Error for PlayError {}
impl From<InputError> for PlayError {
    fn from(error: InputError) -> Self {
        if matches!(error, InputError::Cancelled { .. }) {
            Self::Stopped
        } else {
            Self::Input(error)
        }
    }
}
pub enum Progress {
    Ponder(crate::engine::PonderStatus),
    Status(&'static str),
    Analysis(Analysis),
    Candidate(Analysis),
    Observed(KnownPosition),
    Position(KnownPosition),
    Played(MoveOutcome),
    Terminal,
    Dispatching,
    Timing {
        recognition_ms: u64,
        validation_ms: u64,
        confirmed_ms: u64,
    },
}
#[derive(Clone)]
pub struct KnownPosition {
    pub fen: String,
    pub geometry: BoardGeometry,
    pub source: CaptureBounds,
}
#[derive(Clone)]
pub struct MoveOutcome {
    pub analysis: Analysis,
    pub confirmed_fen: Option<String>,
    pub intermediate_fen: Option<String>,
    pub geometry: BoardGeometry,
    pub source: CaptureBounds,
}
impl MoveOutcome {
    pub fn position(&self) -> Option<KnownPosition> {
        self.confirmed_fen.as_ref().map(|fen| KnownPosition {
            fen: fen.clone(),
            geometry: self.geometry,
            source: self.source,
        })
    }
}
pub struct PlayRequest<'a> {
    pub settings: &'a Settings,
    pub color: Color,
    pub known_position: Option<&'a KnownPosition>,
}
pub struct AutoRequest<'a> {
    pub settings: &'a Settings,
    pub color: Color,
    pub position: Option<KnownPosition>,
}
fn check(cancelled: &AtomicBool) -> Result<(), PlayError> {
    if cancelled.load(Ordering::Acquire) {
        Err(PlayError::Stopped)
    } else {
        Ok(())
    }
}
fn placement(fen: &str) -> &str {
    fen.split_whitespace().next().unwrap_or("")
}
fn same_geometry(a: BoardGeometry, b: BoardGeometry) -> bool {
    let tolerance = (a.square_size.min(b.square_size) * 0.04).clamp(2., 6.);
    (a.x - b.x).abs() <= tolerance
        && (a.y - b.y).abs() <= tolerance
        && ((a.x + a.square_size * 8.) - (b.x + b.square_size * 8.)).abs() <= tolerance
        && ((a.y + a.square_size * 8.) - (b.y + b.square_size * 8.)).abs() <= tolerance
}
fn geometry(reference: &Observation, current: &Observation) -> Result<(), PlayError> {
    if reference.source != current.source
        || !same_geometry(reference.board.geometry, current.board.geometry)
    {
        Err(PlayError::GeometryChanged)
    } else {
        Ok(())
    }
}
fn fresh(captured_at: Instant) -> Result<(), PlayError> {
    if captured_at.elapsed() > Duration::from_secs(3) {
        Err(PlayError::StaleCapture)
    } else {
        Ok(())
    }
}
fn observe(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    color: Color,
    cancelled: &AtomicBool,
) -> Result<Observation, PlayError> {
    let mut last = "No board observation".to_owned();
    for attempt in 0..config::MAX_FEN_EXTRACTION_RETRIES {
        check(cancelled)?;
        match source.observe(color, cancelled) {
            Ok(value) => {
                check(cancelled)?;
                return Ok(value);
            }
            Err(e) => last = e,
        }
        if attempt + 1 < config::MAX_FEN_EXTRACTION_RETRIES {
            input.wait(Duration::from_secs_f64(config::FEN_RETRY_DELAY), cancelled)?;
        }
    }
    check(cancelled)?;
    Err(PlayError::Detection(last))
}
// Allow a surface refresh that began promptly to finish under contention. This
// is a wait for new evidence, not permission to dispatch on an older frame.
fn fresh_before_input(
    source: &mut impl BoardSource,
    reference: &Observation,
    color: Color,
    cancelled: &AtomicBool,
) -> Result<Observation, PlayError> {
    let deadline = Instant::now() + Duration::from_millis(1250);
    let mut cursor = None;
    for attempt in 0..2 {
        check(cancelled)?;
        let (current, _) = source
            .observe_fresh(color, &mut cursor, deadline, cancelled)
            .map_err(PlayError::Detection)?;
        check(cancelled)?;
        geometry(reference, &current)?;
        if placement(&reference.board.fen) != placement(&current.board.fen) {
            return Err(PlayError::PositionChanged);
        }
        if current.captured_at.elapsed() <= Duration::from_millis(500) && Instant::now() < deadline
        {
            return Ok(current);
        }
        if attempt == 0 && Instant::now() < deadline {
            log::debug!(target:"timing", "pre_input_frame_aged retrying_with_same_capture_identity");
        } else {
            break;
        }
    }
    Err(PlayError::StaleCapture)
}
fn dispatch(
    input: &mut impl Automation,
    observation: &Observation,
    color: Color,
    mv: Move,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), PlayError> {
    check(cancelled)?;
    fresh(observation.captured_at)?;
    let (from, to) = mv.indices(color);
    let mut point = |square: (usize, usize)| {
        observation
            .board
            .geometry
            .center(square.0, square.1)
            .and_then(|point| input.humanize(point, observation.board.geometry.square_size, 16.))
            .and_then(|p| observation.source.input_point(p))
            .map_err(PlayError::Detection)
    };
    let start = point(from)?;
    let end = point(to)?;
    input.move_piece(start, end, mode, cancelled)?;
    check(cancelled)
}
fn settle(
    input: &mut impl Automation,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), PlayError> {
    input.wait(
        Duration::from_millis(if mode == MoveMode::Click { 400 } else { 100 }),
        cancelled,
    )?;
    Ok(())
}
struct Verification<'a> {
    color: Color,
    expected: &'a str,
    promotion: bool,
    checkmate: bool,
}
fn verify(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl Analyzer,
    reference: &Observation,
    request: Verification<'_>,
    cancelled: &AtomicBool,
) -> Result<String, PlayError> {
    let Verification {
        color,
        expected,
        promotion,
        checkmate,
    } = request;
    let timeout = Duration::from_secs(2);
    let interval = Duration::from_millis(if promotion { 300 } else { 200 });
    let deadline = Instant::now() + timeout;
    let mut mate_frame = None;
    for _ in 0..timeout.as_millis().div_ceil(interval.as_millis()) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        input.wait(interval.min(remaining), cancelled)?;
        check(cancelled)?;
        if let Ok(current) = source.observe(color, cancelled) {
            if reference.source != current.source {
                return Err(PlayError::GeometryChanged);
            }
            fresh(current.captured_at)?;
            let geometry_result = geometry(reference, &current);
            if geometry_result.is_ok() && placement(&current.board.fen) == placement(expected) {
                check(cancelled)?;
                return Ok(expected.into());
            }
            // Result popups can hide enemy pieces and distort the detected board outline.
            if checkmate {
                let actual = fen_to_list(&current.board.fen).map_err(PlayError::Detection)?;
                let expected_cells = fen_to_list(expected).map_err(PlayError::Engine)?;
                let matches = actual.iter().zip(expected_cells).all(|(&seen, wanted)| {
                    seen == wanted
                        || (seen == ' '
                            && wanted.is_ascii_alphabetic()
                            && wanted.is_ascii_uppercase() != (color == Color::White)
                            && !wanted.eq_ignore_ascii_case(&'k'))
                });
                if matches {
                    let visible = placement(&current.board.fen);
                    if mate_frame.as_deref() == Some(visible) {
                        check(cancelled)?;
                        log::debug!(target: "session", "Verified mating move across two result-overlay frames");
                        return Ok(expected.into());
                    }
                    mate_frame = Some(visible.to_owned());
                    continue;
                }
            }
            mate_frame = None;
            geometry_result?;
            if placement(&current.board.fen) != placement(&reference.board.fen) {
                if let Some(fen) = engine
                    .reconcile_reply(expected, &current.board.fen, cancelled)
                    .map_err(PlayError::Engine)?
                {
                    check(cancelled)?;
                    return Ok(fen);
                }
            }
        } else {
            mate_frame = None;
        }
    }
    check(cancelled)?;
    Err(PlayError::VerificationFailed)
}
fn verify_fresh_move(
    source: &mut impl BoardSource,
    reference: &Observation,
    color: Color,
    expected: &str,
    cancelled: &AtomicBool,
) -> Result<String, PlayError> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut cursor = None;
    let mut confirmation: Option<(String, u64)> = None;
    while Instant::now() < deadline {
        check(cancelled)?;
        match source.observe_fresh(color, &mut cursor, deadline, cancelled) {
            Ok((current, timestamp)) => {
                geometry(reference, &current)?;
                if current.captured_at.elapsed() > Duration::from_millis(500) {
                    continue;
                }
                let next = if placement(&current.board.fen) == placement(expected) {
                    Some(expected.to_owned())
                } else {
                    // A quick opponent reply may arrive before we see our own settled frame.
                    crate::recognition::single_legal_successor(expected, &current.board.fen)
                };
                if let Some(next) = next {
                    if let Some((prior, first)) = &confirmation {
                        if prior == &next {
                            if timestamp.saturating_sub(*first) >= 12_000_000 {
                                log::debug!(target:"timing",
                                    "post_input_confirmed includes_reply={} first_source_ns={first} confirming_source_ns={timestamp}",
                                    next != expected);
                                return Ok(next);
                            }
                            continue;
                        }
                    }
                    confirmation = Some((next, timestamp));
                } else {
                    confirmation = None;
                }
            }
            Err(error)
                if error.contains("no longer active") || error.contains("capture changed") =>
            {
                return Err(PlayError::GeometryChanged)
            }
            Err(_) => {
                confirmation = None;
            }
        }
    }
    Err(PlayError::VerificationFailed)
}
struct CastleMove<'a> {
    king: &'a str,
    side: CastleSide,
    expected: &'a str,
}
fn castle(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    reference: &Observation,
    color: Color,
    plan: CastleMove<'_>,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<bool, PlayError> {
    let CastleMove {
        king,
        side,
        expected,
    } = plan;
    let rook = rook_move(color, side);
    let rook_move = Move::parse(rook).map_err(PlayError::Engine)?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut king_only_seen = false;
    let mut fallback = None;
    input.wait(Duration::from_millis(250), cancelled)?;
    for _ in 0..10 {
        check(cancelled)?;
        if Instant::now() >= deadline {
            break;
        }
        if let Ok(current) = source.observe(color, cancelled) {
            geometry(reference, &current)?;
            fresh(current.captured_at)?;
            if placement(&current.board.fen) == placement(expected) {
                return Ok(true);
            }
            let cells = fen_to_list(&current.board.fen).map_err(PlayError::Detection)?;
            let rook_char = if color == Color::White { 'R' } else { 'r' };
            if did_my_piece_move(color, &reference.board.fen, &current.board.fen, king)
                .map_err(PlayError::Detection)?
                && cells[rook_move.from] == rook_char
                && cells[rook_move.to] == ' '
            {
                // Let the automatic rook animation finish throughout the inspection window.
                fallback = king_only_seen.then_some(current);
                king_only_seen = true;
            } else {
                king_only_seen = false;
                fallback = None;
            }
        } else {
            king_only_seen = false;
            fallback = None;
        }
        input.wait(
            Duration::from_millis(200).min(deadline.saturating_duration_since(Instant::now())),
            cancelled,
        )?;
    }
    check(cancelled)?;
    if let Some(current) = fallback {
        dispatch(
            input,
            &current,
            source.orientation(color),
            rook_move,
            mode,
            cancelled,
        )?;
        settle(input, mode, cancelled)?;
        return Ok(false);
    }
    Err(PlayError::VerificationFailed)
}
fn menu_choice(
    raw: &RawObservation,
    board: BoardGeometry,
    color: Color,
    bottom: Color,
    mv: Move,
) -> Result<Option<Point>, PlayError> {
    let Some(wanted) = mv.promotion else {
        return Ok(None);
    };
    let (_, square) = mv.indices(bottom);
    let target = board
        .center(square.0, square.1)
        .map_err(PlayError::Detection)?;
    let size = board.square_size;
    let pieces = detect_promotion_pieces(&raw.boxes, board, color).map_err(PlayError::Detection)?;
    let mut choice = None;
    // A four-piece aligned menu near the destination is required; ordinary back-rank pieces are insufficient.
    for anchor in pieces.iter().filter(|p| {
        (p.position.x - target.x).abs() <= size * 0.65
            && (p.position.y - target.y).abs() <= size * 0.65
    }) {
        for (dx, dy) in [(0., 1.), (0., -1.), (1., 0.), (-1., 0.)] {
            let mut chars = Vec::new();
            let mut selected = None;
            for step in 0..4 {
                let x = anchor.position.x + dx * size * step as f64;
                let y = anchor.position.y + dy * size * step as f64;
                let matches: Vec<_> = pieces
                    .iter()
                    .filter(|p| {
                        (p.position.x - x).abs() < size * 0.4
                            && (p.position.y - y).abs() < size * 0.4
                    })
                    .collect();
                if matches.len() != 1 {
                    break;
                }
                let piece = matches[0];
                let ch = piece.piece_char.to_ascii_lowercase();
                if chars.contains(&ch) {
                    break;
                }
                chars.push(ch);
                if ch == wanted {
                    selected = Some(piece.position);
                }
            }
            if chars.len() == 4 {
                if choice.is_some() && choice != selected {
                    return Ok(None);
                }
                choice = selected;
            }
        }
    }
    Ok(choice)
}
fn promote(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    reference: &Observation,
    color: Color,
    mv: Move,
    expected: &str,
    cancelled: &AtomicBool,
) -> Result<bool, PlayError> {
    let deadline = Instant::now() + Duration::from_millis(1500);
    for _ in 0..10 {
        check(cancelled)?;
        if Instant::now() >= deadline {
            break;
        }
        if let Ok(raw) = source.raw(cancelled) {
            check(cancelled)?;
            fresh(raw.captured_at)?;
            if raw.source != reference.source {
                return Err(PlayError::GeometryChanged);
            }
            let Some(board) = raw.boxes.iter().find(|b| b.class_id == 12) else {
                input.wait(Duration::from_millis(150), cancelled)?;
                continue;
            };
            let geometry = BoardGeometry::new(board.x, board.y, board.width / 8.)
                .map_err(PlayError::Detection)?;
            if !same_geometry(reference.board.geometry, geometry) {
                return Err(PlayError::GeometryChanged);
            }
            if let Some(current) = get_fen_from_position(source.orientation(color), &raw.boxes)
                .map_err(PlayError::Detection)?
            {
                if placement(&current.fen) == placement(expected) {
                    return Ok(true);
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            if let Some(point) = menu_choice(&raw, geometry, color, source.orientation(color), mv)?
            {
                fresh(raw.captured_at)?;
                check(cancelled)?;
                let point = input
                    .humanize(point, geometry.square_size, 8.)
                    .map_err(PlayError::Detection)?;
                input.tap(
                    raw.source
                        .input_point(point)
                        .map_err(PlayError::Detection)?,
                    cancelled,
                )?;
                input.wait(Duration::from_millis(100), cancelled)?;
                return Ok(false);
            }
        }
        input.wait(Duration::from_millis(150), cancelled)?;
    }
    Ok(false)
}
pub fn play(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    settings: &Settings,
    color: Color,
    cancelled: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<MoveOutcome, PlayError> {
    play_position(
        source,
        input,
        engine,
        PlayRequest {
            settings,
            color,
            known_position: None,
        },
        cancelled,
        progress,
    )
}

const STARTING_FEN: &str = crate::recognition::INITIAL;

fn untracked_fen(fen: &str, color: Color, android: bool) -> Result<String, PlayError> {
    if !android {
        return update_fen_castling_rights(color, true, true, fen).map_err(PlayError::Detection);
    }
    // A screenshot of an ongoing game cannot establish whether a king or rook has moved.
    Ok(format!("{} {} - - 0 1", placement(fen), color.fen()))
}

pub fn play_position(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    request: PlayRequest<'_>,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<MoveOutcome, PlayError> {
    let PlayRequest {
        settings,
        color,
        known_position,
    } = request;
    let android = cfg!(target_os = "android");
    let initial = if android && known_position.is_none() {
        progress(Progress::Status("Analyzing board..."));
        Some(observe(source, input, color, cancelled)?)
    } else {
        None
    };
    let starting_position = initial
        .as_ref()
        .filter(|position| placement(&position.board.fen) == placement(STARTING_FEN))
        .map(|position| KnownPosition {
            fen: STARTING_FEN.into(),
            geometry: position.board.geometry,
            source: position.source,
        });
    let known_position = known_position.or(starting_position.as_ref());
    let reconciled = if let Some(known) =
        known_position.filter(|known| known.fen.split_whitespace().nth(1) != Some(color.fen()))
    {
        check(cancelled)?;
        if !engine
            .has_legal_moves(&known.fen, cancelled)
            .map_err(PlayError::Engine)?
        {
            return Ok(MoveOutcome {
                analysis: Analysis {
                    best_move: None,
                    updated_fen: None,
                    score: None,
                    depth: 0,
                    stopped: false,
                    metrics: Default::default(),
                    ponder_move: None,
                },
                confirmed_fen: None,
                intermediate_fen: None,
                geometry: known.geometry,
                source: known.source,
            });
        }
        progress(Progress::Status("Waiting for opponent..."));
        let position = wait_for_reply(
            source,
            input,
            engine,
            &AutoRequest {
                settings,
                color,
                position: Some(known.clone()),
            },
            cancelled,
            &mut progress,
        )?;
        check(cancelled)?;
        progress(Progress::Observed(position.clone()));
        Some(position)
    } else {
        None
    };
    let recognition_start = Instant::now();
    let original = match (initial, &reconciled) {
        (Some(position), None) => position,
        _ => match source.take_confirmed() {
            Some(approved) => approved,
            None => observe(source, input, color, cancelled)?,
        },
    };
    let recognition_ms = recognition_start.elapsed().as_millis() as u64;
    let response_start = Instant::now();
    let validation_start = Instant::now();
    let known_position = reconciled.as_ref().or(known_position);
    progress(Progress::Status("Analyzing board..."));
    let canonical_fen = if let Some(known) = known_position {
        validate_known(known, &original)?;
        if placement(&known.fen) != placement(&original.board.fen) {
            return Err(PlayError::PositionChanged);
        }
        let fields: Vec<_> = known.fen.split_whitespace().collect();
        if fields.len() != 6 || fields[1] != color.fen() {
            return Err(PlayError::HistoryMismatch);
        }
        known.fen.clone()
    } else {
        untracked_fen(&original.board.fen, color, android)?
    };
    let preparation_ms = validation_start.elapsed().as_millis() as u64;
    progress(Progress::Position(KnownPosition {
        fen: canonical_fen.clone(),
        geometry: original.board.geometry,
        source: original.source,
    }));
    let fen = {
        let mut fields: Vec<_> = canonical_fen.split_whitespace().collect();
        // Preferences restrict analysis; the confirmed position keeps its actual rights.
        let rights: String = fields[2]
            .chars()
            .filter(|ch| match (color, *ch) {
                (Color::White, 'K') | (Color::Black, 'k') => settings.kingside,
                (Color::White, 'Q') | (Color::Black, 'q') => settings.queenside,
                _ => true,
            })
            .collect();
        fields[2] = if rights.is_empty() { "-" } else { &rights };
        fields.join(" ")
    };
    check(cancelled)?;
    let analysis = engine
        .analyze(settings.depth, &fen, cancelled, &mut |analysis| {
            progress(Progress::Analysis(analysis.clone()))
        })
        .map_err(PlayError::Engine)?;
    check(cancelled)?;
    progress(Progress::Candidate(analysis.clone()));
    let Some(value) = analysis.best_move.as_deref() else {
        return Ok(MoveOutcome {
            analysis,
            confirmed_fen: None,
            intermediate_fen: None,
            geometry: original.board.geometry,
            source: original.source,
        });
    };
    let validation_start = Instant::now();
    let mv = Move::parse(value).map_err(PlayError::Engine)?;
    let predicted = analysis
        .updated_fen
        .as_deref()
        .ok_or_else(|| PlayError::Engine("Missing updated position".into()))?;
    let canonical_expected = if canonical_fen != fen {
        engine
            .reconcile_reply(&canonical_fen, predicted, cancelled)
            .map_err(PlayError::Engine)?
            .ok_or_else(|| {
                PlayError::Engine("Best move could not be applied to the canonical position".into())
            })?
    } else {
        predicted.to_owned()
    };
    check(cancelled)?;
    let expected = canonical_expected.as_str();
    let side = is_two_square_king_move(value, &fen, color).map_err(PlayError::Engine)?;
    let valid = if let Some(side) = side {
        if !(if side == CastleSide::Kingside {
            settings.kingside
        } else {
            settings.queenside
        }) {
            return Err(PlayError::Engine(
                "Engine requested disabled castling".into(),
            ));
        }
        let rook = rook_move(color, side);
        did_castling_move(color, &fen, expected, value, rook)
    } else {
        did_my_piece_move(color, &fen, expected, value)
    }
    .map_err(PlayError::Engine)?;
    if !valid {
        return Err(PlayError::Engine(
            "Best move and updated position disagree".into(),
        ));
    }
    let checkmate = analysis.score == Some(Score::Mate(1))
        && !engine
            .has_legal_moves(expected, cancelled)
            .map_err(PlayError::Engine)?;
    progress(Progress::Status("Checking board before input..."));
    let current = if input.fast_execution() {
        fresh_before_input(source, &original, color, cancelled)?
    } else {
        observe(source, input, color, cancelled)?
    };
    geometry(&original, &current)?;
    if placement(&original.board.fen) != placement(&current.board.fen) {
        return Err(PlayError::PositionChanged);
    }
    let validation_ms = preparation_ms + validation_start.elapsed().as_millis() as u64;
    progress(Progress::Dispatching);
    dispatch(
        input,
        &current,
        source.orientation(color),
        mv,
        settings.move_mode,
        cancelled,
    )?;
    let mut confirmed = false;
    if let Some(side) = side {
        confirmed = match castle(
            source,
            input,
            &current,
            color,
            CastleMove {
                king: value,
                side,
                expected,
            },
            settings.move_mode,
            cancelled,
        ) {
            Ok(value) => value,
            Err(PlayError::VerificationFailed) => false,
            Err(error) => return Err(error),
        };
    } else if !input.fast_execution() || mv.promotion.is_some() || checkmate {
        settle(input, settings.move_mode, cancelled)?;
    }
    if mv.promotion.is_some() {
        progress(Progress::Status("Checking promotion..."));
        confirmed = promote(source, input, &current, color, mv, expected, cancelled)?;
    }
    let confirmed_fen = if !confirmed {
        progress(Progress::Status("Verifying move..."));
        if input.fast_execution() && mv.promotion.is_none() && side.is_none() && !checkmate {
            verify_fresh_move(source, &current, color, expected, cancelled)?
        } else {
            verify(
                source,
                input,
                engine,
                &current,
                Verification {
                    color,
                    expected,
                    promotion: mv.promotion.is_some(),
                    checkmate,
                },
                cancelled,
            )?
        }
    } else {
        expected.to_owned()
    };
    check(cancelled)?;
    progress(Progress::Timing {
        recognition_ms,
        validation_ms,
        confirmed_ms: recognition_ms + response_start.elapsed().as_millis() as u64,
    });
    Ok(MoveOutcome {
        intermediate_fen: (canonical_expected != confirmed_fen).then_some(canonical_expected),
        confirmed_fen: Some(confirmed_fen),
        geometry: current.board.geometry,
        source: current.source,
        analysis,
    })
}
fn validate_known(known: &KnownPosition, current: &Observation) -> Result<(), PlayError> {
    if known.source != current.source || !same_geometry(known.geometry, current.board.geometry) {
        return Err(PlayError::GeometryChanged);
    }
    fresh(current.captured_at)
}
/// Observe a unique, stable reply on an already scoped offline board.
fn wait_for_fresh_reply(
    source: &mut impl BoardSource,
    engine: &mut impl History,
    known: &KnownPosition,
    color: Color,
    cancelled: &AtomicBool,
    progress: &mut impl FnMut(Progress),
) -> Result<KnownPosition, PlayError> {
    let mut cursor = None;
    let mut candidate: Option<(String, u64, Instant)> = None;
    let mut unhealthy_since = None;
    let mut ponder = engine.ponder_status();
    loop {
        check(cancelled)?;
        engine.poll_ponder().map_err(PlayError::Engine)?;
        let status = engine.ponder_status();
        if status != ponder {
            progress(Progress::Ponder(status));
            ponder = status;
        }
        let observation = source.observe_fresh(
            color,
            &mut cursor,
            Instant::now() + Duration::from_millis(300),
            cancelled,
        );
        let (current, timestamp) = match observation {
            Ok(pair) => pair,
            Err(error) => {
                check(cancelled)?;
                if error.contains("no longer active")
                    || error.contains("capture changed")
                    || error.contains("Frame identity changed")
                    || error.contains("Floating controls")
                {
                    return Err(PlayError::GeometryChanged);
                }
                candidate = None;
                let since = unhealthy_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(2) {
                    return Err(PlayError::Detection(error));
                }
                continue;
            }
        };
        validate_known(known, &current)?;
        if current.captured_at.elapsed() > Duration::from_millis(500) {
            candidate = None;
            let since = unhealthy_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(2) {
                return Err(PlayError::StaleCapture);
            }
            continue;
        }
        let board = placement(&current.board.fen);
        if board == placement(&known.fen) {
            unhealthy_since = None;
            candidate = None;
            continue;
        }
        if let Some((prior, observed_at, first_seen)) = &candidate {
            if prior == board {
                if timestamp.saturating_sub(*observed_at) < 12_000_000 {
                    continue;
                }
                if let Some(fen) = crate::recognition::single_legal_successor(&known.fen, board) {
                    if fen.split_whitespace().nth(1) == Some(color.fen()) {
                        log::info!(target:"recognition","Verified fresh reply: first_frame_ts_ns={observed_at} confirming_frame_ts_ns={timestamp} first_seen_to_legal_us={}", first_seen.elapsed().as_micros());
                        let position = KnownPosition {
                            fen,
                            geometry: current.board.geometry,
                            source: current.source,
                        };
                        source.keep_confirmed(current);
                        return Ok(position);
                    }
                }
                let since = unhealthy_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(2) {
                    return Err(PlayError::HistoryMismatch);
                }
                continue;
            }
        }
        let since = unhealthy_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= Duration::from_secs(2) {
            return Err(PlayError::PositionChanged);
        }
        candidate = Some((board.to_owned(), timestamp, current.captured_at));
    }
}

fn wait_for_reply(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    request: &AutoRequest<'_>,
    cancelled: &AtomicBool,
    progress: &mut impl FnMut(Progress),
) -> Result<KnownPosition, PlayError> {
    let known = request
        .position
        .as_ref()
        .ok_or(PlayError::HistoryMismatch)?;
    if source.has_fresh_replies() {
        return wait_for_fresh_reply(source, engine, known, request.color, cancelled, progress);
    }
    let mut failures = 0;
    let mut ponder = engine.ponder_status();
    loop {
        check(cancelled)?;
        engine.poll_ponder().map_err(PlayError::Engine)?;
        let next_ponder = engine.ponder_status();
        if next_ponder != ponder {
            progress(Progress::Ponder(next_ponder));
            ponder = next_ponder;
        }
        let observation = (|| {
            let current = observe(source, input, request.color, cancelled)?;
            validate_known(known, &current)?;
            if placement(&current.board.fen) == placement(&known.fen) {
                return Ok(None);
            }
            input.wait(
                Duration::from_secs_f64(
                    config::OPPONENT_MOVE_SETTLE_DELAY + request.settings.screenshot_delay,
                ),
                cancelled,
            )?;
            let stable = observe(source, input, request.color, cancelled)?;
            validate_known(known, &stable)?;
            if placement(&current.board.fen) != placement(&stable.board.fen) {
                return Err(PlayError::PositionChanged);
            }
            let fen = engine
                .reconcile_reply(&known.fen, &stable.board.fen, cancelled)
                .map_err(PlayError::Engine)?
                .ok_or(PlayError::HistoryMismatch)?;
            if fen.split_whitespace().nth(1) != Some(request.color.fen()) {
                return Err(PlayError::HistoryMismatch);
            }
            Ok(Some(KnownPosition {
                fen,
                geometry: stable.board.geometry,
                source: stable.source,
            }))
        })();
        match observation {
            Ok(Some(position)) => return Ok(position),
            Ok(None) => {
                failures = 0;
                input.wait(
                    Duration::from_secs_f64(config::AUTO_MODE_POLL_INTERVAL),
                    cancelled,
                )?;
            }
            Err(error)
                if matches!(
                    error,
                    PlayError::Detection(_)
                        | PlayError::HistoryMismatch
                        | PlayError::PositionChanged
                ) =>
            {
                failures += 1;
                if failures >= config::MAX_CONSECUTIVE_FAILURES {
                    return Err(error);
                }
                input.wait(Duration::from_millis(200), cancelled)?;
            }
            Err(error) => return Err(error),
        }
    }
}
pub fn auto_play(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    mut request: AutoRequest<'_>,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<(), PlayError> {
    let mut prediction: Option<String> = None;
    loop {
        check(cancelled)?;
        if let Some(position) = request.position.as_ref() {
            let active = Color::parse(
                position
                    .fen
                    .split_whitespace()
                    .nth(1)
                    .ok_or(PlayError::HistoryMismatch)?,
            )
            .map_err(|_| PlayError::HistoryMismatch)?;
            if active != request.color {
                if !engine
                    .has_legal_moves(&position.fen, cancelled)
                    .map_err(PlayError::Engine)?
                {
                    progress(Progress::Terminal);
                    return Ok(());
                }
                if let Some(move_hint) = prediction.take() {
                    engine
                        .begin_ponder(&position.fen, &move_hint, cancelled)
                        .map_err(PlayError::Engine)?;
                    progress(Progress::Ponder(engine.ponder_status()));
                }
                progress(Progress::Status("Waiting for opponent..."));
                let reply =
                    wait_for_reply(source, input, engine, &request, cancelled, &mut progress)?;
                check(cancelled)?;
                progress(Progress::Ponder(engine.ponder_status()));
                progress(Progress::Observed(reply.clone()));
                request.position = Some(reply);
            }
        }
        let outcome = play_position(
            source,
            input,
            engine,
            PlayRequest {
                settings: request.settings,
                color: request.color,
                known_position: request.position.as_ref(),
            },
            cancelled,
            &mut progress,
        )?;
        let position = outcome.position();
        prediction = outcome.analysis.ponder_move.clone();
        progress(Progress::Ponder(engine.ponder_status()));
        progress(Progress::Played(outcome));
        let Some(position) = position else {
            progress(Progress::Terminal);
            return Ok(());
        };
        request.position = Some(position);
        if !source.has_fresh_replies() {
            input.wait(
                Duration::from_secs_f64(config::MIN_MOVE_INTERVAL),
                cancelled,
            )?;
        }
    }
}

#[cfg(test)]
mod fresh_overlay_tests {
    use super::*;
    use chesspilot_core::detection::DetectedBoard;
    use std::collections::VecDeque;

    struct Frames(VecDeque<(Observation, u64)>);
    impl BoardSource for Frames {
        fn observe(&mut self, _: Color, _: &AtomicBool) -> Result<Observation, String> {
            panic!("fast reply should not use the cached observation API")
        }
        fn raw(&mut self, _: &AtomicBool) -> Result<RawObservation, String> {
            panic!("fast reply should not request the raw legacy capture")
        }
        fn observe_fresh(
            &mut self,
            _: Color,
            _: &mut Option<FrameIdentity>,
            _: Instant,
            _: &AtomicBool,
        ) -> Result<(Observation, u64), String> {
            self.0
                .pop_front()
                .ok_or_else(|| "The approved offline board is no longer active".into())
        }
    }
    struct Search;
    impl Analyzer for Search {
        fn analyze(
            &mut self,
            _: u32,
            _: &str,
            _: &AtomicBool,
            _: &mut dyn FnMut(&Analysis),
        ) -> Result<Analysis, String> {
            unreachable!()
        }
    }
    impl History for Search {
        fn has_legal_moves(&mut self, _: &str, _: &AtomicBool) -> Result<bool, String> {
            Ok(true)
        }
    }
    fn board(fen: &str) -> Observation {
        Observation {
            board: DetectedBoard {
                geometry: BoardGeometry::new(20., 30., 40.).unwrap(),
                fen: fen.to_owned(),
            },
            source: CaptureBounds {
                x: 0,
                y: 0,
                width: 500,
                height: 500,
            },
            captured_at: Instant::now(),
            inference_count: 1,
        }
    }
    fn known() -> KnownPosition {
        let before = board(crate::recognition::INITIAL);
        KnownPosition {
            fen: before.board.fen,
            geometry: before.board.geometry,
            source: before.source,
        }
    }

    #[test]
    fn pre_input_retries_expired_evidence_only_on_an_unchanged_position() {
        let reference = board(crate::recognition::INITIAL);
        let mut old = reference.clone();
        old.captured_at -= Duration::from_millis(510);
        let mut frames = Frames(VecDeque::from([
            (old.clone(), 20_000_000),
            (reference.clone(), 40_000_000),
        ]));
        let flag = AtomicBool::new(false);
        let result = fresh_before_input(&mut frames, &reference, Color::White, &flag).unwrap();
        assert!(frames.0.is_empty());
        assert_eq!(result.captured_at, reference.captured_at);

        let mut frames = Frames(VecDeque::from([
            (old.clone(), 20_000_000),
            (old, 40_000_000),
        ]));
        assert!(matches!(
            fresh_before_input(&mut frames, &reference, Color::White, &flag),
            Err(PlayError::StaleCapture)
        ));

        let changed = board("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR");
        let mut frames = Frames(VecDeque::from([
            (changed, 20_000_000),
            (reference.clone(), 40_000_000),
        ]));
        assert!(matches!(
            fresh_before_input(&mut frames, &reference, Color::White, &flag),
            Err(PlayError::PositionChanged)
        ));
        assert_eq!(frames.0.len(), 1);
        flag.store(true, Ordering::Release);
        assert!(fresh_before_input(&mut frames, &reference, Color::White, &flag).is_err());
        assert_eq!(frames.0.len(), 1);
    }

    #[test]
    fn fresh_reply_waits_for_two_spaced_agreeing_legal_frames() {
        let e4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR";
        let d4 = "rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR";
        let mut frames = Frames(VecDeque::from([
            (board(e4), 16_000_000),
            (board(d4), 32_000_000),
            (board(e4), 48_000_000),
            (board(e4), 54_000_000),
            (board(e4), 64_000_000),
        ]));
        let result = wait_for_fresh_reply(
            &mut frames,
            &mut Search,
            &known(),
            Color::Black,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        assert!(
            frames.0.is_empty(),
            "No stale or too closely spaced frame can confirm"
        );
        assert_eq!(placement(&result.fen), e4);
        assert_eq!(result.fen.split_whitespace().nth(1), Some("b"));
    }

    #[test]
    fn fresh_reply_cannot_commit_a_two_ply_change() {
        let impossible = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR";
        let mut frames = Frames(VecDeque::from([
            (board(impossible), 16_000_000),
            (board(impossible), 32_000_000),
        ]));
        assert!(matches!(
            wait_for_fresh_reply(
                &mut frames,
                &mut Search,
                &known(),
                Color::Black,
                &AtomicBool::new(false),
                &mut |_| {}
            ),
            Err(PlayError::GeometryChanged)
        ));
    }
}
