# Design: container hosts

Marks: **[v]** checked, with how and when; **[?]** still to check, with the task that checks it.
Numbers marked "est." are estimates to be replaced by measurements.

## Context

native-protocol already reaches hosts through connect commands such as `docker exec -i` and
`kubectl exec -i`, and through forwarded ports (D26), but the host must exist first and hold the
agent. build-environments runs OCI images on a host without a daemon (E3). This change lets rbuild
start the host itself, wherever the user already runs containers, by adding start and stop
commands to D26's connect commands, with presets for Docker, Podman and Kubernetes.

## Goals / Non-Goals

Goals: `rbuild dock -- make` and `rbuild k8s -- make` with nothing running beforehand; the same
results as an ssh host; builders that cost nothing while no build runs; incremental builds across
builder restarts.

Non-goals: managing clusters or node pools (autoscalers do that); a scheduler of rbuild's own
(cluster-mode is for fleets of rbuild servers); Windows containers.

## Decisions

### C1. Launchers

```toml
[hosts.dock]
launcher = "docker"            # or "podman", "kubernetes"
image = "rust:1-bookworm"      # or the tree's [env] base (C7)
cpus = 8
memory = "16g"
idle = "30m"                   # the agent's idle limit (C2); "0" = one-shot

[hosts.k8s]
launcher = "kubernetes"
context = "dev"                # kubectl context; default the current one
namespace = "builds"
image = "rust:1-bookworm"
cpus = 16
memory = "32Gi"
node_selector = { "kubernetes.io/arch" = "amd64" }

[hosts.vm]                     # any other launcher: the commands themselves
start = ["virtctl", "start", "-n", "builds", "vm1"]
stop = ["virtctl", "stop", "-n", "builds", "vm1"]
connect = ["virtctl", "ssh", "-n", "builds", "vmi/vm1", "--local-ssh=false", "--command"]
```

- A launcher extends native-protocol D26: next to `connect` and `forward`, a host entry may set
  `start` (run before the first connect when the host is not reachable; rbuild waits until a
  connect succeeds, up to `start_timeout`, default 120 s, and fails with the command's exit
  status and stderr when `start` fails or the time runs out) and `stop` (run on `rbuild --gc` or
  `--forget`). `docker`, `podman` and
  `kubernetes` are presets that fill in all four from `image`, the limits and the name (C2), so
  Nomad, LXD, a cloud VM or a KubeVirt VM need no code of their own.
- The CLIs run as the user has them: their contexts, credentials and config files. rbuild links no
  Docker or Kubernetes client library. `DOCKER_HOST` and remote Docker contexts work as with
  `docker` itself, so a daemon on another machine is a host too.
- `rbuild --install HOST` (D14) and `rbuild --pair HOST` (D17) run over any connect stream, not
  only over ssh, so a launched host gets the agent and the keys the same way as any other.

### C2. Lifecycle

- Name: `rbuild-<user>-<host entry>-<short hash of the settings>`, labelled
  `rbuild.dev/owner=<user>` and `rbuild.dev/host=<entry>`. A changed image or limit gives a new
  name, so a stale builder is never reused.
- The agent is the builder's main process, started as `rbuild agent --exit-idle <idle>`: it
  accepts sessions (one-shot, or persistent-mode's once that exists) and exits after `idle` with
  none, counted from its start until the first session arrives. Each connect (C4) runs
  `rbuild agent --attach`, which hands its stream to the main agent over its Unix socket in the
  home (as server-mode's `bridge` does), so every session is counted there. When it exits, the
  builder ends:
  Docker `--rm`; on Kubernetes a Job with one pod, `backoffLimit: 0` and
  `ttlSecondsAfterFinished: 0`, so no Completed pod keeps the name and a crash is not retried.
  Idle removal needs nothing on the client.
- First build: stop the entry's builders under other names that hold no session (they would
  keep the volume, C6), create the builder, put the agent in (C3), start it, then connect as to
  any host. Later builds find it by name and connect at once.
- `idle = "0"`: one-shot, the agent exits when the build ends.
- Backstops for builders whose agent never started or hangs: `rbuild --gc` removes the entry's
  builders that hold no session, and Jobs get `activeDeadlineSeconds` (default 24 h).
- Start times: Docker about 1 s with a local image (est.), Kubernetes 2–30 s depending on
  scheduling and the image pull, plus the volume's attach (C6) [?] tasks 2.2 and 3.3.
  `rbuild --stats` shows the start and the attach as their own phases, and `rbuild warm HOST`
  starts one ahead.

### C3. The agent in any image

- The agent is the static musl binary (native-protocol D14), so it runs in any Linux image,
  whatever its libc, with no shell needed in the image.
- It is kept in the volume (C6) by version and architecture and copied only when missing, as
  `--install` does (C1): Docker `docker create`, `docker cp`, `docker start`; a local Docker daemon
  bind-mounts the binary read-only instead. Kubernetes runs it from the volume, and an init
  container from a tiny rbuild image copies it there when it is missing [?] task 3.1.
- Architecture: by `uname -sm` as `--install` picks it, or the node's `kubernetes.io/arch` before
  the pod exists.

### C4. The data path

- Default: the launcher's exec stream as the connect command (native-protocol D26), running
  `rbuild agent --attach` (C2): `docker exec -i <name> ...`, `kubectl exec -i job/<name> -c build
  -- ...`. Lanes open more streams.
- Faster: the agent's listener (D17) through D26's `forward` (`kubectl port-forward`, or a
  published Docker port bound to loopback). `kubectl port-forward` goes through the API server;
  for large builds the pod's IP reached directly is faster [?] task 3.3.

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

### C6. A volume as the agent's home

- One volume per host entry is mounted as the agent's `~/.rbuild/`: work directories (scratch,
  metadata cache, kept outputs), the environment store (build-environments E6) and agent binaries
  (C3). The builder is then a host with a persistent home: D24's expiry, D25's cap and
  `rbuild --forget` apply unchanged.
- A Docker volume, or a PersistentVolumeClaim with `storage_class` and `storage` from the host
  entry. A node-local volume avoids the attach time of a network volume, which can exceed the pod
  start [?] task 3.4.
- Scratch stores (tool-integration T10) apply inside the container as on any host; `encrypted`
  needs fscrypt on the volume's file system, which few CSI drivers give [?] task 3.4.
- Without a volume class, the home lives in the pod's `emptyDir` and is lost with the pod; rbuild
  says so.

### C7. Environments

- Launched hosts are a column of build-environments E2: `base = "image:..."` is satisfied by
  starting the builder from that image; otherwise the entry's `image` runs, and E3/E4 apply inside
  it, installing into the volume's store (E6) so the next builder reuses them.
- An image built ahead (`rbuild env image` writing an OCI image with the environment baked in) is a
  later option.

## Risks / Trade-offs

- [Builders left running cost money] → C2.
- [FUSE needs privileges clusters often refuse] → C5's probe; user-namespaced pods.
- [Exec streams through the API server are slow] → C4.
- [Cold starts] → C2's `rbuild warm`, C6's node-local volumes.

## Migration Plan

The order of tasks.md groups 2–4: Docker and Podman, then Kubernetes, then environments and the
gate.

## Open Questions

- Which cluster, namespace and storage class for the Kubernetes tasks, and whether it gives pods
  `/dev/fuse`?
- Should rbuild publish a tiny image for the init container (C3)?
