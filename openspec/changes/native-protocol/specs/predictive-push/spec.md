## ADDED Requirements

### Requirement: Metadata pushed incrementally, never prepopulated
The local machine SHALL push directory listings to the build host while the build runs, in
predicted order. It SHALL NOT send a whole-tree listing before the build starts.

#### Scenario: First build of a tree
- **WHEN** a tree is built for the first time, with no trace and no cache on the build host
- **THEN** the build starts without waiting for pushes, and the statistics show listings pushed
  while it ran

### Requirement: Changed files first
After local changes, the new listings of the changed directories and the content of the changed
files SHALL be pushed before any other predicted data.

#### Scenario: Incremental rebuild
- **WHEN** 3 source files are edited locally and the build runs again
- **THEN** their content is pushed before any other predicted content

### Requirement: Pushes follow earlier runs
The local machine SHALL record, per tree and command, the order in which the build first used
directories and files. In later runs it SHALL push them in that order, ahead of the build's
progress.

#### Scenario: Repeated build
- **WHEN** the same build runs again with metadata cached on the build host and no content there
- **THEN** at least 80% of the files the build reads were pushed before their first read

### Requirement: Demand preempts and nothing is sent twice
An item the build requests while it is queued for push SHALL be sent at demand priority, once. An
item the build host reports it already holds SHALL NOT be sent.

#### Scenario: Requested while queued
- **WHEN** the build reads a file that is queued for push but not sent yet
- **THEN** the file arrives at demand priority, and the statistics show it sent once

#### Scenario: Already on the build host
- **WHEN** a directory listing is predicted that the build host holds, validated, in its cache
- **THEN** the listing is not sent

### Requirement: Speculation is bounded
Pushed bytes the build never uses SHALL stay within 30% of all pushed bytes over a session.
Pushing SHALL stop while the build host's content store is full.

#### Scenario: Diverging build
- **WHEN** a build uses a different set of files than its trace predicts
- **THEN** unused pushed bytes stay within 30% of pushed bytes, and demand requests are not slowed

### Requirement: Traces hold paths, not content
Traces SHALL be kept on the local machine. They SHALL hold paths, relative times and counts only.

#### Scenario: Trace contents
- **WHEN** a trace file is inspected after a run
- **THEN** it holds paths, times and counts and no file content
