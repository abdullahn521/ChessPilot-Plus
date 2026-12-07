#![cfg(feature = "human-gm-preview")]

use chesspilot_runtime::ffi::request;
use serde_json::json;

#[test]
fn disclosed_ledger_and_coach_do_not_overwrite_standard_session() {
    let opened = request(json!({"command":"open"})).unwrap();
    let id = &opened["session"];
    let legacy_before = request(json!({"command":"status","session":id})).unwrap();
    assert!(
        request(json!({"command":"human_gm_start","session":id,"side":"white","review":true}))
            .is_err()
    );
    let game = request(json!({"command":"human_gm_start","session":id,"side":"white","review":true,"disclosed":true,"history":["e2e4"]})).unwrap();
    assert_eq!(game["history"], json!(["e2e4"]));
    assert!(request(json!({"command":"human_gm_suggest","session":id,"game":game["game"],"revision":0,"remaining_ms":10000})).is_err());
    let next = request(json!({"command":"human_gm_confirm","session":id,"game":game["game"],"revision":0,"uci":"e7e5"})).unwrap();
    let answer = request(json!({"command":"human_gm_ask","session":id,"game":next["game"],"revision":1,"question":"What was the last move?"})).unwrap();
    assert!(answer["answer"].as_str().unwrap().contains("e5"));
    assert!(request(json!({"command":"human_gm_confirm","session":id,"game":game["game"],"revision":0,"uci":"g1f3"})).is_err());
    let legacy_after = request(json!({"command":"status","session":id})).unwrap();
    for key in [
        "confirmed_fen",
        "recent_moves",
        "auto_mode",
        "search",
        "engine_name",
        "generation",
    ] {
        assert_eq!(
            legacy_before["state"][key], legacy_after["state"][key],
            "{key}"
        );
    }
    request(json!({"command":"close","session":id})).unwrap();
    assert!(request(json!({"command":"human_gm_status","session":id})).is_err());
}

#[test]
fn missing_private_weights_fail_closed_without_loading_a_second_engine() {
    let opened = request(json!({"command":"open"})).unwrap();
    let id = &opened["session"];
    let root = std::env::temp_dir().join(format!("gm-preview-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    request(
        json!({"command":"human_gm_start","session":id,"side":"white","disclosed":true,
        "model_directory":root,"runtime_path":root.join("libonnxruntime.so")}),
    )
    .unwrap();
    let mut last = None;
    for _ in 0..100 {
        let current = request(json!({"command":"human_gm_status","session":id})).unwrap();
        if current["loading"] == false {
            last = Some(current);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let state = last.expect("Model eligibility must settle");
    assert!(state["model"].is_null());
    assert!(state["error"].as_str().unwrap().contains("No pinned Maia"));
    assert!(state["suggested"].is_null());
    request(json!({"command":"close","session":id})).unwrap();
    std::fs::remove_dir(&root).unwrap();
}

#[test]
#[ignore = "requires privately provisioned official parity-verified Maia graphs and ONNX Runtime"]
fn real_maia_suggestion_can_be_confirmed_then_followed_by_legal_reply() {
    use std::time::{Duration, Instant};
    let directory = std::env::var("HGM_TEST_MODEL_DIRECTORY").expect("private model directory");
    let runtime = std::env::var("HGM_TEST_RUNTIME").expect("private ONNX Runtime path");
    let opened = request(json!({"command":"open"})).unwrap();
    let id = &opened["session"];
    let mut s = request(json!({"command":"human_gm_start","session":id,"disclosed":true,
        "side":"white","history":["e2e4","e7e5"],"model_directory":directory,"runtime_path":runtime})).unwrap();
    let wait = |key, mut state: serde_json::Value| {
        let until = Instant::now() + Duration::from_secs(15);
        while state[key] == true && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(15));
            state = request(json!({"command":"human_gm_status","session":id})).unwrap();
        }
        assert_eq!(state[key], false);
        assert!(state["error"].is_null(), "{}", state["error"]);
        state
    };
    s = wait("loading", s);
    assert!(s["model"].as_str().unwrap().starts_with("maia3-23m"));
    s = request(
        json!({"command":"human_gm_suggest","session":id,"game":s["game"],
        "revision":0,"remaining_ms":120000,"increment_ms":1000}),
    )
    .unwrap();
    s = wait("busy", s);
    assert_eq!(s["history"], json!(["e2e4", "e7e5"]));
    let proposal = s["suggested"]["uci"].as_str().unwrap();
    assert!(s["legal_moves"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == proposal));
    s = request(
        json!({"command":"human_gm_confirm","session":id,"game":s["game"],
        "revision":0,"uci":proposal}),
    )
    .unwrap();
    let reply = &s["legal_moves"][0];
    s = request(
        json!({"command":"human_gm_confirm","session":id,"game":s["game"],
        "revision":1,"uci":reply}),
    )
    .unwrap();
    assert_eq!(s["revision"], 2);
    assert_eq!(s["history"].as_array().unwrap().len(), 4);
    assert_eq!(s["turn"], "white");
    request(json!({"command":"close","session":id})).unwrap();
}

#[test]
#[ignore = "requires a local Stockfish executable"]
fn stockfish_review_grades_confirmed_mate_through_ffi() {
    use std::path::Path;
    use std::time::{Duration, Instant};
    let bin = std::env::var("HGM_TEST_STOCKFISH").expect("Stockfish binary");
    let cwd = Path::new(&bin).parent().unwrap();
    let opened = request(json!({"command":"open"})).unwrap();
    let id = &opened["session"];
    let start = request(
        json!({"command":"human_gm_start","session":id,"disclosed":true,"review":true,
        "side":"white","fen":"6k1/5ppp/1q6/8/8/8/8/K3R3 w - - 0 1"}),
    )
    .unwrap();
    let game = &start["game"];
    request(
        json!({"command":"human_gm_confirm","session":id,"game":game,"revision":0,"uci":"e1e8"}),
    )
    .unwrap();
    let mut report = request(
        json!({"command":"human_gm_assess","session":id,"game":game,"revision":1,
        "stockfish_path":bin,"stockfish_directory":cwd}),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(14);
    while report["assessment_busy"] == true && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(15));
        report = request(json!({"command":"human_gm_status","session":id})).unwrap();
    }
    assert_eq!(
        report["assessment"]["label"], "Best",
        "{}",
        report["assessment_status"]
    );
    assert_eq!(report["assessment"]["played_score"]["mate"], 1);
    let answer = request(
        json!({"command":"human_gm_ask","session":id,"game":game,"revision":1,
        "question":"Was my last move a mistake?"}),
    )
    .unwrap();
    assert!(answer["answer"].as_str().unwrap().contains("Stockfish"));
    request(json!({"command":"close","session":id})).unwrap();
}
