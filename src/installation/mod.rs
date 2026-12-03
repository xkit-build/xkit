// xkit installs, updates and removes itself: install puts the binary into a directory on the PATH, update replaces it
// with that of the newest release, uninstall takes both back. The releases of github.com/xkit-build/xkit each have a
// manifest.json with the archive of every target and its SHA-256. A copy of a package manager is updated by that.
mod manifest;
mod notice;
mod path;

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use manifest::Manifest;
pub use notice::{UPDATE_CHECK, check as check_for_newer_release};

use crate::common::system;

/// Where the releases are, XKIT_RELEASES names a mirror laid out the same: latest/download/ and download/v<version>/
const RELEASES: &str = "https://github.com/xkit-build/xkit/releases";

#[derive(Debug, PartialEq)]
pub enum SelfCommand {
    Install {
        /// --dir, otherwise $XKIT_INSTALL_DIR, $XDG_BIN_HOME or ~/.local/bin
        directory: Option<PathBuf>,
        /// false with --no-modify-path
        modify_path: bool,
        /// replaces a newer xkit there too
        force: bool,
    },
    Update {
        /// --version: that release instead of the newest, also an older one
        version: Option<String>,
        /// --check only says whether there is a newer one
        check: bool,
    },
    Uninstall {
        /// --all also removes the downloads, the caches and the settings
        all: bool,
    },
}

pub fn run(command: &SelfCommand) -> Result<(), String> {
    return match command {
        SelfCommand::Install { directory, modify_path, force } => install(directory.as_deref(), *modify_path, *force),
        SelfCommand::Update { version, check } => update(version.as_deref(), *check),
        SelfCommand::Uninstall { all } => uninstall(*all),
    };
}

fn releases() -> String {
    return std::env::var("XKIT_RELEASES")
        .ok()
        .filter(|releases| !releases.is_empty())
        .map_or(RELEASES.to_string(), |releases| releases.trim_end_matches('/').to_string());
}

fn binary_name() -> &'static str {
    return if cfg!(windows) { "xkit.exe" } else { "xkit" };
}

/// The binary that runs, with links resolved: a link in the PATH to it still updates the file itself
fn current_binary() -> Result<PathBuf, String> {
    let binary = std::env::current_exe().map_err(|error| format!("could not find the xkit binary: {error}"))?;

    return Ok(system::canonical_path(&binary).unwrap_or(binary));
}

/// The command that updates a copy of a package manager: a package names it when it builds xkit, with
/// XKIT_UPDATE_COMMAND, otherwise where the binary lies tells it
pub fn package_manager(binary: &Path) -> Option<String> {
    if let Some(command) = option_env!("XKIT_UPDATE_COMMAND") {
        return Some(command.to_string());
    }

    let path = binary.to_string_lossy().replace('\\', "/").to_lowercase();
    let managers = [
        ("/nix/store/", "your Nix configuration"),
        ("/cellar/", "brew upgrade xkit"),
        ("/scoop/apps/", "scoop update xkit"),
        ("/winget/packages/", "winget upgrade xkit"),
    ];

    return managers.iter()
        .find(|(part, _)| path.contains(part))
        .map(|(_, command)| command.to_string());
}

fn refuse_package_manager(binary: &Path, what: &str) -> Result<(), String> {
    return match package_manager(binary) {
        Some(command) => Err(format!("{} came from a package manager, it {what}: {command}", binary.display())),
        None => Ok(()),
    };
}

/// What install changed, in the config directory, for update and uninstall
#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
struct Receipt {
    /// the binary install wrote
    binary: PathBuf,
    /// the profiles that got the line with its directory
    profiles: Vec<PathBuf>,
    /// whether its directory went into the user's Path of Windows
    windows_path: bool,
}

impl Receipt {
    fn file() -> PathBuf {
        return system::config_dir().join("install.json");
    }

    fn read() -> Option<Self> {
        let content = system::read_file(&Self::file()).ok()?;

        return serde_json::from_str(&content).ok();
    }

    fn write(&self) -> Result<(), String> {
        let content = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;

        return system::write_file(&Self::file(), &format!("{content}\n"));
    }
}

/// --dir, $XKIT_INSTALL_DIR, $XDG_BIN_HOME, else ~/.local/bin, on Windows too
fn install_directory(directory: Option<&Path>) -> Result<PathBuf, String> {
    let from_environment = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);

    let directory = match directory {
        Some(directory) => directory.to_path_buf(),
        None => match from_environment("XKIT_INSTALL_DIR").or_else(|| from_environment("XDG_BIN_HOME")) {
            Some(directory) => directory,
            None => {
                let home = system::home_dir().ok_or("no home directory, --dir says where xkit goes")?;
                PathBuf::from(home).join(".local").join("bin")
            }
        },
    };

    return std::path::absolute(&directory).map_err(|error| format!("{}: {error}", directory.display()));
}

/// The version an xkit binary prints, None when it does not run
fn version_of(binary: &Path) -> Option<String> {
    let output = std::process::Command::new(binary).arg("--version").output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);

    return stdout.trim().strip_prefix("xkit ").map(str::to_string);
}

/// Copies this binary into the directory, puts the directory on the PATH and notes both for uninstall. The install
/// scripts call it with the binary they downloaded and checked.
fn install(directory: Option<&Path>, modify_path: bool, force: bool) -> Result<(), String> {
    let source = current_binary()?;
    let version = env!("CARGO_PKG_VERSION");
    let directory = install_directory(directory)?;
    let target = directory.join(binary_name());

    let installed = system::canonical_path(&target).is_ok_and(|target| target == source);
    if !installed {
        if let Some(existing) = version_of(&target).filter(|existing| manifest::is_newer(existing, version) && !force) {
            return Err(format!("{} is xkit {existing}, newer than this {version}: --force replaces it", target.display()));
        }

        system::create_dir(&directory)?;
        place(&source, &target)?;
    }

    let mut receipt = Receipt::read().unwrap_or_default();
    receipt.binary = target.clone();

    let mut path_note = None;
    if modify_path && !path::on_path(&directory) {
        let changed = put_on_path(&directory, &mut receipt)?;
        path_note = Some(changed);
    }

    receipt.write()?;
    println!("xkit {version} is installed in {}", target.display());

    match path_note {
        Some(changed) if changed.is_empty() => {}
        Some(changed) => {
            println!("{} is on the PATH in {}", directory.display(), changed.join(", "));
            match cfg!(windows) {
                true => println!("A new terminal finds xkit"),
                false => println!("A new terminal finds xkit, this one after: export PATH=\"{}:$PATH\"", directory.display()),
            }
        }
        None if !path::on_path(&directory) => println!("{} is not on the PATH, add it to run xkit by its name", directory.display()),
        None => {}
    }

    return Ok(());
}

/// Puts the directory on the PATH and returns where, for the message
fn put_on_path(directory: &Path, receipt: &mut Receipt) -> Result<Vec<String>, String> {
    if cfg!(windows) {
        if path::add_to_windows_path(directory)? {
            receipt.windows_path = true;
            return Ok(vec!["the Path of your Windows user".to_string()]);
        }

        return Ok(vec![]);
    }

    let home = PathBuf::from(system::home_dir().ok_or("no home directory for the profiles of the shells")?);
    let shell = std::env::var("SHELL").unwrap_or_default();
    let zdotdir = std::env::var_os("ZDOTDIR").filter(|value| !value.is_empty()).map(PathBuf::from);
    let fish_config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map_or(home.join(".config"), PathBuf::from)
        .join("fish");

    let profiles = path::profiles(&home, &shell, zdotdir.as_deref(), &fish_config);
    let changed = path::add_to_profiles(directory, &home, &profiles)?;

    for profile in &changed {
        if !receipt.profiles.contains(profile) {
            receipt.profiles.push(profile.clone());
        }
    }

    return Ok(changed.iter()
        .map(|profile| match profile.strip_prefix(&home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => profile.display().to_string(),
        })
        .collect());
}

/// Copies `source` next to `target` and renames it over it, so `target` is never half written. A target that runs,
/// which Windows does not let anyone replace, moves aside first.
fn place(source: &Path, target: &Path) -> Result<(), String> {
    let partial = target.with_extension("partial");
    let _ = fs::remove_file(&partial);

    fs::copy(source, &partial)
        .map_err(|error| format!("could not write {}: {error}", partial.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("could not make {} executable: {error}", partial.display()))?;
    }

    if fs::rename(&partial, target).is_ok() {
        return Ok(());
    }

    let aside = target.with_extension("old");
    let _ = fs::remove_file(&aside);
    fs::rename(target, &aside)
        .and_then(|_| fs::rename(&partial, target))
        .map_err(|error| format!("could not replace {}: {error}", target.display()))?;
    let _ = fs::remove_file(&aside);

    return Ok(());
}

/// Replaces this binary with that of the newest release, or of --version. The archive is checked against the
/// manifest, the new binary has to print its version before it takes the place of the old one.
fn update(version: Option<&str>, check: bool) -> Result<(), String> {
    let binary = current_binary()?;
    let current = env!("CARGO_PKG_VERSION");
    let releases = releases();
    let manifest = Manifest::fetch(&releases, version)?;
    let newer = manifest::is_newer(&manifest.version, current);
    notice::LastCheck::note(&manifest.version);

    if check {
        match newer {
            true => println!("xkit {} is out, this is {current}: xkit self update", manifest.version),
            false => println!("xkit {current} is the newest release"),
        }

        return Ok(());
    }

    refuse_package_manager(&binary, "is updated by that")?;

    if manifest.version == current && version.is_some() {
        println!("xkit {current} is this one already");
        return Ok(());
    }

    if version.is_none() && !newer {
        println!("xkit {current} is the newest release");
        return Ok(());
    }

    let file = manifest.file(manifest::release_target()?)?;
    let url = format!("{}/{}", manifest::release_url(&releases, &manifest.version), file.archive);
    let directory = binary.parent().ok_or_else(|| format!("{} has no directory", binary.display()))?;

    // next to the binary, so the new one is renamed over it on the same file system
    let work = directory.join(format!(".xkit-update-{}", std::process::id()));
    let result = replace_with_release(&binary, &work, &url, file, &manifest.version);
    let _ = system::remove_dir(&work);
    result?;

    println!("xkit {current} is now {}", manifest.version);
    for change in manifest.changes.iter().take(20) {
        println!("  {change}");
    }

    return Ok(());
}

fn replace_with_release(binary: &Path, work: &Path, url: &str, file: &manifest::ReleaseFile, version: &str) -> Result<(), String> {
    system::create_dir(work).map_err(|error| {
        format!("{error}\n{} is not writable for you: update it the way it was installed, or install xkit into a directory of yours", work.parent().map_or(String::new(), |parent| parent.display().to_string()))
    })?;

    let archive = work.join(&file.archive);
    let downloaded = system::download_checked(url, &archive, true, None, |partial| {
        let size = fs::metadata(partial).map_or(0, |metadata| metadata.len());
        if size != file.size {
            return Err(format!("{url} has {size} bytes, the manifest says {}", file.size));
        }

        let sha256 = system::sha(partial, 256)?;
        return match sha256 == file.sha256.to_ascii_lowercase() {
            true => Ok(()),
            false => Err(format!("checksum mismatch for {url} (expected {}, got {sha256})", file.sha256)),
        };
    })?;

    if !downloaded {
        return Err(format!("{url} is not there"));
    }

    let unpacked = work.join("unpacked");
    system::extract(&archive, &unpacked)?;

    let new = system::files_below(&[unpacked.clone()])
        .into_iter()
        .find(|path| path.file_name().is_some_and(|name| name == binary_name()))
        .ok_or_else(|| format!("{url} has no {}", binary_name()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).map_err(|error| error.to_string())?;
    }

    match version_of(&new) {
        Some(printed) if printed == version => {}
        printed => return Err(format!("the binary of {url} does not run as xkit {version} here: it printed {printed:?}")),
    }

    return self_replace::self_replace(&new)
        .map_err(|error| format!("could not replace {}: {error}", binary.display()));
}

/// Removes the binary and the lines in the profiles or the Path of Windows that install wrote, with --all also
/// the downloads, the caches and the settings
fn uninstall(all: bool) -> Result<(), String> {
    let binary = current_binary()?;
    refuse_package_manager(&binary, "is removed by that")?;

    let receipt = Receipt::read();
    let installed = receipt.as_ref().map_or(binary.clone(), |receipt| receipt.binary.clone());

    if let Some(receipt) = &receipt {
        path::remove_from_profiles(&receipt.profiles)?;

        if receipt.windows_path && let Some(directory) = receipt.binary.parent() {
            path::remove_from_windows_path(directory)?;
        }

        for profile in &receipt.profiles {
            println!("Removed the line of xkit from {}", profile.display());
        }
    }

    let _ = fs::remove_file(Receipt::file());

    if all {
        // without the separator join("") leaves at the end
        let mut directories: Vec<PathBuf> = [system::data_dir(""), system::cache_dir(""), system::config_dir()]
            .into_iter()
            .map(|directory| directory.components().collect())
            .collect();
        directories.dedup();

        for directory in directories.iter().filter(|directory| directory.exists()) {
            system::remove_dir(directory)?;
            println!("Removed {}", directory.display());
        }
    }

    let installed_is_this = system::canonical_path(&installed).is_ok_and(|installed| installed == binary);
    match installed_is_this {
        true => self_replace::self_delete().map_err(|error| format!("could not remove {}: {error}", binary.display()))?,
        false if installed.exists() => fs::remove_file(&installed)
            .map_err(|error| format!("could not remove {}: {error}", installed.display()))?,
        false => {}
    }

    println!("Removed {}", installed.display());

    return Ok(());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_of_package_managers_are_updated_by_them() {
        assert_eq!(package_manager(Path::new("/opt/homebrew/Cellar/xkit/0.1.0/bin/xkit")).unwrap(), "brew upgrade xkit");
        assert_eq!(package_manager(Path::new("/nix/store/abc-xkit-0.1.0/bin/xkit")).unwrap(), "your Nix configuration");
        assert_eq!(package_manager(Path::new("C:\\Users\\a\\scoop\\apps\\xkit\\current\\xkit.exe")).unwrap(), "scoop update xkit");
        assert_eq!(package_manager(Path::new("/home/a/.local/bin/xkit")), None);
    }

    #[test]
    fn the_directory_comes_from_the_option_then_the_environment() {
        // absolute on every system: /opt/bin is not on Windows, there it lies on the drive of the current directory
        let absolute = std::env::temp_dir().join("bin");
        assert_eq!(install_directory(Some(&absolute)).unwrap(), absolute);
        assert_eq!(install_directory(Some(Path::new("bin"))).unwrap(), std::env::current_dir().unwrap().join("bin"));
        assert!(install_directory(None).unwrap().is_absolute());
    }

    #[test]
    fn place_replaces_the_target_in_one_step() {
        let directory = crate::common::test_support::ScratchDir::new("place");
        let source = directory.join("new");
        let target = directory.join("xkit");
        system::write_file(&source, "new").unwrap();
        system::write_file(&target, "old").unwrap();

        place(&source, &target).unwrap();

        assert_eq!(system::read_file(&target).unwrap(), "new");
        assert!(!target.with_extension("partial").exists());
    }
}
