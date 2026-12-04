# Design: container hosts

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

native-protocol already reaches hosts through connect commands such as `docker exec -i` and
`kubectl exec -i`, and through forwarded ports (D26), but the container must exist first and hold
the agent. build-environments runs OCI images on a host without a daemon (E3). This change starts
the container itself, wherever the user already runs containers.

## Goals / Non-Goals

Goals: `rbuild dock -- make` and `rbuild k8s -- make` with nothing running beforehand; the same
results as an ssh host; containers that cost nothing while no build runs; incremental builds
across container restarts.

Non-goals: managing clusters or node pools (autoscalers do that); a scheduler of rbuild's own
(cluster-mode is for fleets of rbuild servers); Windows containers.

## Decisions

### C1. Configuration

```toml
[hosts.dock]
provider = "docker"            # or "podman"; the CLI found on PATH, or `cli = [...]`
image = "rust:1-bookworm"      # or the tree's [env] base (build-environments E1)
cpus = 8
memory = "16g"
idle = "30m"                   # removed after this long without a build; "0" = one-shot

[hosts.k8s]
provider = "kubernetes"
context = "dev"                # kubectl context; default the current one
namespace = "builds"
image = "rust:1-bookworm"
cpus = 16
memory = "32Gi"
node_selector = { "kubernetes.io/arch" = "amd64" }
idle = "30m"
```

- The provider CLIs are run as the user has them: their contexts, credentials and config files.
  rbuild links no Docker or Kubernetes client library.
- `docker_host`/`DOCKER_HOST` and remote Docker contexts work as with `docker` itself, so a Docker
  daemon on another machine is a host too.

### C2. Lifecycle

- Name: `rbuild-<user>-<host entry>-<short hash of the settings>`, labelled
  `rbuild.dev/owner=<user>` and `rbuild.dev/host=<entry>`. A changed image or limit gives a new
  name, so a stale container is never reused.
- First build: create and start the container (Docker: `docker run -d` with the image and
  `sleep infinity` as the command; Kubernetes: a bare Pod, `restartPolicy: Never`, command
  `sleep infinity`), wait until it runs, copy the agent in (C3), then connect as to any host.
- Warm: later builds find it by name and connect at once. Several builds share it, each in its own
  session (native-protocol), as on any host.
- Idle: the agent records the end of its last session; a build that finds the container idle past
  `idle` removes it first and starts a new one, and `rbuild --gc` removes idle ones. Kubernetes
  pods also get `activeDeadlineSeconds` as a cap (default 24 h), so a forgotten pod ends.
- `idle = "0"`: one-shot, the container is removed when the build ends.
- Start times: Docker about 1 s with a local image (est.), Kubernetes 2–30 s depending on
  scheduling and the image pull [?] tasks 2.2 and 3.3; `rbuild --stats` shows the start as its own
  phase, and `rbuild warm HOST` starts one ahead.

### C3. The agent in any image

- The agent is the static musl binary (native-protocol D14), so it runs in any Linux image,
  whatever its libc, with no shell needed in the image.
- Docker: `docker cp` of the binary into the container's `/tmp/rbuild/`. Kubernetes: an init
  container from a tiny rbuild image copies it into an `emptyDir`, or, where no rbuild image is
  allowed, `kubectl exec -i` writes it through `cat` when the image has a shell [?] task 3.1.
- Architecture: the agent matches the node's (`uname -m` through exec, or the node's
  `kubernetes.io/arch`).

### C4. The data path

- Default: the provider's exec stream as the connect command (native-protocol D26):
  `docker exec -i <name> /tmp/rbuild/rbuild agent`, `kubectl exec -i <pod> -c build -- ...`.
  Lanes open more exec streams.
- Faster: the agent's listener in the container (native-protocol D17) behind a forwarded port
  (`kubectl port-forward`, or a published Docker port bound to loopback), with keys exchanged
  through the exec stream at start. `kubectl port-forward` goes through the API server; for large
  builds a Service or the pod's IP reached directly is faster [?] task 3.3.
- The tree is never copied into the image or the volume: the agent serves it through FUSE as on
  any host.

### C5. FUSE in containers

| Runtime | What the container needs | Notes |
|---|---|---|
| Docker (rootful) | `--device /dev/fuse --cap-add SYS_ADMIN --security-opt apparmor=unconfined` | the default seccomp profile allows `mount` with `CAP_SYS_ADMIN` [?] task 2.1 |
| Podman (rootless) | `--device /dev/fuse`; the container's user namespace gives it `CAP_SYS_ADMIN` there | no root anywhere [?] task 2.1 |
| Docker Desktop (macOS, Windows) | as rootful Docker; FUSE runs in Docker's Linux VM | the build runs in that VM, close to the user's machine: useful for Linux builds on a Mac |
| Kubernetes | `/dev/fuse` from a device plugin (a FUSE or generic device plugin) and `SYS_ADMIN`, or a user-namespaced pod (`hostUsers: false`, Kubernetes 1.33+) with the device | without either, a privileged pod, which rbuild uses only when `privileged = true` is set [?] task 3.2 |
| OpenShift | as Kubernetes, plus a SecurityContextConstraints that allows the device and capability | an administrator's step |

- Inside the container the agent mounts in its own mount namespace as on a host (native-protocol
  D23); the container is the outer isolation.
- `rbuild --explain HOST` starts a probe container and lists what is missing, with the flags or
  the manifest fields that add it.

### C6. Volumes for work directories

- The tree's work directory (`~/.rbuild/work/<tree id>/`: scratch, metadata cache, kept outputs;
  native-protocol D24, D25) is a volume per host entry and tree: a Docker volume, or a
  PersistentVolumeClaim with `storage_class` and `storage` from the host entry. A new container
  mounts it, so incremental builds survive restarts.
- Scratch stores (tool-integration T10) apply: `tmpfs` is an in-memory `emptyDir` or `--tmpfs`;
  `encrypted` needs fscrypt on the volume's file system, which few CSI drivers give [?].
- Without a volume class (a cluster that allows none), the work directory lives in the pod's
  `emptyDir` and is lost with the pod; rbuild says so.
- `rbuild --forget HOST` deletes the tree's volume.

### C7. Environments

- The image is the build environment. With an `[env]` declaration (build-environments E1), the
  provider uses its base image, and its packages and toolchains are installed as in E3/E4 inside
  the container into the volume's store, keyed by environment id, so the next container reuses
  them.
- An image built ahead (`rbuild env image` writing an OCI image with the environment baked in) is a
  later option.

## Risks / Trade-offs

- [Containers left running cost money] → idle removal, `activeDeadlineSeconds`, labels for
  `kubectl delete -l rbuild.dev/owner=...`, and `rbuild --gc`.
- [FUSE needs privileges clusters often refuse] → the probe names the missing piece; user-
  namespaced pods with a device plugin keep the pod unprivileged.
- [Exec streams through the API server are slow] → forwarded ports or direct pod addresses for the
  lanes (C4).
- [Cold starts] → warm containers, `rbuild warm`, and image pulls cached on nodes.

## Migration Plan

1. Docker and Podman provider on the development Mac (Docker Desktop) and on a Linux host with
   rootless Podman.
2. Kubernetes provider on a cluster the user names.
3. Volumes, environments, idle removal.
4. Gate: the smoke suite through each provider.

## Open Questions

- Which cluster, namespace and storage class for the Kubernetes tasks, and whether it gives pods
  `/dev/fuse`?
- Should rbuild publish a tiny image for the init container (C3)?
