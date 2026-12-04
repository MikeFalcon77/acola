## ADDED Requirements

### Requirement: Statistics in every mode
`--stats` SHALL work in every mode. Besides the one-shot statistics, it SHALL name the local
daemon, the server and the session that served the build, whether the session was warm, and the
time the build waited in a queue.

#### Scenario: Build through the daemon
- **WHEN** `rbuild --stats builder -- make` runs through a warm persistent session
- **THEN** the statistics say the session was warm, and show the bytes that the warm session did
  not need to send

### Requirement: Prometheus endpoint
Shared servers and the coordinator SHALL serve metrics in the Prometheus text format at
`/metrics`, on localhost by default. The local daemon SHALL serve them when configured. Every
metric name SHALL start with `rbuild_`, and `promtool check metrics` SHALL report no problems.

#### Scenario: Default listener
- **WHEN** a shared server runs with the default settings
- **THEN** `/metrics` answers on 127.0.0.1, and the port is closed to other hosts

#### Scenario: Lint
- **WHEN** `promtool check metrics` reads the output of a server, the coordinator and the daemon
  after a corpus build
- **THEN** it reports no problems

### Requirement: Health endpoints
Shared servers and the coordinator SHALL answer `/healthz` with success while the process works,
and `/readyz` with success only while they accept new builds or selections.

#### Scenario: Draining server
- **WHEN** a server is draining
- **THEN** `/healthz` succeeds and `/readyz` fails

### Requirement: No sensitive data in metrics
Metric names, labels and values, and logs at the default level, SHALL NOT contain paths, file
names, file contents, command lines or environment values.

#### Scenario: Marker names
- **WHEN** a tree whose file names and command line hold a unique marker string builds through
  the daemon, a server and the coordinator
- **THEN** the marker appears in none of their `/metrics` outputs or default logs

### Requirement: Bounded series
The number of series SHALL NOT grow with files, builds or sessions. It MAY grow with tenants and
servers, and tenant labels SHALL be optional.

#### Scenario: Many builds
- **WHEN** 100 builds run through a server, one after another
- **THEN** the server has as many series after the last build as after the first

#### Scenario: Tenant labels off
- **WHEN** tenant labels are turned off
- **THEN** no series carries a `tenant` label
