//! Coalesce writes from the UI and game workers, then replace the local file atomically.
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

const MAX_BYTES: u64 = 8_000_000;

struct State {
    pending: Option<Value>,
    closed: bool,
    status: &'static str,
}

pub struct Storage {
    queue: Arc<(Mutex<State>, Condvar)>,
    writer: Option<JoinHandle<()>>,
}

impl Storage {
    pub fn open(path: PathBuf) -> (Self, Value) {
        let (restored, status) = match restore(&path) {
            Ok(value) => (value, "ready"),
            Err(error) => {
                log::warn!(target:"storage", "Existing local data retained, writes paused: {}", error.kind());
                (Value::Null, "restore_failed")
            }
        };
        let queue = Arc::new((
            Mutex::new(State {
                pending: None,
                closed: false,
                status,
            }),
            Condvar::new(),
        ));
        let work = queue.clone();
        let writer = if status == "ready" {
            thread::Builder::new()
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
                        let result = write(&path, &value);
                        state.lock().unwrap().status = match result {
                            Ok(()) => "ready",
                            Err(error) => {
                                log::warn!(target:"storage", "Could not save local data: {}", error.kind());
                                "save_failed"
                            }
                        };
                    }
                })
                .map_err(|error| {
                    log::warn!(target:"storage", "Could not start local storage writer: {}", error.kind());
                    queue.0.lock().unwrap().status = "save_failed";
                })
                .ok()
        } else {
            None
        };
        (Self { queue, writer }, restored)
    }

    pub fn status(&self) -> &'static str {
        self.queue.0.lock().unwrap().status
    }

    pub fn save(&self, value: Value) {
        if self.writer.is_some() {
            self.queue.0.lock().unwrap().pending = Some(value);
            self.queue.1.notify_one();
        }
    }
}

fn restore(path: &Path) -> io::Result<Value> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Stored data exceeds the limit",
        ));
    }
    let value: Value = serde_json::from_slice(&bytes)?;
    if value["schema"] != 1 || !value["preferences"].is_object() || !value["history"].is_array() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Unrecognised storage schema",
        ));
    }
    Ok(value)
}

fn write(path: &Path, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Local data exceeds the storage limit",
        ));
    }
    let pending = path.with_extension("partial");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&pending)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(pending, path)?;
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        File::open(parent)?.sync_all()?;
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn corrupt_file_is_retained_and_normal_file_survives_reopen() {
        let dir = std::env::temp_dir().join(format!("plynova-storage-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("data.json");
        let payload = json!({"schema":1,"preferences":{"depth":17},"history":[]});
        fs::write(&path, b"{truncated").unwrap();
        let (store, restored) = Storage::open(path.clone());
        assert!(restored.is_null());
        assert_eq!(store.status(), "restore_failed");
        store.save(payload.clone());
        drop(store);
        assert_eq!(fs::read(&path).unwrap(), b"{truncated");

        fs::remove_file(&path).unwrap();
        let (store, _) = Storage::open(path.clone());
        store.save(payload.clone());
        drop(store);
        let (store, restored) = Storage::open(path);
        assert_eq!(restored, payload);
        drop(store);
        fs::remove_dir_all(dir).unwrap();
    }
}
