use crate::engine::SearchMode;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnginePreferences {
    pub profile: &'static str,
    pub mode: SearchMode,
    pub threads: u32,
    pub hash: u32,
    pub ponder: bool,
    pub analysis_lines: u32,
}

impl Default for EnginePreferences {
    fn default() -> Self {
        Self {
            profile: "blitz",
            mode: if cfg!(target_os = "android") {
                SearchMode::for_profile("blitz").unwrap()
            } else {
                SearchMode::Depth
            },
            threads: 2,
            hash: 128,
            ponder: false,
            analysis_lines: 1,
        }
    }
}

impl EnginePreferences {
    pub fn update(&self, value: &Value) -> Result<Self, String> {
        let mut next = self.clone();
        if let Some(profile) = value.get("profile") {
            next.profile = match profile.as_str() {
                Some("bullet") => "bullet",
                Some("bullet_extreme") => "bullet_extreme",
                Some("blitz") => "blitz",
                Some("rapid") => "rapid",
                _ => return Err("Unknown search profile".into()),
            };
            next.mode = SearchMode::for_profile(next.profile).unwrap();
        }
        if let Some(mode) = value.get("search_mode") {
            next.mode = match mode.as_str() {
                Some("adaptive") => SearchMode::for_profile(next.profile).unwrap(),
                Some("depth") => SearchMode::Depth,
                Some("time") => SearchMode::Time(u64::from(number(value, "time_ms", 50, 15_000)?)),
                Some("custom") => {
                    let min = number(value, "minimum_ms", 50, 15_000)?;
                    let max = number(value, "maximum_ms", min, 15_000)?;
                    SearchMode::Adaptive {
                        minimum_ms: u64::from(min),
                        maximum_ms: u64::from(max),
                    }
                }
                _ => return Err("Unknown search mode".into()),
            };
        }
        if value.get("threads").is_some() {
            next.threads = number(value, "threads", 1, 8)?;
        }
        if value.get("hash_mb").is_some() {
            next.hash = number(value, "hash_mb", 64, 512)?;
        }
        if value.get("analysis_lines").is_some() {
            next.analysis_lines = number(value, "analysis_lines", 1, 3)?;
        }
        if let Some(ponder) = value.get("ponder") {
            next.ponder = ponder.as_bool().ok_or("Expected ponder boolean")?;
        }
        Ok(next)
    }

    pub fn snapshot(&self) -> Value {
        let (mode, min, max) = match self.mode {
            SearchMode::Depth => ("depth", 150, 1_000),
            SearchMode::Time(ms) => ("time", ms, ms),
            SearchMode::Adaptive {
                minimum_ms,
                maximum_ms,
            } => {
                let name = if Some(self.mode) == SearchMode::for_profile(self.profile) {
                    "adaptive"
                } else {
                    "custom"
                };
                (name, minimum_ms, maximum_ms)
            }
        };
        json!({"profile": self.profile, "search_mode": mode, "minimum_ms": min,
            "maximum_ms": max, "time_ms": max, "threads": self.threads, "hash_mb": self.hash,
            "ponder": self.ponder, "analysis_lines":self.analysis_lines})
    }
}

fn number(value: &Value, field: &str, min: u32, max: u32) -> Result<u32, String> {
    value
        .get(field)
        .and_then(Value::as_u64)
        .filter(|n| (u64::from(min)..=u64::from(max)).contains(n))
        .map(|n| n as u32)
        .ok_or_else(|| format!("{field} must be {min}–{max}"))
}
