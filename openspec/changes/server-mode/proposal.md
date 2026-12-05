# Proposal: server mode

## Why

Persistent mode gives one local daemon a long-lived session on a build host. A user with several
clients (a laptop and a desktop, CI runners, several worktrees) wants one long-running server on
the host that serves all of them at once, keeps them apart, shares the host's CPUs fairly between
them, and exports metrics. Serving several users is not a goal: each user runs a server of their
own under their own account.

## What Changes

- `acola-server`: a long-running server on a build host, under the user's own account, with no
  root; on Linux a systemd user service. It does not assume Linux: FreeBSD and macOS get their
  own isolation backends later. It serves one-shot and persistent sessions of several clients at
  once.
- Isolation between clients: each session runs in its own user, mount and PID namespaces and its
  own cgroup (Linux), sees only its own tree, output directories and processes, and is killed
  whole when it ends. One client's runaway build cannot starve or crash another's.
- Limits per client (running builds, memory, CPU weight, processes, RAM store,
  output-directory space), a queue when the server is full, clients served in turn, and drain for maintenance.
- Access: an ssh bridge, ssh forwarding of the server's Unix socket, or direct TLS. Each client
  has its own key; `acola --key-gen` on the client, `acola-server client add` on the server.
- Observability: Prometheus `/metrics`, `/healthz` and `/readyz`, on localhost by default.
- `acola-server check` lists missing prerequisites and the commands that add them. acola
  installs nothing.

## Capabilities

### New Capabilities

- `build-server`: the server process, client isolation, limits, queueing, cleanup and drain.
- `server-access`: access methods, client identity, client keys and revocation.
- `server-metrics`: the metrics and health endpoints and the metric set.

### Modified Capabilities

None.

## Impact

- Code: the `acola-server` binary, sharing the session code of persistent mode; `acola --key-gen`
  in the client.
- Build host (Linux first; FreeBSD and macOS later): a systemd user unit, lingering for the user,
  and `~/.acola/server/`. No root, unless the host restricts unprivileged user namespaces or
  does not delegate the cgroup controllers to users; `check` names the administrator's step then.
- Clients: a server is configured like any host; nothing changes for one-shot or persistent mode.
- Step S14 in `openspec/reference/project/execution-plan.md`.
