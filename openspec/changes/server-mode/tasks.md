# Tasks

Starts after persistent-mode. Steps follow design.md, Migration Plan. Gates run now on a Linux build host
from an older Intel Mac client (`openspec/config.yaml` maps these kinds to what is available); group 6 repeats them in other environments and blocks no step.

## 1. Groundwork

- [ ] 1.1 On each Linux build host at hand, without changing anything: unprivileged user namespaces, the controllers in `/sys/fs/cgroup/user.slice/user-$UID.slice/user@$UID.service/cgroup.controllers`, the systemd version, lingering, `cgroup.kill`, and AppArmor's user-namespace restriction; verify each is recorded with [v] in design.md Context, and tell the user what is missing, without installing it

## 2. Server core

- [ ] 2.1 `acola-server run`, `check` and `init`: refusal to run as root, the prerequisite list with commands, the fallback without cgroup delegation (design.md D9); verify the "Started as root" and "No delegated controllers" scenarios
- [ ] 2.2 Session holders in their own user, mount, PID and cgroup namespaces, masked `~/.acola/`, per-client work directories, path sockets for lanes; verify both "Clients isolated" scenarios with two test clients
- [ ] 2.3 cgroup tree, per-client and per-build limits, `cgroup.kill` at build end; verify the "Memory limit" and "Double-forked process" scenarios
- [ ] 2.4 Admission, queue and clients served in turn, queue position on the client; verify the "Fair share" scenario
- [ ] 2.5 Drain; verify the "Build during a drain" scenario
- [ ] 2.6 One-shot and persistent sessions of several clients; verify the "Four clients" scenario on a Linux build host
- [ ] 2.7 Output stores per client (design.md D10): fscrypt keys per client and tree, added and removed with that tree's sessions; dm-crypt detection in `check`; verify on a Linux build host that one client's output directories are ciphertext while only another client has a session, or, where fscrypt is unavailable, that the fallback notice shows

## 3. Access

- [ ] 3.1 ssh bridge and ssh forwarding, client keys proved in the handshake, registration on first use over ssh; verify the "Bridge", "Forwarded socket" and "First use over ssh" scenarios, with `--ssh` and `--connect` commands as well as plain ssh
- [ ] 3.2 Direct TLS with registered client keys; verify the "Unregistered TLS key" scenario, and that a registered key maps to its client
- [ ] 3.3 `acola --key-gen`, `acola-server client add`, `disable` and `remove`; verify both "Revocation" scenarios

## 4. Metrics

- [ ] 4.1 Endpoints, health checks and the metric set (design.md D8); verify the server-metrics scenarios, and project-requirements task 1.3 for the server

## 5. Gate

- [ ] 5.1 Isolation: run project-requirements tasks 1.1 and 1.2 with two clients on one server, and the security-baseline "Another client of a server" scenario; verify all pass
- [ ] 5.2 Load: on a Linux build host, 4 clients build the corpus at the same time (counter: wall time per build, against one client alone); verify no build fails, the "Fair share" scenario holds under load, and record the table and the chosen default limits in design.md
- [ ] 5.3 Load on a many-core host: 8 clients build the corpus at the same time (counter: wall time per build, against one client alone); verify no build fails and the "Fair share" scenario holds, and set the default limits from the table in design.md

## 6. Later environments (no step waits for these)

- [ ] 6.1 FreeBSD backend (design.md D7): per-session directories and mounts, `RLIMIT_*`, `procctl(PROC_REAP_KILL)` at build end, usage per holder, and the weaker separation stated by `check`; verify "Reading another client's tree", "Nothing left behind" and task 5.1 on a FreeBSD host
- [ ] 6.2 macOS backend (D7): the same with process groups and `proc_pid_rusage`; verify "Reading another client's tree", "Nothing left behind" and task 5.1 on a macOS host
