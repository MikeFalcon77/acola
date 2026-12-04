# Benchmarks

Measured build times. Every row is a clean, cold build with dependency caches warm, using every
CPU of the build host. The method and the corpus are in
[native-protocol design.md D27](openspec/changes/native-protocol/design.md#d27-benchmark-corpus-and-smoke-suite);
the project pins are in [native/bench/corpus.toml](native/bench/corpus.toml). "—" is not measured
yet. All measurements are from 2026-12-04.

Columns:

- **Local**: the tree on the build host's own disk, built there directly.
- **sshfs**: the tree on the client, built on the host through the prototype (`sshfs/acola`).
- **acola**: the tree on the client, built on the host through native acola.

## Machines

| Machine | CPU | Memory | OS | Disk |
|---|---|---|---|---|
| Mac | Intel Core i5-1038NG7 (4 cores, 8 threads, AES-NI) | 16 GiB | macOS 26.7, OpenSSH 10.5p1 with LibreSSL 3.3.6 | local SSD |
| Many-core host | 2 × Xeon Gold 6248R (48 cores, 96 threads, 2 NUMA nodes) | 192 GiB | RHEL CoreOS 9.8, kernel 5.14, OpenSSH 9.9p1 | XFS on software RAID |
| Builder VM | 32 vCPUs (16 cores × 2 threads) of a 2 × Xeon Silver 4516Y+ host, pinned to whole cores on one NUMA node; AES-NI, VAES, AVX-512 | 64 GiB, 1 GiB hugepages on the same node | Ubuntu 26.04.1, kernel 7.0, OpenSSH 10.2p1 with OpenSSL 3.5.5 | 1 TB virtio-blk on an LVM thin pool on NVMe: 223K / 234K random 4 KiB read / write IOPS, 68 / 15 µs at depth 1, 1.9 / 3.3 GB/s sequential |
| Client VM | 4 vCPUs (2 cores × 2 threads) on the same host and NUMA node | 8 GiB | as the builder VM | as the builder VM |

The VMs run on OpenShift Virtualization 4.22, with C6 off on their NUMA node's CPUs.

## Mac → many-core host

Link: WAN over ssh; round trip 111 ms (median of 20 one-byte echoes through `ssh -T HOST cat`);
5.4 MB/s up, 2.7 MB/s down (32 MiB over ssh without compression, connection setup included).

| Build | Local on the Mac | sshfs | acola | Notes |
|---|---|---|---|---|
| acola's `native/` workspace, `cargo build --release` | 96.8 s | 38.0 s (cargo 35.1 s) | 35.9 s (cargo 35.2 s) | acola: 52 files and 520 KB read, 8.2 s waiting on the network (1.7 s metadata, 6.5 s contents) |
| GLib, libfuse and sshfs 3.7.7 (meson and ninja) | — | — | 63.2 s (54.2 + 5.1 + 3.2 s) | the sshfs the prototype now uses there |

## Client VM → builder VM

Link: an SR-IOV VF on each VM, through one port of a Mellanox (mlx5) NIC; ping 0.077 ms idle,
0.022 ms under load.

| Project | Build | Local on the builder | sshfs | acola |
|---|---|---|---|---|
| curl | configure, make | 23.4 s | — | — |
| git | make | 12.4 s | — | — |
| Protocol Buffers | CMake | 56.0 s | — | — |
| Nushell | Cargo | 183.4 s | — | — |
| Prometheus | `go build` | 52.0 s | — | — |
| Apache Maven | Maven, `-T 1C` | 23.4 s | — | — |
| JUnit 5 | Gradle, `--parallel` | 59.2 s | — | — |
| TypeScript | npm, hereby | 21.7 s | — | — |
| pydantic-core | maturin wheel | 104.8 s | — | — |
| Jellyfin | .NET SDK 11 | 9.1–9.8 s | — | — |
| Linux 7.3.7 | `defconfig` | about 105 s | — | — |
| Linux 7.3.7 | `allmodconfig` | — | — | — |
| FreeBSD CURRENT | `buildworld` (userland) through `make.py` | — | — | — |
| FreeBSD CURRENT | `buildkernel` (GENERIC) through `make.py` | — | — | — |
| Bun | Zig, CMake | — (not in apt) | — | — |

## Mac → builder VM

Link: ssh through the cluster's API server (`virtctl ssh`); round trip 113 ms (median of 20
one-byte echoes). No builds measured yet.

| Build | Local on the Mac | sshfs | acola |
|---|---|---|---|
| acola's `native/` workspace | 96.8 s | — | — |
