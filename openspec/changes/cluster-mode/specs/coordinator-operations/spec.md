## ADDED Requirements

### Requirement: Tickets
Each selection SHALL carry a ticket signed by the coordinator, naming the client, the server and
the client key, and expiring after 60 seconds. With `require_ticket` on, a server SHALL accept a
session only with a valid ticket for itself, and only once per ticket.

#### Scenario: Forged or stale tickets
- **WHEN** a client presents a ticket with a bad signature, an expired one, one for another
  server, one for another client key, or one already used
- **THEN** the server refuses the session and counts the reason

### Requirement: Coordinator off the data path
Tree data, paths, file names and commands SHALL NOT pass through the coordinator. Running builds
and sessions SHALL NOT depend on it.

#### Scenario: Coordinator stops during a build
- **WHEN** the coordinator stops while a build runs on a fleet server
- **THEN** the build finishes with the same results

### Requirement: Working without the coordinator
When the coordinator does not answer within 2 seconds, rbuild SHALL pick a server from its last
fleet list while that list is valid, and say so in one line. A server that has lost the
coordinator for more than 15 seconds SHALL admit the clients of its last client list without
tickets.

#### Scenario: Coordinator down
- **WHEN** the coordinator has been down for a minute and a client with a valid fleet list starts
  a build
- **THEN** the build runs on a fleet server, and rbuild prints one line naming the fallback

### Requirement: Access to the coordinator
Clients SHALL reach the coordinator over TLS 1.3, checked against its pinned key and their client
key, or over ssh forwarding of its Unix socket. ssh connections to fleet servers SHALL check host
keys supplied by the coordinator.

#### Scenario: Through ssh only
- **WHEN** a client can reach the coordinator's host only by ssh
- **THEN** selections work through ssh forwarding of the coordinator's socket

#### Scenario: Unknown fleet server
- **WHEN** a user's known hosts lack a fleet server's host key
- **THEN** ssh to that server succeeds with the key from the coordinator, and fails if the server
  shows another key

### Requirement: Coordinator metrics and audit
The coordinator SHALL serve `/metrics`, `/healthz` and `/readyz` as servers do, and SHALL record
every addition, removal and key rotation, with time and operator, in an audit log.

#### Scenario: Audit
- **WHEN** an operator adds and then removes a server
- **THEN** the audit log holds both entries, and `rbuild_coordinator_registry_changes_total`
  rose by two
