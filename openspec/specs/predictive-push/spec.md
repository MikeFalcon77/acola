# predictive-push Specification

## Purpose
What the local machine pushes to the build host before the build asks for it. The rest of
native-protocol's predictive push (D12) joins this spec when that change is archived.

## Requirements

### Requirement: Metadata breadth
From the start of the build, the local machine SHALL push in the background every directory
listing of the tree not yet sent, breadth-first: the working directory's subtree first, `.git`
internals last, a listing never before its parent's, and none twice. It SHALL push no content,
skip the output directories, give way while the build's requests wait, and stop after 1M entries.
A directory the build asks for SHALL move its subdirectories to the front.

#### Scenario: Cold build
- **WHEN** a tree is built for the first time over a WAN link, with no trace and no cache on the
  build host
- **THEN** the build's directory requests are fewer than 5% of those of the same build with the
  walk off

#### Scenario: The build goes first
- **WHEN** the build asks for a directory the walk has not reached
- **THEN** that directory is answered at demand priority, and its subdirectories are pushed next

#### Scenario: Crossing a local change
- **WHEN** a directory changes locally between a push of its first page and the answer to the
  build's request for it
- **THEN** the build host's listing holds only the answer's version

### Requirement: Breadth settings
The walk SHALL run with the threads `breadth_threads` sets in the host's entry of the client's
configuration (0 to 4, 1 when absent, 0 for none), and SHALL NOT run when the tree's `.acola` or
the host's entry sets `breadth = false`. A `breadth_threads` above 4 SHALL fail before acola connects, naming the
key. No environment variable SHALL change the walk.

#### Scenario: Turned off by the tree
- **WHEN** `.acola` sets `breadth = false`, the host's entry sets `breadth_threads = 2`, and a
  build runs with `--stats`
- **THEN** `--stats` reports the push as off

#### Scenario: Turned off for a host
- **WHEN** the host's entry sets `breadth = false`, `.acola` sets `breadth = true`, and a build
  runs with `--stats`
- **THEN** `--stats` reports the push as off

#### Scenario: Threads per host
- **WHEN** the host's entry sets `breadth_threads = 2` and `.acola` does not set `breadth`
- **THEN** the walk runs with 2 threads

#### Scenario: Out of range
- **WHEN** the host's entry sets `breadth_threads = 5`
- **THEN** acola exits non-zero before connecting, and its message names `breadth_threads`
