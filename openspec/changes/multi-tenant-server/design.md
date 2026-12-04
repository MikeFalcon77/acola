# Design: multi-tenant server

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

This change follows persistent-mode and reuses its session code: a server hosts the same one-shot
and persistent sessions, under a service account instead of each user's own.

- [v] builder runs kernel 6.8 (native-protocol design.md Context), which has cgroup v2's
  `cgroup.kill` (5.14 and later) and FUSE in user namespaces (4.18 and later).
- [?] `newuidmap` and `newgidmap`, `/etc/subuid` and `/etc/subgid`, cgroup v2 with systemd
  delegation, and AppArmor's user-namespace restriction on builder: task 1.1.

## Goals / Non-Goals

Goals: many clients and tenants on one host; tenants isolated from each other; limits and a fair
queue; metrics; access over ssh as in the other modes, and direct TLS.

Non-goals: protection against kernel exploits (tenants that must not share a kernel get separate
hosts); accounting or billing; a web interface.

## Decisions

### D1. Process model

- `rbuild-server` runs under a dedicated account (`rbuild` by default). It refuses to run as root.
  On Linux it is a systemd service with `Delegate=yes`, so it owns a cgroup subtree; other hosts
  are in D9.
- Server-side commands live in their own binary, `rbuild-server` (`run`, `check`, `init`,
  `tenant`, `drain`, `bridge`, `authorized-keys`), so they never clash with build commands given to
  `rbuild`.
- The server process holds no tree data itself. Each session runs in a session holder that it
  starts, with persistent mode's code (persistent-mode D2), for one-shot and persistent sessions
  alike.

### D2. Tenant isolation

- Each tenant gets its own range of 65,536 host uids and gids, taken from the service account's
  subordinate ranges when the tenant is added and kept in the server's state.
- A session's user namespace maps namespace ids 0–65535 onto the tenant's range with `newuidmap`
  and `newgidmap`. Namespace root sets up the mount; the build runs as namespace uid 1000, so tools
  that refuse to run as root behave as for a user.
- Tenants' processes run as different host uids from each other and from the service account, so
  they cannot signal, trace or read each other's processes, files or sockets.
- Scratch directories, staging and caches live under `/var/lib/rbuild/tenants/<id>/`, owned by the
  tenant's ids. The server cleans them up from inside a namespace with the tenant's mapping.
- Sockets are path sockets in directories only the server and the tenant's ids can enter.
  native-protocol's lanes use abstract sockets, which every process in the network namespace can
  reach; in server mode they move to path sockets.

### D3. Resources and fairness

- cgroups: `rbuild.service/tenant-<id>/session-<n>/build-<m>/`. A tenant's cgroup has `cpu.weight`
  (equal by default), `memory.max` and `pids.max`; a build's has its own `memory.max` when
  configured. Builds cannot move themselves out: the cgroup files belong to the service account.
- When a build ends, the server writes `cgroup.kill` of its cgroup: every process ends, including
  double-forked ones. Processes kept by a persistent session live in the session's cgroup and end
  with it.
- Admission: `max_builds` for the server (default: number of CPUs, est.) and per tenant. A build
  over either limit waits. Tenants' queues are served in turn; within a tenant, in order of
  arrival. The client prints one line with its queue position, and `--stats` shows the wait.
- Space: limits per tenant for the RAM store and for scratch space. Over the scratch limit, the
  tenant's least recently used scratch directories are removed; they hold only rebuildable
  outputs. New builds wait while free disk space is under the threshold, and `/readyz` fails.

### D4. Access and tenant identity

| Access | Client side | Tenant identified by |
|---|---|---|
| ssh bridge, own account | `ssh HOST rbuild-server bridge`; the bridge connects to the server's socket | peer uid of the bridge (`SO_PEERCRED`), mapped to a tenant in the server's configuration |
| ssh bridge, service account | `ssh rbuild@HOST` with a key whose entry forces `rbuild-server bridge --tenant ID` | the forced command; only sshd's forced commands and the server run as the service account |
| ssh forwarding, own account | `ssh -L <local socket>:<server socket> HOST` | peer uid, as above |
| Direct TLS | TLS 1.3 to the server's port | the client key, which must be a registered tenant key |

- Keys for the service account come from `AuthorizedKeysCommand rbuild-server authorized-keys %u`,
  which prints `restrict,command="rbuild-server bridge --tenant ID"` entries from the tenant list.
  Adding a tenant needs no file edits on the host. Installing the `sshd_config` block is the
  administrator's one-time step.
- Service-account keys get no forwarding: `restrict` turns it off, and OpenSSH cannot limit
  which Unix sockets a key may forward to, so a tenant could otherwise reach the server's other
  sockets. Forwarding is for tenants with their own accounts.
- Tenant keys: `rbuild --key-gen` makes an Ed25519 key pair on the client
  (`~/.config/rbuild/key`, mode 0600) and prints the public key. The operator runs
  `rbuild-server tenant add NAME --key PUBKEY [--ssh-key SSHPUBKEY]`. Private keys never leave the
  client.
- The client authenticates the server by ssh's host key check, or for TLS by the server's key
  given to the client in its configuration (or by the coordinator in cluster mode).
- Revocation: `tenant disable` refuses new connections at once and ends running sessions within
  10 s; `tenant remove` also deletes the tenant's RAM store, scratch directories and caches. Its
  uid range stays reserved until no file owned by it remains.

### D5. Sessions

- One-shot and persistent sessions run as in persistent mode, under the tenant's ids and cgroup. A
  tenant's local daemon reaches the server by any access method of D4 (persistent-mode D6).
- `keep_processes`, idle limits and memory limits work as in persistent mode, capped by the
  tenant's limits.
- Scratch directories are kept per tenant and tree id.
- The RAM store and content ids are per tenant: no content is shared across tenants, so one tenant
  cannot learn through timing whether another holds a file (project-requirements, "Nothing shared
  across tenants").

### D6. Drain and upgrades

- `rbuild-server drain [--timeout 30m]`: no new builds, `/readyz` fails, running builds finish,
  persistent sessions end when idle. After the timeout, remaining builds end, and their clients
  exit with 255 and a message naming the drain.
- Upgrade: drain, replace the binary, restart. Clients negotiate the protocol version as usual.

### D7. Metrics

- `/metrics`, `/healthz` and `/readyz` on `metrics.listen` (127.0.0.1 by default). For a remote
  Prometheus: an agent on the host scraping localhost (Prometheus in agent mode, Grafana Alloy),
  ssh forwarding, or a listener on another address, which the server opens only with TLS and
  client certificate checks.
- `/healthz` succeeds while the event loop answers within 1 s. `/readyz` succeeds while the server
  is not draining, its cgroup subtree is writable, subordinate ids are left, and free disk space is
  above the threshold.
- Metrics; `tenant` labels can be turned off with `metrics.tenant_labels = false`:

| Metric | Type | Labels |
|---|---|---|
| `rbuild_server_builds_total` | counter | tenant, result (ok, failed, killed, refused) |
| `rbuild_server_builds_running` | gauge | tenant |
| `rbuild_server_builds_queued` | gauge | tenant |
| `rbuild_server_build_duration_seconds` | histogram | tenant |
| `rbuild_server_queue_wait_seconds` | histogram | tenant |
| `rbuild_server_sessions` | gauge | tenant, kind (one_shot, persistent) |
| `rbuild_server_tree_wait_seconds_total` | counter | tenant |
| `rbuild_server_link_bytes_total` | counter | tenant, direction, class |
| `rbuild_server_fuse_requests_total` | counter | op |
| `rbuild_server_cache_requests_total` | counter | kind (metadata, content), result (hit, miss) |
| `rbuild_server_ram_store_bytes` | gauge | tenant |
| `rbuild_server_scratch_bytes` | gauge | tenant |
| `rbuild_server_tenant_cpu_seconds_total` | counter | tenant |
| `rbuild_server_tenant_memory_bytes` | gauge | tenant |
| `rbuild_server_tenant_oom_kills_total` | counter | tenant |
| `rbuild_server_connections` | gauge | access (ssh_bridge, ssh_forward, tls) |
| `rbuild_server_auth_failures_total` | counter | access, reason |
| `rbuild_server_draining` | gauge | |
| `rbuild_build_info` | gauge | version, protocol |

- Plus the standard `process_*` metrics. Labels take values from fixed sets, tenant ids and the
  configuration only.

### D8. Setup

- `rbuild-server check` needs no root. It lists what is missing, each with the command an
  administrator runs: subordinate ids for the service account (`usermod --add-subuids` and
  `--add-subgids`), `newuidmap`, cgroup v2 and the systemd unit with `Delegate=yes`, FUSE, an
  AppArmor profile that allows `userns` where the kernel restricts it, the `sshd_config` block, and
  the directories.
- `rbuild-server init` writes the unit, the configuration and the server's key for the
  administrator to install. rbuild never installs packages.
- Without subordinate ids or `newuidmap` the Linux server does not start: there is no fallback
  that runs every tenant under one uid. On FreeBSD and macOS, `check` lists the tenant accounts and
  the helper instead (D9).

### D9. Host backends

The server does not assume Linux. Access, tenants, sessions, queues, metrics and drain are the same
code on every host; isolation, limits and cleanup sit behind a backend per host system, and the
specs state what each backend must guarantee.

| | Linux (first) | FreeBSD (later) | macOS (later) |
|---|---|---|---|
| Tenant's host ids | a subordinate uid range, mapped with `newuidmap`; no root after setup | one uid per tenant, made at `tenant add` by the helper | one local user per tenant, made by the helper |
| Separation | user, mount and PID namespaces | a jail per session, started by the helper | the tenant's uid, file modes, mounts without `allow_other` |
| Limits | cgroup v2: `cpu.weight`, `memory.max`, `pids.max` | `rctl` per jail | `RLIMIT_*` only: no memory or CPU share [?] |
| Ending every process | `cgroup.kill` | removing the jail | the helper kills every process of the tenant's uid |
| Usage per tenant (metrics) | cgroup files | `rctl -u` | `proc_pid_rusage`, summed per uid |
| Service | systemd unit, `Delegate=yes` | rc.d script | launchd daemon |

- Where uids cannot be mapped without root (FreeBSD, macOS), a small root helper,
  `rbuild-server-helper`, does three things only: make or remove a tenant's uid, start a session
  holder as that uid (in its jail on FreeBSD), and end a tenant's or a session's processes. It
  listens on a socket only the service account can open; the server itself stays unprivileged.
- macOS separates tenants less: no memory or CPU shares and one file-system view. `rbuild-server
  check` says so; a macOS server suits a team whose members trust each other's builds.
- Cluster servers report their system and architecture, and builds ask for them (cluster-mode D4).

## Risks / Trade-offs

- [A root helper on FreeBSD and macOS] → it takes three requests from the service account only, and
  checks every uid it is given against the tenant table.
- [Tenants share a kernel] → namespaces, uids and cgroups separate processes, files and resources,
  not against kernel exploits; tenants that must not share a kernel get separate hosts.
- [A tenant uses up memory or processes] → `memory.max` and `pids.max` per tenant; OOM kills stay
  inside the tenant's cgroup and show in the metrics.
- [Service-account keys could forward to other sockets] → no forwarding for them (D4).
- [Timing side channels through shared content] → nothing shared across tenants (D5).
- [Long queues hide behind short ones] → the queue wait is in the client's statistics and in the
  metrics; cluster mode spreads load across servers.

## Migration Plan

1. Server, `check` and `init`; tenants with their own accounts (peer uid); sessions under uid
   ranges and cgroups.
2. Service account with forced commands and `AuthorizedKeysCommand`; direct TLS.
3. Limits, queue and drain.
4. Metrics.
5. Gate (tasks 5.1 and 5.2) on builder, Linux.
6. Later environments: FreeBSD and macOS backends (D9), the load gate on a many-core host.

## Open Questions

- Service account or per-user accounts for the first team server?
- Default `max_builds` and per-tenant limits.
- The default port of the metrics listener.
