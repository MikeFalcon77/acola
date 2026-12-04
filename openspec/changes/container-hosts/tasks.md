# Tasks

Needs native-protocol's M1 (step S17 in `openspec/reference/project/execution-plan.md`); C7 also
build-environments' E1. Function is checked with the smoke suite (native-protocol task 1.7);
corpus runs wait for the user's confirmation.

## 1. Groundwork

- [ ] 1.1 Provider interface in the client (create, find by name, exec stream, copy, remove, volumes) over the `docker`, `podman` and `kubectl` CLIs; verify with a fake CLI in tests

## 2. Docker and Podman

- [ ] 2.1 FUSE in containers (design.md C5): the agent mounts inside rootful Docker (Docker Desktop on the development Mac) and rootless Podman (a Linux host); record the flags each needs in C5 with [v]
- [ ] 2.2 Docker/Podman provider: naming and labels, `docker cp` of the agent, exec stream as the connect command, idle removal, `rbuild --gc`, `rbuild warm`; verify the "First build with Docker", "Warm builder" and "Idle builder" scenarios, and record start times in C2
- [ ] 2.3 Volumes per tree (C6); verify the "Incremental build after a restart" scenario

## 3. Kubernetes

- [ ] 3.1 Pod manifest: limits, node selector, init container or exec copy of the agent, `activeDeadlineSeconds`; verify on the cluster the user names
- [ ] 3.2 FUSE in pods (C5): device plugin, user-namespaced pods, privileged only when set; `rbuild --explain` with a probe pod; verify the "Pod without /dev/fuse" scenario
- [ ] 3.3 Data path (C4): exec stream, then a forwarded port and the pod's address to the agent's listener; verify the "Pod on Kubernetes" scenario and record the link rate of each path in C4
- [ ] 3.4 PersistentVolumeClaims per tree (C6); verify the "Incremental build after a restart" scenario on the cluster

## 4. Environments and gate

- [ ] 4.1 `[env]` images and installs into the volume's store (C7); verify a second builder installs nothing
- [ ] 4.2 Gate: the smoke suite through Docker on the development Mac, rootless Podman on a Linux host, and the cluster; verify all pass, and `native/README.md` shows the three host entries
