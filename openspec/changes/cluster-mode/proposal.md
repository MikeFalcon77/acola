# Proposal: cluster mode

## Why

With several build servers, users pick a host by hand: some servers queue while others sit idle,
and a warm session helps only if the next build goes back to the same server. A coordinator that
knows the fleet can pick the server for each session.

## What Changes

- `acola-coordinator`: keeps the fleet's registry (servers, their keys, labels and load) and the
  client list, and picks a server for each session. It is never on the data path.
- Secure registration, by key: each server makes its own key; an operator adds the public key on
  the coordinator; the server joins with the coordinator's public key. Both sides check each
  other's key over TLS 1.3. No CA, no shared secrets.
- Heartbeats every 5 seconds with load, drain state and warm sessions; servers that miss three
  are not picked.
- Selection: constraints (architecture, labels), affinity to the server with the tree's warm
  session or cache, remaining capacity, site; reservations spread concurrent requests.
- Capacity-based distribution, as DMUCS does for distcc: servers report usable CPUs, speed and
  load, the coordinator ranks them by remaining capacity against the session's expected demand,
  and answers with a ranked list of servers, each with a ticket.
- In persistent mode the daemon holds sessions on several servers and asks the coordinator per
  build which to use, keeping a tree on its warm server unless that server lacks capacity.
- Tickets: short-lived, single-use, signed by the coordinator, bound to the server and the
  client; servers accept sessions with them.
- Clients use `@fleet` as the host. They reach the coordinator over TLS or ssh forwarding, then
  the chosen server over ssh or a socket, with its keys supplied by the coordinator.
- When the coordinator is down: running builds go on, clients pick from their cached fleet list,
  and servers admit known clients without tickets.
- Coordinator metrics and health endpoints, and an audit log of registrations.

## Capabilities

### New Capabilities

- `fleet-registration`: keys, adding servers by key, joining, heartbeats, rotation, removal,
  clients managed on the coordinator.
- `server-selection`: constraints, affinity, remaining capacity, candidate lists, several servers
  in persistent mode, reservations, explanation.
- `coordinator-operations`: tickets, behaviour when the coordinator is down, the data path, access,
  metrics and audit.

### Modified Capabilities

None.

## Impact

- Code: the `acola-coordinator` binary; `acola-server join`; `@fleet` hosts and the cached fleet
  list in the client and daemon.
- Servers: an outbound connection to the coordinator; clients come from the coordinator.
- Operations: one coordinator per fleet, with its key protected like a CA's; standby coordinators
  are left to a later change.
