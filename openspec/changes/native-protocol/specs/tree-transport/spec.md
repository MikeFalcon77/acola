## ADDED Requirements

### Requirement: Transports
rbuild SHALL support `--transport ssh|tcp|auto`, with `ssh` as the default. With `tcp`, rbuild
SHALL connect straight to rbuild's listener on the build host and SHALL NOT use ssh for that
session. With `auto`, it SHALL use the listener when the host has one configured and it answers
within the connect timeout, and ssh otherwise.

#### Scenario: Default
- **WHEN** rbuild runs without `--transport`
- **THEN** all traffic uses the ssh session

#### Scenario: No listener configured
- **WHEN** `--transport auto` is used with a host that has no listener configured, like builder
  today
- **THEN** the build runs over ssh and starts as fast as with `--transport ssh`

#### Scenario: Listener not answering
- **WHEN** `--transport auto` is used with a host whose configured listener does not answer
- **THEN** the build runs over ssh after at most 1 second, and the next builds to that host that
  day use ssh at once

#### Scenario: Direct TCP without ssh
- **WHEN** `--transport tcp` is used with a host whose listener is reachable
- **THEN** no ssh process runs on the local machine during the session, the statistics show all
  traffic on the TCP connection, and the results are the same as over ssh

### Requirement: Direct connections are authenticated
The listener SHALL accept a connection only from a client whose public key the build host's user
has added, and rbuild SHALL accept only a listener whose key matches the one configured for the
host. Neither side SHALL read anything but the handshake before both keys are checked. Outside
trusted mode the connection SHALL be encrypted.

#### Scenario: Unknown client
- **WHEN** a client whose key was not added connects to the listener
- **THEN** the listener closes the connection without reading an rbuild message, and no session
  starts

#### Scenario: Wrong listener key
- **WHEN** the listener at the configured address presents another key than the one configured
- **THEN** rbuild sends no tree data and exits with an error naming both fingerprints, also with
  `--transport auto`

### Requirement: Socket sessions match ssh sessions
A session started over a socket SHALL run the command as the same user, with the same environment
variables, working directory and limits as an ssh session for that user, apart from ssh's own
variables.

#### Scenario: Environment
- **WHEN** `rbuild HOST -- env` runs over ssh and over `--transport tcp` to the same host and user
- **THEN** the two outputs are the same once the variables whose names start with `SSH_` are
  removed

### Requirement: Trusted mode is explicit
Unencrypted connections SHALL be used only with `--trusted` or a per-host `trusted` setting, and
`auto` SHALL NOT choose them otherwise. rbuild SHALL print, once per host, that the tree and the
outputs travel unencrypted.

#### Scenario: Auto on a LAN
- **WHEN** `--transport auto` runs with a LAN host that has no trusted setting
- **THEN** the direct connection is encrypted

#### Scenario: Trusted host
- **WHEN** the host is marked trusted
- **THEN** the direct connection is unencrypted, both keys are still checked when it starts, and
  the warning is printed on first use

### Requirement: Fastest ssh cipher by default
By default, rbuild SHALL put first the ssh cipher with the lowest measured cost for the local ssh
build and CPU, among the ciphers the user's ssh configuration for the host allows. For an ssh build
without measurements it SHALL keep OpenSSH's own order. When the build host has no AES
instructions, ChaCha20-Poly1305 SHALL come first. The statistics SHALL name the cipher in use and
the CPU per GB that ssh and sshd spend.

#### Scenario: OpenSSL-based ssh with AES instructions
- **WHEN** rbuild runs against builder on a modern Intel machine whose ssh uses OpenSSL 3
- **THEN** the session uses `aes128-gcm@openssh.com`, and `--stats` names it

#### Scenario: Apple's ssh on an older Intel Mac
- **WHEN** rbuild runs against builder from the development Mac, whose ssh is Apple's OpenSSH with
  LibreSSL 3.3.6
- **THEN** the session uses `aes128-gcm@openssh.com`

#### Scenario: Restricted configuration
- **WHEN** the user's ssh configuration for the host allows only `chacha20-poly1305@openssh.com`
  and `aes256-gcm@openssh.com`, on a machine whose measurements put AES-GCM first
- **THEN** the session uses `aes256-gcm@openssh.com`

#### Scenario: Unmeasured ssh build
- **WHEN** the local ssh's crypto library has no measurements in rbuild
- **THEN** the session uses the cipher OpenSSH itself would choose

#### Scenario: Build host without AES instructions
- **WHEN** an earlier session reported that the build host's CPU has no AES instructions
- **THEN** the session uses `chacha20-poly1305@openssh.com`

### Requirement: TLS cipher
Direct TLS connections SHALL use AES-128-GCM when both CPUs have AES instructions, and
ChaCha20-Poly1305 otherwise.

#### Scenario: Both CPUs with AES instructions
- **WHEN** `--transport tcp` connects two machines that both have AES instructions
- **THEN** the connection uses `TLS13_AES_128_GCM_SHA256`

#### Scenario: Build host without AES instructions
- **WHEN** `--transport tcp` connects to a build host without AES instructions
- **THEN** the connection uses `TLS13_CHACHA20_POLY1305_SHA256`

### Requirement: Optional bulk lanes
With `--lanes N`, rbuild SHALL open N-1 more connections of the session's transport that carry
only predicted data and result data. Control and demand traffic SHALL stay on the first.

#### Scenario: Four lanes
- **WHEN** rbuild runs with `--lanes 4`
- **THEN** the build's results are the same as with one lane, and the statistics show predicted and
  result bytes on lanes 1-3 and none of their control or demand messages

### Requirement: No stale data across connections
Data for a file or directory that arrives after a newer version of it was announced SHALL be
dropped.

#### Scenario: Edit while old content is in flight
- **WHEN** a file is edited locally while its old content is in flight on another lane
- **THEN** the build host never serves the old content after the edit is announced

### Requirement: Demand traffic goes first
From local to remote, the transport SHALL send control first, then replies to demand requests
(metadata before data), then predicted metadata, then predicted data, then speculative data. From
remote to local it SHALL send control first, then demand requests, then hints, then journal
operations, then result data. A demand message SHALL wait behind at most one bulk frame at the
sender.

#### Scenario: Demand reply during a push
- **WHEN** predicted data fills the link to the build host
- **THEN** the round trip of a demand request for an uncached directory stays within the idle
  round-trip time plus 20 ms

#### Scenario: Demand request during uploads
- **WHEN** result data fills the link from the build host
- **THEN** the round trip of a demand request stays within the idle round-trip time plus 20 ms

### Requirement: Pacing
The sender SHALL limit unacknowledged bulk bytes to about twice the measured bandwidth-delay
product, and SHALL still fill the link when there is bulk to send.

#### Scenario: Saturating push
- **WHEN** predicted data is pushed to builder for 30 seconds
- **THEN** the measured round-trip time stays within 1.2 times the idle round-trip time, and the
  push rate is at least 90% of the single-stream ssh rate measured the same day

### Requirement: Compression
A frame SHALL be compressed only when compression shortens its delivery, and sent uncompressed
otherwise. rbuild SHALL turn off ssh's own compression for its sessions.

#### Scenario: Source text over a slow link
- **WHEN** a tree of C, Rust, Java and TypeScript sources is read by a build on builder
- **THEN** the bytes on the wire are at most half the bytes of file content delivered

#### Scenario: Link faster than the codec
- **WHEN** the link is faster than the fast codec on the slower of the two machines
- **THEN** frames are sent uncompressed

#### Scenario: Compressed files
- **WHEN** a build reads `.jar` and `.png` files
- **THEN** the bytes on the wire exceed the files' sizes by at most 1%

### Requirement: LAN profile
With a round trip under 2 ms and a rate of at least 50 MB/s, or with `--profile lan`, rbuild SHALL
use the LAN profile: a direct connection when allowed, fast compression or none, larger transfer
units, and no thread hand-off on the reply path. The statistics SHALL name the profile in use.

#### Scenario: Directory miss on a LAN
- **WHEN** a build on a 1 GbE LAN host looks up a name in a directory the host does not hold
- **THEN** the lookup completes within the TCP round trip plus 200 µs

### Requirement: Version negotiation
Both sides SHALL exchange protocol versions before anything else. When the versions are
incompatible, rbuild SHALL exit before the command starts, with an error naming both versions.

#### Scenario: Old agent on the build host
- **WHEN** the agent installed on the build host speaks an incompatible protocol version
- **THEN** rbuild exits with an error naming both versions and suggesting `rbuild --install`

### Requirement: Malformed input
A malformed or unexpected frame SHALL end the session with an error. It SHALL NOT crash either
side, and SHALL NOT read or write anything outside the tree.

#### Scenario: Corrupted stream
- **WHEN** a frame with an invalid length or an unknown type arrives
- **THEN** the session ends with an error naming the frame, the build is stopped, and rbuild exits
  with a non-zero code

### Requirement: Custom connection commands
The `--ssh` option, the `RBUILD_SSH` variable or a host's settings SHALL replace `ssh` with
another ssh-compatible command and its arguments, to which rbuild still passes its ssh options.
`--connect`, `RBUILD_CONNECT` or a host's settings SHALL replace it with any command that connects
its standard input and output to a shell on the host, to which rbuild appends the agent's command
line.

#### Scenario: Custom ssh command
- **WHEN** rbuild runs with `--ssh "ssh -F build_config"`, where `build_config` is the only file
  that names builder's address and key
- **THEN** the build runs on builder, and the ssh process's arguments include `-F build_config`
  and rbuild's master socket and cipher options

#### Scenario: Precedence
- **WHEN** a host sets `ssh_command`, `RBUILD_SSH` is set, and rbuild runs with `--ssh`
- **THEN** the `--ssh` command is used; without `--ssh`, `RBUILD_SSH`; without both, the host's
  setting

#### Scenario: Connect command
- **WHEN** rbuild runs with `--connect "virtctl ssh -n builds vmi/vm1 --command"` against a
  KubeVirt VM
- **THEN** the build runs, its results match an ssh run, and no ssh option of rbuild's is passed

### Requirement: Forwarded ports
With a host's `address` set to a local address and port, a direct session SHALL connect there,
to a listener reached through a port forward, and SHALL still check the listener's key. With
`forward` set, rbuild SHALL start the forward itself, wait until the port accepts, and stop it
after the persist period.

#### Scenario: Forwarded port
- **WHEN** `ssh -L 7700:127.0.0.1:7700 builder` runs, the listener on builder binds
  127.0.0.1:7700, and the host's `address` is `127.0.0.1:7700`
- **THEN** `rbuild --transport tcp` builds through the forward with the listener's key checked

#### Scenario: Forward started by rbuild
- **WHEN** the host's `forward` is that `ssh -L` command and no forward is running
- **THEN** rbuild starts it, builds through it, and the forward is gone after the persist period
