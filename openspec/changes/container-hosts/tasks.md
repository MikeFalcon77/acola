# Tasks

Needs native-protocol's M1 (step S17 in `openspec/reference/project/execution-plan.md`); C7 also
build-environments' E1.

## 1. Groundwork

- [ ] 1.1 Launchers (design.md C1): `start` and `stop` per host entry, the `docker`, `podman` and `kubernetes` presets over their CLIs, and `--install` and `--pair` over any connect stream; verify with a fake CLI in tests and the "Own start command" scenario

## 2. Docker and Podman

- [ ] 2.1 FUSE in containers (design.md C5): the agent mounts inside rootful Docker (Docker Desktop on the development Mac) and rootless Podman (a Linux host); record the flags each needs in C5 with [v]
- [ ] 2.2 Docker/Podman presets: naming and labels, the agent as main process with `--exit-idle` from the volume, exec stream as the connect command, idle exit (C2), `rbuild --gc`, `rbuild warm`; verify the "First build with Docker", "Warm builder" and "Idle builder" scenarios, and record start times in C2
- [ ] 2.3 The volume as the agent's home (C6); verify the "Incremental build after a restart" scenario

## 3. Kubernetes

- [ ] 3.1 Job manifest (one pod, `backoffLimit: 0`, `ttlSecondsAfterFinished: 0`): limits, node selector, the agent from the volume or an init container, `activeDeadlineSeconds`; verify on the cluster the user names
- [ ] 3.2 FUSE in pods (C5): device plugin, user-namespaced pods, privileged only when set; `rbuild --explain` with a probe pod; verify the "Pod without /dev/fuse" scenario
- [ ] 3.3 Data path (C4): exec stream, then a forwarded port and the pod's address to the agent's listener; verify the "Pod on Kubernetes" scenario and record the link rate of each path in C4
- [ ] 3.4 PersistentVolumeClaims per host entry (C6), node-local where the cluster has them, and fscrypt on the volume where the driver allows; verify the "Incremental build after a restart" scenario on the cluster and record the attach time in C2

## 4. Environments and gate

- [ ] 4.1 `[env]` images and installs into the volume's store (C7); verify a second builder installs nothing
- [ ] 4.2 Gate: the smoke suite through Docker on the development Mac, rootless Podman on a Linux host, and the cluster; verify all pass, and `native/README.md` shows the three host entries
