//! ssh cipher order (D20): the host's effective `Ciphers`, reordered by a table keyed by the
//! local ssh's crypto library and CPU, with ChaCha20-Poly1305 first for a build host without AES
//! instructions.

use std::collections::BTreeMap;
use std::path::Path;

pub const AES128_GCM: &str = "aes128-gcm@openssh.com";
pub const AES256_GCM: &str = "aes256-gcm@openssh.com";
pub const CHACHA20: &str = "chacha20-poly1305@openssh.com";

/// The local ssh's crypto library, from `ssh -V`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Library {
    OpenSsl3,
    /// LibreSSL with its version, e.g. `3.3.6`.
    LibreSsl(String),
    Other,
}

impl Library {
    /// Parses `ssh -V`'s line, e.g. `OpenSSH_10.5p1, LibreSSL 3.3.6`.
    pub fn parse(version: &str) -> Library {
        for part in version.split(',') {
            let mut words = part.split_whitespace();
            match (words.next(), words.next()) {
                (Some("OpenSSL"), Some(v)) if v.starts_with("3.") => return Library::OpenSsl3,
                (Some("LibreSSL"), Some(v)) => return Library::LibreSsl(v.to_string()),
                _ => {}
            }
        }
        Library::Other
    }
}

/// The machine the local ssh runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Local {
    pub library: Library,
    pub os: &'static str,
    pub arch: &'static str,
    /// AES instructions (AES-NI, ARMv8 AES).
    pub aes: bool,
}

impl Local {
    /// This machine, with the library from `ssh -V`'s line.
    pub fn this(version: &str) -> Local {
        Local {
            library: Library::parse(version),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            aes: cpu_has_aes(),
        }
    }
}

/// Whether this CPU has AES instructions.
pub fn cpu_has_aes() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("aes")
            && std::arch::is_x86_feature_detected!("pclmulqdq")
    }
    #[cfg(target_arch = "aarch64")]
    {
        std::arch::is_aarch64_feature_detected!("aes")
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        false
    }
}

const AES_FIRST: &[&str] = &[AES128_GCM, AES256_GCM, CHACHA20];

/// D20's table: the measured order for this ssh build and CPU, or none to keep OpenSSH's.
pub fn table(local: &Local) -> Option<&'static [&'static str]> {
    match (&local.library, local.os, local.arch) {
        // OpenSSL's AES-GCM is several times cheaper than its ChaCha20-Poly1305 with AES
        // instructions (D20).
        (Library::OpenSsl3, _, _) if local.aes => Some(AES_FIRST),
        // Apple's ssh on an Intel Mac: AES-GCM costs ssh less CPU (D20).
        (Library::LibreSsl(v), "macos", "x86_64") if v.starts_with("3.3.") && local.aes => {
            Some(AES_FIRST)
        }
        _ => None,
    }
}

/// The `Ciphers` list to give ssh, or none to leave ssh's own: `effective` (from `ssh -G`)
/// reordered by `table`, or with ChaCha20-Poly1305 first when the host has no AES instructions.
/// Nothing is added to `effective`, so what the configuration excludes stays excluded.
pub fn order(effective: &[String], table: Option<&[&str]>, host_aes: bool) -> Option<Vec<String>> {
    let rank: Vec<&str> = if host_aes {
        table?.to_vec()
    } else {
        vec![CHACHA20]
    };
    let mut list = effective.to_vec();
    list.sort_by_key(|c| rank.iter().position(|r| r == c).unwrap_or(rank.len()));
    Some(list)
}

/// The `ciphers` line of `ssh -G`'s output.
pub fn effective(ssh_g: &str) -> Vec<String> {
    ssh_g
        .lines()
        .find_map(|l| l.strip_prefix("ciphers "))
        .map(|l| l.trim().split(',').map(str::to_string).collect())
        .unwrap_or_default()
}

/// The cipher the master negotiated, from its `-v` log: the last `kex: server->client cipher:`.
pub fn negotiated(log: &str) -> Option<String> {
    log.lines()
        .rev()
        .find_map(|l| l.split("kex: server->client cipher: ").nth(1))
        .and_then(|rest| rest.split_whitespace().next())
        .map(str::to_string)
}

/// What acola remembers of build hosts' CPUs (D20): `host aes=0|1` lines.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HostCpus(BTreeMap<String, bool>);

impl HostCpus {
    pub fn load(path: &Path) -> HostCpus {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        HostCpus(
            text.lines()
                .filter_map(|l| {
                    let (host, v) = l.split_once(" aes=")?;
                    Some((host.to_string(), v.trim() == "1"))
                })
                .collect(),
        )
    }

    /// Whether `host` has AES instructions; a host not seen yet is assumed to have them.
    pub fn aes(&self, host: &str) -> bool {
        self.0.get(host).copied().unwrap_or(true)
    }

    /// Records what a HELLO reported; true when that changed what was known.
    pub fn set(&mut self, host: &str, aes: bool) -> bool {
        self.0.insert(host.to_string(), aes) != Some(aes)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text: String = self
            .0
            .iter()
            .map(|(h, a)| format!("{h} aes={}\n", u8::from(*a)))
            .collect();
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    const OPENSSH_DEFAULT: &[&str] = &[
        CHACHA20,
        "aes128-ctr",
        "aes192-ctr",
        "aes256-ctr",
        AES128_GCM,
        AES256_GCM,
    ];

    fn mac(lib: &str, arch: &'static str) -> Local {
        Local {
            library: Library::parse(lib),
            os: "macos",
            arch,
            aes: true,
        }
    }

    #[test]
    fn libraries() {
        assert_eq!(
            Library::parse("OpenSSH_10.5p1, LibreSSL 3.3.6"),
            Library::LibreSsl("3.3.6".into())
        );
        assert_eq!(
            Library::parse("OpenSSH_8.9p1 Ubuntu-3ubuntu0.10, OpenSSL 3.0.2 15 Mar 2022"),
            Library::OpenSsl3
        );
        assert_eq!(
            Library::parse("OpenSSH_9.9p1, OpenSSL 1.1.1k  FIPS 25 Mar 2021"),
            Library::Other
        );
        assert_eq!(
            Library::parse("OpenSSH_for_Windows_9.5p1, LibreSSL 3.8.2"),
            Library::LibreSsl("3.8.2".into())
        );
    }

    /// Tree-transport "OpenSSL-based ssh with AES instructions" and "Apple's ssh on an older
    /// Intel Mac": AES-128-GCM first.
    #[test]
    fn measured_builds_put_aes_gcm_first() {
        let openssl = Local {
            library: Library::OpenSsl3,
            os: "linux",
            arch: "x86_64",
            aes: true,
        };
        for local in [openssl, mac("OpenSSH_10.5p1, LibreSSL 3.3.6", "x86_64")] {
            let got = order(&v(OPENSSH_DEFAULT), table(&local), true).unwrap();
            assert_eq!(
                got[..3],
                v(&[AES128_GCM, AES256_GCM, CHACHA20])[..],
                "{local:?}"
            );
            assert_eq!(got.len(), OPENSSH_DEFAULT.len());
        }
    }

    /// "Restricted configuration": only ChaCha20-Poly1305 and AES-256-GCM allowed.
    #[test]
    fn restricted_configuration_gets_aes256_gcm() {
        let local = mac("OpenSSH_10.5p1, LibreSSL 3.3.6", "x86_64");
        let got = order(&v(&[CHACHA20, AES256_GCM]), table(&local), true).unwrap();
        assert_eq!(got, v(&[AES256_GCM, CHACHA20]));
    }

    /// "Unmeasured ssh build": OpenSSH's own order; "Build host without AES": ChaCha20 first.
    #[test]
    fn unmeasured_builds_and_hosts_without_aes() {
        for local in [
            mac("OpenSSH_10.5p1, LibreSSL 3.3.6", "aarch64"),
            mac("OpenSSH_9.0p1, LibreSSL 2.8.3", "x86_64"),
            Local {
                library: Library::OpenSsl3,
                os: "linux",
                arch: "x86_64",
                aes: false,
            },
            Local {
                library: Library::Other,
                os: "windows",
                arch: "x86_64",
                aes: true,
            },
        ] {
            assert_eq!(
                order(&v(OPENSSH_DEFAULT), table(&local), true),
                None,
                "{local:?}"
            );
        }
        let intel = mac("OpenSSH_10.5p1, LibreSSL 3.3.6", "x86_64");
        let got = order(
            &v(&[AES128_GCM, AES256_GCM, CHACHA20]),
            table(&intel),
            false,
        )
        .unwrap();
        assert_eq!(got[0], CHACHA20);
        assert_eq!(
            order(&v(&[AES128_GCM]), table(&intel), false).unwrap(),
            v(&[AES128_GCM])
        );
    }

    #[test]
    fn ssh_outputs() {
        let g = "user u\nciphers chacha20-poly1305@openssh.com,aes256-gcm@openssh.com\nmacs x\n";
        assert_eq!(effective(g), v(&[CHACHA20, AES256_GCM]));
        let log = "debug1: kex: algorithm: sntrup761x25519-sha512@openssh.com\n\
                   debug1: kex: server->client cipher: chacha20-poly1305@openssh.com MAC: <implicit> compression: none\n\
                   debug1: kex: client->server cipher: chacha20-poly1305@openssh.com MAC: <implicit> compression: none\n\
                   debug1: kex: server->client cipher: aes128-gcm@openssh.com MAC: <implicit> compression: none\n";
        assert_eq!(negotiated(log).as_deref(), Some(AES128_GCM));
        assert_eq!(negotiated("nothing"), None);
    }

    #[test]
    fn host_cpus_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/host-cpus");
        let mut m = HostCpus::load(&path);
        assert!(m.aes("new"));
        assert!(m.set("old-box", false));
        assert!(!m.set("old-box", false));
        m.set("fast", true);
        m.save(&path).unwrap();
        let m = HostCpus::load(&path);
        assert!(!m.aes("old-box"));
        assert!(m.aes("fast"));
    }
}
