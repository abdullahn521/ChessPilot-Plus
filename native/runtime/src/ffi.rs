//! Length-delimited UTF-8 JSON across a small C ABI. Returned strings are Rust-owned.
use crate::session::Session;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    ffi::{c_char, CString},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
};
const MAX_REQUEST: usize = 1024 * 1024;
static SESSIONS: OnceLock<Mutex<HashMap<u64, Arc<Session>>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
fn registry() -> &'static Mutex<HashMap<u64, Arc<Session>>> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}
pub fn request(value: Value) -> Result<Value, String> {
    let command = value
        .get("command")
        .and_then(Value::as_str)
        .ok_or("Missing command")?;
    match command {
        "system" => return Ok(crate::cpu::system_info()),
        "configure_diagnostics" => {
            let directory = value
                .get("log_dir")
                .map(|v| v.as_str().ok_or("Expected log directory string"))
                .transpose()?;
            crate::diagnostics::configure(directory.map(std::path::Path::new))
                .map_err(|e| e.to_string())?;
            return Ok(crate::diagnostics::snapshot(false));
        }
        "diagnostics" => {
            crate::diagnostics::ensure();
            return Ok(crate::diagnostics::snapshot(
                value
                    .get("include_tail")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ));
        }
        #[cfg(target_os = "android")]
        "report_capture" => {
            let message = value["message"]
                .as_str()
                .ok_or("Expected capture diagnostic")?;
            if message.len() > 512 {
                return Err("Capture diagnostic exceeded limit".into());
            }
            log::info!(target:"capture","{message}");
            return Ok(json!({"recorded":true}));
        }
        "report_error" => {
            crate::diagnostics::ensure();
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .ok_or("Expected diagnostic message")?;
            log::error!(target:"frontend","{message}");
            return Ok(json!({"recorded":true}));
        }
        #[cfg(target_os = "android")]
        "overlay_surfaces" => {
            let epoch = value["epoch"].as_u64().ok_or("Expected capture epoch")?;
            let rect = |key: &str| -> Result<Option<[i32; 4]>, String> {
                if value[key].is_null() {
                    return Ok(None);
                }
                let values = value[key]
                    .as_array()
                    .filter(|values| values.len() == 4)
                    .ok_or("Expected four overlay coordinates")?;
                let mut result = [0; 4];
                for (index, field) in values.iter().enumerate() {
                    result[index] = field
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .ok_or("Invalid overlay coordinate")?;
                }
                Ok(Some(result))
            };
            crate::android::bridge().overlay_pair(epoch, [rect("controls")?, rect("panel")?])?;
            return Ok(json!({}));
        }
        "open_log_folder" => {
            crate::diagnostics::open_folder()?;
            return Ok(json!({"opened":true}));
        }
        _ => {}
    }
    if command == "open" {
        crate::diagnostics::ensure();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let session = Arc::new(Session::open(
            value.get("storage").and_then(Value::as_str).map(Into::into),
        ));
        let snapshot = session.snapshot();
        registry()
            .lock()
            .map_err(|_| "Session registry unavailable")?
            .insert(id, session);
        log::info!(target:"session","Opened session {id}");
        return Ok(json!({"session":id,"state":snapshot}));
    }
    let id = value
        .get("session")
        .and_then(Value::as_u64)
        .ok_or("Missing session ID")?;
    let session = registry()
        .lock()
        .map_err(|_| "Session registry unavailable")?
        .get(&id)
        .cloned()
        .ok_or("Session is closed or unknown")?;
    #[cfg(all(target_os = "android", feature = "human-gm-preview"))]
    if command == "human_gm_live_coach" {
        return session.live_coach(&value);
    }
    if command.starts_with("human_gm_") {
        #[cfg(feature = "human-gm-preview")]
        return session.human_gm.request(command, &value);
        #[cfg(not(feature = "human-gm-preview"))]
        return Err("Human GM preview is not enabled in this build".into());
    }
    if !matches!(command, "status" | "tablebase_take" | "practice_status") {
        log::debug!(target:"session","Session {id}: {command}");
    }
    match command {
        "status" => {}
        #[cfg(not(target_os = "android"))]
        "practice_status" => return Ok(json!({"practice":session.practice_status()})),
        #[cfg(not(target_os = "android"))]
        "practice_start" => {
            let game_id = session.practice_start(
                value["black"].as_bool().ok_or("Choose a local side")?,
                value["base"].as_u64().ok_or("Choose a Bullet clock")?,
                value["increment"]
                    .as_u64()
                    .ok_or("Choose a Bullet increment")?,
            )?;
            return Ok(json!({"id":game_id}));
        }
        #[cfg(not(target_os = "android"))]
        "practice_play" => {
            session.practice_play(
                value["id"].as_u64().ok_or("Missing local game ID")?,
                value["ply"].as_u64().ok_or("Missing local ply")?,
                value["uci"].as_str().ok_or("Missing local move")?,
            )?;
            return Ok(json!({"practice":session.practice_status()}));
        }
        #[cfg(not(target_os = "android"))]
        "practice_stop" => {
            session.practice_stop();
            return Ok(json!({}));
        }
        "tablebase_take" => return Ok(json!({"job":session.take_intelligence()})),
        "tablebase_complete" => {
            if let Some(reason) = value["transport_failure"].as_str().filter(|s| {
                s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            }) {
                log::info!(target:"intelligence","Cloud transport failed: {reason}; elapsed_ms={}", value["transport_ms"].as_u64().unwrap_or_default());
            }
            session.complete_intelligence(
                value["provider"].as_str().unwrap_or("syzygy"),
                value["token"].as_u64().ok_or("Expected request token")?,
                value["status"].as_u64().unwrap_or(0),
                &value["response"],
            );
            return Ok(json!({}));
        }
        "history" => return Ok(json!({"games":session.history_index()})),
        "game" => return session.game(value["id"].as_u64().ok_or("Expected game ID")?),
        "delete_game" => session.delete_game(value["id"].as_u64().ok_or("Expected game ID")?),
        "clear_history" => session.clear_history(),
        "clear_analysis_cache" => session.clear_analysis_cache(),
        "configure" => session.configure(&value)?,
        "new_game" => session.new_game(&value)?,
        "authorize_game" => session.authorize_game()?,
        "reload_auto" => session.reload_auto()?,
        "scan_board" => session.scan_board(crate::recognition::ScanMode::Manual)?,
        "auto_scan" => session.scan_board(crate::recognition::ScanMode::Auto)?,
        "calibrate_board" => session.scan_board(crate::recognition::ScanMode::Calibrate)?,
        "confirm_restart" => session.scan_board(crate::recognition::ScanMode::ConfirmRestart)?,
        "dismiss_restart" => session.dismiss_restart()?,
        "clear_calibration" => session.clear_calibration()?,
        "benchmark_engine" => {
            session.benchmark_engine(value["compare_threads"].as_bool().unwrap_or(false))?
        }
        "initialize_engine" => session.initialize_engine(&value)?,
        "initialize" => session.initialize(&value, true)?,
        "initialize_capture" => session.initialize_capture(&value)?,
        "play" => session.play(&value)?,
        "set_auto" => {
            if value
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("Expected enabled boolean")?
            {
                session.start_auto()?;
            } else {
                session.stop();
            }
        }
        "analyze" => session.analyze(
            value
                .get("fen")
                .and_then(Value::as_str)
                .ok_or("Missing FEN")?
                .into(),
        )?,
        "review_position" => session.review_position(
            value["id"].as_u64().ok_or("Expected game ID")?,
            value["ply"]
                .as_u64()
                .and_then(|ply| usize::try_from(ply).ok())
                .ok_or("Expected saved move index")?,
        )?,
        "stop" => session.stop(),
        "capture_lost" => session.capture_lost(
            value
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("Capture permission lost"),
        ),
        "close" => {
            registry()
                .lock()
                .map_err(|_| "Session registry unavailable")?
                .remove(&id);
            #[cfg(feature = "human-gm-preview")]
            session.human_gm.stop();
            session.close();
            log::info!(target:"session","Closed session {id}");
            crate::diagnostics::flush();
            return Ok(json!({"closed":true}));
        }
        _ => return Err("Unknown native command".into()),
    }
    Ok(json!({"session":id,"state":session.snapshot()}))
}

#[no_mangle]
pub extern "C" fn chesspilot_alloc(length: usize) -> *mut u8 {
    if length == 0 || length > MAX_REQUEST {
        return std::ptr::null_mut();
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(length).is_err() {
        return std::ptr::null_mut();
    }
    bytes.resize(length, 0);
    Box::into_raw(bytes.into_boxed_slice()) as *mut u8
}
/// # Safety
/// `input` must address `length` initialized bytes, alive for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn chesspilot_request(input: *const u8, length: usize) -> *mut c_char {
    let response = std::panic::catch_unwind(|| {
        if input.is_null() || length == 0 || length > MAX_REQUEST {
            return json!({"ok":false,"error":"Invalid request buffer"});
        }
        let bytes = unsafe { std::slice::from_raw_parts(input, length) };
        let result = serde_json::from_slice(bytes)
            .map_err(|e| e.to_string())
            .and_then(request);
        match result {
            Ok(result) => json!({"ok":true,"result":result}),
            Err(error) => {
                log::error!(target:"ffi","Native request failed: {error}");
                json!({"ok":false,"error":error})
            }
        }
    })
    .unwrap_or_else(|_| json!({"ok":false,"error":"Native request panicked"}));
    CString::new(response.to_string())
        .expect("JSON escapes NUL")
        .into_raw()
}
/// # Safety
/// `input` must be a buffer returned by chesspilot_alloc with the same length, freed once.
#[no_mangle]
pub unsafe extern "C" fn chesspilot_free_input(input: *mut u8, length: usize) {
    if !input.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(input, length)) });
    }
}
/// # Safety
/// `response` must be a live pointer returned by chesspilot_request, freed exactly once.
#[no_mangle]
pub unsafe extern "C" fn chesspilot_free_response(response: *mut c_char) {
    if !response.is_null() {
        drop(unsafe { CString::from_raw(response) });
    }
}
