//! A tree's plan: the presets that apply with `.rbuild.toml` and `.rbuild-scratch` folded in,
//! scratch directories resolved against the tree, and the test of what comes back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};

use crate::config::{Config, Error, Store};
use crate::preset::{self, Kind, Preset, Rules, Scratch, Transfer, Var, When};

/// How the agent runs builds; some variables apply to one mode only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    OneShot,
    Persistent,
}

#[derive(Debug)]
pub struct Plan {
    pub presets: Vec<Preset>,
    /// In-tree scratch directories, relative to the tree root, sorted and without nesting.
    pub scratch: Vec<PathBuf>,
    /// Directories under the scratch root and the variable that names each.
    pub out_of_tree: Vec<(String, String)>,
    pub fetch: Vec<Transfer>,
    pub push: Vec<Transfer>,
    pub tools: Vec<String>,
    pub host_caches: Vec<String>,
    pub store: Store,
    pub store_fallback: Store,
    pub same_path: bool,
    vars: Vec<Var>,
    /// Directories from `.rbuild-scratch`: nothing in them comes back.
    sealed: Vec<PathBuf>,
    returns: Vec<(GlobMatcher, Kind)>,
    keep: GlobSet,
}

/// Directories the scan for module markers does not enter.
const SKIP: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    ".gradle",
    "build",
];
const MAX_DEPTH: usize = 12;

fn glob(pattern: &str) -> Result<Glob, Error> {
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map_err(|e| Error(format!("pattern `{pattern}`: {e}")))
}

/// Reads `.rbuild-scratch`: one relative path per line; blank lines and `#` comments skipped.
pub fn read_scratch_file(root: &Path) -> Result<Vec<String>, Error> {
    match std::fs::read_to_string(root.join(".rbuild-scratch")) {
        Ok(text) => Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| l.trim_end_matches('/').to_string())
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(Error(format!(".rbuild-scratch: {e}"))),
    }
}

impl Plan {
    /// Reads `.rbuild.toml` and `.rbuild-scratch` from `root` and makes the plan.
    pub fn load(root: &Path, host: Option<&Config>) -> Result<Plan, Error> {
        let config = Config::load(root)?.unwrap_or_default();
        Plan::new(root, &config, host, &read_scratch_file(root)?)
    }

    pub fn new(
        root: &Path,
        config: &Config,
        host: Option<&Config>,
        scratch_file: &[String],
    ) -> Result<Plan, Error> {
        let mut presets: Vec<Preset> = match &config.presets {
            Some(names) => names.iter().filter_map(|n| Preset::from_name(n)).collect(),
            None => preset::detect(root),
        };
        for (name, o) in &config.preset {
            let p =
                Preset::from_name(name).ok_or_else(|| Error(format!("unknown preset `{name}`")))?;
            match o.enabled {
                Some(false) => presets.retain(|x| *x != p),
                Some(true) if !presets.contains(&p) => presets.push(p),
                _ => {}
            }
        }
        presets.sort();
        presets.dedup();

        let mut all = Rules::default();
        let mut vars: BTreeMap<String, Var> = BTreeMap::new();
        for &p in &presets {
            let mut r = p.rules();
            if let Some(o) = config.preset.get(p.name()) {
                macro_rules! replace {
                    ($($f:ident),*) => { $(if let Some(v) = &o.$f { r.$f = v.clone(); })* };
                }
                replace!(tools, scratch, returns, keep, fetch, host_caches);
                if let Some(v) = &o.vars {
                    r.vars = v
                        .iter()
                        .map(|(k, v)| Var {
                            name: k.clone(),
                            value: v.clone(),
                            when: When::Always,
                        })
                        .collect();
                }
            }
            all.tools.extend(r.tools);
            all.scratch.extend(r.scratch);
            all.returns.extend(r.returns);
            all.keep.extend(r.keep);
            all.fetch.extend(r.fetch);
            all.host_caches.extend(r.host_caches);
            for v in r.vars {
                vars.insert(v.name.clone(), v);
            }
        }
        all.scratch.extend(config.scratch.iter().cloned());
        all.returns.extend(config.returns.iter().cloned());
        all.fetch.extend(config.fetch.iter().cloned());
        for (k, v) in &config.vars {
            vars.insert(
                k.clone(),
                Var {
                    name: k.clone(),
                    value: v.clone(),
                    when: When::Always,
                },
            );
        }

        let sealed: Vec<PathBuf> = scratch_file.iter().map(PathBuf::from).collect();
        let mut scratch = sealed.clone();
        let mut out_of_tree = Vec::new();
        for s in &all.scratch {
            match s {
                Scratch::InTree(p) => scratch.extend(resolve_in_tree(root, p)?),
                Scratch::InEachDirWith { marker, dir } => {
                    let m = glob(marker)?.compile_matcher();
                    let mut dirs = Vec::new();
                    scan(root, Path::new(""), &m, 0, &mut dirs);
                    scratch.extend(dirs.into_iter().map(|d| d.join(dir)));
                }
                Scratch::OutOfTree { dir, var } => {
                    out_of_tree.push((dir.clone(), var.clone()));
                    vars.insert(
                        var.clone(),
                        Var {
                            name: var.clone(),
                            value: format!("{{scratch}}/{dir}"),
                            when: When::Always,
                        },
                    );
                }
            }
        }
        scratch.sort();
        scratch.dedup();
        // A directory inside another scratch directory is covered by it.
        let mut outer: Vec<PathBuf> = Vec::new();
        for d in scratch {
            if !outer.iter().any(|o| d.starts_with(o)) {
                outer.push(d);
            }
        }

        let mut returns = Vec::new();
        for r in &all.returns {
            returns.push((glob(r.pattern())?.compile_matcher(), r.kind()));
        }
        let mut keep = GlobSetBuilder::new();
        for k in &all.keep {
            keep.add(glob(k)?);
        }
        let (store, store_fallback) = config.store(host);
        dedup(&mut all.tools);
        dedup(&mut all.host_caches);

        Ok(Plan {
            presets,
            scratch: outer,
            out_of_tree,
            fetch: all.fetch,
            push: config.push.clone(),
            tools: all.tools,
            host_caches: all.host_caches,
            store,
            store_fallback,
            same_path: config
                .same_path
                .or_else(|| host.and_then(|h| h.same_path))
                .unwrap_or(false),
            vars: vars.into_values().collect(),
            sealed,
            returns,
            keep: keep.build().map_err(|e| Error(e.to_string()))?,
        })
    }

    /// Whether `rel` (relative to the tree root) is in a scratch directory.
    pub fn is_scratch(&self, rel: &Path) -> bool {
        self.scratch.iter().any(|d| rel.starts_with(d))
    }

    /// Whether a file the build wrote at `rel` comes back to the local tree. Outside scratch
    /// directories every file does; inside, only what a return rule takes.
    pub fn comes_back(&self, rel: &Path, executable: bool) -> bool {
        if !self.is_scratch(rel) {
            return true;
        }
        if self.sealed.iter().any(|d| rel.starts_with(d)) || self.keep.is_match(rel) {
            return false;
        }
        self.returns
            .iter()
            .any(|(m, kind)| m.is_match(rel) && kind_matches(*kind, rel, executable))
    }

    /// The variables for a build, with `{scratch}`, `{mount}` and `{local}` filled in.
    pub fn vars(
        &self,
        mode: Mode,
        scratch: &str,
        mount: &str,
        local: &str,
    ) -> Vec<(String, String)> {
        self.vars
            .iter()
            .filter(|v| v.when == When::Always || mode == Mode::OneShot)
            .map(|v| {
                let value = v
                    .value
                    .replace("{scratch}", scratch)
                    .replace("{mount}", mount)
                    .replace("{local}", local);
                (v.name.clone(), value)
            })
            .collect()
    }
}

fn dedup(v: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|x| seen.insert(x.clone()));
}

/// A path, or a glob in its last component matched against existing directories.
fn resolve_in_tree(root: &Path, p: &str) -> Result<Vec<PathBuf>, Error> {
    let path = PathBuf::from(p);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !name.contains(['*', '?', '[', '{']) {
        return Ok(vec![path]);
    }
    let parent = path.parent().unwrap_or(Path::new(""));
    let m = glob(name)?.compile_matcher();
    let Ok(entries) = std::fs::read_dir(root.join(parent)) else {
        return Ok(Vec::new());
    };
    Ok(entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && m.is_match(e.file_name()))
        .map(|e| parent.join(e.file_name()))
        .collect())
}

/// Collects the directories under `root/rel` holding a file whose name matches `marker`.
fn scan(root: &Path, rel: &Path, marker: &GlobMatcher, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root.join(rel)) else {
        return;
    };
    let mut found = false;
    for e in entries.flatten() {
        let Ok(t) = e.file_type() else { continue };
        let name = e.file_name();
        if t.is_file() && !found && marker.is_match(&name) {
            out.push(rel.to_path_buf());
            found = true;
        } else if t.is_dir() && depth < MAX_DEPTH && !SKIP.iter().any(|s| name == *s) {
            scan(root, &rel.join(&name), marker, depth + 1, out);
        }
    }
}

fn kind_matches(kind: Kind, rel: &Path, executable: bool) -> bool {
    let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let library =
        matches!(ext, "so" | "dylib" | "dll" | "a" | "lib" | "rlib") || name.contains(".so.");
    let exe = ext == "exe" || (executable && !library);
    match kind {
        Kind::Any => true,
        Kind::Executable => exe,
        Kind::Library => library,
        Kind::Artifact => exe || library,
    }
}
