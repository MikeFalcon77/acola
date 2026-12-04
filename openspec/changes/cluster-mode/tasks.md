# Tasks

Starts after server-mode. Steps follow design.md, Migration Plan. Gates run now with what
there is: a Linux build host and an older Intel Mac client (`openspec/config.yaml` maps these kinds to what is available); group 5 repeats them on a real fleet and blocks no step.

## 1. Coordinator and registration

- [ ] 1.1 `acola-coordinator init` and `run`: key, registry and audit log on disk; `server add`, `remove` and `list`; `client add` and `remove`; verify with tests that an unknown key leaves the registry unchanged, and the "Audit" scenario
- [ ] 1.2 `acola-server join`: TLS 1.3 with keys checked both ways, heartbeats, unhealthy after 3 missed, client list pushed to servers; verify the "Registered server", "Unknown key", "Wrong coordinator", "Server stops" and "New client" scenarios
- [ ] 1.3 Key rotation and removal; verify the "Remove" and "Rotate" scenarios

## 2. Selection and tickets

- [ ] 2.1 Selection (design.md D4): constraints, affinity ids, load, site, reservations, `acola --fleet-explain`; verify the server-selection scenarios against a simulated fleet of 50 servers, "Concurrent requests" included
- [ ] 2.2 Tickets and `require_ticket`, clock offsets in heartbeats; verify the "Forged or stale tickets" scenario, and record the chosen ticket lifetime in design.md D5
- [ ] 2.3 Client side: `@fleet` hosts, the coordinator over TLS or ssh forwarding, the signed fleet list, `KnownHostsCommand` for fleet servers, fleet pinning with `fleet.servers`; verify the "Build on the fleet", "Through ssh only" and "Unknown fleet server" scenarios on a test fleet
- [ ] 2.4 Remaining capacity (design.md D10): CPUs, speed index, load, PSI, memory and promised CPUs in heartbeats; demand from the tree's last builds; ranked candidate lists with a ticket each; verify the "Remaining capacity" and "Candidate list" scenarios against the simulated fleet, with unrelated load on some servers, and record the speed index's benchmark in design.md D10
- [ ] 2.5 Several servers in persistent mode (design.md D11): the daemon's connections and warm sessions on up to `fleet.connections` servers, selection per build, push to the active session only; verify the "Several servers in persistent mode" scenarios on the two-server test fleet, and record `fleet.move_factor` in design.md D11

## 3. Failures

- [ ] 3.1 Coordinator down: the cached list on clients, admission without tickets on servers after 15 s; verify the "Coordinator down" and "Coordinator stops during a build" scenarios, and record the fleet list's validity in design.md D7
- [ ] 3.2 A server lost during a persistent session: the daemon asks the coordinator again after the linger time; verify that the next build runs on another server with the same results

## 4. Metrics and gate

- [ ] 4.1 Coordinator metrics and health (design.md D8) and the servers' coordinator metrics; verify `promtool check metrics`, and project-requirements task 1.3 for the coordinator
- [ ] 4.2 Gate on a test fleet of two servers on one Linux build host (both under the user's account, with their own directories and ports) and the simulated fleet of task 2.1, with two clients building the corpus: verify project-requirements task 1.1 across the fleet, that at least 95% of second builds of a tree run on the server with its warm session, and that selection adds at most one round trip to the coordinator to a build's start (counter: time from acola's start to RUN); record the results in design.md

## 5. Later environments (no step waits for these)

- [ ] 5.1 Gate on a real fleet: three build hosts or more chosen with the user, one of them FreeBSD or macOS once those backends exist; verify task 4.2's checks across the fleet, and that a build asking for `linux` never lands on another system
