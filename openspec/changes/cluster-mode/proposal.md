# Proposal: cluster mode

## Why

With several build servers, users pick a host by hand: some servers queue while others sit idle,
and a warm session helps only if the next build goes back to the same server. A coordinator that
knows the fleet can pick the server for each session.

## What Changes

- `rbuild-coordinator`: keeps the fleet's registry (servers, their keys, labels and load) and the
  tenant list, and picks a server for each session. It is never on the data path.
- Secure registration, by key: each server makes its own key; an operator adds the public key on
  the coordinator; the server joins with the coordinator's public key. Both sides check each
  other's key over TLS 1.3. No CA, no shared secrets.
- Heartbeats every 5 seconds with load, drain state and warm sessions; servers that miss three
  are not picked.
- Selection: constraints (architecture, labels), affinity to the server with the tree's warm
  session or cache, load, site; reservations spread concurrent requests.
- Tickets: short-lived, single-use, signed by the coordinator, bound to the server and the
  client; servers accept sessions with them.
- Clients use `@fleet` as the host. They reach the coordinator over TLS or ssh forwarding, then
  the chosen server over ssh or a socket, with its keys supplied by the coordinator.
- When the coordinator is down: running builds go on, clients pick from their cached fleet list,
  and servers admit known tenants without tickets.
- Coordinator metrics and health endpoints, and an audit log of registrations.

## Capabilities

### New Capabilities

- `fleet-registration`: keys, adding servers by key, joining, heartbeats, rotation, removal,
  tenants managed on the coordinator.
- `server-selection`: constraints, affinity, load, reservations, explanation.
- `coordinator-operations`: tickets, behaviour when the coordinator is down, the data path, access,
  metrics and audit.

### Modified Capabilities

None.

## Impact

- Code: the `rbuild-coordinator` binary; `rbuild-server join`; `@fleet` hosts and the cached fleet
  list in the client and daemon.
- Servers: an outbound connection to the coordinator; tenants come from the coordinator.
- Operations: one coordinator per fleet, with its key protected like a CA's; standby coordinators
  are left to a later change.
