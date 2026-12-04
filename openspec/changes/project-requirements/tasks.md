# Tasks

These checks run once the modes they cover exist. Each mode's change adds its mode here as part of
its own final gate.

## 1. Cross-mode checks

- [ ] 1.1 Equivalence: a test that builds each corpus project (native-protocol task 1.5) from a clean tree in every mode and over every transport available, and compares the local tree by content hash and the exit code with the one-shot ssh run; verify it passes for every mode that exists
- [ ] 1.2 No tree content at rest: build a tree whose file names and contents hold a unique marker string in every mode, end the session, then search the build host's filesystems as root and check its swap (native-protocol D23); verify the marker is found only in the scratch directories, and record the build host's swap ([v]) in design.md P4
- [ ] 1.3 Metrics: after a corpus build whose file names and command line hold a marker string, scrape `/metrics` of the daemon, a server and the coordinator; verify `promtool check metrics` passes, the marker is in no output or default log, and a server has as many series after 100 builds as after 1
- [ ] 1.4 Older profile: from an older Intel Mac client to a build host with sshfs over a WAN link, build each corpus project 3 times with native acola and with `sshfs/acola` on the same day; verify native acola's median wall time is at most the prototype's for each project, and that the ported smoke suite passes
- [ ] 1.5 Platform matrix, one pair at a time as machines become available (an older Intel Mac client and a Linux x86-64 build host first); it blocks no milestone: run the ported smoke suite from an Apple Silicon Mac, a modern Intel machine, an older Intel Mac, a Linux x86-64 and a Linux arm64 machine, a Windows 11 x86-64 and a Windows 11 arm64 machine, against a Linux x86-64, a Linux arm64, a FreeBSD and a macOS build host; verify it passes on every pair, and that a host with Ubuntu 24.04's user-namespace restriction gets an error naming the sysctl and the AppArmor profile

## 2. Documentation

- [ ] 2.1 Top-level `README.md` (first written 2026-12-04 from the design): update it with each mode as it is built, with measured numbers and the commands as they work; verify every link resolves and every claim matches a spec or a [v] fact
