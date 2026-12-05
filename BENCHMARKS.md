# Benchmarks

Measured build times. Every row is a clean build from a fresh checkout using every CPU of the builder.
Download caches (registries, modules, ~/.m2, npm, NuGet) are warm, except Bun's, which every
Bun run empties; build caches (Go's build cache, Gradle's compiled caches) always start empty. The
Build cache column says whether the row's download cache was warm or cold, or "—" for a row
with neither cache. The method and the corpus are in
[native-protocol design.md D27](openspec/changes/native-protocol/design.md#d27-benchmark-corpus-and-smoke-suite);
the project pins are in [native/bench/corpus.toml](native/bench/corpus.toml). "…" is queued, "—" is not
run. Percentages compare with the Local column, the baseline (for a range, its midpoint). ✅ marks an acola PoC time faster than reverse sshfs over the same link, or a pass where sshfs failed; ❓ marks a slower one. Measurements from 2026-12-04 and 2026-12-05.

## Machines and links

| Machine | CPU | Memory | OS | Disk |
|---|---|---|---|---|
| WAN client (Mac) | Intel Core i5-1038NG7 (4 cores, 8 threads, AES-NI) | 16 GiB | macOS 26.7, OpenSSH 10.5p1 with LibreSSL 3.3.6 | local SSD |
| LAN client (client VM) | 4 vCPUs (2 cores × 2 threads) on the builder's host and NUMA node | 8 GiB | Ubuntu 26.04.1, kernel 7.0, OpenSSH 10.2p1 with OpenSSL 3.5.5 | as the builder |
| Builder (builder VM) | 32 vCPUs (16 cores × 2 threads) of a 2 × Xeon Silver 4516Y+ host, pinned to whole cores on one NUMA node; AES-NI, VAES, AVX-512 | 64 GiB, 1 GiB hugepages on the same node | Ubuntu 26.04.1, kernel 7.0, OpenSSH 10.2p1 with OpenSSL 3.5.5 | 1 TB virtio-blk on an LVM thin pool on NVMe: 223K / 234K random 4 KiB read / write IOPS, 68 / 15 µs at depth 1, 1.9 / 3.3 GB/s sequential |

The VMs run on OpenShift Virtualization 4.22, with C6 off on their NUMA node's CPUs.

| Link | Path | Round trip | Throughput |
|---|---|---|---|
| WAN: Mac → builder | ssh through the cluster's API server (`virtctl ssh`) | 113 ms (median of 20 one-byte echoes) | … |
| LAN: client VM → builder | an SR-IOV VF on each VM, one port of a Mellanox (mlx5) NIC | 0.077 ms idle, 0.022 ms under load (ping) | … |

## Conclusions

LAN is the client VM to the builder, WAN the Mac to the builder; the times are in
[Benchmark results](#benchmark-results) below. Rows that keep their outputs on the builder's disk
(in `$obj` or `.acola-scratch`, the Kernel/world rows included) are apart from the rows under "No
local scratchdir", which write their outputs into the tree, so every output crosses the link.

### LAN, local scratchdir

- Every build takes 0–12% longer through acola PoC than Local: within 2% for acola itself,
  Protocol Buffers, Nushell, pydantic-core, both TypeScript builds and FreeBSD
  `kernel-toolchain` and `buildworld`; 4–5% for curl and Prometheus; 10–12% for FreeBSD
  `buildkernel` and both Linux builds.
- It is faster than LAN reverse sshfs on all 13 rows that both ran (on two of them, sshfs
  failed). The gap is widest where a build makes many small file-system calls: curl's
  `configure` (+4% against sshfs's +35%), Protocol Buffers (+2% against +40%) and both Linux
  builds (+12% against +61%). TypeScript with npm, slower than sshfs in a single run, is 6%
  faster in the median of 3 (footnote 6).
- FreeBSD `buildkernel` and `buildworld` complete through acola PoC and fail through sshfs.

### LAN, no local scratchdir

- git takes 18% longer than Local through acola PoC, against 77% through sshfs; JUnit 5 6%,
  against 14%.
- Jellyfin takes 47% longer, against 42% through sshfs (medians of 3, footnote 7).
- Apache Maven fails the same license check through sshfs and acola PoC (footnote 1).

### WAN, local scratchdir

- Every build completes through acola PoC, 14–559% longer than Local: 14–58% for acola itself,
  Protocol Buffers, pydantic-core, both TypeScript builds, Linux `allmodconfig` and FreeBSD
  `kernel-toolchain` and `buildworld`; 120–559% for curl, Nushell, Prometheus, Linux `defconfig`
  and FreeBSD `buildkernel`.
- It is faster than WAN reverse sshfs on all 8 rows that have a WAN sshfs time, by 1.4 to 14.5
  times. The gap is widest for curl (76 s against 750 s) and Protocol Buffers (72 s against
  1044 s).
- The Kernel/world rows have no WAN sshfs time.

### WAN, no local scratchdir

- git fails through acola PoC: the build completes, but its `git` binary does not reach the tree
  intact; with 8f64023 it arrives empty without an error (footnote 3).
- Apache Maven takes 430.0 s with 3bcc827, 1738% longer than Local, and passes the license
  check that fails over the LAN (footnote 1).
- JUnit 5's warm-up fails the same way as git with 1a17134 and 8f64023 (footnote 4); its re-run
  with 3bcc827 is queued.
- Jellyfin takes 1163.0 s with 8f64023, 3910% longer than Local; dotnet's own timing covers
  118.1 s of it. With the earlier build it took 473.0 s (footnote 7).
- These rows have no WAN sshfs time.

## Benchmark results

- **Mac**: the tree on the WAN client (Mac), built there directly, for comparison.
- **Local**: the tree on the builder's own disk, built there directly.
- **LAN reverse sshfs**: the tree on the client VM, built on the builder through the prototype
  (`sshfs/acola`).
- **WAN reverse sshfs**: the tree on the Mac, built on the builder through the prototype.
- **LAN acola PoC**: the tree on the client VM, built on the builder through native acola.
- **WAN acola PoC**: the tree on the Mac, built on the builder through native acola.

|  | Version |
|---|---|
| LAN sshfs | sshfs 3.7.3 with libfuse 3.18.2<br>OpenSSH 10.2p1 `sftp-server` |
| WAN sshfs | sshfs 3.7.3 with libfuse 3.18.2<br>OpenSSH 10.5p1 `sftp-server` |
| acola PoC | @ 7cbc3a2, 2026-12-04<br>@ 1a17134, 2026-12-05: LAN git, JUnit 5, Jellyfin and TypeScript with npm; WAN git and JUnit 5 also with the Mac client @ 7cbc3a2 (client code unchanged in 1a17134)<br>@ 8f64023, 2026-12-05: WAN git, JUnit 5 and Jellyfin<br>@ 3bcc827, 2026-12-05: WAN Apache Maven |

| Project | Build | Build cache | Mac | Local | LAN reverse sshfs | WAN reverse sshfs | LAN acola PoC | WAN acola PoC |
|---|---|---|---|---|---|---|---|---|
| acola PoC (`native/`) | `cargo build --release` | warm download | 96.8 s | 33.2 s | 34.1 s (+3%) | 54.0 s (+63%) | ✅ 33.3 s (+0%) | ✅ 38.0 s (+14%) |
| curl (v8.23.0) | configure, make | — | — | 23.4 s | 31.5 s (+35%) | 750.0 s (+3105%) | ✅ 24.4 s (+4%) | ✅ 76.0 s (+225%) |
| Protocol Buffers (v36.2) | CMake | — | — | 56.0 s | 78.6 s (+40%) | 1044.0 s (+1764%) | ✅ 56.9 s (+2%) | ✅ 72.0 s (+29%) |
| Nushell (v0.117.0) | Cargo | warm download | — | 183.4 s | 185.5 s (+1%) | 1887.0 s (+929%) | ✅ 184.2 s (+0%) | ✅ 404.0 s (+120%) |
| Prometheus (v3.16.0) | `go build` | warm download | — | 52.0 s | 55.3 s (+6%) | 1170.0 s (+2150%) | ✅ 54.5 s (+5%) | ✅ 296.0 s (+469%) |
| pydantic-core (v2.41.5) | maturin wheel | warm download | — | 104.8 s | 115.7 s (+10%) | 196.0 s (+87%) | ✅ 105.3 s (+0%) | ✅ 132.0 s (+26%) |
| TypeScript (v6.0.3) | npm, hereby | warm download | — | 18.5 s⁶ | 19.7 s (+6%)⁶ | 120.0 s (+549%) | ✅ 18.5 s (+0%)⁶ | ✅ 24.0 s (+30%) |
| TypeScript (v6.0.3) | Bun, hereby | cold | — | 15.4 s | 16.6 s (+8%) | 109.0 s (+608%) | ✅ 15.6 s (+1%) | ✅ 22.0 s (+43%) |
| **No local scratchdir** |  |  |  |  |  |  |  |  |
| git (v2.56.1) | make | — | — | 12.4 s | 21.9 s (+77%) | — | ✅ 14.6 s (+18%) | ❌ failed³ |
| Apache Maven (v3.10.2) | Maven, `-T 1C` | warm download | — | 23.4 s | ❌ failed¹ | — | ❌ failed¹ | 430.0 s (+1738%) |
| JUnit 5 (v5.14.5) | Gradle, `--parallel` | warm download | — | 123.3 s | 141.1 s (+14%) | — | ✅ 130.4 s (+6%) | ❌ failed⁴ |
| Jellyfin (v12.4) | .NET SDK 11 | warm download | — | 29.0 s⁷ | 41.3 s (+42%)⁷ | — | ❓ 42.6 s (+47%)⁷ | 1163.0 s (+3910%)⁷ |
| **Kernel/world** |  |  |  |  |  |  |  |  |
| Linux (v7.3.7) | `defconfig` | — | — | 105.2 s | 169.8 s (+61%) | — | ✅ 118.2 s (+12%) | 630.0 s (+499%) |
| Linux (v7.3.7) | `allmodconfig` | — | — | 1299.5 s | 2094.6 s (+61%) | — | ✅ 1453.0 s (+12%) | 2053.0 s (+58%) |
| FreeBSD CURRENT (@ b82b4c2, 2026-12-04) | `kernel-toolchain` through `make.py`, objdir `obj-GENERIC` | — | — | 354.6 s | 365.6 s (+3%) | — | ✅ 358.0 s (+1%) | 545.0 s (+54%) |
| FreeBSD CURRENT (@ b82b4c2, 2026-12-04) | `buildkernel` GENERIC through `make.py`, objdir `obj-GENERIC` | — | — | 96.6 s | ❌ failed² | — | ✅ 106.4 s (+10%) | 637.0 s (+559%) |
| FreeBSD CURRENT (@ b82b4c2, 2026-12-04) | `buildworld` through `make.py`, objdir `obj-world` | — | — | 1419.5 s | ❌ failed⁵ | — | ✅ 1439.9 s (+1%) | 2011.0 s (+42%) |

`make.py` builds its own bmake in each objdir, so `buildworld` (in `obj-world`) and
`kernel-toolchain` (in `obj-GENERIC`) each include that bootstrap; `buildkernel` reuses
`obj-GENERIC`'s.

WAN reverse sshfs is skipped ("—") from git onward: at 20 to 30 times Local on the rows
before it, the rest would have taken days.

In the remote columns, `.acola-scratch` keeps build outputs and installed packages on the
builder's disk: `node_modules/` and `built/` for TypeScript.

1. apache-rat failed `maven-settings` with 4 unapproved files in its `target/`: `.plxarc`,
   `checkstyle-cachefile`, `checkstyle-result.xml` and `spotless-index` (native acola; the sshfs
   prototype's run also counted 4). A local build passes. `.git` and `.gitignore`
   (`**/target/**`) are visible on the build host, so the cause is not yet known. Over the WAN,
   with acola PoC @ 3bcc827, the check passes.
2. clang could not open headers in the tree over sshfs ("Operation not permitted", e.g.
   `sys/vm/uma_align_mask.h`, `sys/sys/_task.h`) under the 32-job build, after 20.4 s. The first
   attempt failed earlier, in `make.py`'s bmake bootstrap, because the prototype ran builds with
   SIGINT ignored (fixed in e3f25a3).
3. make finished, but the client could not write the built `git` binary back into the Mac's tree
   ("not applied: git: Stale NFS file handle", 148 times; git's built-in commands are hard links
   to it). The tree was left with an empty `git`, and acola exited with 70 after 683.0 s. With
   acola PoC @ 8f64023, the build passed after 344.0 s with no error, but `git` and its 144 hard
   links came back empty (0 bytes) in the Mac's tree; other binaries such as `scalar` arrived
   whole.
4. The warm-up (`gradlew --parallel assemble`, which fills the download cache) failed: the client
   could not write Gradle's `.gradle/noVersion/buildLogic.lock` back into the Mac's tree ("Stale
   NFS file handle", 8 times), the error of footnote 3. With acola PoC @ 8f64023, the same; that
   run's other error, an unreadable `executionHistory.bin`, came from a copy the first failed run
   had left in the tree, since the warm-up runs before the clean step.
5. bmake stopped in the `libraries` stage of `buildworld` after 502.8 s. The next run overwrote
   the log before the error line was read, so the cause is not known.
6. The median of 3 runs on 2026-12-05, one column after the other in each round, with acola PoC at
   1a17134: Local 18.3–18.5 s, LAN reverse sshfs 19.6–19.9 s, LAN acola PoC 18.4–18.6 s. Single
   runs on 2026-12-04 took 21.7 s, 19.7 s and 23.8 s.
7. The clean step now stops .NET's build servers (MSBuild nodes and the compiler server), which
   earlier runs found still running from the previous build. LAN: the median of 3 runs on
   2026-12-05, one column after the other in each round: Local 28.2–31.0 s, LAN reverse sshfs
   39.8–44.0 s, LAN acola PoC 41.6–42.7 s, of which dotnet itself reported 31.1–31.8 s. WAN: one
   run with acola PoC @ 8f64023, of which dotnet reported 118.1 s; with the earlier build (Mac
   client @ 7cbc3a2, agent @ 1a17134) it took 473.0 s, dotnet 102.9 s. With warm build servers, Local took 9.1–9.8 s, LAN
   reverse sshfs 39.8 s, and acola PoC 42.1 s over the LAN and 427.0 s over the WAN.
