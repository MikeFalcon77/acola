## ADDED Requirements

### Requirement: One daemon per user
`acola --daemon` SHALL run at most one daemon per local user, listening on a Unix socket in a
directory only that user can enter, and SHALL serve only clients with its own uid. In persistent
mode, the first `acola` that finds no daemon SHALL start one.

#### Scenario: Started on demand
- **WHEN** persistent mode is configured for the build host, no daemon runs, and two terminals start
  `acola HOST -- make` at the same moment
- **THEN** one daemon starts, and both builds run through it

#### Scenario: Another user
- **WHEN** a process of another local user connects to the daemon's socket
- **THEN** the daemon closes the connection without reading a request

### Requirement: Thin client
`acola` SHALL hand the command, its arguments, the environment, the working directory and its
signals to the daemon, write the build's standard output and error to its own, and exit with the
command's exit code, or with 128 plus the signal that ended it.

#### Scenario: Exit code
- **WHEN** CMD exits with code 7 in a persistent session
- **THEN** acola exits with code 7

#### Scenario: Ctrl-C
- **WHEN** the user presses Ctrl-C during a build in a persistent session without kept processes
- **THEN** within 2 seconds no process of that build runs on the build host, and the session
  stays open

### Requirement: Command forms
`acola HOST -- CMD` SHALL run CMD on HOST. When the second argument is not `--` and a default
host is configured for the tree or the user, all arguments SHALL form the command. Without a
default host, the first argument SHALL be the host. acola's own commands SHALL be options, such as
`--daemon`, `--status` and `--end`.

#### Scenario: Default host
- **WHEN** the build host is the configured default host and the user runs
  `acola cargo test -- --nocapture`
- **THEN** `cargo test -- --nocapture` runs on the build host

#### Scenario: Prototype form
- **WHEN** no default host is configured and the user runs `acola HOST make`
- **THEN** `make` runs on the build host

#### Scenario: A command named status
- **WHEN** the build host is the default host and the user runs `acola status`
- **THEN** `status` runs on the build host

### Requirement: Older daemon replaced
The client and the daemon SHALL exchange versions first. A daemon older than the client SHALL stop
accepting builds, finish the builds it runs and exit, and a daemon of the client's version SHALL
serve the client.

#### Scenario: Upgrade while a build runs
- **WHEN** acola is upgraded while a build runs through the old daemon, and a new build starts
- **THEN** the running build finishes through the old daemon, and the new build runs through a new
  daemon

### Requirement: Push on save
While a session is open, the daemon SHALL watch its tree, send each change to the build host when
it happens, and send the content of changed files that the session's last build read, while no
build runs or the link is idle.

#### Scenario: Edited files arrive before the build
- **WHEN** 10 files that the last build read are edited, and the next build starts 2 seconds later
- **THEN** the build's statistics show no demand misses for those 10 files

### Requirement: Status and end
`acola --status` SHALL list the daemon's sessions with their tree, host, state, idle time and the
memory they hold on the build host. `acola --end` SHALL end the session of the current tree, and
`acola --end --all` every session.

#### Scenario: End a session
- **WHEN** the user runs `acola --end` in a tree with an open session
- **THEN** the session's processes on the build host end, and `acola --status` no longer lists it

### Requirement: One connection per host
The daemon SHALL carry all sessions to one host over one connection and its lanes. Demand traffic
of any session SHALL go before bulk traffic of every session.

#### Scenario: Two trees
- **WHEN** a build in tree A runs while the daemon pushes changed files of tree B to the same host
- **THEN** the round trip of A's demand requests stays within the idle round-trip time plus 20 ms
