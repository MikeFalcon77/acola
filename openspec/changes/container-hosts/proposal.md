# Proposal: container hosts

## Why

A build host today is a machine the user reaches over ssh or a connect command, and it must exist
before the build. Many teams have Docker on a workstation or a Kubernetes cluster instead, with
capacity that should be used only while builds run. rbuild should start a builder there on demand,
build, and remove it when it is no longer used, with the same command and results as any host.

## What Changes

- Launchers: `start` and `stop` commands next to native-protocol D26's `connect` and `forward`,
  with presets for Docker, Podman and Kubernetes that start a builder from an image on the first
  build; the agent is its main process and ends it after its idle limit.
- The agent and its keys reach a launched host as any host's do (`--install`, `--pair`, over any
  connect stream); any Linux image works, and the image is the build environment.
- A volume per host entry is the agent's home, so a new builder keeps incremental builds.
- FUSE inside containers: rbuild checks it and names what is missing.

## Capabilities

### New Capabilities

- `container-hosts`: launchers, lifecycle, the agent in any image, volumes, FUSE requirements.

### Modified Capabilities

- `tree-transport` (native-protocol): `start`, `stop` and `start_timeout` per host next to
  `connect` and `forward`; `--install` and `--pair` over any connect stream, not only ssh.

## Impact

- Code: launchers in the client, using the `docker`, `podman` and `kubectl` command-line tools the
  user already has (no client libraries, the user's contexts and credentials as they are).
- Step S17 in `openspec/reference/project/execution-plan.md`.
