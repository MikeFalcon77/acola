# Tasks

native-protocol task 7.8. Needs only native-protocol's M1. Unit tests on the client and the
agent; the gate from an older Intel Mac client to a many-core Linux build host over a WAN link.

## 1. Walk

- [x] 1.1 The walk (design.md B1–B3): queues, the tap, the bump, the pause, the room in C3, the cap, skipped output directories, 1–4 threads; verify with unit tests with a fake tree and transport for the order, the bump, no listing sent twice, a listing after its parent's, skipped output directories, the pause and the cap (2026-12-06)
- [x] 1.2 One version per listing on the agent (B4); verify with agent tests for a push racing a GETDIR, a listing pushed ahead and pages of another version (2026-12-06)
- [x] 1.3 Settings (B5): `breadth` in `.acola` and per host, `breadth_threads` per host; verify the "Breadth settings" scenarios with unit tests of the resolution and of both parsers (2026-12-06)
- [x] 1.4 `--stats` (B6) and `docs/usage.md`; verify with a session test that counts listings and entries pushed after RUN (2026-12-06)

## 2. Gate

- [x] 2.1 On Linux `defconfig` from a cold start over a WAN link, with and without the walk: directory requests fall below 5% (counter: directory requests in `--stats`); record the config and make steps in tests/bench/linux-wan.md and check design.md's [?]; the corpus run waits for the user's confirmation (2026-12-06, 29051a0: 0 directory requests against 2062; config step 209 s against 440 s)
- [x] 2.2 The smoke suite with the walk on, against a Linux build host (2026-12-06: 23 ok, 0 failed on 29051a0 and on 238dfd3)
