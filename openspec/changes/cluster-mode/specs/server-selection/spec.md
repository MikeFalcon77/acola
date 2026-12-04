## ADDED Requirements

### Requirement: Fleet as a host
With `@fleet` as the host, rbuild SHALL ask the coordinator for a server and then run the session
on that server, as with a host given by name.

#### Scenario: Build on the fleet
- **WHEN** a user runs `rbuild @fleet -- make` with a three-server fleet
- **THEN** the build runs on one of the servers, and `--stats` names it

### Requirement: Constraints
The coordinator SHALL pick only healthy servers that are not draining, that allow the client, and
that meet the client's constraints on architecture and labels. When none does, rbuild SHALL exit
with an error naming the constraints.

#### Scenario: arm64 only
- **WHEN** a client asks for `arch=arm64` and the fleet has no healthy arm64 server
- **THEN** rbuild exits before the command starts, with an error naming `arch=arm64`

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
`rbuild --fleet-explain` SHALL print the candidate servers and the reason the chosen one won.

#### Scenario: Explain
- **WHEN** a user runs `rbuild --fleet-explain` in a tree
- **THEN** rbuild prints each candidate with its free slots, queue and affinity, and marks the one
  it would use
