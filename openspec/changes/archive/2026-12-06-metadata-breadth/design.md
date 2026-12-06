# Design: Metadata breadth

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.

## Context

native-protocol D12 pushes data ahead of the build from five sources; this change is source 5.
Pushes are DIR messages with no request id (D12), sent in class C3 behind the client's demand
answers (C1). The client's I/O threads answer GETDIR and LOOKUP from a pool; the agent builds
listings from DIR pages (D5).

**Goals:** a cold build asks for almost no listings; the walk never slows the build's own
requests.

**Non-Goals:** pushing content; listing the tree before the build starts (predictive-push
forbids prepopulating); following local changes during the walk (the watcher, task 6.3, does).

## Decisions

### B1. Order

- Four queues, taken in order: the front (directories the build has reached), the working
  directory's subtree, the rest of the tree from the root, and `.git` internals.
- Each directory carries its class (workdir, rest, git) from its parent, so a subtree keeps its
  place.
- A listing is pushed only after its parent's, which the agent needs to place it. Pushes keep
  their order in C3; an answer in C1 always leaves first, so an answered child never overtakes
  its parent.
- Rejected: depth-first. A build reaches the top levels first; breadth-first matches it and
  keeps the parent rule cheap.

### B2. Following the build

- The client's transport is wrapped by a tap that sees every DIR and ENTRY sent, pushed or
  answered.
- A listing sent counts as done, whatever sent it: none is sent twice by the walk.
- An answered GETDIR, or a LOOKUP that finds a directory, puts that directory's subdirectories at
  the front of the walk: the build is there now.
- A pushed listing queues its subdirectories at the back of their class.

### B3. Giving way

- Pause: while any request waits for the client's I/O threads, the walk stops (checked every
  5 ms). The build's misses are never queued behind the walk's disk reads.
- Room: before each push, the walk waits until C3 holds less than 256 KiB, so the link's queue
  stays short and a later C3 item of another source is not stuck behind thousands of listings.
- End: when every listing is sent, after 1M entries, or when the run ends.
- Threads: 1 by default, up to 4; more threads list the disk in parallel on a fast client.
- Skipped: the output directories the agent mounts (from the tree's `.acola`, read on the client)
  and temporary files.

### B4. One version per listing

- Every DIR page carries the listing's version. The agent keeps one version per listing.
- A pushed page of another version than an incomplete listing's pages is dropped; the listing is
  then completed by the build's GETDIR or a later push.
- An answered page of another version resets the listing, and the names of the dropped pages go
  with it: the answer's version wins.
- Until the watcher (task 6.3), a pushed listing is the tree as of its push, as an answered one is
  as of its answer.

### B5. Settings

- `breadth = false` in `.acola` turns the walk off for a tree: a project that knows the walk
  does not pay off says so once, for everyone.
- `breadth = false` in a host's entry of `~/.config/acola/config.toml` turns it off for that
  host: a client or link where the walk does not pay off, for every tree.
- `breadth_threads = N` in a host's entry: 0 to 4, 0 turning it off, 1 by default. Threads depend
  on the client and the link, not the project.
- Off wins: either `breadth = false` turns the walk off, whatever the other file says. A
  `breadth_threads` above 4 fails before acola connects, naming the key, even when the walk is
  off.
- No environment variable: settings are read back from files and a bug report can name them.
- An `.acola` the client cannot read leaves the defaults on the client; the agent reports the
  error, as for output directories.

### B6. Statistics

- `--stats`: `push: N listings, N entries, N pauses; agent: N pages received, N listings whole
  before asked`, or `push: off`.
- The agent counts pushed pages apart from answered ones, and listings complete before the build
  asked for them.

## Risks / Trade-offs

- [A huge tree floods the link] → the 1M-entry cap, the 256 KiB room and C3 behind C1.
- [The walk's disk reads compete with the build's misses] → the pause; one thread by default.
- [A listing pushed and then changed locally] → as stale as an answered one until the watcher
  (task 6.3); B4 keeps pages of one version together.
- [An agent older than the client refuses `breadth` in `.acola`] → client and agent are installed
  together; only a hand-installed agent shows it.

## Verification

- [v] Order, the bump, the pause, the cap, each listing once and after its parent's with
  4 threads: unit tests with a fake tree and transport (2026-12-06).
- [v] A push racing a GETDIR, a listing pushed ahead, pages of another version: agent unit tests
  (2026-12-06).
- [v] On a cold Linux `defconfig` over a WAN link, directory requests fall from 2062 to 0, and
  the config step from 440 s to 209 s; `allmodconfig`'s config step takes 212 s, against 402 s
  before (task 2.1, 2026-12-06, tests/bench/linux-wan.md).
