## ADDED Requirements

### Requirement: Local platforms
The client and the local daemon SHALL run on macOS on Apple Silicon and on Intel, on Linux on
x86-64 and arm64, and natively on Windows 10 (version 1809 or later) and Windows 11 on x86-64 and
arm64. Intel Macs SHALL stay supported on the last macOS release that runs on them. Every client
platform SHALL give the same build results.

#### Scenario: Intel Mac
- **WHEN** rbuild runs on the development Mac (2020 Intel MacBook) against builder
- **THEN** every command and mode that works from an Apple Silicon Mac works the same

#### Scenario: Linux client
- **WHEN** rbuild runs on a Linux arm64 machine against builder
- **THEN** the build runs and its outputs land in the local tree

#### Scenario: Windows client
- **WHEN** rbuild runs on Windows 11, outside WSL, in a tree on an NTFS volume, against builder
- **THEN** the build runs, its outputs land in the local tree, and the local tree matches the one
  a run from a Mac leaves for the same project

### Requirement: Change detection on every client
Every client platform SHALL detect local changes without a platform-only tool: through the
platform's persistent change journal where one is readable without administrator rights, and
otherwise through a bulk check of kept metadata. A missing journal SHALL cost speed only, never
correctness.

#### Scenario: Client without a journal
- **WHEN** a file is edited between two runs on a Linux client, or on a Windows volume without a
  change journal
- **THEN** the second run sees the new content

### Requirement: Build hosts
Build hosts SHALL be Unix systems with FUSE: Linux on x86-64 or arm64 first, then FreeBSD and
macOS. rbuild SHALL NOT need a Linux-only feature on the build host except as a faster path. When a
host lacks something rbuild needs, rbuild SHALL exit before the command starts, naming what is
missing and the setting or package an administrator would change.

#### Scenario: User namespaces restricted
- **WHEN** the build host restricts unprivileged user namespaces, like Ubuntu 24.04's AppArmor
  default, and rbuild's agent has no profile that allows them
- **THEN** rbuild exits before the command starts, naming the sysctl and the AppArmor profile

#### Scenario: FreeBSD or macOS host
- **WHEN** rbuild runs against a FreeBSD host with `fusefs`, or a macOS host with macFUSE
- **THEN** the build runs and its outputs land in the local tree, as from a Linux host

#### Scenario: arm64 host
- **WHEN** rbuild runs against a Linux arm64 build host
- **THEN** the build runs as on builder

### Requirement: Hardware profiles
Apple Silicon Macs and modern Intel machines SHALL form the modern profile. Older machines, like a
2020 Intel MacBook, SHALL form the older profile: every feature SHALL work there, and on the
benchmark corpus rbuild SHALL NOT be slower there than the sshfs prototype.

#### Scenario: Older profile against the prototype
- **WHEN** each corpus project builds from the development Mac to builder, with native rbuild and
  with `sshfs/rbuild` on the same day
- **THEN** native rbuild's median wall time is at most the prototype's for each project

### Requirement: Gates in the environment at hand
A performance gate SHALL run in the environment available when it is reached, which is now the
development Mac against builder over ssh. Each further environment (modern machines, other
clients and hosts, a LAN, more cores) SHALL repeat the gate in a task of its own, which SHALL NOT
block a milestone.

#### Scenario: Gate reached
- **WHEN** a milestone's gate is checked and no modern machine is available
- **THEN** it runs from the development Mac to builder, and a later-environment task stays open
  for each environment that is still missing

### Requirement: Defaults follow the machine
Defaults that depend on the machine, such as the ssh cipher order, the codec and thread counts,
SHALL come from measurements of the machine's class or from the running session, never from a
constant tuned on one machine. A class without measurements SHALL get the defaults of the tools
rbuild relies on.

#### Scenario: Unmeasured machine
- **WHEN** rbuild runs on a machine whose CPU and ssh build have no measurements in rbuild
- **THEN** ssh keeps OpenSSH's own cipher order, and the codec choice follows the rates measured
  during the session

### Requirement: Nothing installed system-wide
In one-shot and persistent modes, rbuild SHALL need no root on the build host: its agent SHALL run
from the user's home directory, and rbuild SHALL NOT install system packages. Server and cluster
modes SHALL need root only for setup that `rbuild-server check` lists.

#### Scenario: Install the agent
- **WHEN** `rbuild --install builder` runs
- **THEN** the agent is copied under the user's home directory on builder, and nothing outside it
  changes
