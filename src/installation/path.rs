// The directory of the xkit command on the PATH: a line in the profiles of the shells on Linux and macOS, the user's
// Path of Windows. Each change is noted in the receipt, so that uninstall takes back what install did.
use std::path::{Path, PathBuf};

use crate::common::system;

/// The end of the line install writes into a profile, uninstall removes the lines that end with it
const MARKER: &str = "# xkit self install, xkit self uninstall removes this line";

/// Whether the PATH this process got already has `directory`
pub fn on_path(directory: &Path) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };

    return std::env::split_paths(&path).any(|entry| same_directory(&entry, directory));
}

fn same_directory(a: &Path, b: &Path) -> bool {
    let normal = |path: &Path| {
        let text = path.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
        if cfg!(windows) { text.to_lowercase() } else { text }
    };

    return normal(a) == normal(b);
}

/// The profiles that get the line: ~/.profile for sh and login shells, those of bash and zsh when that is the
/// shell or they exist, and a file of its own in conf.d of fish
pub fn profiles(home: &Path, shell: &str, zdotdir: Option<&Path>, fish_config: &Path) -> Vec<PathBuf> {
    let is_shell = |name: &str| Path::new(shell).file_name().is_some_and(|file| file == name);
    let mut profiles = vec![home.join(".profile")];

    if is_shell("bash") || home.join(".bashrc").is_file() {
        profiles.push(home.join(".bashrc"));
    }

    // bash reads it instead of .profile when it exists
    if home.join(".bash_profile").is_file() {
        profiles.push(home.join(".bash_profile"));
    }

    // zsh reads .zshenv for every shell, also those that run a script
    let zsh_home = zdotdir.unwrap_or(home);
    if is_shell("zsh") || zsh_home.join(".zshenv").is_file() || zsh_home.join(".zshrc").is_file() {
        profiles.push(zsh_home.join(".zshenv"));
    }

    if is_shell("fish") || fish_config.is_dir() {
        profiles.push(fish_config.join("conf.d").join("xkit.fish"));
    }

    return profiles;
}

/// The line that puts `directory` in front of the PATH unless it is there, with $HOME where it is below it
pub fn profile_line(directory: &Path, home: &Path, fish: bool) -> String {
    let below_home = directory.strip_prefix(home)
        .ok()
        .map(|rest| rest.to_string_lossy().replace('\\', "/"))
        .filter(|rest| rest.chars().all(|char| char.is_ascii_alphanumeric() || "._-/".contains(char)));

    if fish {
        let directory = match below_home {
            Some(rest) => format!("$HOME/{rest}"),
            None => format!("'{}'", directory.to_string_lossy().replace('\\', "\\\\").replace('\'', "\\'")),
        };

        return format!("contains -- {directory} $PATH; or set -gx PATH {directory} $PATH  {MARKER}");
    }

    let directory = match below_home {
        Some(rest) => format!("$HOME/{rest}"),
        None => directory.to_string_lossy()
            .chars()
            .map(|char| match char {
                '"' | '\\' | '$' | '`' => format!("\\{char}"),
                char => char.to_string(),
            })
            .collect(),
    };

    return format!("case \":$PATH:\" in *\":{directory}:\"*) ;; *) export PATH=\"{directory}:$PATH\" ;; esac  {MARKER}");
}

/// The profile with `line` at its end, None when it has a line of install already
pub fn with_line(profile: &str, line: &str) -> Option<String> {
    if profile.lines().any(|existing| existing.trim_end().ends_with(MARKER)) {
        return None;
    }

    let separator = match profile.is_empty() || profile.ends_with('\n') {
        true => "",
        false => "\n",
    };

    return Some(format!("{profile}{separator}{line}\n"));
}

/// The profile without the lines of install, None when it has none
pub fn without_lines(profile: &str) -> Option<String> {
    if !profile.lines().any(|line| line.trim_end().ends_with(MARKER)) {
        return None;
    }

    let kept: Vec<&str> = profile.lines()
        .filter(|line| !line.trim_end().ends_with(MARKER))
        .collect();

    return Some(match kept.is_empty() {
        true => String::new(),
        false => format!("{}\n", kept.join("\n")),
    });
}

/// Writes the line into every profile that lacks it and returns those it went into
pub fn add_to_profiles(directory: &Path, home: &Path, profiles: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut changed = vec![];

    for profile in profiles {
        let fish = profile.extension().is_some_and(|extension| extension == "fish");
        let content = match profile.is_file() {
            true => system::read_file(profile)?,
            false => String::new(),
        };

        if let Some(content) = with_line(&content, &profile_line(directory, home, fish)) {
            system::create_parent_dir(profile)?;
            system::write_file(profile, &content)?;
            changed.push(profile.clone());
        }
    }

    return Ok(changed);
}

/// Takes the line out of the profiles again, a profile that is empty then goes too: install made it
pub fn remove_from_profiles(profiles: &[PathBuf]) -> Result<(), String> {
    for profile in profiles.iter().filter(|profile| profile.is_file()) {
        let Some(content) = without_lines(&system::read_file(profile)?) else {
            continue;
        };

        match content.trim().is_empty() {
            true => std::fs::remove_file(profile).map_err(|error| format!("could not remove {}: {error}", profile.display()))?,
            false => system::write_file(profile, &content)?,
        }
    }

    return Ok(());
}

/// The Path of Windows with `directory` at its end, None when it has it already
#[cfg(any(windows, test))]
pub fn windows_path_with(path: &str, directory: &str) -> Option<String> {
    let entries: Vec<&str> = path.split(';').filter(|entry| !entry.is_empty()).collect();

    if entries.iter().any(|entry| same_directory(Path::new(entry), Path::new(directory))) {
        return None;
    }

    let mut entries = entries;
    entries.push(directory);

    return Some(entries.join(";"));
}

/// The Path of Windows without `directory`, None when it does not have it
#[cfg(any(windows, test))]
pub fn windows_path_without(path: &str, directory: &str) -> Option<String> {
    let entries: Vec<&str> = path.split(';').filter(|entry| !entry.is_empty()).collect();
    let kept: Vec<&str> = entries.iter()
        .copied()
        .filter(|entry| !same_directory(Path::new(entry), Path::new(directory)))
        .collect();

    return match kept.len() == entries.len() {
        true => None,
        false => Some(kept.join(";")),
    };
}

/// The user's Path of Windows in the registry, as written, with %USERPROFILE% and the like, and its kind of value
#[cfg(windows)]
fn read_windows_path() -> Result<(String, String), String> {
    // DoNotExpandEnvironmentNames keeps %USERPROFILE%, ExpandString keeps it working
    let script = "$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')\n\
        $value = $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')\n\
        $kind = 'ExpandString'\n\
        if ($key.GetValueNames() -contains 'Path') { $kind = $key.GetValueKind('Path').ToString() }\n\
        Write-Output $kind\n\
        Write-Output $value";
    let output = system::command_output(&mut powershell(script), "reading the Path of Windows")?;
    let mut lines = output.lines();
    let kind = lines.next().unwrap_or("ExpandString").trim().to_string();
    let value = lines.next().unwrap_or("").trim().to_string();

    return Ok((kind, value));
}

#[cfg(windows)]
fn write_windows_path(kind: &str, value: &str) -> Result<(), String> {
    // a variable set through .NET also tells the programs that are open, like Explorer, that the environment
    // changed: the next terminal has the Path
    let script = "$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)\n\
        $key.SetValue('Path', $env:XKIT_PATH_VALUE, [Microsoft.Win32.RegistryValueKind]$env:XKIT_PATH_KIND)\n\
        [Environment]::SetEnvironmentVariable('XKIT_PATH_CHANGED', '1', 'User')\n\
        [Environment]::SetEnvironmentVariable('XKIT_PATH_CHANGED', $null, 'User')";
    let mut command = powershell(script);
    command.env("XKIT_PATH_VALUE", value).env("XKIT_PATH_KIND", kind);

    return system::run_command_quietly(&mut command, "writing the Path of Windows");
}

#[cfg(windows)]
fn powershell(script: &str) -> std::process::Command {
    let mut command = std::process::Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]);

    return command;
}

/// Puts `directory` into the user's Path of Windows, false when it was there
#[cfg(windows)]
pub fn add_to_windows_path(directory: &Path) -> Result<bool, String> {
    let (kind, value) = read_windows_path()?;

    return match windows_path_with(&value, &directory.to_string_lossy()) {
        Some(value) => write_windows_path(&kind, &value).map(|_| true),
        None => Ok(false),
    };
}

#[cfg(windows)]
pub fn remove_from_windows_path(directory: &Path) -> Result<(), String> {
    let (kind, value) = read_windows_path()?;

    return match windows_path_without(&value, &directory.to_string_lossy()) {
        Some(value) => write_windows_path(&kind, &value),
        None => Ok(()),
    };
}

#[cfg(not(windows))]
pub fn add_to_windows_path(_directory: &Path) -> Result<bool, String> {
    return Ok(false);
}

#[cfg(not(windows))]
pub fn remove_from_windows_path(_directory: &Path) -> Result<(), String> {
    return Ok(());
}

#[cfg(test)]
mod tests {
    use crate::common::test_support::ScratchDir;

    use super::*;

    #[test]
    fn the_line_puts_the_directory_in_front_once_with_home_where_it_can() {
        let home = Path::new("/home/a");

        assert_eq!(
            profile_line(Path::new("/home/a/.local/bin"), home, false),
            format!("case \":$PATH:\" in *\":$HOME/.local/bin:\"*) ;; *) export PATH=\"$HOME/.local/bin:$PATH\" ;; esac  {MARKER}")
        );
        assert_eq!(
            profile_line(Path::new("/opt/x $y"), home, false),
            format!("case \":$PATH:\" in *\":/opt/x \\$y:\"*) ;; *) export PATH=\"/opt/x \\$y:$PATH\" ;; esac  {MARKER}")
        );
        assert_eq!(
            profile_line(Path::new("/home/a/.local/bin"), home, true),
            format!("contains -- $HOME/.local/bin $PATH; or set -gx PATH $HOME/.local/bin $PATH  {MARKER}")
        );
        assert_eq!(
            profile_line(Path::new("/opt/it's"), home, true),
            format!("contains -- '/opt/it\\'s' $PATH; or set -gx PATH '/opt/it\\'s' $PATH  {MARKER}")
        );
    }

    #[test]
    fn a_profile_gets_the_line_once_and_loses_only_it() {
        let line = profile_line(Path::new("/home/a/.local/bin"), Path::new("/home/a"), false);
        let profile = "export EDITOR=vim";

        let added = with_line(profile, &line).unwrap();
        assert_eq!(added, format!("export EDITOR=vim\n{line}\n"));
        assert_eq!(with_line(&added, &line), None);
        assert_eq!(with_line("", &line).unwrap(), format!("{line}\n"));

        assert_eq!(without_lines(&added).unwrap(), "export EDITOR=vim\n");
        assert_eq!(without_lines("export EDITOR=vim\n"), None);
        assert_eq!(without_lines(&format!("{line}\n")).unwrap(), "");
    }

    #[test]
    fn profiles_follow_the_shell_and_the_files_there_are() {
        let home = ScratchDir::new("profiles");
        let fish = home.join(".config/fish");

        assert_eq!(profiles(&home, "/bin/zsh", None, &fish), vec![home.join(".profile"), home.join(".zshenv")]);
        assert_eq!(profiles(&home, "/bin/bash", None, &fish), vec![home.join(".profile"), home.join(".bashrc")]);

        system::write_file(&home.join(".bash_profile"), "").unwrap();
        system::create_dir(&fish).unwrap();
        let zdotdir = home.join("zsh");
        assert_eq!(
            profiles(&home, "/usr/bin/zsh", Some(&zdotdir), &fish),
            vec![home.join(".profile"), home.join(".bash_profile"), zdotdir.join(".zshenv"), fish.join("conf.d/xkit.fish")]
        );
    }

    #[test]
    fn install_and_uninstall_leave_the_profiles_as_they_were() {
        let home = ScratchDir::new("profile-lines");
        let profile = home.join(".zshenv");
        let fish = home.join(".config/fish/conf.d/xkit.fish");
        system::write_file(&profile, "export A=1\n").unwrap();
        let directory = home.join(".local/bin");

        let changed = add_to_profiles(&directory, &home, &[profile.clone(), fish.clone()]).unwrap();
        assert_eq!(changed, vec![profile.clone(), fish.clone()]);
        assert!(system::read_file(&profile).unwrap().contains("export PATH=\"$HOME/.local/bin:$PATH\""));
        assert!(add_to_profiles(&directory, &home, &[profile.clone()]).unwrap().is_empty());

        remove_from_profiles(&changed).unwrap();
        assert_eq!(system::read_file(&profile).unwrap(), "export A=1\n");
        assert!(!fish.exists());
    }

    #[test]
    fn the_path_of_windows_gets_the_directory_once() {
        let path = "%USERPROFILE%\\AppData\\Local\\Microsoft\\WindowsApps;C:\\Tools";

        assert_eq!(
            windows_path_with(path, "C:\\Users\\a\\.local\\bin").unwrap(),
            format!("{path};C:\\Users\\a\\.local\\bin")
        );
        assert_eq!(windows_path_with("C:\\Tools;", "C:\\Tools\\"), None);
        assert_eq!(windows_path_with("", "C:\\bin").unwrap(), "C:\\bin");
        assert_eq!(windows_path_without(&format!("{path};C:\\bin"), "C:\\bin").unwrap(), path);
        assert_eq!(windows_path_without(path, "C:\\bin"), None);
    }
}
