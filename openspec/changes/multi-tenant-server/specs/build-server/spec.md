## ADDED Requirements

### Requirement: Own unprivileged account
`rbuild-server` SHALL run under its own unprivileged account and SHALL refuse to start as root;
on hosts that cannot map uids without root, only a helper limited to tenant uids and their
processes MAY run as root.
`rbuild-server check` SHALL list every missing prerequisite with the command an administrator runs
to add it, and the server SHALL NOT start while one is missing.

#### Scenario: Started as root
- **WHEN** root runs `rbuild-server run`
- **THEN** it exits with an error naming the account to use

#### Scenario: No subordinate ids
- **WHEN** the service account has no subordinate uid range
- **THEN** `rbuild-server check` names `usermod --add-subuids` for that account, and
  `rbuild-server run` exits with the same message

### Requirement: Tenants isolated
Each tenant's sessions SHALL run as host uids that belong to that tenant alone, kept from other
tenants' files, processes and sockets. On Linux they SHALL run in their own user, mount and PID
namespaces and the tenant's cgroup. Builds SHALL run as a non-root uid.

#### Scenario: Reading another tenant
- **WHEN** a build of tenant B tries to read tenant A's tree, scratch directories, processes or
  sockets
- **THEN** every attempt fails with a permission error

#### Scenario: User inside the build
- **WHEN** a build on a Linux server runs `id -u`
- **THEN** it prints 1000, and the process runs on the host as a uid from its tenant's range

### Requirement: Several tenants at once
The server SHALL serve one-shot and persistent sessions of several tenants at once, and several
sessions per tenant.

#### Scenario: Four tenants
- **WHEN** four tenants each build two corpus projects at the same time, one of them through a
  persistent session
- **THEN** every build's local tree and exit code match a one-shot ssh build of the same project

### Requirement: Limits and fair queue
The server SHALL enforce per tenant: running builds, memory, CPU weight, processes, RAM store and
scratch space. Builds over a limit SHALL wait in a queue, the tenants' queues SHALL be served in
turn, and the client SHALL show its position.

#### Scenario: Fair share
- **WHEN** the server runs at most 2 builds, tenant A has 20 builds queued, and tenant B queues 2
- **THEN** B's builds start before A's next two

#### Scenario: Memory limit
- **WHEN** a build of tenant A exceeds A's memory limit
- **THEN** only processes in A's cgroup are killed, and the client's error names the limit

### Requirement: Nothing left behind
When a build ends, the server SHALL kill every process the build started, on Linux every process
in the build's cgroup. Processes kept by a
persistent session SHALL end with their session.

#### Scenario: Double-forked process
- **WHEN** a build starts a process that double-forks and calls `setsid`, and the build ends
- **THEN** within 2 seconds that process no longer runs

### Requirement: Drain
`rbuild-server drain` SHALL stop the server from starting new builds and let running builds finish,
up to a timeout after which it SHALL end them. While draining, `/readyz` SHALL fail.

#### Scenario: Build during a drain
- **WHEN** a build runs and the server starts draining
- **THEN** the build finishes, a new build is refused with a message naming the drain, and
  `/readyz` fails
