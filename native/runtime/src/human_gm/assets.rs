//! Candidate model identity for private acquisition. No bundled weight files,
//! network downloads, or permission to redistribute are implied.
use super::validate_asset;
use std::{fs, io::ErrorKind, path::{Path, PathBuf}};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Variant { Primary23M, Lightweight5M }

impl Variant {
    pub(crate) fn filename(self) -> &'static str {
        match self {
            Self::Primary23M => "maia3-23m.history.fp32.onnx",
            Self::Lightweight5M => "maia3-5m.history.fp32.onnx",
        }
    }

    pub(crate) fn sha256(self) -> &'static str {
        match self {
            Self::Primary23M => "6ca0f6c8753f75848b42723d8481cfcebb58a13278524cc0a1034a2c61777a21",
            Self::Lightweight5M => "1dcb18be81f72abbdbfdcb6bfe614ee024e7255e28cead561e74734d19f092bf",
        }
    }
}

pub(crate) struct Asset {
    pub(crate) variant: Variant,
    pub(crate) path: PathBuf,
}

/// The caller owns the private model directory. An absent primary can select
/// the 5M model; a corrupt or unreadable primary is surfaced explicitly.
pub(crate) fn locate(directory: &Path) -> Result<Asset, String> {
    for variant in [Variant::Primary23M, Variant::Lightweight5M] {
        let path = directory.join(variant.filename());
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.file_type().is_file() => {
                return Err(format!("Not a regular model file: {}", variant.filename()));
            }
            Ok(_) => {
                validate_asset(&path, variant.sha256())
                    .map_err(|error| format!("{}: {error}", variant.filename()))?;
                return Ok(Asset { variant, path });
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("No pinned Maia model in the private directory".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn missing_models_and_digest_failures_are_distinct() {
        let temp = std::env::temp_dir().join(format!("plynova-gm-asset-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&temp).unwrap();
        assert_eq!(locate(&temp).err().unwrap(), "No pinned Maia model in the private directory");
        fs::write(temp.join(Variant::Lightweight5M.filename()), "not a graph").unwrap();
        assert!(locate(&temp).err().unwrap().starts_with(Variant::Lightweight5M.filename()));
        fs::write(temp.join(Variant::Primary23M.filename()), "not a graph").unwrap();
        assert!(locate(&temp).err().unwrap().starts_with(Variant::Primary23M.filename()));
        fs::remove_dir_all(temp).unwrap();
    }
}
