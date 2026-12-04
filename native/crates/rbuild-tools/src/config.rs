//! The `.rbuild.toml` model: scratch, fetch and push rules, preset overrides and the scratch
//! store (tool-integration design.md T3, T4, T10).
//!
//! ```toml
//! host = "builder"
//! scratch_store = "encrypted"          # disk | encrypted | tmpfs
//! scratch_store_fallback = "disk"
//! presets = ["cargo"]                  # replaces detection
//! scratch = ["out", { dir = "obj", var = "OBJDIR" }]
//! returns = ["out/*.bin", { pattern = "out/bin/*", kind = "executable" }]
//! fetch = [{ from = "linux/arch/x86/boot/bzImage", to = "out/" }]
//! push = [{ from = "kernel.config", to = "linux/.config" }]
//! vars = { CFLAGS = "-O2" }
//!
//! [preset.cargo]                       # each key replaces the preset's own
//! scratch = ["target", "target-alt"]
//!
//! [preset.make]
//! enabled = false
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::preset::{Preset, Return, Scratch, Transfer};

/// Where the scratch root is stored (T10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Store {
    #[default]
    Disk,
    Encrypted,
    Tmpfs,
}

/// A parsed `.rbuild.toml`. Absent entries are `None` or empty, and the defaults apply.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub host: Option<String>,
    pub same_path: Option<bool>,
    pub scratch_store: Option<Store>,
    pub scratch_store_fallback: Option<Store>,
    /// When set, these presets apply instead of the detected ones.
    pub presets: Option<Vec<String>>,
    /// Added to the presets' scratch directories.
    #[serde(default)]
    pub scratch: Vec<Scratch>,
    /// Added to the presets' return rules.
    #[serde(default)]
    pub returns: Vec<Return>,
    #[serde(default)]
    pub fetch: Vec<Transfer>,
    #[serde(default)]
    pub push: Vec<Transfer>,
    /// Variables for the build, added to and overriding the presets'.
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// Per-preset overrides, by preset name.
    #[serde(default)]
    pub preset: BTreeMap<String, PresetOverride>,
    /// The build environment (change build-environments); not read here.
    pub env: Option<toml::Table>,
}

/// Replaces items of one preset's rules; an absent key keeps the preset's default.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetOverride {
    /// `false` turns a detected preset off; `true` turns an undetected one on.
    pub enabled: Option<bool>,
    pub tools: Option<Vec<String>>,
    pub scratch: Option<Vec<Scratch>>,
    pub returns: Option<Vec<Return>>,
    pub keep: Option<Vec<String>>,
    pub fetch: Option<Vec<Transfer>>,
    pub host_caches: Option<Vec<String>>,
    pub vars: Option<BTreeMap<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Config {
    /// Parses and checks a `.rbuild.toml`.
    pub fn parse(text: &str) -> Result<Config, Error> {
        let c: Config = toml::from_str(text).map_err(|e| Error(format!(".rbuild.toml: {e}")))?;
        c.check()?;
        Ok(c)
    }

    /// Reads `root/.rbuild.toml`; `None` when there is none.
    pub fn load(root: &Path) -> Result<Option<Config>, Error> {
        match std::fs::read_to_string(root.join(".rbuild.toml")) {
            Ok(text) => Config::parse(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error(format!(".rbuild.toml: {e}"))),
        }
    }

    fn check(&self) -> Result<(), Error> {
        for name in self.presets.iter().flatten().chain(self.preset.keys()) {
            if Preset::from_name(name).is_none() {
                return Err(Error(format!("unknown preset `{name}`")));
            }
        }
        if self.scratch_store_fallback == Some(Store::Encrypted) {
            return Err(Error("scratch_store_fallback cannot be `encrypted`".into()));
        }
        let overrides = self.preset.values();
        let scratch = self
            .scratch
            .iter()
            .chain(overrides.clone().flat_map(|o| o.scratch.iter().flatten()));
        for s in scratch {
            match s {
                Scratch::InTree(p) => relative("scratch", p)?,
                Scratch::InEachDirWith { marker, dir } => {
                    relative("scratch marker", marker)?;
                    relative("scratch", dir)?;
                }
                Scratch::OutOfTree { dir, var } => {
                    relative("scratch", dir)?;
                    if var.is_empty() || var.contains('=') {
                        return Err(Error(format!("scratch `{dir}`: bad variable name `{var}`")));
                    }
                }
            }
        }
        let fetch = self
            .fetch
            .iter()
            .chain(overrides.clone().flat_map(|o| o.fetch.iter().flatten()));
        for t in fetch.chain(&self.push) {
            relative("from", &t.from)?;
            if !t.to.is_empty() {
                relative("to", &t.to)?;
            }
        }
        let returns = self
            .returns
            .iter()
            .chain(overrides.flat_map(|o| o.returns.iter().flatten()));
        for r in returns {
            relative("returns", r.pattern())?;
        }
        Ok(())
    }

    /// The store to use and its fallback: the tree's setting, else the host's, else `disk`.
    pub fn store(&self, host: Option<&Config>) -> (Store, Store) {
        let pick = |f: fn(&Config) -> Option<Store>| f(self).or_else(|| host.and_then(f));
        (
            pick(|c| c.scratch_store).unwrap_or_default(),
            pick(|c| c.scratch_store_fallback).unwrap_or_default(),
        )
    }
}

/// A path that stays inside its root: relative, not empty, no `..`.
fn relative(what: &str, p: &str) -> Result<(), Error> {
    let path = Path::new(p);
    let ok = !p.is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if ok {
        Ok(())
    } else {
        Err(Error(format!(
            "{what} `{p}` must be a relative path without `..`"
        )))
    }
}
