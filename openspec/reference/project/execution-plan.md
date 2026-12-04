# rbuild — execution plan

The order of work across all changes. It is not a spec: what is built is in `openspec/specs/`, the
work in progress is its change in `openspec/changes/`, and progress is that change's `tasks.md`.

OpenSpec (1.14.3) has no plan that spans changes. A change's `tasks.md` orders the work inside that
change only, and `references:` in `config.yaml` names other OpenSpec repositories (stores) whose
specs are read, not documents. So the order lives here, in `openspec/reference/`, outside the changes.

## Rules

- A step starts when everything in its "Needs" column is done. No step needs a later one.
- A step ends at its gate. A failed gate stops the steps that need it, not the others.
- ssh comes first: when two steps could run, the one on the ssh path goes first.
- Gates run in the environment at hand: now the development Mac against builder over ssh, where
  rbuild must be faster than `sshfs/rbuild`. Each change has a "Later environments" group (modern
  machines, an open port, a LAN, more cores, other clients and hosts) that repeats its gates when
  those exist; it blocks no step (see "Later environments" below).
- Nothing is installed on a build host without asking the user. "From the user" lists what a step
  waits for; a step waiting on it never holds up the ssh path.
- A change's proposal names its steps here. A commit that changes a step changes its row too.
- No status column: progress is the change's `tasks.md`. Rows name their change; once a change is
  archived, its row names the archive.
- A change is archived when its last task is done, so the main specs state only what is built.
  native-protocol spans M1–M6 and is archived after its task 10.2. Open later-environment tasks
  of an archived change move to `open-tasks.md` next to this file. To get a milestone into the main
  specs sooner, split its requirements into a change of its own when the milestone starts.

## Steps

| # | Step | Change, tasks | Needs | Gate | From the user |
|---|---|---|---|---|---|
| S0 | Prototype | `sshfs/` | — | its 14 smoke checks pass on builder [v] | — |
| S1 | Groundwork: workspace and Linux build, FUSE checks, Nagle, FSEvents and `notify`, corpus, cipher costs | native-protocol 1.1–1.6 | — | the [?] facts of D3, D4, D10, D11, D14 and D20 checked; corpus chosen (D27) and baseline table recorded | approval of the corpus (1.5) |
| S2 | Wire format | native-protocol 2.1–2.4 | S1's task 1.1 | property tests; 10 minutes of fuzzing without a crash | — |
| S3 | Link: scheduler, compression, pacing, ssh launcher | native-protocol 3.1–3.6 | S2 | 3.5: the tree-transport latency and rate scenarios on builder | — |
| S4 | Local tree server, local platform layer, tree identity | native-protocol 4.1–4.5 | S2 | tests on case-insensitive APFS and on a case-sensitive volume; the "Tree identity" scenarios | — |
| S5 | Remote file system behind the remote platform layer (Linux); command, output and signals (M1) | native-protocol 5.1–5.9 | S3, S4 | 5.9: faster than `sshfs/` on every corpus project from the development Mac to builder | — |
| S6 | Metadata cache and kept outputs (M2) | native-protocol 6.1–6.7 | S5 | 6.7 | — |
| S7 | Predictive push (M3, M4) | native-protocol 7.1–7.7 | S6 | 7.3 (M3) and 7.5 | — |
| S8 | Sockets without ssh, trusted mode, LAN profile (M5) | native-protocol 8.1–8.9 | S5 | 8.1–8.6 and 8.8, over an ssh-forwarded port to builder | — |
| S9 | Scale-out where gates call for it, overlayfs check, `LD_PRELOAD` fast path, QUIC decision (M6) | native-protocol 9.1–9.8 | S5; 9.3 and 9.4 also S8 | 9.1–9.8 on builder | — |
| S10 | Integration: native by default, the future of `sshfs/` | native-protocol 10.1–10.2 | S7 | 10.2, then native-protocol is archived | — |
| S11 | Persistent mode | persistent-mode 1.1–5.2 | S7; 4.3 also S8 | 5.2 | the JVM build tool and project (1.1) |
| S12 | Server mode: several isolated clients of one user (Linux backend) | server-mode 1.1–5.2 | S11; 3.2 also S8 | 5.1 and 5.2 on builder | lingering and cgroup delegation on builder, if task 1.1 finds them missing |
| S13 | Cluster mode | cluster-mode 1.1–4.2 | S12 | 4.2 on two servers on builder | — |
| S14 | Windows client | windows-client 1.1–4.2 | S5; 4.1 also S11 | 3.1, and 4.1 for persistent mode | a Windows 11 machine; until then the step waits, and blocks nothing |
| S15 | Tool integration: presets, shims, persistent scratch, checks and scans, kernel and FreeBSD builds | tool-integration 1.1–4.4 | S5; group 4 also S7 and S16's task 2.2 | 3.4; 4.2 and 4.3 for large trees | a Linux kernel and a FreeBSD src checkout on a case-sensitive local volume |
| S16 | Build environments: images, packages, toolchains, cross targets | build-environments 1.1–4.6 | S5; 4.4 also S12 | 4.6 | — |
| X | Checks across modes, and the README | project-requirements 1.1–2.1 | at the gates below | below | — |

Critical path: S1 → S2 → S3 → S5 → S6 → S7 → S11 → S12 → S13. S4 runs beside S3.

## Running side by side

- After S1's task 1.1: tasks 1.2–1.6 are independent of each other; 1.4 and 1.6 need no build.
- After S2: S3 and S4.
- After S5: S6 and S7 are the ssh path and go first. S8 and S9's measurements (9.1, 9.2) need
  only S5, so they run beside S6 and S7 when there is room, or when the ssh path waits.
- S10's task 10.1 (`rbuild --install`) can be done any time after S5.
- S15 (tools) and S16 (environments) need only S5 and run beside S6 and S7, after the ssh path's
  current step; S16's image provider (2.2) comes before S15's group 4.
- S14 (Windows) needs only S5. It runs beside S6 and S7 when there is room, and never ahead of
  the ssh path; its group 4 waits for S11.

## Later environments

Each change's last task group repeats its gates where we cannot run them now. They block no step;
a task here starts when its environment exists, which the user provides.

| Environment | Tasks |
|---|---|
| Apple Silicon Mac, modern Intel machine | native-protocol 11.1, 11.2; persistent-mode 6.1; tool-integration 5.3 |
| A build host with an open port | native-protocol 11.3; persistent-mode 6.2 |
| A LAN host | native-protocol 11.4 |
| A many-core host | native-protocol 11.5; server-mode 6.1; tool-integration 5.1 |
| FreeBSD and macOS build hosts | native-protocol 11.6; persistent-mode 6.3; server-mode 6.2, 6.3; tool-integration 5.2; build-environments 5.2 |
| A KubeVirt VM | native-protocol 11.8 |
| A host with root and Linux 6.14+ | native-protocol 11.9, 11.10 |
| Linux client, Linux arm64 build host | native-protocol 11.7; build-environments 5.1 |
| A fleet of three hosts | cluster-mode 5.1 |
| Windows 11 machine | windows-client (step S14) |
| All of the above, pair by pair | project-requirements 1.5 |

## Checks along the way

| Check | Runs at |
|---|---|
| project-requirements 1.4: older profile against `sshfs/rbuild` | S5's gate, again at S7, S8 and S11 |
| project-requirements 1.1: same results in every mode and transport | S5 (the ssh baseline), S8, S11, S12, S13, S14 |
| project-requirements 1.2: no tree content at rest | S5, S6, S11, S12 |
| project-requirements 1.3: metrics | S11 (daemon), S12 (server), S13 (coordinator) |
| project-requirements 1.5: platform matrix | after S5 once its hosts exist, again at S10 and S14 |
| project-requirements 2.1: top-level README | S10, then updated with each mode |

## How a step runs

1. Read the step's tasks, the design decisions they name and the specs they verify. Check the
   [?] facts the step depends on first.
2. Implement in task order. `openspec instructions apply --change <change>` gives the agent the
   change's context. A task is ticked only when its verification has passed.
3. Record measurements in the change's `design.md` as [v], with how and when.
4. Run the gate and the checks that fall on it; record the gate's table in `design.md`.
5. Run `openspec validate <change> --strict` before each commit that touches the change.
6. When a change's last task is done, `openspec archive <change>`, and name the archive in the
   step's row.
