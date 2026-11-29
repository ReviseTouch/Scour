//! Whether a newer release is out. The releases are asked of GitHub's API —
//! the one request this program makes to the internet, and only when the
//! person turned it on — through the system's own `curl`, so the system's
//! certificates and proxy apply, and the answer is compared with the running
//! version. Nothing is downloaded or installed: a newer release is a version
//! and the page that offers it.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The releases, newest first; pre-releases among them, which is what every
/// release has been so far.
pub const RELEASES: &str = "https://api.github.com/repos/ReviseTouch/Scour/releases?per_page=10";

/// Where a release is offered, before its tag. The page is made from the
/// tag, never taken from the answer: a face opens it as it is.
pub const PAGE: &str = "https://github.com/ReviseTouch/Scour/releases/tag/";

/// Asked again no sooner than this.
pub const EVERY: u64 = 24 * 3600;

/// A release, by its version without the `v` and the page it is offered on.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// What the last question found, and when: kept between runs, so a service
/// started ten times a day asks once.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Checked {
    /// Seconds since the epoch.
    pub at: u64,
    /// The newest release then, newer or not.
    pub newest: Release,
}

impl Checked {
    pub fn load(path: &Path) -> Option<Checked> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(tmp, path)
    }

    /// Whether it is time to ask again.
    pub fn due(&self, now: u64) -> bool {
        now.saturating_sub(self.at) >= EVERY || now < self.at
    }

    /// The release it found, when that is newer than `running`.
    pub fn newer_than(&self, running: &str) -> Option<&Release> {
        newer(running, &self.newest.version).then_some(&self.newest)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Ask GitHub, and say what its newest release is. `agent` names the program
/// and its version, nothing of the person.
pub fn ask(agent: &str) -> Result<Release, String> {
    let out = std::process::Command::new(curl())
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "20",
            "--header",
            "Accept: application/vnd.github+json",
            "--user-agent",
            agent,
            RELEASES,
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    newest(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| "no release in the answer".into())
}

/// The system's `curl` by its full path where it has one: a name is looked
/// for beside the program first, and on Windows the service runs as the system.
fn curl() -> PathBuf {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let full = Path::new(&root).join("System32").join("curl.exe");
        if full.exists() {
            return full;
        }
    }
    #[cfg(not(windows))]
    for full in ["/usr/bin/curl", "/bin/curl", "/usr/local/bin/curl"] {
        if Path::new(full).exists() {
            return full.into();
        }
    }
    "curl".into()
}

/// The newest release in GitHub's list of them, drafts left out.
pub fn newest(json: &str) -> Option<Release> {
    let list: serde_json::Value = serde_json::from_str(json).ok()?;
    list.as_array()?
        .iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            let version = tag.strip_prefix('v').unwrap_or(tag);
            Version::parse(version)?;
            Some(Release {
                version: version.to_owned(),
                url: format!("{PAGE}{tag}"),
            })
        })
        .max_by(|a, b| {
            let (a, b) = (Version::parse(&a.version), Version::parse(&b.version));
            a.cmp(&b)
        })
}

/// Whether `candidate` comes after `running`, as semantic versioning orders
/// them: `0.2.0-alpha.12` before `0.2.0-alpha.13` before `0.2.0`. A version
/// that does not read is never newer.
pub fn newer(running: &str, candidate: &str) -> bool {
    match (Version::parse(running), Version::parse(candidate)) {
        (Some(running), Some(candidate)) => candidate > running,
        _ => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Version<'a> {
    core: [u64; 3],
    pre: Vec<&'a str>,
}

impl<'a> Version<'a> {
    fn parse(text: &'a str) -> Option<Version<'a>> {
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, pre.split('.').collect()),
            None => (text, Vec::new()),
        };
        let mut numbers = core.split('.').map(|n| n.parse::<u64>().ok());
        let core = [numbers.next()??, numbers.next()??, numbers.next()??];
        if numbers.next().is_some() || pre.iter().any(|p: &&str| p.is_empty()) {
            return None;
        }
        Some(Version { core, pre })
    }
}

impl PartialOrd for Version<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering::*;
        self.core.cmp(&other.core).then_with(|| {
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Equal,
                // A release comes after its pre-releases.
                (true, false) => Greater,
                (false, true) => Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(&other.pre) {
                        let order = match (a.parse::<u64>(), b.parse::<u64>()) {
                            (Ok(a), Ok(b)) => a.cmp(&b),
                            (Ok(_), Err(_)) => Less,
                            (Err(_), Ok(_)) => Greater,
                            (Err(_), Err(_)) => a.cmp(b),
                        };
                        if order != Equal {
                            return order;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered_as_semantic_versioning_orders_them() {
        let rising = [
            "0.1.9",
            "0.2.0-alpha.2",
            "0.2.0-alpha.12",
            "0.2.0-alpha.13",
            "0.2.0-beta",
            "0.2.0-beta.1",
            "0.2.0-rc.1",
            "0.2.0",
            "0.2.1",
            "0.10.0",
            "1.0.0",
        ];
        for pair in rising.windows(2) {
            assert!(newer(pair[0], pair[1]), "{} < {}", pair[0], pair[1]);
            assert!(!newer(pair[1], pair[0]), "{} > {}", pair[1], pair[0]);
        }
        assert!(!newer("0.2.0-alpha.12", "0.2.0-alpha.12"));
        assert!(!newer("0.2.0", "nonsense"));
        assert!(!newer("0.2.0", "1.2"));
        assert!(
            !newer("0.2.0-alpha..1", "0.3.0"),
            "a running version that does not read"
        );
    }

    #[test]
    fn the_newest_release_is_found_whatever_the_order_and_drafts_are_left() {
        let json = r#"[
            {"tag_name": "v0.2.0-alpha.12", "draft": false, "prerelease": true,
             "html_url": "https://github.com/ReviseTouch/Scour/releases/tag/v0.2.0-alpha.12"},
            {"tag_name": "v0.3.0", "draft": true, "prerelease": false, "html_url": "x"},
            {"tag_name": "v0.2.0-alpha.13", "draft": false, "prerelease": true,
             "html_url": "https://github.com/ReviseTouch/Scour/releases/tag/v0.2.0-alpha.13"},
            {"tag_name": "nightly", "draft": false, "html_url": "y"}
        ]"#;
        let found = newest(json).unwrap();
        assert_eq!(found.version, "0.2.0-alpha.13");
        assert!(found.url.ends_with("v0.2.0-alpha.13"));
        assert_eq!(newest("{\"message\": \"rate limited\"}"), None);
        assert_eq!(newest("[]"), None);
    }

    #[test]
    fn what_was_found_is_kept_and_asked_again_a_day_later() {
        let dir = std::env::temp_dir().join(format!("scour-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("update.json");
        let checked = Checked {
            at: 1_000_000,
            newest: Release {
                version: "0.2.0-alpha.13".into(),
                url: "u".into(),
            },
        };
        checked.save(&path).unwrap();
        let back = Checked::load(&path).unwrap();
        assert_eq!(back, checked);
        assert!(!back.due(1_000_000 + EVERY - 1));
        assert!(back.due(1_000_000 + EVERY));
        assert!(back.due(999_999), "a clock set back asks again");
        assert_eq!(
            back.newer_than("0.2.0-alpha.12").map(|r| r.url.as_str()),
            Some("u")
        );
        assert_eq!(back.newer_than("0.2.0-alpha.13"), None);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
