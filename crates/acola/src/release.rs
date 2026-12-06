//! The Linux agent from the GitHub release of this client's own version, for a client with no
//! agent beside it, such as one built by `cargo install` (tool-integration design.md T12).

use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Downloads a URL into a file.
pub(crate) trait Fetch {
    fn fetch(&self, url: &str, to: &Path) -> io::Result<()>;
}

/// Downloads with curl(1), HTTPS only.
pub(crate) struct Curl;

impl Fetch for Curl {
    fn fetch(&self, url: &str, to: &Path) -> io::Result<()> {
        let status = Command::new("curl")
            .args(["-fsSL", "--proto", "=https", "--retry", "2", "-o"])
            .arg(to)
            .arg(url)
            .status()
            .map_err(|e| io::Error::new(e.kind(), format!("curl: {e}")))?;
        if !status.success() {
            return Err(io::Error::other(format!("curl {url}: {status}")));
        }
        Ok(())
    }
}

/// Where the release of `version` keeps its files.
pub(crate) fn release_url(repository: &str, version: &str) -> String {
    format!(
        "{}/releases/download/v{version}",
        repository.trim_end_matches('/')
    )
}

/// The cache of the agents of `version`: `~/.acola/agents/<version>/`.
pub(crate) fn cache_dir(home: &Path, version: &str) -> PathBuf {
    home.join(".acola/agents").join(version)
}

/// The hash `sums` (sha256sum's output) lists for `name`.
fn listed_sum<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.split_once(' ')?;
        (file.trim_start_matches([' ', '*']) == name).then_some(hash)
    })
}

fn sha256_hex(path: &Path) -> io::Result<String> {
    let data = std::fs::read(path)?;
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &data);
    Ok(digest.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// The agent for a Linux host of `arch`, from `cache`; if it is not there, taken from the
/// release's `acola_<version>_linux_<arch>.tar.gz`, checked against the release's `SHA256SUMS`,
/// and put there.
pub(crate) fn agent(
    cache: &Path,
    base: &str,
    version: &str,
    arch: &str,
    fetch: &dyn Fetch,
) -> Result<PathBuf> {
    let dest = cache.join(format!("acola-linux-{arch}"));
    if dest.is_file() {
        return Ok(dest);
    }
    std::fs::create_dir_all(cache)?;
    let tmp = cache.join(format!(".download-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir(&tmp)?;
    let r = download(&tmp, base, &format!("acola_{version}_linux_{arch}"), fetch)
        .and_then(|bin| Ok(std::fs::rename(bin, &dest)?));
    let _ = std::fs::remove_dir_all(&tmp);
    r.map(|()| dest)
}

/// Downloads and checks `<name>.tar.gz` into `tmp`, and returns its `<name>/acola`.
fn download(tmp: &Path, base: &str, name: &str, fetch: &dyn Fetch) -> Result<PathBuf> {
    let archive = format!("{name}.tar.gz");
    let sums_file = tmp.join("SHA256SUMS");
    fetch.fetch(&format!("{base}/SHA256SUMS"), &sums_file)?;
    let sums = std::fs::read_to_string(&sums_file)?;
    let want = listed_sum(&sums, &archive)
        .ok_or_else(|| format!("{base}/SHA256SUMS does not list {archive}"))?;
    let _ = writeln!(io::stderr(), "acola: downloading {base}/{archive}");
    let path = tmp.join(&archive);
    fetch.fetch(&format!("{base}/{archive}"), &path)?;
    let got = sha256_hex(&path)?;
    if !got.eq_ignore_ascii_case(want) {
        return Err(format!("{archive}: SHA-256 is {got}, SHA256SUMS lists {want}").into());
    }
    let member = format!("{name}/acola");
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&path)
        .arg("-C")
        .arg(tmp)
        .arg(&member)
        .status()
        .map_err(|e| format!("tar: {e}"))?;
    if !status.success() {
        return Err(format!("tar: {archive}: no {member} ({status})").into());
    }
    let bin = tmp.join(member);
    std::fs::set_permissions(&bin, PermissionsExt::from_mode(0o755))?;
    Ok(bin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const BASE: &str = "https://example.invalid/r/releases/download/v1.2.3";

    /// Serves `BASE/<file>` from a directory and records each URL.
    struct Dir(PathBuf, RefCell<Vec<String>>);

    impl Fetch for Dir {
        fn fetch(&self, url: &str, to: &Path) -> io::Result<()> {
            self.1.borrow_mut().push(url.to_string());
            let file = url.strip_prefix(&format!("{BASE}/")).unwrap();
            std::fs::copy(self.0.join(file), to).map(|_| ())
        }
    }

    /// A release directory with `acola_1.2.3_linux_x86_64.tar.gz` holding `agent` as its
    /// `acola`, and a `SHA256SUMS` listing `sum` for it (its real hash when None).
    fn release(agent: &[u8], sum: Option<&str>) -> (tempfile::TempDir, Dir) {
        let d = tempfile::tempdir().unwrap();
        let name = "acola_1.2.3_linux_x86_64";
        let stage = d.path().join("stage");
        std::fs::create_dir_all(stage.join(name)).unwrap();
        std::fs::write(stage.join(name).join("acola"), agent).unwrap();
        let archive = d.path().join(format!("{name}.tar.gz"));
        let ok = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&stage)
            .arg(name)
            .status()
            .unwrap();
        assert!(ok.success());
        let real = sha256_hex(&archive).unwrap();
        let sums = format!(
            "{}  acola_1.2.3_macos_x86_64.zip\n{}  {name}.tar.gz\n",
            "0".repeat(64),
            sum.unwrap_or(&real)
        );
        std::fs::write(d.path().join("SHA256SUMS"), sums).unwrap();
        let dir = Dir(d.path().to_path_buf(), RefCell::default());
        (d, dir)
    }

    #[test]
    fn the_release_url_names_the_version_tag() {
        assert_eq!(
            release_url("https://github.com/soylent-io/acola", "26.12.0-rc0"),
            "https://github.com/soylent-io/acola/releases/download/v26.12.0-rc0"
        );
        assert_eq!(
            release_url(env!("CARGO_PKG_REPOSITORY"), env!("CARGO_PKG_VERSION")),
            format!(
                "https://github.com/soylent-io/acola/releases/download/v{}",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert_eq!(
            cache_dir(Path::new("/h"), "1.2.3"),
            Path::new("/h/.acola/agents/1.2.3")
        );
    }

    #[test]
    fn listed_sum_reads_text_and_binary_mode_lines() {
        let sums = "aa  a.tar.gz\nbb *b.zip\n";
        assert_eq!(listed_sum(sums, "a.tar.gz"), Some("aa"));
        assert_eq!(listed_sum(sums, "b.zip"), Some("bb"));
        assert_eq!(listed_sum(sums, "a.tar"), None);
    }

    #[test]
    fn the_agent_is_downloaded_checked_and_cached() {
        let (_d, dir) = release(b"agent", None);
        let cache = tempfile::tempdir().unwrap();
        let got = agent(cache.path(), BASE, "1.2.3", "x86_64", &dir).unwrap();
        assert_eq!(got, cache.path().join("acola-linux-x86_64"));
        assert_eq!(std::fs::read(&got).unwrap(), b"agent");
        let mode = got.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(
            *dir.1.borrow(),
            [
                format!("{BASE}/SHA256SUMS"),
                format!("{BASE}/acola_1.2.3_linux_x86_64.tar.gz")
            ]
        );
        // Only the agent is left in the cache.
        let names: Vec<_> = std::fs::read_dir(cache.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["acola-linux-x86_64"]);

        // The second time it comes from the cache.
        dir.1.borrow_mut().clear();
        let again = agent(cache.path(), BASE, "1.2.3", "x86_64", &dir).unwrap();
        assert_eq!(again, got);
        assert!(dir.1.borrow().is_empty());
    }

    #[test]
    fn a_wrong_checksum_fails_and_caches_nothing() {
        let (_d, dir) = release(b"agent", Some(&"1".repeat(64)));
        let cache = tempfile::tempdir().unwrap();
        let e = agent(cache.path(), BASE, "1.2.3", "x86_64", &dir).unwrap_err();
        assert!(e.to_string().contains("SHA256SUMS lists 1111"), "{e}");
        assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 0);
    }

    #[test]
    fn an_archive_missing_from_the_sums_fails() {
        let (_d, dir) = release(b"agent", None);
        let cache = tempfile::tempdir().unwrap();
        let e = agent(cache.path(), BASE, "1.2.3", "aarch64", &dir).unwrap_err();
        assert!(
            e.to_string()
                .contains("does not list acola_1.2.3_linux_aarch64.tar.gz"),
            "{e}"
        );
        assert_eq!(dir.1.borrow().len(), 1);
    }

    #[test]
    fn sha256_of_a_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("empty");
        std::fs::write(&f, b"").unwrap();
        assert_eq!(
            sha256_hex(&f).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
