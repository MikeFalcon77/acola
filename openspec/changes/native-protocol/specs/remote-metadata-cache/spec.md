## ADDED Requirements

### Requirement: Tree metadata kept between sessions
The build host SHALL keep, per tree, the directory listings and attributes it received, between
sessions. It SHALL NOT keep file content. The kept metadata SHALL be encrypted with a key that
only the local machine stores.

#### Scenario: Unchanged tree, second run
- **WHEN** the same build runs twice with no local changes in between
- **THEN** the second run's statistics show no directory requests for directories the first run
  used

#### Scenario: Cache read without the key
- **WHEN** the cache files on the build host are searched for a file name known to be in the tree
- **THEN** the name is not found

### Requirement: Never stale
Kept metadata SHALL be checked against local changes made since it was stored before any of it is
served.

#### Scenario: File edited between runs
- **WHEN** a file is edited locally between two runs
- **THEN** the second run sees its new size and content

#### Scenario: Files added, deleted and renamed between runs
- **WHEN** a file is added, one deleted and a directory renamed locally between two runs
- **THEN** the second run sees the new file, "no such file" for the deleted one, and the
  directory only under its new name

### Requirement: Validation in the first flight
When the local change journal covers the time since the last confirmed session, the check SHALL
travel with the session's first messages and SHALL NOT add a round trip before the build starts.

#### Scenario: Warm start on macOS
- **WHEN** a second run starts on macOS after 10 local edits
- **THEN** the build starts within the session setup time plus half a round trip, and the edits
  are visible

### Requirement: Fallback when the journal cannot tell
When the local change journal does not cover the gap (history purged, another volume, a local
machine without a persistent journal), the build host SHALL either have its kept metadata checked
in bulk or discard it. It SHALL NOT serve unchecked metadata.

#### Scenario: Journal history unavailable
- **WHEN** the journal has no history back to the last confirmed session, and a file was edited in
  that gap
- **THEN** the run sees the edited file's new content

#### Scenario: Linux local machine
- **WHEN** the local machine runs Linux and a file was edited between runs
- **THEN** the run sees the new content, and the statistics show the bulk check

### Requirement: Bounded and recoverable
The kept metadata SHALL stay within a size cap per tree and in total. A cache that cannot be read
or decrypted SHALL be discarded without failing the build. A session that ends abnormally SHALL
NOT make a later session see stale metadata.

#### Scenario: Corrupted cache
- **WHEN** the cache files for a tree are truncated
- **THEN** the next run discards them, warns, and builds correctly

#### Scenario: Interrupted session
- **WHEN** a session is killed, a file is then edited locally, and a new run starts
- **THEN** the new run sees the edit
