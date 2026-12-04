## ADDED Requirements

### Requirement: Builders started on demand
A host entry with `provider = "docker"`, `"podman"` or `"kubernetes"` SHALL need nothing running
beforehand: the first build SHALL start a container or pod from the entry's image, copy the agent
into it and build there, with the same command, output and exit code as on an ssh host.

#### Scenario: First build with Docker
- **WHEN** no rbuild container exists and the user runs `rbuild dock -- cargo build`
- **THEN** a container starts from the entry's image, the build runs in it, and the artifacts are
  in the local tree

#### Scenario: Pod on Kubernetes
- **WHEN** the user runs `rbuild k8s -- make` with a `kubernetes` entry and no pod running
- **THEN** a pod starts in the entry's namespace with the entry's limits, and the build runs in it

### Requirement: Reuse and removal
A running builder SHALL be reused by later builds of the same host entry while its settings are
unchanged, and SHALL be removed after `idle` without builds; with `idle = "0"` it SHALL be removed
when the build ends.

#### Scenario: Warm builder
- **WHEN** a second build runs within the idle time
- **THEN** it uses the same container, and no new container is created

#### Scenario: Idle builder
- **WHEN** the idle time has passed since the last build and `rbuild --gc` runs
- **THEN** the container or pod no longer exists

### Requirement: Work directories survive the builder
A tree's work directory SHALL live in a volume per host entry and tree when the provider allows
one, so that a new builder keeps the tree's scratch, metadata cache and kept outputs.

#### Scenario: Incremental build after a restart
- **WHEN** a builder is removed and a new one is started for the next build of the same tree
- **THEN** the build is incremental: it does not rebuild what the previous build built

### Requirement: FUSE prerequisites named
When a container cannot mount FUSE, rbuild SHALL fail before the build starts and SHALL name the
missing device, capability or policy, with the flag or manifest field that adds it.

#### Scenario: Pod without /dev/fuse
- **WHEN** a pod gets no `/dev/fuse`
- **THEN** rbuild exits with an error naming the device and the two ways to provide it
