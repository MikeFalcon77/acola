# Proposal: rbuild native protocol

## Why

The sshfs prototype (`sshfs/`) builds remotely against the local tree, but every first access
costs round trips, and SFTP can only answer requests. On builder (121 ms round trip) a lookup
costs 133 ms, a missing name 133 ms every time, and open plus read of a small file about 220 ms.
A build that touches thousands of files spends most of its time waiting. With a protocol of our
own the local side can push what the build will need, the remote can answer most metadata
itself, and demand traffic never waits behind bulk.

## What Changes

- New Rust implementation in `native/`: a local tree server and a remote FUSE view that speak
  their own framed protocol over the ssh session or a direct socket, replacing `sftp-server` and
  `sshfs`.
- The protocol carries the command, the build's stdout and stderr as separate streams, and
  Ctrl-C, over every transport; output is complete before the exit code.
- Metadata moves as whole directory listings, so the remote answers lookups of missing names
  itself; small files move whole, so open plus read of one costs at most one round trip.
- No prepopulation: the build starts right after the handshake. Metadata and content are pushed
  incrementally while it runs, in predicted order: changed files first, then previous runs'
  access traces, references in the sources, and directory structure. Demand always preempts.
- Priority classes in both directions, pacing at the bandwidth-delay product, compression only
  where it shortens delivery (zstd on slow links, a Snappy-class codec on fast ones), ssh master
  reuse, and optional extra channels for bulk.
- ssh stays the first priority: the default transport, and the first four milestones make it
  fast. rbuild puts the cheapest cipher first instead of OpenSSH's fixed order, from measurements
  per ssh crypto library and CPU class: modern Apple Silicon and Intel machines, and older Intel
  machines like the development Mac.
- Direct transports without ssh: the build host runs rbuild's listener, and both ends check each
  other's keys, added once ("gen key, add by key"). TCP with TLS, and plain TCP in an explicit
  trusted mode. A LAN profile cuts per-message costs: no thread hand-offs on the reply path, larger
  transfer units, in-memory listings on the local side. QUIC for lossy WAN paths is designed but
  left to a follow-up change, if measurements show TCP stalling demand traffic.
- A persistent metadata cache on the build host per tree: listings and attributes, never
  content, encrypted with a key only the local side keeps. It is validated from the local change
  journal in the first flight, without an extra round trip: FSEvents on macOS, the USN journal on
  Windows, and a bulk check where there is none, as on Linux.
- Build outputs are staged on the build host, uploaded in the background, and applied
  atomically before rbuild exits with the build's exit code.
- A local platform layer keeps the local side the same code on macOS, Linux and Windows: file ids,
  bulk listings, opens that follow no links, change journals and live watching (the `notify` crate
  where it suffices). The Windows client itself is change `windows-client`.
- `sshfs/` stays unchanged as the reference and fallback until the native version passes its
  smoke suite and performance gates.

## Capabilities

### New Capabilities

- `remote-build`: running a command on a build host against the local tree: start, isolation,
  scratch directories, exit code, cleanup, statistics.
- `tree-transport`: the wire protocol and its transports: framing, negotiation, priority classes
  in both directions, pacing, compression, ssh and direct connections, extra channels.
- `remote-tree-view`: what the build sees: lookups, listings, reads, concurrency, consistency
  with local edits, no content at rest.
- `remote-metadata-cache`: tree metadata kept on the build host across sessions, and its
  validation.
- `predictive-push`: metadata and content pushed ahead of need, and its limits.
- `result-writeback`: build outputs written back to the local tree.

### Modified Capabilities

None: the project has no specs yet.

## Impact

- New code: `native/` (Cargo workspace, tests, benchmarks). `sshfs/` is untouched.
- Build host: Unix with FUSE: Linux with unprivileged user namespaces now, FreeBSD and macOS
  later through a remote platform layer. New files under `~/.rbuild/work/<tree id>/`: per-tree
  encrypted metadata caches and kept outputs, scratch directories, per-session staging. No root.
- Local machine: gates run now from the development Mac; modern Apple Silicon Macs and modern
  Intel machines repeat them later;
  older machines like the development Mac (2020 Intel MacBook) are supported and never slower than
  `sshfs/` (project-requirements); macOS and Linux in this change, Windows in `windows-client`,
  all through one platform layer. Linux has no persistent change journal, so its cache validation
  costs a bulk check. Traces of earlier runs are
  kept under the user's cache directory.
- ssh: rbuild keeps its own master socket, disables ssh compression and puts the fastest cipher
  first for its sessions; ciphers the user's ssh configuration excludes stay excluded.
- Network: direct transports need one inbound port and rbuild's listener (a systemd user unit) on
  the build host; builder accepts only ssh today, so there they stay off until a port is opened.
  Trusted mode sends the tree and outputs unencrypted, by explicit choice only.
