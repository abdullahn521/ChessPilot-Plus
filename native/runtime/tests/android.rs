use chesspilot_core::{board::Point, config::MoveMode};
use chesspilot_runtime::{
    android::{rgba_frame, Bridge},
    controller::Automation,
    desktop::{capture_positions, input::InputError, Capture},
    vision::{BoardReader, Predictor, RgbFrame},
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
const A: Point = Point { x: 20., y: 30. };
const B: Point = Point { x: 60., y: 70. };
struct NoDetection;
impl Predictor for NoDetection {
    fn predict(
        &mut self,
        _: &RgbFrame,
    ) -> Result<Vec<chesspilot_core::detection::Detection>, String> {
        Ok(vec![])
    }
}

#[test]
fn cached_observation_reproduces_duplicate_timestamp_in_the_capture_pipeline() {
    let (bridge, _) = ready();
    let (mut capture, _) = bridge.open().unwrap();
    let mut reader = BoardReader::new(NoDetection);
    let cancelled = AtomicBool::new(false);
    let first = capture_positions(&mut capture, &mut reader, false, &cancelled).unwrap();
    let second = capture_positions(&mut capture, &mut reader, false, &cancelled).unwrap();
    // The general capture API may reuse a frame. Consensus must request fresh ones.
    assert_eq!(first.captured_at, second.captured_at);
}
#[test]
fn fresh_consensus_wait_excludes_cached_frames_and_cancels() {
    let (bridge, epoch) = ready();
    let (mut capture, _) = bridge.open().unwrap();
    let cancel = AtomicBool::new(false);
    let cached = capture.capture().unwrap().identity.unwrap();
    let (new, later) = thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..2 {
                let deadline = Instant::now() + Duration::from_secs(2);
                while !bridge.take_frame_request(epoch) {
                    assert!(Instant::now() < deadline);
                    thread::sleep(Duration::from_millis(1));
                }
                bridge
                    .frame(
                        epoch,
                        RgbFrame::new(100, 100, vec![0; 30_000]).unwrap(),
                        Duration::ZERO,
                    )
                    .unwrap();
            }
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        let first = capture.capture_fresh(None, deadline, &cancel).unwrap();
        let second = capture
            .capture_fresh(first.identity, deadline, &cancel)
            .unwrap();
        (first, second)
    });
    assert_ne!(new.identity, Some(cached));
    assert!(later.captured_at > new.captured_at);
    assert_ne!(later.identity, new.identity);
    cancel.store(true, Ordering::Release);
    assert!(capture
        .capture_fresh(
            later.identity,
            Instant::now() + Duration::from_secs(2),
            &cancel
        )
        .is_err());
}

fn ready() -> (Arc<Bridge>, u64) {
    let bridge = Arc::new(Bridge::default());
    bridge.input_connected(true);
    let epoch = bridge.begin(100, 100).unwrap();
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![0; 30_000]).unwrap(),
            Duration::ZERO,
        )
        .unwrap();
    (bridge, epoch)
}
fn action(bridge: &Bridge, epoch: u64) -> serde_json::Value {
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(a) = bridge.take_action(epoch) {
            return a;
        }
        assert!(Instant::now() < until, "Gesture was not queued");
        thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn rgba_strides_and_bounds_are_checked_before_reading() {
    let bytes = [
        1, 2, 3, 255, 0, 0, 4, 5, 6, 255, 0, 0, 0, 0, 7, 8, 9, 255, 0, 0, 10, 11, 12, 255,
    ];
    assert_eq!(
        rgba_frame(&bytes, 2, 2, 14, 6).unwrap().pixels(),
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
    );
    for (w, h, row, pixel) in [
        (0, 1, 4, 4),
        (2, 2, 14, 3),
        (2, 2, 4, 4),
        (usize::MAX, 2, 4, 4),
        (2, 3, 14, 6),
    ] {
        assert!(rgba_frame(&bytes, w, h, row, pixel).is_err());
    }
}
#[test]
fn contiguous_rgba_respects_row_padding_and_last_row_capacity() {
    for width in [1, 2, 15, 16, 17, 1080] {
        let height = 3;
        for padding in [0, 7, 32] {
            let row = width * 4 + padding;
            let bytes: Vec<u8> = (0..row * (height - 1) + width * 4)
                .map(|i| (13 * i + i / 31) as u8)
                .collect();
            let mut expected = Vec::new();
            for y in 0..height {
                for x in 0..width {
                    let start = y * row + x * 4;
                    expected.extend_from_slice(&bytes[start..start + 3]);
                }
            }
            let frame = rgba_frame(&bytes, width, height, row, 4).unwrap();
            assert_eq!(frame.pixels(), expected);
            assert!(rgba_frame(&bytes[..bytes.len() - 1], width, height, row, 4).is_err());
        }
    }
}
#[test]
fn one_drag_waits_for_its_exact_completion_callback() {
    let (bridge, epoch) = ready();
    let (_, mut input) = bridge.open().unwrap();
    let (tx, rx) = mpsc::channel();
    let job = thread::spawn(move || {
        tx.send(input.move_piece(A, B, MoveMode::Drag, &AtomicBool::new(false)))
            .unwrap()
    });
    let a = action(&bridge, epoch);
    assert!(bridge.gesture_current(epoch, a["id"].as_u64().unwrap()));
    let id = a["id"].as_u64().unwrap();
    assert_eq!(a["duration"], 200);
    assert_eq!(a["x1"], 20.);
    assert_eq!(a["y2"], 70.);
    assert!(bridge.take_action(epoch).is_none());
    bridge.complete(epoch + 1, id, 0);
    bridge.complete(epoch, id + 1, 0);
    assert!(rx.recv_timeout(Duration::from_millis(25)).is_err());
    bridge.complete(epoch, id, 0);
    assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), Ok(()));
    job.join().unwrap();
    bridge.complete(epoch, id, 0);
    assert!(bridge.take_action(epoch).is_none());
}
#[test]
fn click_taps_are_callback_sequenced_and_second_rejection_is_uncertain() {
    let (bridge, epoch) = ready();
    let (_, mut input) = bridge.open().unwrap();
    assert!(matches!(
        input.move_piece(
            A,
            Point { x: 100., y: 2. },
            MoveMode::Click,
            &AtomicBool::new(false)
        ),
        Err(InputError::NotDispatched(_))
    ));
    assert!(bridge.take_action(epoch).is_none());
    let job =
        thread::spawn(move || input.move_piece(A, B, MoveMode::Click, &AtomicBool::new(false)));
    let first = action(&bridge, epoch);
    assert_eq!(first["x1"], first["x2"]);
    assert_eq!(first["duration"], 50);
    assert!(bridge.take_action(epoch).is_none());
    bridge.complete(epoch, first["id"].as_u64().unwrap(), 0);
    let second = action(&bridge, epoch);
    assert_eq!(second["x1"], 60.);
    bridge.complete(epoch, second["id"].as_u64().unwrap(), 1);
    assert!(matches!(job.join().unwrap(), Err(InputError::Uncertain(_))));
}
#[test]
fn stopped_dispatched_gesture_keeps_ownership_until_late_callback() {
    let (bridge, epoch) = ready();
    let (_, mut input) = bridge.open().unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let job = thread::spawn(move || input.tap(A, &flag));
    let a = action(&bridge, epoch);
    cancelled.store(true, Ordering::Release);
    assert_eq!(
        job.join().unwrap(),
        Err(InputError::Cancelled { dispatched: true })
    );
    assert!(!bridge.gesture_current(epoch, a["id"].as_u64().unwrap()));
    assert!(bridge.reset_game().is_err());
    let (_, mut next) = bridge.open().unwrap();
    assert!(matches!(
        next.tap(B, &AtomicBool::new(false)),
        Err(InputError::NotDispatched(_))
    ));
    bridge.complete(epoch, a["id"].as_u64().unwrap(), 0);
    bridge.reset_game().unwrap();
    assert!(bridge.take_frame_request(epoch));
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![1; 30_000]).unwrap(),
            Duration::from_millis(30),
        )
        .unwrap();
    let (mut capture, _) = bridge.open().unwrap();
    let fresh = bridge.clone();
    let frames = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        fresh
            .frame(
                epoch,
                RgbFrame::new(100, 100, vec![2; 30_000]).unwrap(),
                Duration::ZERO,
            )
            .unwrap();
    });
    assert_eq!(capture.capture().unwrap().image.pixels()[0], 2);
    frames.join().unwrap();
    let job = thread::spawn(move || next.tap(B, &AtomicBool::new(false)));
    let b = action(&bridge, epoch);
    assert_ne!(a["id"], b["id"]);
    bridge.complete(epoch, b["id"].as_u64().unwrap(), 0);
    assert!(job.join().unwrap().is_ok());
}
#[test]
fn capture_generation_disconnect_and_stale_frames_invalidate_input() {
    let (bridge, epoch) = ready();
    let (mut capture, mut input) = bridge.open().unwrap();
    assert_eq!(capture.capture().unwrap().bounds.width, 100);
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![0; 30_000]).unwrap(),
            Duration::from_secs(4),
        )
        .unwrap();
    assert!(capture.capture().is_err());
    assert!(matches!(
        input.tap(A, &AtomicBool::new(false)),
        Err(InputError::NotDispatched(_))
    ));
    let next = bridge.begin(200, 100).unwrap();
    assert!(capture.capture().is_err());
    assert!(bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![0; 30_000]).unwrap(),
            Duration::ZERO
        )
        .is_err());
    bridge.invalidate(epoch, "old callback");
    assert!(bridge.open().is_ok());
    bridge.invalidate(next, "rotation");
    assert!(bridge.open().is_err());
    bridge.input_connected(false);
    bridge.begin(100, 100).unwrap();
    assert!(bridge.open().is_err());
}
#[test]
fn cancellation_before_dispatch_does_not_leave_a_queued_gesture() {
    let (bridge, epoch) = ready();
    let (_, mut input) = bridge.open().unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let cancelled = flag.clone();
    let job = thread::spawn(move || input.tap(A, &cancelled));
    thread::sleep(Duration::from_millis(30));
    flag.store(true, Ordering::Release);
    assert_eq!(
        job.join().unwrap(),
        Err(InputError::Cancelled { dispatched: false })
    );
    assert!(bridge.take_action(epoch).is_none());
}
#[test]
fn missing_callback_times_out_without_releasing_the_inflight_owner() {
    let (bridge, epoch) = ready();
    let (_, mut input) = bridge.open().unwrap();
    let job = thread::spawn(move || input.tap(A, &AtomicBool::new(false)));
    let a = action(&bridge, epoch);
    assert!(matches!(job.join().unwrap(), Err(InputError::Uncertain(_))));
    assert!(bridge.take_action(epoch).is_none());
    let (_, mut next) = bridge.open().unwrap();
    assert!(matches!(
        next.tap(B, &AtomicBool::new(false)),
        Err(InputError::NotDispatched(_))
    ));
    bridge.complete(epoch, a["id"].as_u64().unwrap(), 0);
}
#[test]
fn static_screen_capture_requests_a_new_buffer_instead_of_relabeling_old_pixels() {
    let (bridge, epoch) = ready();
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![1; 30_000]).unwrap(),
            Duration::from_secs(1),
        )
        .unwrap();
    let (mut capture, _) = bridge.open().unwrap();
    let job = thread::spawn(move || capture.capture());
    let until = Instant::now() + Duration::from_secs(2);
    while !bridge.take_frame_request(epoch) {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![2; 30_000]).unwrap(),
            Duration::ZERO,
        )
        .unwrap();
    let frame = job.join().unwrap().unwrap();
    assert_eq!(frame.image.pixels()[0], 2);
    assert!(frame.captured_at.elapsed() < Duration::from_millis(500));
}
#[test]
fn stop_and_immediate_late_callback_cannot_lose_cancellation() {
    let (bridge, epoch) = ready();
    let (_, mut input) = bridge.open().unwrap();
    let job = thread::spawn(move || input.tap(A, &AtomicBool::new(false)));
    let a = action(&bridge, epoch);
    bridge.cancel_pending();
    bridge.complete(epoch, a["id"].as_u64().unwrap(), 0);
    assert_eq!(
        job.join().unwrap(),
        Err(InputError::Cancelled { dispatched: true })
    );
}
#[test]
fn replacing_capture_during_dispatch_reports_uncertain_and_ignores_old_callback() {
    let (bridge, epoch) = ready();
    let (_, mut input) = bridge.open().unwrap();
    let job = thread::spawn(move || input.tap(A, &AtomicBool::new(false)));
    let a = action(&bridge, epoch);
    let next = bridge.begin(100, 100).unwrap();
    assert!(matches!(job.join().unwrap(), Err(InputError::Uncertain(_))));
    bridge.complete(epoch, a["id"].as_u64().unwrap(), 0);
    assert_ne!(next, epoch);
    assert!(bridge.take_action(next).is_none());
}
#[test]
fn overlay_is_masked_and_a_covered_board_is_rejected() {
    use chesspilot_core::board::BoardGeometry;
    let (bridge, epoch) = ready();
    bridge.overlay(epoch, Some([-5, 0, 10, 10])).unwrap();
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![7; 30_000]).unwrap(),
            Duration::ZERO,
        )
        .unwrap();
    let (mut capture, _) = bridge.open().unwrap();
    let frame = capture.capture().unwrap();
    assert_eq!(&frame.image.pixels()[..3], &[45; 3]);
    assert_eq!(&frame.image.pixels()[10 * 3..11 * 3], &[7; 3]);
    assert!(capture
        .validate_board(BoardGeometry::new(0., 0., 5.).unwrap())
        .is_err());
    assert!(capture
        .validate_board(BoardGeometry::new(20., 20., 5.).unwrap())
        .is_ok());
    assert!(bridge.overlay(epoch, Some([3, 3, 2, 4])).is_err());
    let mut frame = RgbFrame::new(1, 1, vec![0; 3]).unwrap();
    assert!(frame.mask([0, 0, 2, 1], 1).is_err());
}
#[test]
fn overlay_blocks_taps_and_the_entire_drag_path_including_after_analysis() {
    let (bridge, epoch) = ready();
    bridge.overlay(epoch, Some([35, 45, 45, 55])).unwrap();
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![7; 30_000]).unwrap(),
            Duration::ZERO,
        )
        .unwrap();
    let (_, mut input) = bridge.open().unwrap();
    assert!(matches!(
        input.move_piece(A, B, MoveMode::Drag, &AtomicBool::new(false)),
        Err(InputError::NotDispatched(_))
    ));
    assert!(matches!(
        input.tap(Point { x: 40., y: 50. }, &AtomicBool::new(false)),
        Err(InputError::NotDispatched(_))
    ));
    // This segment's bounding box overlaps the controls, but its line stays outside them.
    let job = thread::spawn(move || {
        input.move_piece(
            Point { x: 20., y: 20. },
            Point { x: 60., y: 50. },
            MoveMode::Drag,
            &AtomicBool::new(false),
        )
    });
    let a = action(&bridge, epoch);
    bridge.overlay(epoch, Some([20, 20, 30, 30])).unwrap();
    assert!(!bridge.gesture_current(epoch, a["id"].as_u64().unwrap()));
    bridge.complete(epoch, a["id"].as_u64().unwrap(), 1);
    assert!(matches!(
        job.join().unwrap(),
        Err(InputError::NotDispatched(_))
    ));
    bridge.overlay(epoch, None).unwrap();
    assert!(bridge.take_frame_request(epoch));
}
#[test]
fn moving_controls_away_still_requires_a_new_observation_before_input() {
    let (bridge, epoch) = ready();
    let (mut capture, mut input) = bridge.open().unwrap();
    capture.capture().unwrap();
    bridge.overlay(epoch, Some([0, 0, 10, 10])).unwrap();
    bridge
        .frame(
            epoch,
            RgbFrame::new(100, 100, vec![0; 30_000]).unwrap(),
            Duration::ZERO,
        )
        .unwrap();
    assert!(matches!(
        input.move_piece(A, B, MoveMode::Drag, &AtomicBool::new(false)),
        Err(InputError::NotDispatched(_))
    ));
    capture.capture().unwrap();
    let geometry = chesspilot_core::board::BoardGeometry::new(20., 20., 5.).unwrap();
    assert!(capture.validate_board(geometry).is_ok());
    bridge.overlay(epoch, Some([80, 80, 90, 90])).unwrap();
    assert!(capture.validate_board(geometry).is_err());
}

#[test]
fn android_source_timestamps_reject_reused_buffers_but_allow_static_pixels() {
    let bridge = Arc::new(Bridge::default());
    bridge.input_connected(true);
    let epoch = bridge.begin(2, 2).unwrap();
    let image = || RgbFrame::new(2, 2, vec![77; 12]).unwrap();
    let (mut capture, _) = bridge.open().unwrap();
    bridge
        .record_frame(epoch, image(), Duration::ZERO, Some(100))
        .unwrap();
    let first = capture.capture().unwrap();
    assert_eq!(first.source_timestamp, Some(100));
    for timestamp in [100, 99] {
        bridge
            .record_frame(epoch, image(), Duration::ZERO, Some(timestamp))
            .unwrap();
        assert_eq!(capture.capture().unwrap().identity, first.identity);
    }
    bridge
        .record_frame(epoch, image(), Duration::ZERO, Some(101))
        .unwrap();
    let last = capture.capture().unwrap();
    assert_eq!(last.source_timestamp, Some(101));
    assert_ne!(last.identity, first.identity);
    assert_eq!(first.image.pixels(), last.image.pixels());
}

#[test]
fn fast_overlay_is_pinned_to_the_approved_capture_and_cancels_queued_gestures() {
    let (bridge, epoch) = ready();
    let (mut unsupported, _) = bridge.open().unwrap();
    assert!(!unsupported.enable_fresh_replies());
    assert!(!bridge.fast_frames(epoch));
    bridge.approved_board(epoch, true);
    assert!(!bridge.fast_frames(epoch));
    let (mut capture, mut input) = bridge.open().unwrap();
    assert!(capture.enable_fresh_replies());
    assert!(bridge.fast_frames(epoch));
    capture.set_fast_execution(true);
    assert!(input.fast_execution());
    bridge
        .record_frame(
            epoch,
            RgbFrame::new(100, 100, vec![0; 30_000]).unwrap(),
            Duration::ZERO,
            Some(100),
        )
        .unwrap();
    capture.capture().unwrap();
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let sent = scope.spawn(|| input.move_piece(A, B, MoveMode::Drag, &stop));
        let queued = action(&bridge, epoch);
        let id = queued["id"].as_u64().unwrap();
        assert_eq!(queued["duration"], 120);
        assert!(bridge.gesture_current(epoch, id));
        bridge.approved_board(epoch, false);
        assert!(!bridge.gesture_current(epoch, id));
        assert!(!bridge.fast_frames(epoch));
        assert!(sent.join().unwrap().is_err());
        bridge.complete(epoch, id, 1);
    });
    bridge.approved_board(epoch, true);
    assert!(
        capture.capture().is_err(),
        "Returning cannot revive the old session"
    );
}

#[test]
fn delayed_delivery_cannot_satisfy_a_new_pre_input_capture() {
    let (bridge, epoch) = ready();
    let (mut capture, _) = bridge.open().unwrap();
    let deadline = Instant::now() + Duration::from_millis(500);
    thread::scope(|scope| {
        scope.spawn(|| {
            while !bridge.take_frame_request(epoch) {
                assert!(Instant::now() < deadline);
                thread::yield_now();
            }
            // Delivered after the request, but acquired before it.
            bridge
                .frame(
                    epoch,
                    RgbFrame::new(100, 100, vec![0; 30_000]).unwrap(),
                    Duration::from_millis(200),
                )
                .unwrap();
        });
        let result = capture.capture_fresh(None, deadline, &AtomicBool::new(false));
        assert!(result.is_err(), "queued pre-request image accepted");
    });
}
