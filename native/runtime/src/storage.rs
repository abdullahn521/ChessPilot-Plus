//! Coalesce writes from the UI and game workers, then replace the local file atomically.
use serde_json::Value;
use std::{
    fs, io,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

struct State {
    pending: Option<Value>,
    closed: bool,
}

pub struct Storage {
    queue: Arc<(Mutex<State>, Condvar)>,
    writer: Option<JoinHandle<()>>,
}

impl Storage {
    pub fn open(path: PathBuf) -> (Self, Value) {
        let restored = fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= 8_000_000)
            .and_then(|_| fs::read(&path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        let queue = Arc::new((
            Mutex::new(State {
                pending: None,
                closed: false,
            }),
            Condvar::new(),
        ));
        let work = queue.clone();
        let writer = thread::Builder::new()
            .name("plynova-storage".into())
            .spawn(move || {
                let (state, signal) = &*work;
                loop {
                    let mut data = state.lock().unwrap();
                    while !data.closed && data.pending.is_none() {
                        data = signal.wait(data).unwrap();
                    }
                    let Some(value) = data.pending.take() else {
                        break;
                    };
                    drop(data);
                    if let Err(error) = write(&path, &value) {
                        log::warn!(target:"storage", "Could not save local data: {}", error.kind());
                    }
                }
            })
            .ok();
        (Self { queue, writer }, restored)
    }

    pub fn save(&self, value: Value) {
        self.queue.0.lock().unwrap().pending = Some(value);
        self.queue.1.notify_one();
    }
}

fn write(path: &std::path::Path, value: &Value) -> io::Result<()> {
    let pending = path.with_extension("partial");
    fs::write(&pending, serde_json::to_vec(value)?)?;
    fs::rename(pending, path)
}

impl Drop for Storage {
    fn drop(&mut self) {
        self.queue.0.lock().unwrap().closed = true;
        self.queue.1.notify_one();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}
