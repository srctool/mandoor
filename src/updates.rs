//! Release discovery is read-only. Installing requires a separate user action.
use crate::paths::PRODUCTION;
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

pub const INSTALLED: &str = env!("CARGO_PKG_VERSION");
const PAGE_SIZE: usize = 100;
const MAX_PAGES: usize = 10;
const MAX_METADATA: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version([u64; 3]);

impl Version {
    fn parse(s: &str) -> Option<Self> {
        let mut parts = s.strip_prefix('v')?.split('.');
        let mut numbers = [0; 3];
        for number in &mut numbers {
            let text = parts.next()?;
            if (text.len() > 1 && text.starts_with('0'))
                || !text.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            *number = text.parse().ok()?;
        }
        parts.next().is_none().then_some(Self(numbers))
    }
}

#[derive(Clone, Copy)]
struct Target<'a> {
    flavor: &'a str,
    os: &'a str,
    arch: &'a str,
}

const TARGET: Target<'static> = Target {
    flavor: if PRODUCTION { "prod" } else { "dev" },
    os: std::env::consts::OS,
    arch: std::env::consts::ARCH,
};
impl Target<'_> {
    fn asset(self, tag: &str) -> String {
        let arch = if self.arch == "aarch64" {
            "arm64"
        } else {
            self.arch
        };
        let ext = if self.os == "linux" { "tar.gz" } else { "zip" };
        format!("mandoor-{}-{}-{arch}-{tag}.{ext}", self.flavor, self.os)
    }
}

pub fn package_name() -> String {
    TARGET.asset(&format!("v{INSTALLED}"))
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub tag: String,
    pub notes: String,
    pub asset: String,
    pub size: u64,
    pub digest: Option<String>,
}

fn discover(
    target: Target<'_>,
    installed: &str,
    mut page: impl FnMut(usize) -> Result<Vec<u8>>,
) -> Result<Option<Update>> {
    let mut highest = Version::parse(installed).context("Invalid installed version")?;
    let mut result = None;
    for index in 1..=MAX_PAGES {
        let data = page(index)?;
        ensure!(
            data.len() as u64 <= MAX_METADATA,
            "Release metadata is too large"
        );
        let releases: Vec<Release> =
            serde_json::from_slice(&data).context("Invalid release list")?;
        let last = releases.len() < PAGE_SIZE;
        for release in releases {
            let Some(version) = Version::parse(&release.tag_name) else {
                continue;
            };
            if version <= highest
                || release.draft
                || release.prerelease
                || release.published_at.as_deref().is_none_or(str::is_empty)
            {
                continue;
            }
            let name = target.asset(&release.tag_name);
            let Some(asset) = release
                .assets
                .into_iter()
                .find(|a| a.state == "uploaded" && a.size > 0 && a.name == name)
            else {
                continue;
            };
            highest = version;
            let notes = release
                .body
                .unwrap_or_default()
                .trim()
                .chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .take(4000)
                .collect();
            result = Some(Update {
                tag: release.tag_name,
                notes,
                asset: name,
                size: asset.size,
                digest: asset.digest,
            });
        }
        if last {
            return Ok(result);
        }
    }
    bail!("Too many releases to check safely")
}

#[cfg(feature = "desktop")]
fn client() -> Result<reqwest::blocking::Client> {
    use reqwest::redirect::Policy;
    use std::time::Duration;
    Ok(reqwest::blocking::Client::builder()
        .user_agent(concat!("Mandoor/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(6))
        .redirect(Policy::custom(|attempt| {
            let host = attempt.url().host_str().unwrap_or("");
            if attempt.previous().len() >= 4
                || attempt.url().scheme() != "https"
                || !matches!(
                    host,
                    "release-assets.githubusercontent.com" | "objects.githubusercontent.com"
                )
            {
                attempt.error("Unexpected update redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()?)
}

#[cfg(feature = "desktop")]
pub fn check() -> Result<Option<Update>> {
    use std::{io::Read, time::Duration};
    let client = client()?;
    discover(TARGET, &format!("v{INSTALLED}"), |index| {
        let url = format!(
            "https://api.github.com/repos/srctool/mandoor/releases?per_page={PAGE_SIZE}&page={index}"
        );
        let response = client
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .timeout(Duration::from_secs(12))
            .send()?
            .error_for_status()?;
        let mut bytes = Vec::new();
        response.take(MAX_METADATA + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const MAC: Target<'static> = Target {
        flavor: "prod",
        os: "macos",
        arch: "aarch64",
    };
    fn release(tag: &str) -> Value {
        json!({"tag_name":tag,"draft":false,"prerelease":false,"published_at":"2027-01-01T00:00:00Z",
            "body":" Release notes ","assets":[{"state":"uploaded","name":MAC.asset(tag),"size":365}]})
    }
    fn find(releases: Vec<Value>) -> Option<Update> {
        discover(MAC, "v1.9.0", |_| Ok(serde_json::to_vec(&releases)?)).unwrap()
    }
    #[test]
    fn only_newer_stable_published_compatible_assets_are_offered() {
        let mut invalid: Vec<_> = [
            "v1.9.0",
            "v1.2.44",
            "2.0.0",
            "v+2.0.0",
            "v2.0",
            "v2.0.0.0",
            "v2.0.0-beta",
            "v2.0.0+build",
            "v02.0.0",
            "v2.0.0 ",
            "v18446744073709551616.0.0",
        ]
        .into_iter()
        .map(release)
        .collect();
        for (key, value) in [
            ("published_at", Value::Null),
            ("draft", true.into()),
            ("prerelease", true.into()),
            ("assets", json!([])),
        ] {
            let mut r = release("v3.0.0");
            r[key] = value;
            invalid.push(r);
        }
        for (key, value) in [
            ("size", 0.into()),
            ("state", "new".into()),
            ("name", "mandoor-dev-macos-arm64-v3.0.0.zip".into()),
            ("name", "mandoor-prod-macos-x86_64-v3.0.0.zip".into()),
            ("name", "mandoor-prod-windows-arm64-v3.0.0.zip".into()),
        ] {
            let mut r = release("v3.0.0");
            r["assets"][0][key] = value;
            invalid.push(r);
        }
        assert!(find(invalid.clone()).is_none());
        invalid.extend([release("v1.10.0"), release("v1.9.9")]);
        let update = find(invalid).unwrap();
        assert_eq!(update.tag, "v1.10.0");
        assert_eq!(update.asset, "mandoor-prod-macos-arm64-v1.10.0.zip");
        assert_eq!(update.notes, "Release notes");
        assert_eq!(
            Target {
                flavor: "dev",
                os: "linux",
                arch: "x86_64"
            }
            .asset("v1.0.0"),
            "mandoor-dev-linux-x86_64-v1.0.0.tar.gz"
        );
    }
    #[test]
    fn check_all_pages_or_report_failure_instead_of_a_partial_result() {
        let first = serde_json::to_vec(&vec![release("v1.9.9"); PAGE_SIZE]).unwrap();
        let check = |second: &[u8]| {
            discover(MAC, "v1.9.0", |i| {
                Ok(if i == 1 {
                    first.clone()
                } else {
                    second.to_vec()
                })
            })
        };
        assert!(check(b"offline").is_err());
        assert!(discover(MAC, "v1.9.0", |_| bail!("offline")).is_err());
        assert_eq!(
            check(&serde_json::to_vec(&[release("v2.0.0")]).unwrap())
                .unwrap()
                .unwrap()
                .tag,
            "v2.0.0"
        );
    }
}

#[cfg(all(feature = "desktop", target_os = "macos"))]
mod macos;
#[cfg(all(feature = "desktop", target_os = "macos"))]
pub use macos::{install, install_support, verify_release_archive};
