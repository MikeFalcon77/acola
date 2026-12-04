# Design: cluster mode

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

This change follows server-mode: every server in a fleet runs `acola-server`. Clients
(acola or the persistent-mode daemon) reach servers as in that change. What is missing is a place
that knows the fleet: which servers exist, which keys they have, how loaded they are, and which
one holds a tree's warm session.

## Goals / Non-Goals

Goals: pick a server per session by constraints, affinity and load; register servers securely, by
key; keep building when the coordinator is down; keep the coordinator off the data path.

Non-goals: splitting one build across servers; scheduling jobs other than acola sessions; a
standby coordinator (a later change).

## Decisions

### D1. Roles

- Coordinator: `acola-coordinator`, one per fleet. It holds the registry (servers, keys, labels),
  the client list, live load, and an audit log.
- Servers: `acola-server` instances joined to the coordinator.
- Clients: acola or the daemon, with `host = "@fleet"` (or `@fleet/<pool>`), and the coordinator's
  address and public key in their configuration.

### D2. Keys and registration

- Every component makes its own Ed25519 key, and only public keys are exchanged:
  `acola-coordinator init` and `acola-server init` make and print theirs; clients use
  `acola --key-gen` (server-mode D4).
- An operator adds a server by key: `acola-coordinator server add NAME --key PUBKEY
  [--label k=v]…`.
- The server joins with the coordinator's key: `acola-server join ADDRESS --coordinator-key
  PUBKEY`. Both sides present self-signed certificates in TLS 1.3, and each checks the other's key
  against the one it was given. There is no CA and no shared secret.
- A key the coordinator does not know is refused during the handshake and counted. Nothing is
  stored for it: no pending list that strangers could fill.
- Rotation: the server makes a second key, the operator adds it, the server switches to it, and
  the operator removes the old one.
- Removal: `acola-coordinator server remove NAME` closes the server's connection at once. The
  server is no longer picked, and no ticket names it any more.
- Clients are managed on the coordinator (`acola-coordinator client add NAME --key …`), which
  pushes the list to every server. Servers use it for TLS checks and to name ssh clients
  (server-mode D4), so a client added once can use every server.
- The audit log records each addition, removal and rotation, with the time and the operator's
  uid.

### D3. Heartbeats

- Servers dial the coordinator and keep the connection, so servers behind NAT or firewalls that
  allow outbound connections can join.
- Every 5 seconds a server reports: running and queued builds, free slots, its capacity (D10),
  CPU and memory pressure, drain state, version, labels, the affinity ids of its warm sessions and caches, and
  its clock. The coordinator answers with client list changes.
- After 3 missed heartbeats a server is unhealthy and not picked; when it reports again, it is
  healthy.
- Registrations, clients and the audit log are stored on disk; load lives in memory and comes back
  from heartbeats after a restart.

### D4. Selection

- A client sends its client (authenticated by its key), constraints (system and architecture, default
  `linux` and the client's last host's architecture; labels such as `pool=ci`), the tree's affinity id and its site.
- Affinity id: HMAC-SHA256 of the tree id (native-protocol HELLO) under a secret that only the
  client holds. The coordinator never sees paths or names, and the server reports the ids it got
  from clients.
- Steps:
  1. Filter: healthy, not draining, the client allowed, the constraints met. No server left: an
     error that names the constraints.
  2. Affinity: a server with a warm session for the affinity id wins if it has a free slot, or at
     most `affinity_queue` builds queued (default 1). A server with the tree's metadata cache comes
     next.
  3. Load: the most remaining capacity (D10) at or above the session's demand, then the shortest
     queue, then the client's site, then the lowest round trip the client reported for that
     server before. Free slots stay a hard limit.
  4. Reservation: the chosen server's slot and the session's demand count as taken until the
     server reports the session or the ticket expires, so concurrent requests spread over the
     fleet.
- The reply is a ranked list of up to `fleet.candidates` servers (default 3), each with its own
  ticket (D5); only the first is reserved. The client connects to the first and moves down the
  list when one refuses or does not answer within the connect timeout, and reports which one it
  used, so the coordinator moves the reservation.
- `acola --fleet-explain` prints the candidates and why one won.
- In persistent mode the daemon may hold sessions on several servers and asks the coordinator per
  build which to use (D11).

### D5. Tickets

- A selection reply holds: the server's name, its address per access method, its TLS key and ssh
  host keys, and a ticket.
- A ticket holds the client, the server, the client key's fingerprint, the issue and expiry times
  (60 s, est.) and a nonce, signed with the coordinator's key.
- The server checks the signature against the coordinator's key, its own name, the expiry (with 30
  s of clock skew allowed), that it has not seen the nonce (nonces are kept until they expire), and
  for TLS that the client key matches. Over ssh the ticket travels in HELLO.
- With `require_ticket` (default on in a fleet) a server refuses sessions without a ticket, so
  every admission passes the coordinator's selection and reservation.
- The coordinator measures each server's clock offset from heartbeats and reports offsets over 5 s
  in its metrics.

### D6. Reaching the coordinator and the server

- Clients reach the coordinator over TLS 1.3 with its pinned key and their client key, or over ssh
  forwarding of its Unix socket where only ssh is allowed. A selection is one round trip; the
  daemon keeps the connection open.
- The client then connects to the server as in server-mode. For ssh, the server's host
  keys come from the coordinator through ssh's `KnownHostsCommand` (OpenSSH 8.5 and later; Apple's
  ssh is 10.5 [v] `ssh -V` on an older Intel Mac client), in addition to the user's own known hosts. It
  replaces a `KnownHostsCommand` of the user's own for these connections only.
- For TLS, the client checks the server's key against the one in the selection reply.

### D7. When the coordinator is down

- Running builds and sessions do not depend on it.
- Clients keep the last fleet list, signed by the coordinator and valid for 1 hour (est.). When the
  coordinator does not answer within 2 s, the client picks from that list with its own affinity
  and the last known load, and prints one line saying so.
- A server that has lost the coordinator for more than 15 s admits clients from its last client
  list without tickets, and shows that in its metrics. When the coordinator is back, tickets are
  required again.
- Hosts listed directly in the client's configuration are the last fallback.

### D8. Metrics and health

- `/metrics`, `/healthz` and `/readyz` as for servers (server-mode D8). `/readyz` fails
  while the registry cannot be written.

| Metric | Type | Labels |
|---|---|---|
| `acola_coordinator_servers` | gauge | state (healthy, unhealthy, draining) |
| `acola_coordinator_server_free_slots` | gauge | server |
| `acola_coordinator_server_remaining_cpus` | gauge | server |
| `acola_coordinator_server_queued_builds` | gauge | server |
| `acola_coordinator_server_clock_offset_seconds` | gauge | server |
| `acola_coordinator_heartbeat_age_seconds` | gauge | server |
| `acola_coordinator_selections_total` | counter | result (ok, no_match, no_capacity) |
| `acola_coordinator_selection_duration_seconds` | histogram | |
| `acola_coordinator_affinity_total` | counter | outcome (warm, cache, none) |
| `acola_coordinator_tickets_issued_total` | counter | |
| `acola_coordinator_tickets_refused_total` | counter | reason, as reported by servers |
| `acola_coordinator_registry_changes_total` | counter | action (add, remove, rotate) |
| `acola_coordinator_auth_failures_total` | counter | peer (server, client) |
| `acola_build_info` | gauge | version, protocol |

- `server` labels grow with the fleet, which the operator sets (project-requirements, "Bounded
  series").
- Servers add `acola_server_coordinator_connected` and `acola_server_tickets_refused_total{reason}`.

### D9. Security

- The coordinator holds public keys, the client list and its own private key. It never sees tree
  data, paths or commands.
- A compromised coordinator could register a rogue server and send clients to it. So its key and
  host need a CA's care, every registration is in the audit log, and clients may pin the fleet
  with `fleet.servers`, a list of server keys they accept.
- Tickets are short-lived, single-use and bound to one server and one client key; a stolen ticket
  is worthless elsewhere and after a minute.
- Every connection is mutually authenticated against pinned keys: server and coordinator, client
  and coordinator, client and server.

### D10. Remaining capacity

Modelled on DMUCS (distcc's Distributed Multi-User Compilation System): hosts report what they
can take, and a central server hands out hosts by remaining capacity instead of a fixed slot
count. acola's unit is a whole build, not one compile, so capacity is in CPUs.

- A server reports per heartbeat: usable CPUs (online, within its cgroup's `cpu.max` and cpuset),
  a speed index (from its own short benchmark at start, est. 1.0 = an older Intel client's core),
  the 1-minute load, CPU pressure (PSI `some avg10`), available memory, and the CPUs its running
  sessions were promised.
- Remaining capacity = usable CPUs × speed index − max(load, promised CPUs), floored at 0, and
  0 while memory pressure is above its limit. Load from outside acola counts, so a host busy with
  other work is picked less, as in DMUCS.
- Demand: the client sends the session's expected CPUs, from the tree's last builds (the peak of
  `--stats` CPU use, kept locally with the affinity id), or the `-j` the user gave, or 1 when it
  knows neither.
- Between heartbeats the coordinator subtracts reservations, so 20 requests in one second do not
  all land on the host that looked idlest.
- A server with remaining capacity below a session's demand is still a candidate when none has
  more; the list is ranked, never empty because of capacity alone.

### D11. Several servers in persistent mode

- The daemon keeps connections to up to `fleet.connections` servers (default 3) and may hold a
  warm session for one tree on more than one of them (persistent-mode's sessions, each with its
  own idle limit).
- Per build it asks the coordinator, sending the servers it is connected to and on which it has
  the tree's warm session. Ranking as D4, with two extra preferences after affinity: a server
  the daemon is already connected to (no ssh or TLS setup), then a warm session there.
- It moves a build off the warm server only when that server's remaining capacity is below the
  build's demand and a connected server's is at least `fleet.move_factor` (default 2) times
  larger: a cold session reads its tree again, and that costs more than a short wait on a busy
  host.
- Push on save goes to the tree's active session only; the others catch up through the metadata
  cache delta (native-protocol D11) when next used, before their build's barrier.
- When the coordinator is down, the daemon keeps using its connected servers with the last known
  capacity (D7).

## Risks / Trade-offs

- [The coordinator is a single point of failure] → D7: builds go on from cached lists and direct
  hosts; a standby coordinator is a later change.
- [Clock skew breaks tickets] → 30 s allowed; offsets in the metrics.
- [Affinity piles builds onto one server] → affinity yields once its queue exceeds
  `affinity_queue`.
- [Reported capacity is up to 5 s old] → reservations between heartbeats (D10); a server refuses a
  session over its slot limit, and the client moves down its list.
- [Warm sessions on several servers cost host memory] → each has persistent-mode's idle limit; the
  daemon holds at most `fleet.connections` servers.
- [A server admits without tickets during an outage] → only clients of its last list, only after
  15 s without the coordinator, visible in the metrics.

## Migration Plan

1. Coordinator, registry, server join with heartbeats; clients pushed to servers.
2. Selection with tickets; `@fleet` in the client.
3. Behaviour when the coordinator is down.
4. Metrics and audit log.
5. Gate (task 4.2).

## Open Questions

- Ticket lifetime and the fleet list's validity (tasks 2.2 and 3.1).
- The speed index's benchmark, and the default `fleet.move_factor` (tasks 2.4 and 2.5).
- A standby coordinator: shared storage, or registry replication?
- Which hosts form the real test fleet (task 5.1)?
