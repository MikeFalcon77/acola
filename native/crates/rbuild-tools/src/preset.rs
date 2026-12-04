//! Presets (tool-integration design.md T3): detection from files in the tree root, and the
//! defaults each preset gives.

use std::path::Path;

use serde::Deserialize;

/// A tool whose defaults rbuild knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Preset {
    Cargo,
    Go,
    Make,
    CMake,
    Maven,
    Gradle,
    /// npm, yarn and pnpm.
    Node,
    Bun,
    DotNet,
    Python,
    Meson,
    Zig,
    SwiftPm,
    Sbt,
    /// Mix (Elixir) and rebar3 (Erlang).
    Mix,
    LinuxKernel,
    FreeBsdSrc,
}

/// A scratch directory: stays on the host, under the tree's scratch root.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Scratch {
    /// A path relative to the tree root. Its last component may be a glob (`cmake-build-*`),
    /// which matches only directories that exist when the plan is made.
    InTree(String),
    /// `dir` next to every file, at any depth, whose name matches the glob `marker`
    /// (`target/` beside each `pom.xml`).
    InEachDirWith { marker: String, dir: String },
    /// `dir` under the scratch root, given to the tool as the variable `var`
    /// (`KBUILD_OUTPUT`). The command line is never changed.
    OutOfTree { dir: String, var: String },
}

/// Which files a return rule takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Every file the pattern matches.
    #[default]
    Any,
    /// Files with an execute bit, or `.exe`.
    Executable,
    /// Shared and static libraries.
    Library,
    /// Executables and libraries.
    Artifact,
}

/// Files under a scratch directory that come back to the local tree. The pattern is a glob
/// relative to the tree root; `*` does not cross `/`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Return {
    Pattern(String),
    WithKind {
        pattern: String,
        #[serde(default)]
        kind: Kind,
    },
}

impl Return {
    pub fn pattern(&self) -> &str {
        match self {
            Return::Pattern(p) | Return::WithKind { pattern: p, .. } => p,
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Return::Pattern(_) => Kind::Any,
            Return::WithKind { kind, .. } => *kind,
        }
    }
}

/// When a preset's variable is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    /// Only in one-shot mode; persistent mode keeps the processes it would stop.
    OneShot,
}

/// A variable a preset sets for the build. `{scratch}`, `{mount}` and `{local}` in the value
/// stand for the scratch root, the tree's mount path on the host and the local tree root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Var {
    pub name: String,
    pub value: String,
    pub when: When,
}

/// A copy between the scratch root and the local tree. For fetch, `from` is relative to the
/// scratch root (a glob) and `to` to the tree root; for push the other way round. A `to` that is
/// empty or ends in `/` is a directory, and each file keeps its name.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub from: String,
    #[serde(default)]
    pub to: String,
}

/// A preset's defaults; every field can be replaced in `.rbuild.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Commands the preset expects on the host, named before the build when missing (T1).
    pub tools: Vec<String>,
    pub scratch: Vec<Scratch>,
    /// What comes back from scratch directories. Outside them, everything the build writes does.
    pub returns: Vec<Return>,
    /// Globs that stay on the host although a return rule matches.
    pub keep: Vec<String>,
    pub fetch: Vec<Transfer>,
    /// The host user's caches the tool uses; not tree content.
    pub host_caches: Vec<String>,
    pub vars: Vec<Var>,
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn in_tree(v: &[&str]) -> Vec<Scratch> {
    v.iter().map(|x| Scratch::InTree(x.to_string())).collect()
}

fn each(marker: &str, dir: &str) -> Scratch {
    Scratch::InEachDirWith {
        marker: marker.into(),
        dir: dir.into(),
    }
}

fn out_of_tree(dir: &str, var: &str) -> Scratch {
    Scratch::OutOfTree {
        dir: dir.into(),
        var: var.into(),
    }
}

fn ret(pattern: &str, kind: Kind) -> Return {
    Return::WithKind {
        pattern: pattern.into(),
        kind,
    }
}

fn var(name: &str, value: &str, when: When) -> Var {
    Var {
        name: name.into(),
        value: value.into(),
        when,
    }
}

/// Cargo's own directories inside `target/<profile>/`; they stay on the host.
const CARGO_INTERNAL: &str = "{deps,build,incremental,.fingerprint,examples}";

impl Preset {
    pub const ALL: [Preset; 17] = [
        Preset::Cargo,
        Preset::Go,
        Preset::Make,
        Preset::CMake,
        Preset::Maven,
        Preset::Gradle,
        Preset::Node,
        Preset::Bun,
        Preset::DotNet,
        Preset::Python,
        Preset::Meson,
        Preset::Zig,
        Preset::SwiftPm,
        Preset::Sbt,
        Preset::Mix,
        Preset::LinuxKernel,
        Preset::FreeBsdSrc,
    ];

    /// The name used in `.rbuild.toml` (`presets = [...]`, `[preset.<name>]`).
    pub fn name(self) -> &'static str {
        match self {
            Preset::Cargo => "cargo",
            Preset::Go => "go",
            Preset::Make => "make",
            Preset::CMake => "cmake",
            Preset::Maven => "maven",
            Preset::Gradle => "gradle",
            Preset::Node => "node",
            Preset::Bun => "bun",
            Preset::DotNet => "dotnet",
            Preset::Python => "python",
            Preset::Meson => "meson",
            Preset::Zig => "zig",
            Preset::SwiftPm => "swiftpm",
            Preset::Sbt => "sbt",
            Preset::Mix => "mix",
            Preset::LinuxKernel => "linux",
            Preset::FreeBsdSrc => "freebsd",
        }
    }

    pub fn from_name(name: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.name() == name)
    }

    /// Whether the preset's files are in `root`. Bun's lock file takes `package.json` from
    /// the npm preset; see [`detect`].
    pub fn detected_in(self, root: &Path) -> bool {
        let file = |n: &str| root.join(n).is_file();
        let any = |names: &[&str]| names.iter().any(|n| file(n));
        match self {
            Preset::Cargo => file("Cargo.toml"),
            Preset::Go => file("go.mod"),
            // GNU make reads all three; on a case-insensitive volume they are one name.
            Preset::Make => any(&["Makefile", "makefile", "GNUmakefile"]),
            Preset::CMake => file("CMakeLists.txt"),
            Preset::Maven => file("pom.xml"),
            Preset::Gradle => any(&["build.gradle", "build.gradle.kts"]),
            Preset::Node => file("package.json") && !Preset::Bun.detected_in(root),
            Preset::Bun => any(&["bun.lock", "bun.lockb"]),
            Preset::DotNet => {
                file("global.json") || has_extension(root, &["sln", "slnx", "csproj", "fsproj"])
            }
            Preset::Python => any(&["pyproject.toml", "setup.py"]),
            Preset::Meson => file("meson.build"),
            Preset::Zig => file("build.zig"),
            Preset::SwiftPm => file("Package.swift"),
            Preset::Sbt => file("build.sbt"),
            Preset::Mix => any(&["mix.exs", "rebar.config"]),
            Preset::LinuxKernel => file("Kbuild") && file("MAINTAINERS"),
            Preset::FreeBsdSrc => file("Makefile.inc1") && root.join("sys/conf").is_dir(),
        }
    }

    pub fn rules(self) -> Rules {
        use Kind::*;
        let mut r = Rules::default();
        match self {
            Preset::Cargo => {
                r.tools = s(&["cargo"]);
                r.scratch = in_tree(&["target"]);
                r.returns = vec![ret("target/*/*", Artifact), ret("target/*/*/*", Artifact)];
                r.keep = vec![
                    format!("target/*/{CARGO_INTERNAL}/**"),
                    format!("target/*/*/{CARGO_INTERNAL}/**"),
                ];
                r.host_caches = s(&["~/.cargo"]);
            }
            Preset::Go => {
                r.tools = s(&["go"]);
                r.host_caches = s(&["~/.cache/go-build", "~/go/pkg/mod"]);
            }
            Preset::Make => r.tools = s(&["make"]),
            Preset::CMake => {
                r.tools = s(&["cmake"]);
                r.scratch = in_tree(&["build", "cmake-build-*"]);
                r.returns = vec![
                    ret("build/**", Artifact),
                    ret("cmake-build-*/**", Artifact),
                    ret("build/compile_commands.json", Any),
                    ret("cmake-build-*/compile_commands.json", Any),
                ];
                r.keep = s(&["**/CMakeFiles/**"]);
            }
            Preset::Maven => {
                r.tools = s(&["mvn", "java"]);
                r.scratch = vec![each("pom.xml", "target")];
                r.returns = vec![
                    ret("**/target/*.jar", Any),
                    ret("**/target/*.war", Any),
                    ret("**/target/*.ear", Any),
                ];
                r.host_caches = s(&["~/.m2"]);
            }
            Preset::Gradle => {
                r.tools = s(&["java"]);
                r.scratch = vec![
                    Scratch::InTree(".gradle".into()),
                    each("build.gradle{,.kts}", "build"),
                ];
                r.returns = vec![
                    ret("**/build/libs/**", Any),
                    ret("**/build/distributions/**", Any),
                ];
                r.host_caches = s(&["~/.gradle"]);
            }
            Preset::Node => {
                r.tools = s(&["node"]);
                r.scratch = vec![each("package.json", "node_modules")];
                r.host_caches = s(&["~/.npm", "~/.cache/yarn", "~/.local/share/pnpm"]);
            }
            Preset::Bun => {
                r.tools = s(&["bun"]);
                r.scratch = vec![each("package.json", "node_modules")];
                r.host_caches = s(&["~/.bun/install/cache"]);
            }
            Preset::DotNet => {
                r.tools = s(&["dotnet"]);
                r.scratch = vec![each("*.{csproj,fsproj,vbproj}", "obj")];
                r.host_caches = s(&["~/.nuget/packages"]);
                r.vars = vec![
                    var("MSBUILDDISABLENODEREUSE", "1", When::OneShot),
                    var("UseSharedCompilation", "false", When::OneShot),
                    var("PathMap", "{mount}={local}", When::Always),
                ];
            }
            Preset::Python => {
                r.tools = s(&["python3"]);
                r.scratch = in_tree(&[".venv", "build", ".tox", ".nox"]);
                r.scratch
                    .push(out_of_tree("pycache", "PYTHONPYCACHEPREFIX"));
                r.host_caches = s(&["~/.cache/uv", "~/.cache/pip"]);
            }
            Preset::Meson => {
                r.tools = s(&["meson", "ninja"]);
                r.scratch = in_tree(&["build", "builddir", "subprojects/packagecache"]);
                r.returns = vec![
                    ret("build/**", Artifact),
                    ret("builddir/**", Artifact),
                    ret("build/compile_commands.json", Any),
                    ret("builddir/compile_commands.json", Any),
                ];
                r.keep = s(&["**/meson-private/**", "**/meson-logs/**", "**/*.p/**"]);
            }
            Preset::Zig => {
                r.tools = s(&["zig"]);
                r.scratch = in_tree(&[".zig-cache"]);
                r.host_caches = s(&["~/.cache/zig"]);
            }
            Preset::SwiftPm => {
                r.tools = s(&["swift"]);
                r.scratch = in_tree(&[".build"]);
                r.returns = vec![
                    ret(".build/release/*", Executable),
                    ret(".build/debug/*", Executable),
                ];
                r.host_caches = s(&["~/.cache/org.swift.swiftpm"]);
            }
            Preset::Sbt => {
                r.tools = s(&["sbt"]);
                r.scratch = vec![
                    each("build.sbt", "target"),
                    each("build.sbt", "project/target"),
                ];
                r.returns = vec![ret("**/target/scala-*/*.jar", Any)];
                r.host_caches = s(&["~/.ivy2", "~/.cache/coursier", "~/.sbt"]);
            }
            Preset::Mix => {
                r.tools = s(&["erl"]);
                r.scratch = in_tree(&["_build", "deps"]);
                r.returns = vec![ret("_build/*/rel/**", Any)];
                r.host_caches = s(&["~/.hex", "~/.mix", "~/.cache/rebar3"]);
            }
            Preset::LinuxKernel => {
                r.tools = s(&["make"]);
                r.scratch = vec![out_of_tree("linux", "KBUILD_OUTPUT")];
                r.fetch = vec![Transfer {
                    from: "linux/arch/*/boot/*Image".into(),
                    to: "".into(),
                }];
            }
            Preset::FreeBsdSrc => {
                r.scratch = vec![out_of_tree("obj", "MAKEOBJDIRPREFIX")];
            }
        }
        r
    }
}

fn has_extension(root: &Path, exts: &[&str]) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else {
        return false;
    };
    entries.flatten().any(|e| {
        let p = e.path();
        p.is_file()
            && p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| exts.contains(&x))
    })
}

/// The presets whose files are in `root`, in [`Preset::ALL`] order. Several can apply; their
/// rules add up.
pub fn detect(root: &Path) -> Vec<Preset> {
    Preset::ALL
        .into_iter()
        .filter(|p| p.detected_in(root))
        .collect()
}
