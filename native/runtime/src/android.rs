//! MediaProjection frames and callback-confirmed accessibility gestures; no JVM pointers escape JNI.
use crate::{
    controller::Automation,
    desktop::{input::InputError, Capture, CapturedFrame, FrameIdentity},
    vision::RgbFrame,
};
use chesspilot_core::{
    board::{BoardGeometry, Point},
    config::MoveMode,
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
#[cfg(target_os = "android")]
mod jni_bridge;

const DEADLINE: Duration = Duration::from_secs(3);
const MAX_PIXELS: usize = 64 * 1024 * 1024;
fn intersects(rect: [i32; 4], start: Point, end: Point) -> bool {
    let mut near = 0.0f64;
    let mut far = 1.0f64;
    for (a, b, low, high) in [
        (start.x, end.x, rect[0] as f64, rect[2] as f64),
        (start.y, end.y, rect[1] as f64, rect[3] as f64),
    ] {
        let delta = b - a;
        if delta == 0. {
            if a < low || a > high {
                return false;
            }
        } else {
            let t1 = (low - a) / delta;
            let t2 = (high - a) / delta;
            near = near.max(t1.min(t2));
            far = far.min(t1.max(t2));
            if near > far {
                return false;
            }
        }
    }
    true
}
fn points(width: usize, height: usize, start: Point, end: Point) -> Result<(), InputError> {
    for p in [start, end] {
        if !p.x.is_finite()
            || !p.y.is_finite()
            || p.x < 0.
            || p.y < 0.
            || p.x >= width as f64
            || p.y >= height as f64
        {
            return Err(InputError::NotDispatched(
                "Android gesture outside captured display".into(),
            ));
        }
    }
    Ok(())
}

pub fn rgba_frame(
    bytes: &[u8],
    width: usize,
    height: usize,
    row_stride: usize,
    pixel_stride: usize,
) -> Result<RgbFrame, String> {
    let count = width
        .checked_mul(height)
        .filter(|&n| n > 0 && n <= MAX_PIXELS)
        .ok_or("Invalid Android frame dimensions")?;
    if !(4..=64).contains(&pixel_stride) {
        return Err("Unsupported Android pixel stride".into());
    }
    let row = (width - 1)
        .checked_mul(pixel_stride)
        .and_then(|n| n.checked_add(4))
        .ok_or("Android row overflow")?;
    let required = (height - 1)
        .checked_mul(row_stride)
        .and_then(|n| n.checked_add(row))
        .ok_or("Android buffer overflow")?;
    if row_stride < row || bytes.len() < required {
        return Err("Truncated Android RGBA buffer".into());
    }
    let mut rgb = vec![0; count * 3];
    for y in 0..height {
        let start = y * row_stride;
        let input = &bytes[start..start + row];
        let output = &mut rgb[y * width * 3..(y + 1) * width * 3];
        if pixel_stride == 4 {
            for (src, dst) in input.chunks_exact(4).zip(output.chunks_exact_mut(3)) {
                dst.copy_from_slice(&src[..3]);
            }
        } else {
            for (x, dst) in output.chunks_exact_mut(3).enumerate() {
                let i = x * pixel_stride;
                dst.copy_from_slice(&input[i..i + 3]);
            }
        }
    }
    RgbFrame::new(width, height, rgb)
}
struct Frame {
    image: RgbFrame,
    at: Instant,
    sequence: u64,
    source_timestamp: Option<u64>,
}
struct Action {
    id: u64,
    start: Point,
    end: Point,
    milliseconds: u64,
    sent: bool,
    abandoned: bool,
    outcome: Option<i32>,
    overlay_revision: u64,
    fast_scope: u64,
}
#[derive(Default)]
struct State {
    epoch: u64,
    size: Option<(usize, usize)>,
    input: bool,
    frame: Option<Arc<Frame>>,
    frame_sequence: u64,
    last_source_timestamp: Option<u64>,
    next_action: u64,
    action: Option<Action>,
    cancellations: u64,
    frame_requested: bool,
    overlay: [Option<[i32; 4]>; 2],
    frame_not_before: Option<Instant>,
    overlay_revision: u64,
    error: Option<String>,
    approved_board: bool,
    board_scope: u64,
    active_fast_scope: u64,
}
#[derive(Default)]
pub struct Bridge {
    state: Mutex<State>,
    changed: Condvar,
}
static BRIDGE: OnceLock<Arc<Bridge>> = OnceLock::new();
pub fn bridge() -> &'static Arc<Bridge> {
    BRIDGE.get_or_init(|| Arc::new(Bridge::default()))
}
impl Bridge {
    pub fn approved_board(&self, epoch: u64, approved: bool) {
        if let Ok(mut s) = self.state.lock() {
            if Self::check(&s, epoch).is_err() || s.approved_board == approved {
                return;
            }
            s.approved_board = approved;
            s.board_scope = s.board_scope.wrapping_add(1).max(1);
            if s.active_fast_scope != 0 {
                s.active_fast_scope = 0;
                if let Some(action) = s.action.as_mut().filter(|a| a.fast_scope != 0) {
                    action.abandoned = true;
                }
                s.cancellations = s.cancellations.wrapping_add(1);
            }
            // Frames captured before entering the approved window cannot drive fast play.
            if approved {
                s.frame = None;
                s.frame_not_before = Some(Instant::now());
                s.frame_requested = true;
            }
            self.changed.notify_all();
        }
    }

    pub fn fast_frames(&self, epoch: u64) -> bool {
        self.state.lock().ok().is_some_and(|s| {
            Self::check(&s, epoch).is_ok() && s.approved_board && s.active_fast_scope != 0
        })
    }

    fn check_scope(state: &State, scope: u64) -> Result<(), String> {
        if scope == 0
            || (state.approved_board
                && state.active_fast_scope == scope
                && state.board_scope == scope)
        {
            Ok(())
        } else {
            Err("The approved offline board is no longer active".into())
        }
    }

    #[cfg(feature = "human-gm-preview")]
    pub(crate) fn live_coach_capture(&self) -> Option<(u64, u64, u64)> {
        let s = self.state.lock().ok()?;
        Self::check(&s, s.epoch).ok()?;
        // Use the same signed, full-screen, default-display target already
        // verified by Android. This does not grant access or dispatch actions.
        (s.approved_board && s.frame.is_some()).then_some((s.epoch, s.overlay_revision, s.board_scope))
    }

    pub fn capture_identity(&self) -> Option<(u64, u64)> {
        let s = self.state.lock().ok()?;
        Self::check(&s, s.epoch).ok()?;
        Some((s.epoch, s.overlay_revision))
    }

    pub fn reset_game(&self) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Android bridge unavailable")?;
        if state
            .action
            .as_ref()
            .is_some_and(|action| action.sent && action.outcome.is_none())
        {
            return Err("Waiting for the previous Android gesture to finish".into());
        }
        state.frame_not_before = Some(Instant::now());
        state.frame = None;
        state.frame_requested = state.size.is_some() && state.input;
        Ok(())
    }
    pub fn cancel_pending(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.cancellations = s.cancellations.wrapping_add(1);
            if let Some(action) = s.action.as_mut() {
                action.abandoned = true;
            }
            self.changed.notify_all();
        }
    }
    pub fn begin(&self, width: usize, height: usize) -> Result<u64, String> {
        width
            .checked_mul(height)
            .filter(|&n| n > 0 && n <= MAX_PIXELS)
            .ok_or("Invalid capture dimensions")?;
        let mut s = self
            .state
            .lock()
            .map_err(|_| "Android bridge unavailable")?;
        s.epoch = s
            .epoch
            .checked_add(1)
            .ok_or("Capture generation exhausted")?;
        s.size = Some((width, height));
        s.approved_board = false;
        s.active_fast_scope = 0;
        s.frame = None;
        s.last_source_timestamp = None;
        s.action = None;
        s.error = None;
        s.overlay = [None; 2];
        s.frame_not_before = None;
        s.frame_requested = false;
        self.changed.notify_all();
        Ok(s.epoch)
    }
    pub fn invalidate(&self, epoch: u64, reason: &str) {
        if let Ok(mut s) = self.state.lock() {
            if epoch != s.epoch {
                return;
            }
            s.size = None;
            s.approved_board = false;
            s.active_fast_scope = 0;
            s.frame = None;
            s.error = Some(reason.chars().take(512).collect());
            self.changed.notify_all();
        }
    }
    pub fn input_connected(&self, connected: bool) {
        if let Ok(mut s) = self.state.lock() {
            s.input = connected;
            if !connected {
                s.approved_board = false;
                s.active_fast_scope = 0;
                s.size = None;
                s.frame = None;
                s.error = Some("Accessibility input disconnected; restart capture".into());
            }
            self.changed.notify_all();
        }
    }
    #[cfg(not(target_os = "android"))]
    pub fn frame(&self, epoch: u64, image: RgbFrame, age: Duration) -> Result<(), String> {
        self.record_frame(epoch, image, age, None)
    }

    pub fn record_frame(
        &self,
        epoch: u64,
        mut image: RgbFrame,
        age: Duration,
        source_timestamp: Option<u64>,
    ) -> Result<(), String> {
        let mut s = self
            .state
            .lock()
            .map_err(|_| "Android bridge unavailable")?;
        if s.epoch != epoch || s.size != Some((image.width(), image.height())) {
            return Err("Android capture generation or dimensions changed".into());
        }
        if source_timestamp
            .zip(s.last_source_timestamp)
            .is_some_and(|(current, previous)| current <= previous)
        {
            return Ok(());
        }
        let at = Instant::now().checked_sub(age).ok_or("Invalid frame age")?;
        if s.frame_not_before.is_some_and(|cutoff| at < cutoff) {
            return Ok(());
        }
        for rect in s.overlay.into_iter().flatten() {
            image.mask(rect.map(|n| n as usize), 45)?;
        }
        s.frame_sequence = s
            .frame_sequence
            .checked_add(1)
            .ok_or("Capture sequence exhausted")?;
        s.frame = Some(Arc::new(Frame {
            image,
            at,
            sequence: s.frame_sequence,
            source_timestamp,
        }));
        s.last_source_timestamp = source_timestamp;
        s.frame_requested = false;
        self.changed.notify_all();
        Ok(())
    }
    pub fn overlay(&self, epoch: u64, rect: Option<[i32; 4]>) -> Result<(), String> {
        self.overlay_pair(epoch, [rect, None])
    }

    pub fn overlay_pair(&self, epoch: u64, mut rects: [Option<[i32; 4]>; 2]) -> Result<(), String> {
        let mut s = self
            .state
            .lock()
            .map_err(|_| "Android bridge unavailable")?;
        let (width, height) = Self::check(&s, epoch)?;
        for rect in &mut rects {
            let Some([left, top, right, bottom]) = *rect else {
                continue;
            };

            if left >= right || top >= bottom {
                return Err("Invalid overlay bounds".into());
            }
            let clipped = [
                left.clamp(0, width as i32),
                top.clamp(0, height as i32),
                right.clamp(0, width as i32),
                bottom.clamp(0, height as i32),
            ];
            *rect = (clipped[0] < clipped[2] && clipped[1] < clipped[3]).then_some(clipped);
        }
        if s.overlay != rects {
            s.overlay_revision = s.overlay_revision.wrapping_add(1);
            s.overlay = rects;
            s.frame_not_before = Some(Instant::now());
            s.frame = None;
            s.frame_requested = true;
            self.changed.notify_all();
        }
        Ok(())
    }
    pub fn take_frame_request(&self, epoch: u64) -> bool {
        let Ok(mut s) = self.state.lock() else {
            return false;
        };
        if Self::check(&s, epoch).is_err() {
            return false;
        }
        std::mem::take(&mut s.frame_requested)
    }
    fn check(s: &State, epoch: u64) -> Result<(usize, usize), String> {
        if epoch != s.epoch {
            return Err("Android capture generation changed".into());
        }
        if !s.input {
            return Err("Enable ChessPilot's accessibility service".into());
        }
        s.size.ok_or_else(|| {
            s.error
                .clone()
                .unwrap_or_else(|| "Start full-display capture first".into())
        })
    }
    pub fn open(self: &Arc<Self>) -> Result<(AndroidCapture, AndroidInput), String> {
        let s = self
            .state
            .lock()
            .map_err(|_| "Android bridge unavailable")?;
        Self::check(&s, s.epoch)?;
        let revision = Arc::new(AtomicU64::new(s.overlay_revision));
        let fast_scope = Arc::new(AtomicU64::new(0));
        let fast_execution = Arc::new(AtomicBool::new(false));
        Ok((
            AndroidCapture {
                bridge: self.clone(),
                epoch: s.epoch,
                revision: revision.clone(),
                fast_scope: fast_scope.clone(),
                fast_execution: fast_execution.clone(),
            },
            AndroidInput {
                bridge: self.clone(),
                epoch: s.epoch,
                revision,
                fast_scope,
                fast_execution,
            },
        ))
    }
    /// Called on Android's main handler. The request is claimed once; callbacks carry IDs only.
    pub fn take_action(&self, epoch: u64) -> Option<Value> {
        let mut s = self.state.lock().ok()?;
        Self::check(&s, epoch).ok()?;
        let overlay = s.overlay;
        let revision = s.overlay_revision;
        Self::check_scope(&s, s.action.as_ref()?.fast_scope).ok()?;
        let a = s.action.as_mut()?;
        if a.sent || a.abandoned || a.outcome.is_some() {
            return None;
        }
        if a.overlay_revision != revision
            || overlay
                .into_iter()
                .flatten()
                .any(|rect| intersects(rect, a.start, a.end))
        {
            a.outcome = Some(1);
            self.changed.notify_all();
            return None;
        }
        a.sent = true;
        Some(
            json!({"epoch":epoch,"id":a.id,"x1":a.start.x,"y1":a.start.y,"x2":a.end.x,"y2":a.end.y,"duration":a.milliseconds}),
        )
    }
    pub fn gesture_current(&self, epoch: u64, id: u64) -> bool {
        let Ok(s) = self.state.lock() else {
            return false;
        };
        Self::check(&s, epoch).is_ok()
            && s.action.as_ref().is_some_and(|a| {
                Self::check_scope(&s, a.fast_scope).is_ok()
                    && a.id == id
                    && a.sent
                    && !a.abandoned
                    && a.outcome.is_none()
                    && a.overlay_revision == s.overlay_revision
                    && !s
                        .overlay
                        .into_iter()
                        .flatten()
                        .any(|rect| intersects(rect, a.start, a.end))
            })
    }
    /// 0=completed, 1=rejected before dispatch, 2=cancelled/uncertain after dispatch.
    pub fn complete(&self, epoch: u64, id: u64, outcome: i32) {
        if let Ok(mut s) = self.state.lock() {
            if s.epoch != epoch {
                return;
            }
            if let Some(a) = s.action.as_mut() {
                if a.id != id || !a.sent || a.outcome.is_some() {
                    return;
                }
                if a.abandoned {
                    s.action = None;
                } else {
                    a.outcome = Some(if (0..=2).contains(&outcome) {
                        outcome
                    } else {
                        2
                    });
                }
                self.changed.notify_all();
            }
        }
    }
    fn stroke(
        &self,
        epoch: u64,
        revision: u64,
        fast_scope: u64,
        start: Point,
        end: Point,
        milliseconds: u64,
        cancelled: &AtomicBool,
    ) -> Result<(), InputError> {
        let fail = |e: String| InputError::NotDispatched(e);
        let mut s = self
            .state
            .lock()
            .map_err(|_| fail("Android bridge unavailable".into()))?;
        let (width, height) = Self::check(&s, epoch).map_err(fail)?;
        Self::check_scope(&s, fast_scope).map_err(fail)?;
        if s.overlay_revision != revision {
            return Err(fail(
                "Floating controls changed after observation; capture again".into(),
            ));
        }
        points(width, height, start, end)?;
        if s.overlay
            .into_iter()
            .flatten()
            .any(|rect| intersects(rect, start, end))
        {
            return Err(fail(
                "Move floating controls away from the gesture path".into(),
            ));
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(InputError::Cancelled { dispatched: false });
        }
        if s.action.is_some() {
            return Err(fail(
                "Previous Android gesture is awaiting its callback".into(),
            ));
        }
        if s.frame.as_ref().is_none_or(|f| f.at.elapsed() > DEADLINE) {
            return Err(fail("Android capture is stale".into()));
        }
        s.next_action = s
            .next_action
            .checked_add(1)
            .ok_or_else(|| fail("Android action IDs exhausted".into()))?;
        let id = s.next_action;
        let cancellation = s.cancellations;
        s.action = Some(Action {
            id,
            start,
            end,
            milliseconds,
            sent: false,
            abandoned: false,
            outcome: None,
            overlay_revision: revision,
            fast_scope,
        });
        let deadline = Instant::now() + DEADLINE;
        loop {
            let sent = s
                .action
                .as_ref()
                .filter(|a| a.id == id)
                .map(|a| a.sent)
                .unwrap_or(true);
            if let Err(e) = Self::check(&s, epoch).and_then(|_| Self::check_scope(&s, fast_scope)) {
                Self::abandon_action(&mut s, id);
                return Err(if sent {
                    InputError::Uncertain(e)
                } else {
                    fail(e)
                });
            }
            let stopped = cancelled.load(Ordering::Acquire) || s.cancellations != cancellation;
            if stopped || Instant::now() >= deadline {
                Self::abandon_action(&mut s, id);
                return if stopped {
                    Err(InputError::Cancelled { dispatched: sent })
                } else if sent {
                    Err(InputError::Uncertain(
                        "Android gesture callback timed out".into(),
                    ))
                } else {
                    Err(fail(
                        "Android input handler timed out before dispatch".into(),
                    ))
                };
            }
            if let Some(outcome) = s
                .action
                .as_ref()
                .filter(|a| a.id == id)
                .and_then(|a| a.outcome)
            {
                s.action = None;
                return match outcome {
                    0 => Ok(()),
                    1 => Err(fail("Android rejected the gesture".into())),
                    _ => Err(InputError::Uncertain(
                        "Android cancelled the gesture".into(),
                    )),
                };
            }
            s = self
                .changed
                .wait_timeout(s, Duration::from_millis(10))
                .map_err(|_| InputError::Uncertain("Android bridge unavailable".into()))?
                .0;
        }
    }
    fn abandon_action(state: &mut State, id: u64) {
        if let Some(action) = state.action.as_mut().filter(|action| action.id == id) {
            if action.sent && action.outcome.is_none() {
                action.abandoned = true;
            } else {
                state.action = None;
            }
        }
    }
}
pub struct AndroidCapture {
    bridge: Arc<Bridge>,
    epoch: u64,
    revision: Arc<AtomicU64>,
    fast_scope: Arc<AtomicU64>,
    fast_execution: Arc<AtomicBool>,
}
impl Drop for AndroidCapture {
    fn drop(&mut self) {
        let scope = self.fast_scope.load(Ordering::Acquire);
        if scope == 0 {
            return;
        }
        if let Ok(mut state) = self.bridge.state.lock() {
            if state.epoch == self.epoch && state.active_fast_scope == scope {
                state.active_fast_scope = 0;
            }
        }
    }
}
impl Capture for AndroidCapture {
    fn enable_fresh_replies(&mut self) -> bool {
        let Ok(mut s) = self.bridge.state.lock() else {
            return false;
        };
        if Bridge::check(&s, self.epoch).is_err() || !s.approved_board || s.active_fast_scope != 0 {
            return false;
        }
        s.active_fast_scope = s.board_scope;
        self.fast_scope.store(s.board_scope, Ordering::Release);
        true
    }
    fn has_fresh_replies(&self) -> bool {
        self.fast_scope.load(Ordering::Acquire) != 0
    }
    fn set_fast_execution(&mut self, enabled: bool) {
        self.fast_execution
            .store(enabled && self.has_fresh_replies(), Ordering::Release);
    }
    fn validate_board(&self, geometry: BoardGeometry) -> Result<(), String> {
        let s = self
            .bridge
            .state
            .lock()
            .map_err(|_| "Android bridge unavailable")?;
        Bridge::check(&s, self.epoch)?;
        Bridge::check_scope(&s, self.fast_scope.load(Ordering::Acquire))?;
        if s.overlay_revision != self.revision.load(Ordering::Acquire) {
            return Err("Floating controls changed during observation".into());
        }
        if s.overlay.into_iter().flatten().any(|[l, t, r, b]| {
            geometry.x < r as f64
                && geometry.y < b as f64
                && geometry.x + geometry.square_size * 8. > l as f64
                && geometry.y + geometry.square_size * 8. > t as f64
        }) {
            return Err("Move floating controls outside the chessboard".into());
        }
        Ok(())
    }
    fn capture(&mut self) -> Result<CapturedFrame, String> {
        self.wait_frame(None, None, Instant::now() + DEADLINE)
    }
    fn capture_fresh(
        &mut self,
        previous: Option<FrameIdentity>,
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Result<CapturedFrame, String> {
        self.wait_frame(previous, Some(cancelled), deadline)
    }
}
impl AndroidCapture {
    fn wait_frame(
        &self,
        previous: Option<FrameIdentity>,
        cancelled: Option<&AtomicBool>,
        deadline: Instant,
    ) -> Result<CapturedFrame, String> {
        let mut s = self
            .bridge
            .state
            .lock()
            .map_err(|_| "Android bridge unavailable")?;
        let minimum = previous
            .map(|frame| frame.sequence)
            .or_else(|| cancelled.map(|_| s.frame_sequence));
        let revision = previous
            .map(|frame| frame.revision)
            .unwrap_or(s.overlay_revision);
        let started = Instant::now();
        // Delivery sequence alone cannot exclude a pre-search ImageReader buffer
        // still crossing JNI when the final board check started.
        let fresh_since = (cancelled.is_some() && previous.is_none()).then_some(started);
        let mut next_request = started;
        let mut requests = 0;
        loop {
            Bridge::check(&s, self.epoch)?;
            Bridge::check_scope(&s, self.fast_scope.load(Ordering::Acquire))?;
            if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Err("Board capture cancelled".into());
            }
            if cancelled.is_some()
                && (s.overlay_revision != revision
                    || previous.is_some_and(|frame| frame.epoch != s.epoch))
            {
                return Err("Overlay or capture changed while scanning".into());
            }
            let now = Instant::now();
            if now >= deadline {
                log::warn!(target:"capture",
                    "frame_timeout epoch={} revision={} minimum_seq={:?} latest_seq={} source_ts_ns={:?} age_ms={:?} requests={} wait_ms={}",
                    self.epoch, revision, minimum, s.frame_sequence, s.last_source_timestamp,
                    s.frame.as_ref().map(|frame| frame.at.elapsed().as_millis()),
                    requests, started.elapsed().as_millis());
                return Err("No fresh Android capture frame received".into());
            }
            if let Some(frame) = &s.frame {
                if frame.at.elapsed() <= Duration::from_millis(500)
                    && fresh_since.is_none_or(|start| frame.at >= start)
                    && minimum.is_none_or(|id| frame.sequence > id)
                {
                    self.revision.store(s.overlay_revision, Ordering::Release);
                    let identity = FrameIdentity {
                        epoch: s.epoch,
                        revision: s.overlay_revision,
                        sequence: frame.sequence,
                    };
                    let frame = frame.clone();
                    drop(s);
                    // Frame RGB bytes are immutable and shared; do not copy the display
                    // again after delivery. Overlay masking is copy-on-write.
                    let mut captured = CapturedFrame::new(frame.image.clone(), 0, 0);
                    log::debug!(target:"capture", "sample source_age_ms={} wait_ms={} seq={}",
                        frame.at.elapsed().as_millis(), started.elapsed().as_millis(), identity.sequence);
                    captured.captured_at = frame.at;
                    captured.identity = Some(identity);
                    captured.source_timestamp = frame.source_timestamp;
                    return Ok(captured);
                }
            }
            if now >= next_request {
                requests += 1;
                s.frame_requested = true;
                next_request = now + Duration::from_millis(250);
            }
            s = self
                .bridge
                .changed
                .wait_timeout(
                    s,
                    Duration::from_millis(20).min(deadline.saturating_duration_since(now)),
                )
                .map_err(|_| "Android bridge unavailable")?
                .0;
        }
    }
}
pub struct AndroidInput {
    bridge: Arc<Bridge>,
    epoch: u64,
    revision: Arc<AtomicU64>,
    fast_scope: Arc<AtomicU64>,
    fast_execution: Arc<AtomicBool>,
}
impl Automation for AndroidInput {
    fn fast_execution(&self) -> bool {
        self.fast_execution.load(Ordering::Acquire)
    }
    fn move_piece(
        &mut self,
        start: Point,
        end: Point,
        mode: MoveMode,
        cancelled: &AtomicBool,
    ) -> Result<(), InputError> {
        {
            let s = self
                .bridge
                .state
                .lock()
                .map_err(|_| InputError::NotDispatched("Android bridge unavailable".into()))?;
            let (width, height) =
                Bridge::check(&s, self.epoch).map_err(InputError::NotDispatched)?;
            points(width, height, start, end)?;
        }
        if mode == MoveMode::Drag {
            self.bridge.stroke(
                self.epoch,
                self.revision.load(Ordering::Acquire),
                self.fast_scope.load(Ordering::Acquire),
                start,
                end,
                if self.fast_execution() { 120 } else { 200 },
                cancelled,
            )
        } else {
            self.tap(start, cancelled)?;
            let after_dispatch = |error: InputError| match error {
                InputError::Cancelled { .. } => InputError::Cancelled { dispatched: true },
                InputError::Uncertain(_) => error,
                _ => InputError::Uncertain(error.to_string()),
            };
            self.wait(
                Duration::from_millis(if self.fast_execution() { 20 } else { 40 }),
                cancelled,
            )
            .map_err(after_dispatch)?;
            self.tap(end, cancelled).map_err(after_dispatch)
        }
    }
    fn tap(&mut self, point: Point, cancelled: &AtomicBool) -> Result<(), InputError> {
        self.bridge.stroke(
            self.epoch,
            self.revision.load(Ordering::Acquire),
            self.fast_scope.load(Ordering::Acquire),
            point,
            point,
            if self.fast_execution() { 35 } else { 50 },
            cancelled,
        )
    }
}
