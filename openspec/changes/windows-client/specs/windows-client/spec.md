## ADDED Requirements

### Requirement: Native Windows client
rbuild and its local daemon SHALL run natively on Windows 10 (1809 or later) and Windows 11, on
x86-64 and arm64, against trees on NTFS and ReFS volumes, with Windows' OpenSSH client and without
WSL or administrator rights. A build SHALL give the same results as from a Mac.

#### Scenario: Build from Windows
- **WHEN** `rbuild builder -- make` runs on Windows 11 in a tree on an NTFS volume
- **THEN** the build runs on builder, its outputs land in the local tree, and rbuild exits with
  the build's exit code

#### Scenario: No administrator rights
- **WHEN** rbuild runs as a standard Windows user
- **THEN** every one-shot and persistent-mode feature works

### Requirement: The tree stays inside
The client SHALL NOT follow symlinks, junctions or other reparse points out of the tree. Junctions
and reparse points other than symlinks SHALL appear on the build host as empty, read-only
directories.

#### Scenario: Junction out of the tree
- **WHEN** the tree holds a junction to `C:\Users` and the build lists it
- **THEN** the build sees an empty directory, and nothing under `C:\Users` is read

### Requirement: Executable files
A file SHALL be executable on the build host when git's index records it as executable or its path
matches the `exec` patterns in rbuild's configuration, and SHALL NOT be executable otherwise.

#### Scenario: Wrapper script from git
- **WHEN** the tree is a git checkout whose index records `gradlew` with mode 100755, and the build
  runs `./gradlew build`
- **THEN** the script runs on the build host

### Requirement: Results Windows cannot hold
When the build creates a name Windows cannot hold, such as a reserved device name, a forbidden
character, a trailing dot or space, or two names that differ only in case, rbuild SHALL exit 70 and
list the paths, even if the build succeeded. It SHALL apply every other result.

#### Scenario: Reserved name
- **WHEN** the build creates `aux.txt` and `out.txt` in the tree
- **THEN** `out.txt` lands in the local tree, and rbuild exits 70 naming `aux.txt`

### Requirement: Changes detected on Windows
The client SHALL detect changes between runs through the volume's USN journal, read without
administrator rights, in the session's first messages. On a volume without a readable journal it
SHALL fall back to a bulk check of kept metadata.

#### Scenario: Warm start on Windows
- **WHEN** a second run starts on Windows after 10 local edits in an NTFS tree
- **THEN** the build starts within the session setup time plus half a round trip, and the edits
  are visible

#### Scenario: Volume without a journal
- **WHEN** a file is edited between two runs in a tree on an exFAT volume
- **THEN** the second run sees the new content, and the statistics show the bulk check

### Requirement: Console behaviour
Ctrl-C in the console SHALL reach the build as SIGINT. Output written to a console SHALL show
UTF-8 text correctly whatever the console's code page; output to a pipe or file SHALL be the
build's bytes unchanged.

#### Scenario: Ctrl-C on Windows
- **WHEN** the user presses Ctrl-C during a build started from Windows Terminal
- **THEN** the build's processes receive SIGINT, and within 2 seconds rbuild exits with no
  process left on the build host

#### Scenario: UTF-8 output
- **WHEN** the build prints `größe ✓` and rbuild runs in a console with code page 437
- **THEN** the console shows `größe ✓`, and with output redirected to a file the file holds the
  build's UTF-8 bytes
