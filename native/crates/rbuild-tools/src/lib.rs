//! Tool knowledge for rbuild (openspec change tool-integration): presets (design.md T3) and the
//! `.rbuild.toml` model for scratch, fetch and push rules and the scratch store (T4, T10).
//! Not yet wired into the binary.

pub mod config;
pub mod plan;
pub mod preset;

pub use config::{Config, Error, PresetOverride, Store};
pub use plan::{Mode, Plan};
pub use preset::{Kind, Preset, Return, Rules, Scratch, Transfer, detect};

#[cfg(test)]
mod tests;
