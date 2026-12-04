//! The `.rbuild.toml` model: scratch, fetch and push rules, preset overrides and the scratch
//! store (tool-integration design.md T3, T4, T10).
//!
//! ```toml
//! host = "builder"
//! scratch_store = "encrypted"          # disk | encrypted | tmpfs
//! scratch_store_fallback = "disk"
//! presets = ["cargo"]                  # replaces detection
//! scratch = ["out", { dir = "obj", var = "OBJDIR" }]
//! returns = ["*.bin", { pattern = "bin/*", kind = "executable" }]  # relative to `out/`
//! keep = ["tmp/**"]
//! fetch = [{ from = "linux/arch/x86/boot/bzImage", to = "out/" }]
//! push = [{ from = "kernel.config", to = "linux/.config" }]
//! vars = { CFLAGS = "-O2" }
//!
//! [preset.cargo]                       # each key replaces the preset's own; vars merge
//! scratch = ["target", "target-alt"]
//!
//! [preset.make]
//! enabled = false
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::preset::{Preset, Return, Rules, Scratch, Transfer, Var};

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
    /// Added to the presets' scratch directories; `returns` and `keep` apply to these.
    #[serde(default)]
    pub scratch: Vec<Scratch>,
    #[serde(default)]
    pub returns: Vec<Return>,
    #[serde(default)]
    pub keep: Vec<String>,
    #[serde(default)]
    pub fetch: Vec<Transfer>,
    #[serde(default)]
    pub push: Vec<Transfer>,
    /// Variables for the build, overriding the presets'.
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// Per-preset overrides, by preset name.
    #[serde(default)]
    pub preset: BTreeMap<String, PresetOverride>,
    /// The build environment (change build-environments); not read here.
    pub env: Option<toml::Table>,
}

/// Replaces items of one preset's rules; an absent key keeps the preset's default. `vars`
/// merge by name. Keys do not follow each other: `fetch` paths name scratch directories, so a
/// new `scratch` may need a new `fetch` too.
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
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
}

/// Settings a tree takes from its `.rbuild.toml`, else from the host's configuration, else the
/// defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub store: Store,
    pub store_fallback: Store,
    pub same_path: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// Reads `root/name`; `None` when there is no such file.
pub(crate) fn read_optional(root: &Path, name: &str) -> Result<Option<String>, Error> {
    match std::fs::read_to_string(root.join(name)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error(format!("{name}: {e}"))),
    }
}

fn user_vars(vars: &BTreeMap<String, String>) -> impl Iterator<Item = (String, Var)> + '_ {
    vars.iter().map(|(k, v)| {
        (
            k.clone(),
            Var {
                value: v.clone(),
                one_shot: false,
            },
        )
    })
}

/// Sets values by name; a variable already there keeps whether it is one-shot only.
pub(crate) fn merge_vars(
    into: &mut BTreeMap<String, Var>,
    vars: impl IntoIterator<Item = (String, Var)>,
) {
    for (k, v) in vars {
        into.entry(k)
            .and_modify(|x| x.value.clone_from(&v.value))
            .or_insert(v);
    }
}

impl PresetOverride {
    pub fn apply(&self, r: &mut Rules) {
        macro_rules! replace {
            ($($f:ident),*) => { $(if let Some(v) = &self.$f { r.$f = v.clone(); })* };
        }
        replace!(tools, scratch, returns, keep, fetch, host_caches);
        merge_vars(&mut r.vars, user_vars(&self.vars));
    }
}

impl Config {
    /// Parses and checks a `.rbuild.toml`.
    pub fn parse(text: &str) -> Result<Config, Error> {
        let c: Config = toml::from_str(text).map_err(|e| Error(format!(".rbuild.toml: {e}")))?;
        c.check()?;
        Ok(c)
    }

    /// Reads `root/.rbuild.toml`; `None` when there is none.
    pub fn load(root: &Path) -> Result<Option<Config>, Error> {
        read_optional(root, ".rbuild.toml")?
            .map(|t| Config::parse(&t))
            .transpose()
    }

    /// The tree's own rules: added to the presets'.
    pub fn rules(&self) -> Rules {
        Rules {
            scratch: self.scratch.clone(),
            returns: self.returns.clone(),
            keep: self.keep.clone(),
            fetch: self.fetch.clone(),
            vars: user_vars(&self.vars).collect(),
            ..Rules::default()
        }
    }

    /// Checks names and paths; [`Config::parse`] and [`crate::Plan::new`] call it.
    pub fn check(&self) -> Result<(), Error> {
        for name in self.presets.iter().flatten().chain(self.preset.keys()) {
            if Preset::from_name(name).is_none() {
                return Err(Error(format!("unknown preset `{name}`")));
            }
        }
        if self.scratch_store_fallback == Some(Store::Encrypted) {
            return Err(Error("scratch_store_fallback cannot be `encrypted`".into()));
        }
        let override_vars = self.preset.values().flat_map(|o| o.vars.keys());
        for name in self.vars.keys().chain(override_vars) {
            var_name(name)?;
        }
        check_rules(&self.scratch, &self.returns, &self.keep, &self.fetch)?;
        check_rules(&[], &[], &[], &self.push)?;
        for o in self.preset.values() {
            check_rules(
                o.scratch.as_deref().unwrap_or_default(),
                o.returns.as_deref().unwrap_or_default(),
                o.keep.as_deref().unwrap_or_default(),
                o.fetch.as_deref().unwrap_or_default(),
            )?;
        }
        Ok(())
    }

    /// The tree's settings over the host's.
    pub fn settings(&self, host: Option<&Config>) -> Settings {
        fn pick<T>(tree: &Config, host: Option<&Config>, f: fn(&Config) -> Option<T>) -> Option<T> {
            f(tree).or_else(|| host.and_then(f))
        }
        Settings {
            store: pick(self, host, |c| c.scratch_store).unwrap_or_default(),
            store_fallback: pick(self, host, |c| c.scratch_store_fallback).unwrap_or_default(),
            same_path: pick(self, host, |c| c.same_path).unwrap_or_default(),
        }
    }
}

fn check_rules(
    scratch: &[Scratch],
    returns: &[Return],
    keep: &[String],
    transfers: &[Transfer],
) -> Result<(), Error> {
    for s in scratch {
        match s {
            Scratch::InTree(p) => {
                relative("scratch", p)?;
                let parent = Path::new(p)
                    .parent()
                    .and_then(|x| x.to_str())
                    .unwrap_or_default();
                if parent.contains(['*', '?', '[', '{']) {
                    return Err(Error(format!(
                        "scratch `{p}`: a glob only in the last component"
                    )));
                }
            }
            Scratch::InEachDirWith { marker, dir } => {
                if marker.is_empty() || marker.contains('/') {
                    return Err(Error(format!(
                        "scratch marker `{marker}` must be a file name"
                    )));
                }
                relative("scratch", dir)?;
            }
            Scratch::OutOfTree { dir, var } => {
                relative("scratch", dir)?;
                var_name(var)?;
            }
        }
    }
    for p in returns.iter().map(|r| &r.pattern).chain(keep) {
        relative("pattern", p)?;
    }
    for t in transfers {
        relative("from", &t.from)?;
        if !t.to.is_empty() {
            relative("to", &t.to)?;
        }
    }
    Ok(())
}

/// A name that can be set in an environment.
fn var_name(name: &str) -> Result<(), Error> {
    if name.is_empty() || name.contains(['=', '\0']) {
        return Err(Error(format!("bad variable name `{name}`")));
    }
    Ok(())
}

/// A path that stays inside its root: relative, not empty, no `..`.
pub(crate) fn relative(what: &str, p: &str) -> Result<(), Error> {
    let path = Path::new(p);
    let ok = path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && path.components().any(|c| matches!(c, Component::Normal(_)));
    if ok {
        Ok(())
    } else {
        Err(Error(format!(
            "{what} `{p}` must be a relative path without `..`"
        )))
    }
}
