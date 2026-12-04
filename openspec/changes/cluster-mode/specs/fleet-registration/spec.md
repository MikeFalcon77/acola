## ADDED Requirements

### Requirement: Servers added by key
A server SHALL join the fleet only after an operator has added its public key on the coordinator.
Servers and the coordinator SHALL make their own keys, and only public keys SHALL be exchanged. The
coordinator SHALL refuse unknown keys and store nothing for them.

#### Scenario: Registered server
- **WHEN** an operator adds a server's public key and the server runs `rbuild-server join` with
  the coordinator's public key
- **THEN** the server appears as healthy within one heartbeat

#### Scenario: Unknown key
- **WHEN** a server whose key was never added tries to join
- **THEN** the handshake fails, the coordinator counts an authentication failure, and its registry
  is unchanged

### Requirement: Both ends checked
The server and the coordinator SHALL authenticate each other in TLS 1.3 against the keys each was
given. A server SHALL send nothing to a coordinator whose key differs from the one it was given.

#### Scenario: Wrong coordinator
- **WHEN** a server is pointed at an address where a coordinator with another key answers
- **THEN** the server ends the handshake and sends no heartbeat

### Requirement: Heartbeats
Servers SHALL report their load, drain state, version, labels and warm sessions every 5 seconds.
A server that misses 3 heartbeats SHALL NOT be picked until it reports again.

#### Scenario: Server stops
- **WHEN** a server's process stops
- **THEN** within 15 seconds the coordinator marks it unhealthy and picks other servers

### Requirement: Removal and rotation
Removing a server SHALL close its connection at once, and the coordinator SHALL never pick it or
issue tickets for it again. A server SHALL be able to rotate its key without leaving the fleet.

#### Scenario: Remove
- **WHEN** an operator removes a server during a build on it
- **THEN** its connection to the coordinator closes, no new session is sent to it, and the
  running build finishes

#### Scenario: Rotate
- **WHEN** a server makes a new key, the operator adds it, the server switches, and the operator
  removes the old key
- **THEN** the server stays healthy throughout, and the old key is refused

### Requirement: Clients managed once
Clients SHALL be added and removed on the coordinator, which SHALL push the change to every server
within one heartbeat.

#### Scenario: New client
- **WHEN** an operator adds a client on the coordinator
- **THEN** within 5 seconds every server accepts that client's keys
