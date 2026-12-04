## ADDED Requirements

### Requirement: Access methods
Clients SHALL reach the server through an ssh bridge, through ssh forwarding of the server's Unix
socket, or through direct TLS, with the custom ssh and connect commands that reach a build host.

#### Scenario: Bridge
- **WHEN** a client runs `rbuild buildsrv -- make` and `buildsrv` is configured as a server
- **THEN** ssh runs `rbuild-server bridge`, and the build runs as that client's session

#### Scenario: Forwarded socket
- **WHEN** a client's local daemon reaches the server through `ssh -L` to the server's socket
- **THEN** the session runs as that client

### Requirement: Client identity
The server SHALL take a connection's client only from the client key proved in the session
handshake. Over ssh it SHALL register an unknown key on first use unless `client.auto_add` is
false; over TLS it SHALL refuse every key that is not registered and enabled.

#### Scenario: First use over ssh
- **WHEN** a new client key connects through the ssh bridge
- **THEN** the server registers it under its fingerprint, and `rbuild-server client list` shows it

#### Scenario: Unregistered TLS key
- **WHEN** a client connects over TLS with a key that is not registered
- **THEN** the TLS handshake fails, no rbuild message is read, and an authentication failure is
  counted

### Requirement: Clients added by key
`rbuild --key-gen` SHALL make an Ed25519 key pair on the client and print only the public key.
`rbuild-server client add` SHALL take public keys only.

#### Scenario: Add a client
- **WHEN** the user runs `rbuild-server client add ci --key PUBKEY`
- **THEN** the next TLS connection with that key runs as client ci

### Requirement: Revocation
`rbuild-server client disable` SHALL refuse the client's new connections at once and end its
running sessions within 10 seconds. `rbuild-server client remove` SHALL also delete the client's
RAM store, scratch and work directories.

#### Scenario: Disable during a build
- **WHEN** a client is disabled while its build runs
- **THEN** within 10 seconds no process of that client's sessions runs, and the client exits with
  255 and a message naming the revocation

#### Scenario: Remove
- **WHEN** a client is removed
- **THEN** nothing under `~/.rbuild/server/clients/<id>/` remains, and its key no longer connects
