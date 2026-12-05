## ADDED Requirements

### Requirement: The user's own account
`acola-server` SHALL run under the account of the user it serves, without root, and SHALL refuse
to start as root. `acola-server check` SHALL list every missing prerequisite with the command that
adds it, naming the steps that need an administrator.

#### Scenario: Started as root
- **WHEN** root runs `acola-server run`
- **THEN** it exits with an error saying the server runs under the user's own account

#### Scenario: No delegated controllers
- **WHEN** systemd does not delegate the `memory` controller to the user's services
- **THEN** `acola-server check` names the administrator's step, the server starts with
  `RLIMIT_*` limits, and `/readyz` reports weak limits

### Requirement: Clients isolated
Each session SHALL see only its own tree, output and work directories and processes. On Linux it
SHALL run in its own user, mount, PID and cgroup namespaces, with other clients' work directories
and the server's sockets out of sight.

#### Scenario: Reading another client's tree
- **WHEN** a build of client B tries to read client A's tree, work or output directories, or the
  server's sockets
- **THEN** every attempt fails, because none of them is visible

#### Scenario: Another client's processes
- **WHEN** a build of client B on a Linux server lists processes or signals a pid of client A's
  build
- **THEN** it sees only its own processes, and the signal fails

### Requirement: Several clients at once
The server SHALL serve one-shot and persistent sessions of several clients at once, and several
sessions per client.

#### Scenario: Four clients
- **WHEN** four clients each build two corpus projects at the same time, one of them through a
  persistent session
- **THEN** every build's local tree and exit code match a one-shot ssh build of the same project

### Requirement: Limits and fair queue
The server SHALL enforce per client: running builds, memory, CPU weight, processes, RAM store and
output-directory space. Builds over a limit SHALL wait in a queue, the clients' queues SHALL be
served in turn, and the client SHALL show its position.

#### Scenario: Fair share
- **WHEN** the server runs at most 2 builds, client A has 20 builds queued, and client B queues 2
- **THEN** B's builds start before A's next two

#### Scenario: Memory limit
- **WHEN** a build of client A exceeds A's memory limit
- **THEN** only processes in A's cgroup are killed, and the client's error names the limit

### Requirement: Nothing left behind
When a build ends, the server SHALL kill every process the build started, on Linux every process
in the build's cgroup. Processes kept by a persistent session SHALL end with their session.

#### Scenario: Double-forked process
- **WHEN** a build starts a process that double-forks and calls `setsid`, and the build ends
- **THEN** within 2 seconds that process no longer runs

### Requirement: Drain
`acola-server drain` SHALL stop the server from starting new builds and let running builds finish,
up to a timeout after which it SHALL end them. While draining, `/readyz` SHALL fail.

#### Scenario: Build during a drain
- **WHEN** a build runs and the server starts draining
- **THEN** the build finishes, a new build is refused with a message naming the drain, and
  `/readyz` fails
