// The manifest.json of a release: its version and, for every target, the archive with its SHA-256 and size.
// releases/latest/download/manifest.json is that of the newest release, without asking the API of GitHub.
use std::collections::BTreeMap;

use serde::Deserialize;

use crate::common::system;

/// The manifests this xkit reads, a newer schema needs a newer install script
const SCHEMA: u32 = 1;

#[derive(Debug, Deserialize, PartialEq)]
pub struct Manifest {
    pub schema: u32,
    pub version: String,
    /// the day of the release, like 2026-12-01
    #[serde(default)]
    pub date: String,
    /// the feat and fix commits since the release before
    #[serde(default)]
    pub changes: Vec<String>,
    pub targets: BTreeMap<String, ReleaseFile>,
}

#[derive(Debug, Deserialize, PartialEq)]
pub struct ReleaseFile {
    pub archive: String,
    pub sha256: String,
    pub size: u64,
}

impl Manifest {
    pub fn parse(json: &str, url: &str) -> Result<Self, String> {
        let manifest: Manifest = serde_json::from_str(json)
            .map_err(|error| format!("{url} is no manifest of a release: {error}"))?;

        if manifest.schema > SCHEMA {
            return Err(format!(
                "{url} has schema {} of the manifest, this xkit reads {SCHEMA}: the install script brings the newest",
                manifest.schema
            ));
        }

        return Ok(manifest);
    }

    /// That of the newest release, or of the release `version` names
    pub fn fetch(releases: &str, version: Option<&str>) -> Result<Self, String> {
        let url = match version {
            Some(version) => format!("{}/manifest.json", release_url(releases, version)),
            None => format!("{releases}/latest/download/manifest.json"),
        };

        let (status, body) = system::http_get(&url, None)?;

        return match (status, version) {
            (200, _) => Self::parse(&body, &url),
            (404, Some(version)) => Err(format!("there is no release {version} of xkit ({url})")),
            (404, None) => Err(format!("xkit has no release yet ({url})")),
            _ => Err(format!("{url} answered HTTP {status}")),
        };
    }

    /// The archive of `target`, a release without it names the targets it has
    pub fn file(&self, target: &str) -> Result<&ReleaseFile, String> {
        return self.targets.get(target).ok_or_else(|| {
            let targets: Vec<&str> = self.targets.keys().map(String::as_str).collect();
            format!("release {} of xkit has nothing for {target}, only for {}", self.version, targets.join(", "))
        });
    }
}

/// The directory of the files of a release: download/v<version>
pub fn release_url(releases: &str, version: &str) -> String {
    return format!("{releases}/download/v{}", version.trim_start_matches('v'));
}

/// The target of the archives for this machine, like aarch64-apple-darwin. On Apple silicon an x86_64 build under
/// Rosetta gets the native one, Windows on ARM runs the x86_64 one.
pub fn release_target() -> Result<&'static str, String> {
    return match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") if runs_under_rosetta() => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-musl"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-musl"),
        ("windows", "x86_64" | "aarch64") => Ok("x86_64-pc-windows-msvc"),
        (system, architecture) => Err(format!("xkit has no releases for {system} on {architecture}, build it from its sources")),
    };
}

fn runs_under_rosetta() -> bool {
    let output = std::process::Command::new("sysctl")
        .args(["-n", "sysctl.proc_translated"])
        .output();

    return output.is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "1");
}

/// Whether `candidate` is a newer version than `current`: numbers compared one by one, a pre-release like
/// 0.2.0-rc.1 comes before 0.2.0
pub fn is_newer(candidate: &str, current: &str) -> bool {
    return version_key(candidate) > version_key(current);
}

fn version_key(version: &str) -> (Vec<u64>, bool, Vec<String>) {
    let version = version.trim().trim_start_matches('v');
    let (numbers, pre_release) = match version.split_once('-') {
        Some((numbers, pre_release)) => (numbers, Some(pre_release)),
        None => (version, None),
    };

    let mut numbers: Vec<u64> = numbers.split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect();

    while numbers.len() < 3 {
        numbers.push(0);
    }

    // a release sorts after its pre-releases, those by their dot-separated parts
    let parts = pre_release.map_or(vec![], |pre_release| {
        pre_release.split('.')
            .map(|part| format!("{part:0>12}"))
            .collect()
    });

    return (numbers, pre_release.is_none(), parts);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{
        "schema": 1,
        "version": "0.2.0",
        "date": "2026-12-01",
        "changes": ["feat: xkit self update"],
        "targets": {
            "aarch64-apple-darwin": {"archive": "xkit-aarch64-apple-darwin.tar.gz", "sha256": "ab", "size": 3}
        }
    }"#;

    #[test]
    fn manifests_name_the_archive_of_each_target() {
        let manifest = Manifest::parse(MANIFEST, "m").unwrap();

        assert_eq!(manifest.version, "0.2.0");
        assert_eq!(manifest.changes, vec!["feat: xkit self update"]);
        assert_eq!(manifest.file("aarch64-apple-darwin").unwrap().archive, "xkit-aarch64-apple-darwin.tar.gz");
        assert_eq!(
            manifest.file("x86_64-pc-windows-msvc").unwrap_err(),
            "release 0.2.0 of xkit has nothing for x86_64-pc-windows-msvc, only for aarch64-apple-darwin"
        );
    }

    #[test]
    fn a_newer_schema_asks_for_the_install_script() {
        let error = Manifest::parse(&MANIFEST.replace("\"schema\": 1", "\"schema\": 2"), "m").unwrap_err();

        assert!(error.contains("has schema 2 of the manifest, this xkit reads 1"), "{error}");
        assert!(Manifest::parse("{}", "m").unwrap_err().starts_with("m is no manifest of a release"));
    }

    #[test]
    fn versions_compare_by_their_numbers_and_pre_releases_come_first() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("1.0", "0.99.99"));
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.2.0-rc.1", "0.2.0"));
        assert!(is_newer("0.2.0", "0.2.0-rc.1"));
        assert!(is_newer("0.2.0-rc.10", "0.2.0-rc.9"));
    }

    #[test]
    fn manifests_come_from_the_newest_release_or_one_version() {
        let url = crate::common::test_support::serve_files(vec![
            ("/latest/download/manifest.json".to_string(), MANIFEST.to_string()),
            ("/download/v0.1.0/manifest.json".to_string(), MANIFEST.replace("0.2.0", "0.1.0")),
        ]);

        assert_eq!(Manifest::fetch(&url, None).unwrap().version, "0.2.0");
        assert_eq!(Manifest::fetch(&url, Some("v0.1.0")).unwrap().version, "0.1.0");
        assert!(Manifest::fetch(&url, Some("0.0.1")).unwrap_err().starts_with("there is no release 0.0.1 of xkit"));
        assert_eq!(release_url("https://r", "v1.2.3"), "https://r/download/v1.2.3");
    }
}
