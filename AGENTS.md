# Agent rules

acola runs a build on a remote Unix host with FUSE against the source tree on the local machine, without copying the tree there. `sshfs/` is the working prototype (POSIX sh, `sftp-server` and `sshfs`), kept unchanged as the reference. `native/` is the Rust implementation: `crates/acola-proto` (wire format), `acola-link` (transports), `acola-local` (local side), `acola-remote` (agent), `acola` (binary), `scripts/` (Linux build), `tests/` (smoke suite). Specs and changes live in `openspec/` (OpenSpec; see `openspec/config.yaml`, and `openspec/reference/project/` for the requirements and the execution plan); plan new work as an OpenSpec change.

## Workflow per change

1. Implement.
2. In `native/`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` must pass; `openspec validate --all --strict` must pass; the smoke suite (`native/tests/smoke.sh`) runs after every task that changes behaviour.
3. Simplify the change's code (reuse, clarity, efficiency); re-run the tests.
4. Review the diff for bugs, fix every real finding, re-run the tests. Repeat until a review finds no new real findings, for at most 5 rounds; if real findings remain after round 5, ask the maintainer whether to run more rounds. A finding already examined and rejected as not real, with the reason recorded in the session report, does not count again.

## Public repository

- The repository is public. Never commit private names: hosts other than the alias `builder`, usernames, home paths, keys, company or customer names. A second host is called "the many-core test host".
- Push only at milestones, after checking the commits for private names.

## Git

- Never push or force-push without the maintainer's explicit approval for that push.
- A commit made with an AI tool ends with an `Assisted-by:` trailer naming it, e.g. `Assisted-by: Claude Opus 5.5`. `Co-Authored-By` is only for a human co-author.

## Build hosts

- Never install packages on build hosts and never use root there; ask the maintainer.
- Benchmark corpus runs (performance gates) wait for the maintainer's confirmation; the smoke suite does not.

## Testing

- Unit tests wherever possible: keep logic in pure functions or behind traits with fakes (clock, filesystem, transport, process launcher).
- Checks on a real host only for kernel or OS behaviour that can't be simulated, and always alongside a unit test where one is possible.
