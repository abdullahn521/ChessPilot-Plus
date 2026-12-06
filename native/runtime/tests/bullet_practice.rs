use chesspilot_runtime::ffi::request;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn until(mut f: impl FnMut() -> Option<Value>) -> Value {
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = f() {
            return value;
        }
        assert!(Instant::now() < limit, "timed out waiting for local board");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn exercise(engine: &str, rounds: usize) {
    let id = request(json!({"command":"open"})).unwrap()["session"].clone();
    let call = |command: &str, mut args: Value| {
        args["command"] = json!(command);
        args["session"] = id.clone();
        request(args)
    };
    let snapshot = || call("practice_status", json!({})).unwrap()["practice"].clone();
    let state = || call("status", json!({})).unwrap()["state"].clone();
    let idle = || {
        until(|| {
            let current = state();
            (current["busy"] == false).then_some(current)
        })
    };
    assert!(call(
        "practice_start",
        json!({"black":false,"base":60,"increment":0})
    )
    .is_err());
    call("initialize_engine", json!({"engine_path":engine})).unwrap();
    let ready = idle();
    assert_eq!(ready["engine_ready"], true, "{ready}");
    let mut timings = Vec::new();
    let mut previous = None;
    for _ in 0..rounds {
        let game = call(
            "practice_start",
            json!({"black":false,"base":60,"increment":0}),
        )
        .unwrap()["id"]
            .clone();
        until(|| {
            let current = snapshot();
            (current["id"] == game).then_some(current)
        });
        assert!(call("practice_play", json!({"id":game,"ply":0,"uci":"e2e5"})).is_err());
        if let Some(old) = previous {
            assert!(call("practice_play", json!({"id":old,"ply":0,"uci":"e2e4"})).is_err());
        }
        call("practice_play", json!({"id":game,"ply":0,"uci":"e2e4"})).unwrap();
        let reply = until(|| {
            let current = snapshot();
            assert!(current["result"].is_null(), "{current}");
            (current["history"]
                .as_array()
                .is_some_and(|list| list.len() == 2))
            .then_some(current)
        });
        assert_eq!(reply["history"][0], "e2e4");
        assert_eq!(reply["turn"], "w");
        assert!(!reply["legal"].as_array().unwrap().is_empty());
        assert!(reply["reply"]["depth"].as_u64().unwrap() > 0);
        timings.push(reply["reply"].clone());
        call("practice_stop", json!({})).unwrap();
        idle();
        assert_eq!(snapshot()["result"], "Stopped");
        assert!(call("practice_play", json!({"id":game,"ply":2,"uci":"g1f3"})).is_err());
        previous = Some(game);
    }
    println!("Host native Bullet stage measurements: {}", json!(timings));
    assert!(call("close", json!({})).is_ok());
}

#[test]
#[ignore = "Requires CHESSPILOT_STOCKFISH to measure the local FFI and real UCI pipeline"]
fn local_board_wakes_real_stockfish_without_capture() {
    exercise(&std::env::var("CHESSPILOT_STOCKFISH").unwrap(), 24);
}

#[cfg(unix)]
#[test]
fn local_board_wakes_engine_and_rejects_invalid_stale_or_stopped_moves() {
    use std::os::unix::fs::PermissionsExt;
    let temp =
        std::env::temp_dir().join(format!("plynova-practice-fixture-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let path = temp.join("fake-stockfish");
    std::fs::write(
        &path,
        r#"#!/bin/sh
while IFS= read -r line; do
    case "$line" in
        uci) printf 'id name Stockfish Fixture\nuciok\n' ;;
        isready) printf 'readyok\n' ;;
        "position "*e2e4) state=ready ;;
        "go movetime "*)
             if [ "$state" = ready ]; then
                 printf 'info depth 12 score cp 18 pv e7e5\nbestmove e7e5\n'
             else
                 printf 'bestmove (none)\n'
             fi ;;
        quit) exit 0 ;;
    esac
done
"#,
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    exercise(path.to_str().unwrap(), 2);
    std::fs::remove_dir_all(&temp).unwrap();
}
