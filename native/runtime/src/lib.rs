//! Native services ported from src/services and src/utils.
pub mod android;
pub mod controller;
pub mod cpu;
pub mod desktop;
pub mod diagnostics;
pub mod engine;
pub mod ffi;
mod history;
pub mod installer;
mod intelligence;
pub mod local_bullet;
mod onnx_runtime;
#[cfg(any(test, feature = "human-gm-qualification", feature = "human-gm-preview"))]
pub mod human_gm;
mod practice;
mod preferences;
mod recognition;
pub mod resources;
pub mod session;
mod storage;
mod tablebase;
pub mod vision;
