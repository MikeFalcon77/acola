## ADDED Requirements

### Requirement: Four modes
rbuild SHALL offer four modes: one-shot (the default), persistent, server (several isolated clients of one user) and cluster.
One-shot SHALL need nothing on the build host beyond ssh access and the agent. The other modes
SHALL be turned on per host or per tree in the configuration, or per run with `--mode`.

#### Scenario: First use
- **WHEN** a user with no rbuild configuration runs `rbuild builder -- make`
- **THEN** the build runs one-shot over ssh, with nothing set up beforehand except the agent

#### Scenario: Mode per run
- **WHEN** persistent mode is configured for builder and the user runs
  `rbuild --mode one-shot builder -- make`
- **THEN** the build runs one-shot and leaves the persistent session untouched

### Requirement: Same results in every mode
A build SHALL leave the same files with the same contents in the local tree, and SHALL exit with
the same code, in every mode and over every transport.

#### Scenario: Corpus in every mode
- **WHEN** each corpus project builds from a clean tree in each mode and over each transport
  available
- **THEN** the local trees match the one-shot ssh run by content hash, apart from files the build
  stamps with times, and the exit codes match

### Requirement: Same command in every mode
`rbuild HOST -- CMD` SHALL work in every mode. A mode SHALL change where and how the build runs,
not how a user starts it, and the build's output, Ctrl-C and exit codes SHALL behave as in
one-shot mode.

#### Scenario: Persistent mode with the prototype form
- **WHEN** persistent mode is on for builder and the user runs `rbuild builder -- make`
- **THEN** the build runs through the local daemon

#### Scenario: Ctrl-C in cluster mode
- **WHEN** the user presses Ctrl-C during a build that the coordinator placed on a fleet server,
  with default settings
- **THEN** within 2 seconds no process of that build runs on the server

### Requirement: Fallback to a simpler mode
When a component of the chosen mode cannot be reached, such as the local daemon, a server or the
coordinator, rbuild SHALL fall back to the next simpler mode it is allowed to use and print one line
saying so. When the mode was given with `--mode`, rbuild SHALL exit with an error instead.

#### Scenario: Daemon does not start
- **WHEN** persistent mode is configured and the local daemon cannot start
- **THEN** the build runs one-shot and rbuild prints one line naming the reason

#### Scenario: Mode required
- **WHEN** the user runs `rbuild --mode persistent builder -- make` and the daemon cannot start
- **THEN** rbuild exits with an error before the command starts
