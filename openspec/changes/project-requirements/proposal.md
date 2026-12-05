# Proposal: project requirements

## Why

acola has one change in flight (`native-protocol`) and three modes ahead: persistent, shared
server and cluster. The requirements that hold across all of them, and the reasons acola exists
next to existing tools, were only in conversation. They belong in specs that every change is
checked against.

## What Changes

- Project-wide requirements as specs: platforms and hardware profiles, operating modes, a security
  baseline, and observability.
- Hardware profiles: modern machines (Apple Silicon Macs, modern Intel machines) set the
  performance targets. Older machines, like the 2020 Intel MacBook used for development, are
  supported: every feature works, defaults follow measurements of that class, and acola is never
  slower there than the sshfs prototype.
- `openspec/reference/project/requirements.md`, a living document outside the changes: the
  requirements overview, and the comparison with existing projects and products, with what acola
  takes from them.
- The roadmap: `native-protocol`, then `persistent-mode`, `server-mode` and `cluster-mode`,
  ordered step by step in `openspec/reference/project/execution-plan.md`.
- Compatibility across releases as a hard requirement (P8): every acola component works with
  older and newer releases of the others within a support window, in both directions.
- Cross-mode checks (same results in every mode, no tree content at rest, no file names in
  metrics) as tasks that run once the modes exist.

## Capabilities

### New Capabilities

- `platform-support`: local and build-host platforms, and hardware profiles.
- `operating-modes`: one-shot, persistent, server and cluster modes, and what holds in all
  of them.
- `security-baseline`: encryption, authentication, keys, isolation and data at rest, in every
  mode.
- `observability`: client statistics and Prometheus metrics of long-running components.

### Modified Capabilities

None: the project has no specs yet.

## Impact

- Specs and design for the whole project; code comes with the other changes.
- `openspec/reference/project/`: the requirements document and the execution plan: documents that
  span changes, kept outside them.
- `openspec/config.yaml` keeps a short summary for generating artifacts, and points to the
  reference documents.
- `native-protocol` gets the older-profile check in its M1 gate.
