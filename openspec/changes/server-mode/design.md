# Design: server mode

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

This change follows persistent-mode and reuses its session code: a server hosts the same one-shot
and persistent sessions, for several clients of one user at once.

- [v] The Linux build hosts measured so far run kernels 6.8 and 5.14 (native-protocol design.md
  Context), which have cgroup v2's `cgroup.kill` (5.14 and later) and FUSE in user namespaces (4.18 and later).
- [?] Unprivileged user namespaces, the cgroup controllers systemd delegates to user services
  (`cpu`, `memory`, `pids`), lingering for the user, and AppArmor's user-namespace restriction on
  each Linux build host at hand: task 1.1.

## Goals / Non-Goals

Goals: many clients of one user on one host (machines, CI runners, worktrees); clients isolated
from each other; limits and a fair queue; metrics; access over ssh as in the other modes, and
direct TLS.

Non-goals: several users on one server (each user runs a server under their own account; an
administrator caps users with their systemd slices); protection against a hostile client of the
same user, or against kernel exploits; accounting or billing; a web interface.

## Decisions

### D1. Process model

- `acola-server` runs under the user's own account and refuses to run as root. On Linux it is a
  systemd user service with `Delegate=yes`, so it owns a cgroup subtree under the user's manager;
  with lingering on, it runs without a login session. Other hosts are in D7.
- Server-side commands live in their own binary, `acola-server` (`run`, `check`, `init`,
  `client`, `drain`, `bridge`), so they never clash with build commands given to `acola`.
- The server process holds no tree data itself. Each session runs in a session holder that it
  starts, with persistent mode's code (persistent-mode D2), for one-shot and persistent sessions
  alike. A crashed holder takes only its own session with it.

### D2. Client isolation

Clients share the user's uid, so isolation comes from namespaces, not from uids. It separates
clients against mistakes and runaway builds (a `make clean` in the wrong tree, a fork bomb, a
build that fills memory), not against a hostile client: a client the user does not trust gets a
server under another account or another host.

- Each session runs in its own user namespace (only the user's uid mapped, so no `newuidmap`), its
  own mount namespace and its own PID namespace. The build sees its tree, its scratch and kept
  outputs (native-protocol D24, D25), a private `/tmp`, and the environments store read-only;
  `~/.acola/` and the server's runtime directory are covered with empty mounts, so other
  clients' work directories and sockets are out of sight.
- In its PID namespace a build sees and can signal only its own processes; `/proc` is mounted for
  that namespace.
- Sessions keep the host's network, so builds can fetch dependencies. Lanes use path sockets in
  the session's runtime directory, not abstract sockets, which every process in the network
  namespace could reach (native-protocol uses abstract sockets in one-shot mode).
- Work directories are per client and tree id: `~/.acola/server/clients/<id>/work/<tree id>/`.
  The same tree built from two clients gets two work directories.
- No RAM store, metadata cache or content id is shared across clients, so a client's stale or
  damaged cache never reaches another (project-requirements, "Nothing shared across clients").

### D3. Resources and fairness

- cgroups: `acola-server.service/client-<id>/session-<n>/build-<m>/`. A client's cgroup has
  `cpu.weight` (equal by default), `memory.max` and `pids.max`; a build's has its own `memory.max`
  when configured. Builds cannot move themselves out: they cannot see the cgroup tree outside
  their own (cgroup namespace).
- When a build ends, the server writes `cgroup.kill` of its cgroup: every process ends, including
  double-forked ones. Processes kept by a persistent session live in the session's cgroup and end
  with it.
- Admission: `max_builds` for the server (default: number of CPUs, est.) and per client. A build
  over either limit waits. Clients' queues are served in turn; within a client, in order of
  arrival. The client prints one line with its queue position, and `--stats` shows the wait.
- Space: limits per client for the RAM store and for scratch space. Over the scratch limit, the
  client's least recently used scratch directories are removed; they hold only rebuildable
  outputs. New builds wait while free disk space is under the threshold, and `/readyz` fails.

### D4. Access and client identity

| Access | Client side | Client identified by |
|---|---|---|
| ssh bridge | `ssh HOST acola-server bridge`; the bridge connects to the server's socket | the client key, proved in the session handshake |
| ssh forwarding | `ssh -L <local socket>:<server socket> HOST` | the client key, as above |
| Direct TLS | TLS 1.3 to the server's port | the client key, which must be registered |

- Client keys: `acola --key-gen` makes an Ed25519 key pair on the client
  (`~/.config/acola/key`, mode 0600) and prints the public key. `acola-server client add NAME
  --key PUBKEY` registers it. Private keys never leave the client.
- Over ssh the user is already authenticated by sshd, so a client key the server has not seen is
  registered on first use, named after its fingerprint; `client.auto_add = false` turns this off.
  Over TLS only registered keys get in.
- The custom ssh and connect commands of native-protocol D26 reach a server as they reach a host.
- The client authenticates the server by ssh's host key check, or for TLS by the server's key
  given to the client in its configuration (or by the coordinator in cluster mode).
- Revocation: `client disable` refuses new connections at once and ends running sessions within
  10 s; `client remove` also deletes the client's RAM store, scratch and work directories.

### D5. Sessions

- One-shot and persistent sessions run as in persistent mode, in the client's namespaces and
  cgroup. A client's local daemon reaches the server by any access method of D4 (persistent-mode
  D6).
- `keep_processes`, idle limits and memory limits work as in persistent mode, capped by the
  client's limits.

### D6. Drain and upgrades

- `acola-server drain [--timeout 30m]`: no new builds, `/readyz` fails, running builds finish,
  persistent sessions end when idle. After the timeout, remaining builds end, and their clients
  exit with 255 and a message naming the drain.
- Upgrade: drain, replace the binary, restart. Clients negotiate the protocol version as usual.

### D7. Host backends

The server does not assume Linux. Access, clients, sessions, queues, metrics and drain are the
same code on every host; isolation, limits and cleanup sit behind a backend per host system, and
the specs state what each backend must guarantee. No backend needs root.

| | Linux (first) | FreeBSD (later) | macOS (later) |
|---|---|---|---|
| Separation | user, mount, PID and cgroup namespaces | per-session directories and FUSE mounts; no unprivileged namespaces [?] | per-session directories and mounts; no namespaces |
| Limits | cgroup v2: `cpu.weight`, `memory.max`, `pids.max` | `RLIMIT_*` (`rctl` needs root) | `RLIMIT_*` only |
| Ending every process | `cgroup.kill` | `procctl(PROC_REAP_KILL)`: the session holder is the reaper of its descendants | the holder's process group, then a sweep of its descendants |
| Usage per client (metrics) | cgroup files | `getrusage(RUSAGE_CHILDREN)` per holder | `proc_pid_rusage`, summed per holder |
| Service | systemd user unit, `Delegate=yes` | a user's rc script or `daemon(8)` | launchd agent |

- FreeBSD and macOS separate clients less: builds can see each other's processes and paths (they
  still cannot see trees, which are mounted per session). `acola-server check` says so.
- Cluster servers report their system and architecture, and builds ask for them (cluster-mode D4).

### D8. Metrics

- `/metrics`, `/healthz` and `/readyz` on `metrics.listen` (127.0.0.1 by default). For a remote
  Prometheus: an agent on the host scraping localhost (Prometheus in agent mode, Grafana Alloy),
  ssh forwarding, or a listener on another address, which the server opens only with TLS and
  client certificate checks.
- `/healthz` succeeds while the event loop answers within 1 s. `/readyz` succeeds while the server
  is not draining, its cgroup subtree is writable, and free disk space is above the threshold.
- Metrics; `client` labels can be turned off with `metrics.client_labels = false`:

| Metric | Type | Labels |
|---|---|---|
| `acola_server_builds_total` | counter | client, result (ok, failed, killed, refused) |
| `acola_server_builds_running` | gauge | client |
| `acola_server_builds_queued` | gauge | client |
| `acola_server_build_duration_seconds` | histogram | client |
| `acola_server_queue_wait_seconds` | histogram | client |
| `acola_server_sessions` | gauge | client, kind (one_shot, persistent) |
| `acola_server_tree_wait_seconds_total` | counter | client |
| `acola_server_link_bytes_total` | counter | client, direction, class |
| `acola_server_fuse_requests_total` | counter | op |
| `acola_server_cache_requests_total` | counter | kind (metadata, content), result (hit, miss) |
| `acola_server_ram_store_bytes` | gauge | client |
| `acola_server_scratch_bytes` | gauge | client |
| `acola_server_client_cpu_seconds_total` | counter | client |
| `acola_server_client_memory_bytes` | gauge | client |
| `acola_server_client_oom_kills_total` | counter | client |
| `acola_server_connections` | gauge | access (ssh_bridge, ssh_forward, tls) |
| `acola_server_auth_failures_total` | counter | access, reason |
| `acola_server_draining` | gauge | |
| `acola_build_info` | gauge | version, protocol |

- Plus the standard `process_*` metrics. Labels take values from fixed sets, client names and the
  configuration only.

### D9. Setup

- `acola-server check` lists what is missing, each with the command that adds it: lingering
  (`loginctl enable-linger`), the user unit, FUSE, and the steps only an administrator can take:
  delegating `cpu` to user services where systemd does not, and an AppArmor profile that allows
  `userns` where the kernel restricts it (Ubuntu 24.04).
- `acola-server init` writes the unit, the configuration and the server's key. acola never
  installs packages.
- Without cgroup delegation the Linux server still starts, with `RLIMIT_*` limits and a session
  holder as reaper (`PR_SET_CHILD_SUBREAPER`) instead; `check` and `/readyz` say limits are weak.

### D10. Scratch stores on a server

- Tool-integration T10 applies per client and tree work directory (D2); `tmpfs` counts against the
  client's memory limit (D3).
- fscrypt keys are per client: a client's keys are loaded only while that client has a session
  of the tree (T10), so a stolen disk, a snapshot or a backup shows ciphertext for every client
  without one at that moment. A dm-crypt volume under the work directories adds the host's key below them.
- `acola-server check` reports the stores the host offers with T10's probe.

## Risks / Trade-offs

- [Clients share a uid] → namespaces hide other clients' trees, work directories, sockets and
  processes; a hostile client is out of scope, and gets its own account or host.
- [A client uses up memory or processes] → `memory.max` and `pids.max` per client; OOM kills stay
  inside the client's cgroup and show in the metrics.
- [Weaker isolation on FreeBSD and macOS] → `check` says so; trees stay per session.
- [Long queues hide behind short ones] → the queue wait is in the client's statistics and in the
  metrics; cluster mode spreads load across servers.

## Migration Plan

1. Server, `check` and `init`; sessions in namespaces and cgroups.
2. Access: ssh bridge and forwarding, client keys, direct TLS.
3. Limits, queue and drain.
4. Metrics.
5. Gate (tasks 5.1 and 5.2) on a Linux build host.
6. Later environments: FreeBSD and macOS backends (D7), the load gate on a many-core host.

## Open Questions

- Default `max_builds` and per-client limits.
- The default port of the metrics listener.
