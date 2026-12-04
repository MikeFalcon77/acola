## ADDED Requirements

### Requirement: Access methods
Tenants SHALL reach the server through an ssh bridge, with their own accounts or with the service
account and a forced command per key; through ssh forwarding of the server's Unix socket, with
their own accounts; or through direct TLS. Keys for the service account SHALL allow no
forwarding.

#### Scenario: Own account
- **WHEN** alice, who has her own account on the server host, runs `rbuild buildsrv -- make`
- **THEN** the build runs as tenant alice

#### Scenario: Service account
- **WHEN** a key registered for tenant bob logs in as the service account and asks for a forward
- **THEN** sshd refuses the forward, and runs only the bridge for bob

#### Scenario: Forwarded socket
- **WHEN** alice's local daemon reaches the server through `ssh -L` to the server's socket
- **THEN** the session runs as tenant alice

### Requirement: Tenant identity
The server SHALL take a connection's tenant only from the peer uid of an own-account bridge or
forwarded socket, from the forced command of a service-account key, or from the client key of a TLS
connection. It SHALL refuse every connection it cannot map to an enabled tenant.

#### Scenario: Unknown uid
- **WHEN** a local user who is no tenant connects to the server's socket
- **THEN** the server refuses the connection and counts an authentication failure

#### Scenario: Unregistered TLS key
- **WHEN** a client connects over TLS with a key no tenant has
- **THEN** the TLS handshake fails, and no rbuild message is read

### Requirement: Tenants added by key
`rbuild --key-gen` SHALL make an Ed25519 key pair on the client and print only the public key.
`rbuild-server tenant add` SHALL take public keys only. sshd SHALL learn service-account keys from
the tenant list through `AuthorizedKeysCommand`.

#### Scenario: Add a tenant
- **WHEN** an operator adds tenant carol with her public ssh key
- **THEN** carol's next ssh login as the service account runs the bridge for carol, with no file
  edited on the host

### Requirement: Revocation
`rbuild-server tenant disable` SHALL refuse the tenant's new connections at once and end its
running sessions within 10 seconds. `rbuild-server tenant remove` SHALL also delete the tenant's
RAM store, scratch directories and caches.

#### Scenario: Disable during a build
- **WHEN** a tenant is disabled while its build runs
- **THEN** within 10 seconds no process of the tenant runs, and its client exits with 255 and a
  message naming the revocation

#### Scenario: Remove
- **WHEN** a tenant is removed
- **THEN** no file under `/var/lib/rbuild/tenants/` belongs to it, and its keys no longer log in
