## ADDED Requirements

### Requirement: Endpoints
The server SHALL serve `/metrics` in the Prometheus text format, and `/healthz` and `/readyz`, on
127.0.0.1 by default. It SHALL listen on another address only with TLS and client certificate
checks configured.

#### Scenario: Default
- **WHEN** the server runs with the default settings
- **THEN** `curl http://127.0.0.1:<port>/metrics` returns its metrics, and the port is closed to
  other hosts

#### Scenario: Public address without TLS
- **WHEN** `metrics.listen` names a non-loopback address and no TLS is configured
- **THEN** the server exits at start with an error naming the setting

### Requirement: Metric set
The server SHALL export builds by result, running and queued builds, build and queue-wait
durations, sessions by kind, link bytes by direction and class, time builds waited on the tree,
cache hits and misses, CPU, memory and OOM kills per client, RAM store and output-directory bytes,
connections by access method, authentication failures, the draining state and the build info.

#### Scenario: After a build
- **WHEN** a corpus project has built through the server
- **THEN** `/metrics` has a series for each of these, and `promtool check metrics` reports no
  problems

### Requirement: Labels from fixed sets
Label values SHALL come from fixed sets, the client names and the server's configuration only. With
`metrics.client_labels = false`, no series SHALL carry a client label.

#### Scenario: New tree
- **WHEN** a client builds a tree the server has not seen before
- **THEN** the number of series does not grow
