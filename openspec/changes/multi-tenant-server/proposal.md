# Proposal: multi-tenant server

## Why

In one-shot and persistent modes, rbuild runs under each user's own account on the build host. A
team that shares build hosts then needs an account per user on every host, gets no limits between
users and no queue when a host is full, and cannot see the load. A server mode serves many clients
from one long-running process, isolates them from each other, shares the host fairly, and exports
metrics.

## What Changes

- `rbuild-server`: a long-running server on a build host, under its own unprivileged account; on
  Linux a systemd service with a delegated cgroup subtree. It does not assume Linux: FreeBSD and
  macOS get their own isolation backends later. It serves one-shot and persistent sessions of
  several tenants at once.
- Isolation: each tenant gets its own host uids (on Linux a subordinate range mapped with
  `newuidmap`, elsewhere a uid per tenant made by a small root helper), its own limits (cgroup,
  `rctl`), and its own directories and sockets. Nothing is shared across
  tenants.
- Limits per tenant (running builds, memory, CPU weight, processes, RAM store, scratch space), a
  queue when the server is full, tenants served in turn, and drain for maintenance.
- Access: an ssh bridge (tenants' own accounts, or the service account with a forced command per
  key), ssh forwarding of the server's Unix socket (own accounts), or direct TLS with tenant keys.
- Tenants are added by public key: `rbuild --key-gen` on the client, `rbuild-server tenant add` on
  the server. sshd learns the keys through `AuthorizedKeysCommand`.
- Observability: Prometheus `/metrics`, `/healthz` and `/readyz`, on localhost by default.
- `rbuild-server check` lists missing prerequisites and the commands that add them. rbuild
  installs nothing.

## Capabilities

### New Capabilities

- `build-server`: the server process, tenant isolation, limits, queueing, cleanup and drain.
- `server-access`: access methods, tenant identity, tenant keys and revocation.
- `server-metrics`: the metrics and health endpoints and the metric set.

### Modified Capabilities

None.

## Impact

- Code: the `rbuild-server` binary, sharing the session code of persistent mode; `rbuild --key-gen`
  in the client.
- Build host (Linux first; FreeBSD and macOS later): a service account with subordinate id ranges, a systemd unit with `Delegate=yes`,
  `/var/lib/rbuild/`, and for the service-account access, an `sshd_config` block. Root is needed
  once, to set these up.
- Clients: a server is configured like any host; nothing changes for one-shot or persistent mode.
