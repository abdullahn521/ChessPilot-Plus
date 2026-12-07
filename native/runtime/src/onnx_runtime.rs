//! One ORT library for the process; every model gets its own independent session.
use ort::session::Session;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

static RUNTIME: Mutex<Option<PathBuf>> = Mutex::new(None);

pub(crate) fn load_session(
    model: &Path,
    runtime: &Path,
    threads: Option<usize>,
    allow_worker_spinning: bool,
) -> Result<Session, String> {
    let runtime = runtime
        .canonicalize()
        .map_err(|error| format!("ONNX Runtime is missing: {error}"))?;
    if !model.is_file() {
        return Err("ONNX model file is missing".into());
    }
    let mut initialized = RUNTIME
        .lock()
        .map_err(|_| "ONNX initialization lock failed")?;
    if initialized
        .as_ref()
        .is_some_and(|loaded| loaded != &runtime)
    {
        return Err("Restart the application before changing ONNX Runtime libraries".into());
    }
    // Catch incompatible-library initialization without poisoning the shared lock.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if initialized.is_none() {
            ort::init_from(runtime.to_string_lossy())
                .with_name("ChessPilot")
                .commit()
                .map_err(|error| error.to_string())?;
            *initialized = Some(runtime);
        }
        Ok::<_, String>(())
    }))
    .map_err(|_| "ONNX Runtime could not be initialized")??;
    drop(initialized);
    std::panic::catch_unwind(|| {
        let mut builder = Session::builder().map_err(|error| error.to_string())?;
        if let Some(threads) = threads {
            builder = builder
                .with_intra_threads(threads)
                .map_err(|error| error.to_string())?;
        }
        if !allow_worker_spinning {
            builder = builder
                .with_intra_op_spinning(false)
                .and_then(|builder| builder.with_inter_op_spinning(false))
                .map_err(|error| error.to_string())?;
        }
        builder
            .commit_from_file(model)
            .map_err(|error| error.to_string())
    })
    .unwrap_or_else(|_| Err("ONNX model session could not be created".into()))
}
