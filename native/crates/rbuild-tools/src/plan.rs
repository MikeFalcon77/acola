//! A tree's plan: the presets that apply with `.rbuild.toml` and `.rbuild-scratch` folded in,
//! scratch directories resolved against the tree, and the test of what comes back.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use globset::{Candidate, Glob, GlobBuilder, GlobSet, GlobSetBuilder};

use crate::config::{self, Config, Error, Settings};
use crate::preset::{self, Kind, Preset, Rules, Scratch, Transfer, Var};

/// How the agent runs builds; some variables apply in one-shot mode only.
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
    pub settings: Settings,
    vars: BTreeMap<String, Var>,
    /// Each scratch directory and who owns it.
    owners: HashMap<PathBuf, Owner>,
    /// Return and keep rules per preset, then the tree's own.
    rule_sets: Vec<RuleSet>,
}

#[derive(Debug, Default)]
struct Owner {
    /// From `.rbuild-scratch`: nothing in it comes back.
    sealed: bool,
    /// Indexes into `rule_sets`.
    sets: BTreeSet<usize>,
}

#[derive(Debug)]
struct RuleSet {
    returns: GlobSet,
    kinds: Vec<Kind>,
    keep: GlobSet,
}

/// Directories the scan for module markers never enters.
const VCS: &[&str] = &[".git", ".hg", ".svn"];
const MAX_DEPTH: usize = 12;

fn glob(pattern: &str) -> Result<Glob, Error> {
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map_err(|e| Error(format!("pattern `{pattern}`: {e}")))
}

fn glob_set<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Result<GlobSet, Error> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        b.add(glob(p)?);
    }
    b.build().map_err(|e| Error(e.to_string()))
}

/// Reads `.rbuild-scratch`: one relative path per line; blank lines and `#` comments skipped.
fn read_scratch_file(root: &Path) -> Result<Vec<PathBuf>, Error> {
    let text = config::read_optional(root, ".rbuild-scratch")?.unwrap_or_default();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let l = l.trim_end_matches('/');
            config::relative(".rbuild-scratch", l).map(|()| PathBuf::from(l))
        })
        .collect()
}

/// A marker rule for the tree scan.
struct Marker {
    set: usize,
    dir: String,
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
        sealed: &[PathBuf],
    ) -> Result<Plan, Error> {
        config.check()?;
        let mut presets: Vec<Preset> = match &config.presets {
            Some(names) => names.iter().filter_map(|n| Preset::from_name(n)).collect(),
            None => preset::detect(root),
        };
        for (name, o) in &config.preset {
            let p = Preset::from_name(name).expect("checked");
            match o.enabled {
                Some(false) => presets.retain(|x| *x != p),
                Some(true) => presets.push(p),
                None => {}
            }
        }
        presets.sort();
        presets.dedup();

        // One set of rules per preset, then the tree's own.
        let mut groups: Vec<Rules> = presets
            .iter()
            .map(|&p| {
                let mut r = p.rules();
                if let Some(o) = config.preset.get(p.name()) {
                    o.apply(&mut r);
                }
                r
            })
            .collect();
        groups.push(config.rules());

        let mut owners: HashMap<PathBuf, Owner> = HashMap::new();
        for d in sealed {
            owners.entry(d.clone()).or_default().sealed = true;
        }
        let mut vars = BTreeMap::new();
        let mut out_of_tree = Vec::new();
        let mut markers = Vec::new();
        let mut marker_globs = GlobSetBuilder::new();
        for (i, g) in groups.iter().enumerate() {
            for s in &g.scratch {
                match s {
                    Scratch::InTree(p) => {
                        for d in resolve_in_tree(root, p)? {
                            owners.entry(d).or_default().sets.insert(i);
                        }
                    }
                    Scratch::InEachDirWith { marker, dir } => {
                        marker_globs.add(glob(marker)?);
                        markers.push(Marker {
                            set: i,
                            dir: dir.clone(),
                        });
                    }
                    Scratch::OutOfTree { dir, var } => {
                        out_of_tree.push((dir.clone(), var.clone()));
                        let value = format!("{{scratch}}/{dir}");
                        vars.insert(
                            var.clone(),
                            Var {
                                value,
                                one_shot: false,
                            },
                        );
                    }
                }
            }
            // After the scratch variables, so the group's own `vars` override them.
            config::merge_vars(&mut vars, g.vars.clone());
        }
        if !markers.is_empty() {
            let globs = marker_globs.build().map_err(|e| Error(e.to_string()))?;
            scan(root, Path::new(""), 0, &globs, &markers, &mut owners);
        }

        // A directory inside another scratch directory is covered by it.
        let mut scratch: Vec<PathBuf> = owners.keys().cloned().collect();
        scratch.sort();
        scratch.dedup_by(|inner, outer| inner.starts_with(&*outer));

        let rule_sets = groups
            .iter()
            .map(|g| {
                Ok(RuleSet {
                    returns: glob_set(g.returns.iter().map(|r| r.pattern.as_str()))?,
                    kinds: g.returns.iter().map(|r| r.kind).collect(),
                    keep: glob_set(g.keep.iter().map(String::as_str))?,
                })
            })
            .collect::<Result<_, Error>>()?;
        let flat = |f: fn(&Rules) -> &Vec<String>| {
            let mut v: Vec<String> = groups.iter().flat_map(f).cloned().collect();
            let mut seen = std::collections::HashSet::new();
            v.retain(|x| seen.insert(x.clone()));
            v
        };

        Ok(Plan {
            tools: flat(|g| &g.tools),
            host_caches: flat(|g| &g.host_caches),
            fetch: groups
                .iter()
                .flat_map(|g| g.fetch.iter().cloned())
                .collect(),
            presets,
            scratch,
            out_of_tree,
            push: config.push.clone(),
            settings: config.settings(host),
            vars,
            owners,
            rule_sets,
        })
    }

    /// The scratch directory holding `rel`, if any.
    /// The scratch directories holding `rel`, innermost first.
    fn owners<'a>(&'a self, rel: &'a Path) -> impl Iterator<Item = (&'a Path, &'a Owner)> {
        rel.ancestors()
            .filter_map(|a| self.owners.get(a).map(|o| (a, o)))
    }

    /// Whether `rel` (relative to the tree root) is in a scratch directory.
    pub fn is_scratch(&self, rel: &Path) -> bool {
        self.owners(rel).next().is_some()
    }

    /// Whether a file the build wrote at `rel` comes back to the local tree. Outside scratch
    /// directories every file does; inside, only what a return rule of a directory holding it
    /// takes, and nothing from a directory of `.rbuild-scratch`.
    pub fn comes_back(&self, rel: &Path, executable: bool) -> bool {
        let owners: Vec<_> = self.owners(rel).collect();
        if owners.is_empty() {
            return true;
        }
        if owners.iter().any(|(_, o)| o.sealed) {
            return false;
        }
        owners.iter().any(|(dir, owner)| {
            let inner = Candidate::new(rel.strip_prefix(dir).unwrap_or(rel));
            owner.sets.iter().any(|&i| {
                let set = &self.rule_sets[i];
                !set.keep.is_match_candidate(&inner)
                    && set
                        .returns
                        .matches_candidate(&inner)
                        .into_iter()
                        .any(|r| kind_matches(set.kinds[r], rel, executable))
            })
        })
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
            .filter(|(_, v)| !v.one_shot || mode == Mode::OneShot)
            .map(|(name, v)| {
                let value = v
                    .value
                    .replace("{scratch}", scratch)
                    .replace("{mount}", mount)
                    .replace("{local}", local);
                (name.clone(), value)
            })
            .collect()
    }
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
        .filter(|e| m.is_match(e.file_name()) && e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| parent.join(e.file_name()))
        .collect())
}

/// One walk for all marker rules: claims `dir` beside each matching file. It does not enter
/// version-control directories or directories already claimed as scratch.
fn scan(
    root: &Path,
    rel: &Path,
    depth: usize,
    globs: &GlobSet,
    markers: &[Marker],
    owners: &mut HashMap<PathBuf, Owner>,
) {
    let Ok(entries) = std::fs::read_dir(root.join(rel)) else {
        return;
    };
    let mut subdirs = Vec::new();
    for e in entries.flatten() {
        let Ok(t) = e.file_type() else { continue };
        let name = e.file_name();
        if t.is_dir() {
            if depth < MAX_DEPTH && !VCS.iter().any(|v| name == *v) {
                subdirs.push(rel.join(name));
            }
        } else if t.is_file() {
            for i in globs.matches(&name) {
                let m = &markers[i];
                owners
                    .entry(rel.join(&m.dir))
                    .or_default()
                    .sets
                    .insert(m.set);
            }
        }
    }
    for d in subdirs {
        if !owners.contains_key(&d) {
            scan(root, &d, depth + 1, globs, markers, owners);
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
