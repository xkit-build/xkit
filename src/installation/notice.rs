// A line about a newer release of xkit: its manifest is looked up once a day in the background, while the command
// runs, and the next command says it. Never in CI, without a terminal, for a copy of a package manager, with
// update_check = never or with XKIT_NO_UPDATE_CHECK.
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::manifest::{self, Manifest};
use crate::common::settings::Settings;
use crate::common::system;

/// The setting that turns it off: update_check = never
pub const UPDATE_CHECK: &str = "update_check";

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What the last look found
#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct LastCheck {
    /// seconds since 1970
    pub checked: u64,
    pub newest: String,
}

impl LastCheck {
    fn file() -> PathBuf {
        return system::cache_dir("update-check.json");
    }

    fn read(file: &Path) -> Option<Self> {
        let content = system::read_file(file).ok()?;

        return serde_json::from_str(&content).ok();
    }

    pub fn write(&self, file: &Path) -> Result<(), String> {
        let content = serde_json::to_string(self).map_err(|error| error.to_string())?;

        return system::produce_atomically(file, |partial| system::write_file(partial, &content));
    }

    /// Notes `newest` as looked up now, the next look is a day later
    pub fn note(newest: &str) {
        let _ = LastCheck { checked: now(), newest: newest.to_string() }.write(&Self::file());
    }
}

fn now() -> u64 {
    return SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
}

/// Whether this run may say and look up a newer release
fn enabled(binary: &Path) -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());

    if set("XKIT_NO_UPDATE_CHECK") || set("CI") || !std::io::stderr().is_terminal() {
        return false;
    }

    if super::package_manager(binary).is_some() {
        return false;
    }

    return Settings::load().map_or(true, |settings| settings.get(UPDATE_CHECK) != Some("never"));
}

/// The line about a newer release, if the last look found one
pub fn newer_release_line(last: Option<&LastCheck>, current: &str) -> Option<String> {
    let last = last?;

    return manifest::is_newer(&last.newest, current)
        .then(|| format!("xkit {} is out, this is {current}: xkit self update", last.newest));
}

/// Says what the last look found and looks again in the background once it is a day old. The look ends with the
/// process, a command that ends sooner leaves it to the next one.
pub fn check(binary: &Path) {
    if !enabled(binary) {
        return;
    }

    let file = LastCheck::file();
    let last = LastCheck::read(&file);

    if let Some(line) = newer_release_line(last.as_ref(), env!("CARGO_PKG_VERSION")) {
        eprintln!("{line}");
    }

    let due = last.as_ref().is_none_or(|last| now().saturating_sub(last.checked) >= DAY.as_secs());
    if !due {
        return;
    }

    // a look that fails, offline or before the first release, also waits a day
    let known = last.map_or(String::new(), |last| last.newest);
    std::thread::spawn(move || {
        let newest = Manifest::fetch(&super::releases(), None).map_or(known, |manifest| manifest.version);
        let _ = LastCheck { checked: now(), newest }.write(&file);
    });
}

#[cfg(test)]
mod tests {
    use crate::common::test_support::ScratchDir;

    use super::*;

    #[test]
    fn the_line_names_a_newer_release_only() {
        let last = LastCheck { checked: 0, newest: "0.2.0".to_string() };

        assert_eq!(newer_release_line(Some(&last), "0.1.0").unwrap(), "xkit 0.2.0 is out, this is 0.1.0: xkit self update");
        assert_eq!(newer_release_line(Some(&last), "0.2.0"), None);
        assert_eq!(newer_release_line(Some(&last), "0.3.0"), None);
        assert_eq!(newer_release_line(None, "0.1.0"), None);
    }

    #[test]
    fn the_last_check_survives_a_restart() {
        let directory = ScratchDir::new("update-check");
        let file = directory.join("update-check.json");
        let last = LastCheck { checked: 7, newest: "0.2.0".to_string() };

        last.write(&file).unwrap();
        assert_eq!(LastCheck::read(&file), Some(last));

        system::write_file(&file, "{").unwrap();
        assert_eq!(LastCheck::read(&file), None);
    }
}
