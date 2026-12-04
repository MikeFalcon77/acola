# Tasks

Starts after persistent-mode. Steps follow design.md, Migration Plan. Gates run now on builder (Linux) from the
development Mac; group 6 repeats them in other environments and blocks no step.

## 1. Groundwork

- [ ] 1.1 On builder, without changing anything: `newuidmap` and `newgidmap`, `/etc/subuid` and `/etc/subgid`, cgroup v2 and the systemd version, `cgroup.kill`, and AppArmor's user-namespace restriction; verify each is recorded with [v] in design.md Context, and tell the user what is missing, without installing it

## 2. Server core

- [ ] 2.1 `rbuild-server run`, `check` and `init`: refusal to run as root, the prerequisite list with commands; verify both "Own unprivileged account" scenarios
- [ ] 2.2 Tenant uid ranges, session holders mapped with `newuidmap`, per-tenant directories, path sockets for lanes; verify both "Tenants isolated" scenarios with two test tenants
- [ ] 2.3 cgroup tree, per-tenant and per-build limits, `cgroup.kill` at build end; verify the "Memory limit" and "Double-forked process" scenarios
- [ ] 2.4 Admission, queue and tenants served in turn, queue position on the client; verify the "Fair share" scenario
- [ ] 2.5 Drain; verify the "Build during a drain" scenario
- [ ] 2.6 One-shot and persistent sessions of several tenants; verify the "Four tenants" scenario on builder

## 3. Access

- [ ] 3.1 Own-account bridge and ssh forwarding, tenant from the peer uid; verify the "Own account", "Forwarded socket" and "Unknown uid" scenarios
- [ ] 3.2 Service account: `rbuild-server bridge --tenant`, `rbuild-server authorized-keys` for `AuthorizedKeysCommand`, the `sshd_config` block printed by `init`; verify the "Service account" and "Add a tenant" scenarios on a test host the user sets up
- [ ] 3.3 Direct TLS with tenant keys; verify the "Unregistered TLS key" scenario, and that a registered key maps to its tenant
- [ ] 3.4 `rbuild --key-gen`, `rbuild-server tenant add`, `disable` and `remove`; verify both "Revocation" scenarios

## 4. Metrics

- [ ] 4.1 Endpoints, health checks and the metric set (design.md D7); verify the server-metrics scenarios, and project-requirements task 1.3 for the server

## 5. Gate

- [ ] 5.1 Isolation: run project-requirements tasks 1.1 and 1.2 with two tenants on one server, and the security-baseline "Another tenant on a shared server" scenario; verify all pass
- [ ] 5.2 Load: on builder, 4 tenants build the corpus at the same time (counter: wall time per build, against one tenant alone); verify no build fails, the "Fair share" scenario holds under load, and record the table and the chosen default limits in design.md

## 6. Later environments (no step waits for these)

- [ ] 6.1 Load on a many-core host: 8 tenants build the corpus at the same time (counter: wall time per build, against one tenant alone); verify no build fails and the "Fair share" scenario holds, and set the default limits from the table in design.md
- [ ] 6.2 FreeBSD backend (design.md D9): `rbuild-server-helper`, a uid and a jail per tenant session, `rctl` limits, jail removal at build end, usage from `rctl -u`; verify the build-server scenarios that the backend can meet on a FreeBSD host, and task 5.1
- [ ] 6.3 macOS backend (D9): the helper, a local user per tenant, `RLIMIT_*`, ending a uid's processes, usage per uid, and the weaker separation stated by `rbuild-server check`; verify "Reading another tenant", "Nothing left behind" and task 5.1 on a macOS host
