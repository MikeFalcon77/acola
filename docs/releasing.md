# Releasing

A tag `v<version>` matching `[workspace.package] version` in `Cargo.toml` runs
`.github/workflows/release.yml`: the unit tests, the Linux and macOS packages, a draft GitHub
release with `SHA256SUMS` (a prerelease for `X.Y.Z-rcN`), then the crates.io publish once that is
switched on. A version bump changes `[workspace.package] version` and the `=<version>` of every
internal dependency in `[workspace.dependencies]`; `scripts/version.sh` fails when they differ.

Publish the draft GitHub release before announcing the crates: a client installed from
crates.io downloads its Linux agent from the release of its own version, and a draft serves no
files.

## crates.io: first publish, by hand

crates.io sets up trusted publishing only for a crate that exists, so the first version of each
crate is published from the maintainer's machine. Once:

1. Sign in at <https://crates.io> with GitHub, verify the account's e-mail address, and create
   an API token (Account Settings → API Tokens) with the `publish-new` and `publish-update`
   scopes and a short expiry.
2. `cargo login` and paste the token.
3. From a clean checkout of the release tag: `cargo publish --workspace --dry-run`, then
   `cargo publish --workspace`. Cargo publishes the crates in dependency order (`acola-proto`,
   `acola-link`, `acola-local`, `acola-tools`, `acola-remote`, `acola`, `cargo-acola`) and waits
   for each to be in the index. If it stops partway, rerun it with `--exclude` for the crates
   already published.
4. For each of the seven crates, on crates.io: Settings → Trusted Publishing → Add, with
   publisher GitHub, owner `soylent-io`, repository `acola`, workflow `release.yml`, no
   environment.
5. Add a second owner to each crate, so that losing one account does not orphan them:
   `cargo owner --add <github-user> <crate>` for a person, or `github:soylent-io:<team>` for a
   team (the team's organisation must grant crates.io access).
6. Revoke the API token (`cargo logout`, and delete it on crates.io).
7. In the repository's Settings → Secrets and variables → Actions → Variables, set
   `CRATES_IO_PUBLISH` to `true`. From the next tag on, the release workflow's `crates-io` job
   publishes with a short-lived token from trusted publishing.

A version on crates.io can be yanked (`cargo yank --version <version> <crate>`) but never
replaced: a broken release needs a new version.
