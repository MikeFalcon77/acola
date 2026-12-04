## ADDED Requirements

### Requirement: Fleet as a host
With `@fleet` as the host, acola SHALL ask the coordinator for a server and then run the session
on that server, as with a host given by name.

#### Scenario: Build on the fleet
- **WHEN** a user runs `acola @fleet -- make` with a three-server fleet
- **THEN** the build runs on one of the servers, and `--stats` names it

### Requirement: Constraints
The coordinator SHALL pick only healthy servers that are not draining, that allow the client, and
that meet the client's constraints on architecture and labels. When none does, acola SHALL exit
with an error naming the constraints.

#### Scenario: arm64 only
- **WHEN** a client asks for `arch=arm64` and the fleet has no healthy arm64 server
- **THEN** acola exits before the command starts, with an error naming `arch=arm64`

### Requirement: Affinity
The coordinator SHALL prefer the server that holds the tree's warm session, then one that holds
its metadata cache, while that server has a free slot or a short queue. It SHALL learn trees only
as opaque affinity ids.

#### Scenario: Second build
- **WHEN** a tree builds twice in a row on an otherwise idle fleet
- **THEN** both builds run on the same server

#### Scenario: Busy warm server
- **WHEN** the server with the tree's warm session has more queued builds than `affinity_queue`
- **THEN** the build goes to the least loaded other server

### Requirement: Load spread
Among equal candidates the coordinator SHALL pick the one with the most free slots, then the
shortest queue, then the client's site. It SHALL count a picked slot as taken until the session
starts or its ticket expires.

#### Scenario: Concurrent requests
- **WHEN** 20 clients ask for a server at the same moment and 4 idle servers have equal capacity
- **THEN** each server gets 5 sessions, give or take one

### Requirement: Explained choice
`acola --fleet-explain` SHALL print the candidate servers and the reason the chosen one won.

#### Scenario: Explain
- **WHEN** a user runs `acola --fleet-explain` in a tree
- **THEN** acola prints each candidate with its free slots, queue and affinity, and marks the one
  it would use

### Requirement: Remaining capacity
Servers SHALL report their usable CPUs, speed, load and the CPUs promised to their sessions, and
the coordinator SHALL rank candidates by remaining capacity against the session's expected CPU
demand, counting load from outside acola and reservations made since the last report.

#### Scenario: Busy host
- **WHEN** two otherwise equal servers are idle in acola, and one runs an unrelated job that keeps
  half its CPUs busy
- **THEN** a session that needs more CPUs than that host has left goes to the other server

#### Scenario: Demand from earlier builds
- **WHEN** a tree's last build used at most 8 CPUs and one server has 6 CPUs left, another 12
- **THEN** the session goes to the server with 12

### Requirement: Candidate list
The coordinator SHALL answer a selection with a ranked list of up to `fleet.candidates` servers,
each with its own ticket, and reserve only the first. The client SHALL move down the list when a
server refuses or does not answer, and report the server it used.

#### Scenario: First candidate unreachable
- **WHEN** the first server in the reply does not answer within the connect timeout
- **THEN** the build runs on the second, and the coordinator's reservation moves to it

### Requirement: Several servers in persistent mode
In persistent mode the daemon SHALL be able to hold sessions on several servers and ask the
coordinator per build which one to use. The coordinator SHALL prefer a server with the tree's
warm session, then one the daemon is connected to, and SHALL move a build off its warm server
only when that server's remaining capacity is below the build's demand and a connected server
has at least `fleet.move_factor` times more.

#### Scenario: Warm server busy
- **WHEN** the daemon is connected to two servers, the tree's warm session is on the first, and
  the first has no CPUs left while the second is idle
- **THEN** the build runs on the second, and the next build after the first is idle again runs on
  the first

#### Scenario: Warm server fine
- **WHEN** the warm server has enough remaining capacity for the build
- **THEN** the build runs there, even if another connected server has more
