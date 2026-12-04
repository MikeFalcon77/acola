## ADDED Requirements

### Requirement: Encrypted and authenticated by default
Every connection that carries tree data, results, commands or tickets SHALL be encrypted and
authenticate both ends, through ssh or TLS 1.3, unless trusted mode is set for that host or run.
No mode SHALL choose trusted mode on its own.

#### Scenario: Server over the network
- **WHEN** a client reaches a shared server over the network without a trusted setting
- **THEN** the connection is ssh or TLS 1.3, and both ends are checked against keys they were given
  beforehand

### Requirement: Private keys stay on their machine
Private keys SHALL be made on the machine that uses them and SHALL never be sent over any
connection. Other machines SHALL learn only public keys, added by the user or an operator.

#### Scenario: Server joins a fleet
- **WHEN** a server is added to a cluster
- **THEN** only its public key and fingerprint leave the server

### Requirement: No tree content at rest
Tree content SHALL be kept on a build host only in RAM, in the tree's scratch directories, and in
outputs staged for write-back, and SHALL be dropped when its session ends. Caches kept between
sessions SHALL hold no content the host did not write, and SHALL be encrypted with a key that only
the client holds.

#### Scenario: Marker in every mode
- **WHEN** a tree whose file names and contents hold a unique marker string builds in each mode,
  and its session ends
- **THEN** a search of the build host's filesystems as root finds the marker only in the tree's
  scratch directories

### Requirement: Swap is reported
The agent SHALL detect swap on the build host that is neither encrypted nor in RAM, and rbuild
SHALL then print a warning, once per host, that tree content held in RAM can reach that swap.

#### Scenario: Plain swap file
- **WHEN** the build host swaps to an unencrypted file
- **THEN** the first build on that host prints a warning naming the swap file, and later builds do
  not repeat it

### Requirement: Other users never see the tree
The tree SHALL NOT appear in the build host's mount table, and other users on the build host,
including other tenants of a shared server, SHALL NOT be able to read the tree, the scratch
directories or the build's processes.

#### Scenario: Another tenant on a shared server
- **WHEN** a build of tenant B tries to read tenant A's tree through `/proc`, the scratch
  directories or the server's sockets
- **THEN** every attempt fails with a permission error

### Requirement: Nothing shared across tenants
No cache, RAM store, scratch directory or content id SHALL be shared across tenants, so that one
tenant cannot learn whether another holds a file.

#### Scenario: Same file in two tenants
- **WHEN** tenants A and B build trees with an identical file on one server
- **THEN** the file's content is sent to the server once for each tenant

### Requirement: Least privilege
One-shot and persistent modes SHALL run without root on the build host. A shared server SHALL run
under its own unprivileged account and SHALL refuse to start as root.

#### Scenario: User without sudo
- **WHEN** a user without sudo rights on the build host runs rbuild one-shot or persistent
- **THEN** the build runs
