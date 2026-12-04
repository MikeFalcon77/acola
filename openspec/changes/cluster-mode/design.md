# Design: cluster mode

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

This change follows multi-tenant-server: every server in a fleet runs `rbuild-server`. Clients
(rbuild or the persistent-mode daemon) reach servers as in that change. What is missing is a place
that knows the fleet: which servers exist, which keys they have, how loaded they are, and which
one holds a tree's warm session.

## Goals / Non-Goals

Goals: pick a server per session by constraints, affinity and load; register servers securely, by
key; keep building when the coordinator is down; keep the coordinator off the data path.

Non-goals: splitting one build across servers; scheduling jobs other than rbuild sessions; a
standby coordinator (a later change).

## Decisions

### D1. Roles

- Coordinator: `rbuild-coordinator`, one per fleet. It holds the registry (servers, keys, labels),
  the tenant list, live load, and an audit log.
- Servers: `rbuild-server` instances joined to the coordinator.
- Clients: rbuild or the daemon, with `host = "@fleet"` (or `@fleet/<pool>`), and the coordinator's
  address and public key in their configuration.

### D2. Keys and registration

- Every component makes its own Ed25519 key, and only public keys are exchanged:
  `rbuild-coordinator init` and `rbuild-server init` make and print theirs; clients use
  `rbuild --key-gen` (multi-tenant-server D4).
- An operator adds a server by key: `rbuild-coordinator server add NAME --key PUBKEY
  [--label k=v]…`.
- The server joins with the coordinator's key: `rbuild-server join ADDRESS --coordinator-key
  PUBKEY`. Both sides present self-signed certificates in TLS 1.3, and each checks the other's key
  against the one it was given. There is no CA and no shared secret.
- A key the coordinator does not know is refused during the handshake and counted. Nothing is
  stored for it: no pending list that strangers could fill.
- Rotation: the server makes a second key, the operator adds it, the server switches to it, and
  the operator removes the old one.
- Removal: `rbuild-coordinator server remove NAME` closes the server's connection at once. The
  server is no longer picked, and no ticket names it any more.
- Tenants are managed on the coordinator (`rbuild-coordinator tenant add NAME --key …
  --ssh-key …`), which pushes the list to every server. Servers use it for TLS checks and for
  `AuthorizedKeysCommand` (multi-tenant-server D4), so a tenant added once can use every server.
- The audit log records each addition, removal and rotation, with the time and the operator's
  uid.

### D3. Heartbeats

- Servers dial the coordinator and keep the connection, so servers behind NAT or firewalls that
  allow outbound connections can join.
- Every 5 seconds a server reports: running and queued builds, free slots, CPU and memory
  pressure, drain state, version, labels, the affinity ids of its warm sessions and caches, and
  its clock. The coordinator answers with tenant list changes.
- After 3 missed heartbeats a server is unhealthy and not picked; when it reports again, it is
  healthy.
- Registrations, tenants and the audit log are stored on disk; load lives in memory and comes back
  from heartbeats after a restart.

### D4. Selection

- A client sends its tenant (authenticated by its key), constraints (system and architecture, default
  `linux` and the client's last host's architecture; labels such as `pool=ci`), the tree's affinity id and its site.
- Affinity id: HMAC-SHA256 of the tree id (native-protocol HELLO) under a secret that only the
  client holds. The coordinator never sees paths or names, and the server reports the ids it got
  from clients.
- Steps:
  1. Filter: healthy, not draining, the tenant allowed, the constraints met. No server left: an
     error that names the constraints.
  2. Affinity: a server with a warm session for the affinity id wins if it has a free slot, or at
     most `affinity_queue` builds queued (default 1). A server with the tree's metadata cache comes
     next.
  3. Load: most free slots, then the shortest queue, then the client's site, then the lowest round
     trip the client reported for that server before.
  4. Reservation: the chosen server's slot counts as taken until the server reports the session or
     the ticket expires, so concurrent requests spread over the fleet.
- `rbuild --fleet-explain` prints the candidates and why one won.
- A persistent session stays on its server. The daemon asks the coordinator again only when that
  server is gone, draining, or removed.

### D5. Tickets

- A selection reply holds: the server's name, its address per access method, its TLS key and ssh
  host keys, and a ticket.
- A ticket holds the tenant, the server, the client key's fingerprint, the issue and expiry times
  (60 s, est.) and a nonce, signed with the coordinator's key.
- The server checks the signature against the coordinator's key, its own name, the expiry (with 30
  s of clock skew allowed), that it has not seen the nonce (nonces are kept until they expire), and
  for TLS that the client key matches. Over ssh the ticket travels in HELLO.
- With `require_ticket` (default on in a fleet) a server refuses sessions without a ticket, so
  every admission passes the coordinator's selection and reservation.
- The coordinator measures each server's clock offset from heartbeats and reports offsets over 5 s
  in its metrics.

### D6. Reaching the coordinator and the server

- Clients reach the coordinator over TLS 1.3 with its pinned key and their tenant key, or over ssh
  forwarding of its Unix socket where only ssh is allowed. A selection is one round trip; the
  daemon keeps the connection open.
- The client then connects to the server as in multi-tenant-server. For ssh, the server's host
  keys come from the coordinator through ssh's `KnownHostsCommand` (OpenSSH 8.5 and later; Apple's
  ssh is 10.5 [v] `ssh -V` on the development Mac), in addition to the user's own known hosts. It
  replaces a `KnownHostsCommand` of the user's own for these connections only.
- For TLS, the client checks the server's key against the one in the selection reply.

### D7. When the coordinator is down

- Running builds and sessions do not depend on it.
- Clients keep the last fleet list, signed by the coordinator and valid for 1 hour (est.). When the
  coordinator does not answer within 2 s, the client picks from that list with its own affinity
  and the last known load, and prints one line saying so.
- A server that has lost the coordinator for more than 15 s admits tenants from its last tenant
  list without tickets, and shows that in its metrics. When the coordinator is back, tickets are
  required again.
- Hosts listed directly in the client's configuration are the last fallback.

### D8. Metrics and health

- `/metrics`, `/healthz` and `/readyz` as for servers (multi-tenant-server D7). `/readyz` fails
  while the registry cannot be written.

| Metric | Type | Labels |
|---|---|---|
| `rbuild_coordinator_servers` | gauge | state (healthy, unhealthy, draining) |
| `rbuild_coordinator_server_free_slots` | gauge | server |
| `rbuild_coordinator_server_queued_builds` | gauge | server |
| `rbuild_coordinator_server_clock_offset_seconds` | gauge | server |
| `rbuild_coordinator_heartbeat_age_seconds` | gauge | server |
| `rbuild_coordinator_selections_total` | counter | result (ok, no_match, no_capacity) |
| `rbuild_coordinator_selection_duration_seconds` | histogram | |
| `rbuild_coordinator_affinity_total` | counter | outcome (warm, cache, none) |
| `rbuild_coordinator_tickets_issued_total` | counter | |
| `rbuild_coordinator_tickets_refused_total` | counter | reason, as reported by servers |
| `rbuild_coordinator_registry_changes_total` | counter | action (add, remove, rotate) |
| `rbuild_coordinator_auth_failures_total` | counter | peer (server, client) |
| `rbuild_build_info` | gauge | version, protocol |

- `server` labels grow with the fleet, which the operator sets (project-requirements, "Bounded
  series").
- Servers add `rbuild_server_coordinator_connected` and `rbuild_server_tickets_refused_total{reason}`.

### D9. Security

- The coordinator holds public keys, the tenant list and its own private key. It never sees tree
  data, paths or commands.
- A compromised coordinator could register a rogue server and send clients to it. So its key and
  host need a CA's care, every registration is in the audit log, and clients may pin the fleet
  with `fleet.servers`, a list of server keys they accept.
- Tickets are short-lived, single-use and bound to one server and one client key; a stolen ticket
  is worthless elsewhere and after a minute.
- Every connection is mutually authenticated against pinned keys: server and coordinator, client
  and coordinator, client and server.

## Risks / Trade-offs

- [The coordinator is a single point of failure] → D7: builds go on from cached lists and direct
  hosts; a standby coordinator is a later change.
- [Clock skew breaks tickets] → 30 s allowed; offsets in the metrics.
- [Affinity piles builds onto one server] → affinity yields once its queue exceeds
  `affinity_queue`.
- [A server admits without tickets during an outage] → only tenants of its last list, only after
  15 s without the coordinator, visible in the metrics.

## Migration Plan

1. Coordinator, registry, server join with heartbeats; tenants pushed to servers.
2. Selection with tickets; `@fleet` in the client.
3. Behaviour when the coordinator is down.
4. Metrics and audit log.
5. Gate (task 4.2).

## Open Questions

- Ticket lifetime and the fleet list's validity (tasks 2.2 and 3.1).
- A standby coordinator: shared storage, or registry replication?
- Which hosts form the test fleet besides builder (task 4.2)?
