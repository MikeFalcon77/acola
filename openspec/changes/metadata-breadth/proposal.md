# Proposal: Metadata breadth

## Why

On a cold build over a WAN link, the build host learns the tree one directory at a time: every
directory a build opens costs a GETDIR round trip. Linux `defconfig` from a cold start spends
about 398 s in its config step, much of it waiting on listings (tests/bench/linux-wan.md). The
predictors of native-protocol D12 (sources 1–4) need a trace or a first use to act, so a first
build gets little from them. Listings are small (D2: about 1 MB compressed per 100k entries,
est.): the client can send them all, ahead of the build, at a cost a WAN link carries easily.

## What Changes

- From RUN, background threads on the client walk the tree breadth-first and push every listing
  not yet sent, in C3 after the other C3 items: the working directory's subtree first, then the
  rest from the root, `.git` internals last. It never pushes content.
- The walk follows the build: a directory the build asks for counts as sent, and its
  subdirectories go to the front.
- The walk gives way to the build: it pauses while requests wait for the client's I/O threads,
  and waits while pushes already queued fill the link.
- The agent keeps the pages of one listing at one version, so a push and an answer of the same
  directory that cross a local change do not mix.
- Settings: `breadth = false` turns it off, in `.acola` for a tree or in a host's entry of
  `~/.config/acola/config.toml` for that host; `breadth_threads` per host sets its threads (0 to
  4, 1 by default). No environment variable.
- `--stats` reports what was pushed and what the agent received before the build asked.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `predictive-push` (native-protocol): adds the breadth walk and its settings.

## Impact

- Code: `acola-local` (`breadth.rs`, the Pool's waiting count), `acola` (session wiring, settings,
  `--stats`), `acola-remote` (versions per listing, counters), `acola-link` and `acola-tools`
  (the two settings).
- Protocol: none. Pushed listings are DIR messages with no request id, as D12 already allows.
- native-protocol D12 source 5 is this change; native-protocol task 7.8 is this change's tasks.
- Order: needs native-protocol's M1 only (execution plan step S7, "7.8 only S5").
