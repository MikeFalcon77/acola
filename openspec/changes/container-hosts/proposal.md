# Proposal: container hosts

## Why

A build host today is a machine the user reaches over ssh or a connect command, and it must exist
before the build. Many teams have Docker on a workstation or a Kubernetes cluster instead, with
capacity that should be used only while builds run. rbuild should start a builder there on demand,
build, and remove it when it is no longer used, with the same command and results as any host.

## What Changes

- Host providers `docker` (also Podman) and `kubernetes`: a host entry names an image and limits
  instead of an address; rbuild starts a container or pod for it on the first build, reuses it
  while it is warm, and removes it after an idle time.
- The agent is the static Linux binary, copied into any image, so no rbuild-specific image is
  needed; the image is the build environment (build-environments E1 declarations pick it).
- The data path is the provider's own stream (`docker exec -i`, `kubectl exec -i`), as a connect
  command (native-protocol D26), or a forwarded port to the agent's listener for lanes and direct
  sockets.
- Work directories (scratch, metadata cache, kept outputs) live in a volume per tree (a Docker
  volume, a PersistentVolumeClaim), so a new container keeps incremental builds.
- FUSE inside the container: `/dev/fuse` and the right to mount, which differs by runtime; rbuild
  checks it and names what is missing.

## Capabilities

### New Capabilities

- `container-hosts`: providers, lifecycle, the agent in any image, volumes, FUSE requirements.

### Modified Capabilities

None.

## Impact

- Code: providers in the client, using the `docker`, `podman` and `kubectl` command-line tools the
  user already has (no client libraries, the user's contexts and credentials as they are).
- Clusters: a namespace the user may create pods in, and a way to give pods `/dev/fuse` (a device
  plugin, or user-namespaced pods with the device); an administrator's step where the cluster
  lacks it.
- Step S17 in `openspec/reference/project/execution-plan.md`.
