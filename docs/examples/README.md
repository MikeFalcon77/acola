# Examples

One small project per tool preset (openspec change tool-integration, design.md T3 and T8, task
1.1). Each directory is its own tree root and holds:

- `command`: the one command that builds it, run in that directory.
- `expected-artifacts`: what the build leaves in the local tree, one glob per line, relative to the
  directory. Every line matches at least one file, and every file the build adds matches a line.

| Example | Preset | Command |
|---|---|---|
| `cargo/` | Cargo (a workspace: binary and library) | `cargo build --release` |
| `go/` | Go | `go build` |
| `make/` | Make (C) | `make` |
| `cmake/` | CMake (C, static library) | `cmake -B build -DCMAKE_BUILD_TYPE=Release && cmake --build build` |
| `maven/` | Maven | `mvn -q package` |
| `gradle/` | Gradle (application plugin) | `gradle build` |
| `npm/` | npm | `npm ci && npm run build` |
| `bun/` | Bun | `bun build --compile index.ts --outfile hello` |
| `dotnet/` | .NET (a C# solution: console app and library, net10.0) | `dotnet build -c Release` |
| `python/` | Python and Cargo (a Rust extension through maturin and PyO3) | `uv build --wheel` |

The Rust examples declare their own `[workspace]`, so they are not members of acola's workspace.
None has been built on a build host yet (task 1.1). `sshfs/examples/` belongs to the prototype.
