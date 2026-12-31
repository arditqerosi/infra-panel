use super::model::{EnvFile, EnvFiles, EnvName, EnvPlace, FileKind, InGit, NameState, Places};
use super::script::{self, Place};
use crate::pipeline::executor::Executor;
use crate::profile::model::SecretFolder;
use crate::ssh::shell_quote;
use std::time::Duration;
use uuid::Uuid;

const WITHIN: Duration = Duration::from_secs(60);
/// `kubectl` reads lines of at most 64 KB.
const LONGEST: usize = 32 * 1024;

/// The files of one project, on the machine that deploys it.
pub struct Files<'a> {
    pub executor: &'a Executor,
    pub repo: &'a str,
    pub secrets: &'a SecretFolder,
}

/// What a write is about. `seen` is the mark of the file that the person looked at.
pub struct Change<'a> {
    pub file: &'a str,
    pub name: &'a str,
    pub seen: &'a str,
    /// The person knows that there is a value, and that it is lost.
    pub replace: bool,
}

/// Also what `awk` and `git` get, so nothing in it can mean something to them.
pub fn check_target(file: &str, name: &str) -> Result<(), String> {
    let simple = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !file.ends_with(".env") || !simple(file) {
        return Err("The name of the file has letters, digits, '.', '_' and '-', and ends in .env".to_string());
    }
    if !simple(name) || name.starts_with(|c: char| c.is_ascii_digit()) {
        return Err("A name has letters, digits, '.', '_' and '-', and does not start with a digit".to_string());
    }
    Ok(())
}

/// Refuses what `NAME=value` cannot hold.
pub fn check_value(value: &str, replace: bool) -> Result<(), String> {
    if value.contains(['\n', '\r', '\0']) {
        return Err("The value has a line break, which these files cannot hold".to_string());
    }
    if value.len() > LONGEST {
        return Err("The value is longer than 32 KB".to_string());
    }
    if value.is_empty() && replace {
        return Err("Write the new value first".to_string());
    }
    Ok(())
}

/// 192 of 244 random bits of the system, as hexadecimal characters: safe inside an address too.
pub fn generate() -> String {
    let digits = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    // The fixed digits of a UUID are the 13th and 17th.
    digits.char_indices().filter(|(at, _)| !matches!(at % 32, 12 | 16)).map(|(_, digit)| digit).take(48).collect()
}

fn folder(path: &str) -> &str {
    path.strip_suffix('/').unwrap_or(path)
}

pub fn ignore_line(secrets: &SecretFolder) -> String {
    format!("{}/*.env", folder(&secrets.folder))
}

/// The lines of the script's own answer. `None`: it did not come to its end.
fn answer(stdout: &str) -> Option<Vec<&str>> {
    let mut lines: Vec<&str> = stdout.split('\n').filter_map(|line| line.strip_prefix("::")).collect();
    (lines.pop()? == "done").then_some(lines)
}

fn stopped<'a>(lines: &[&'a str]) -> Option<&'a str> {
    lines.iter().find_map(|line| line.strip_prefix("stop "))
}

fn name_of(line: &str, has_template: bool) -> Option<EnvName> {
    let mut words = line.splitn(4, ' ');
    let (state, example, times, name) = (words.next()?, words.next()?, words.next()?, words.next()?);
    let extra = has_template && example == "unknown";
    let state = match state {
        "set" if extra => NameState::Extra,
        "empty" if extra => NameState::ExtraEmpty,
        "set" => NameState::Set,
        "same" => NameState::Same,
        "empty" => NameState::Empty,
        "missing" => NameState::Missing,
        _ => return None,
    };
    Some(EnvName { name: name.to_string(), state, may_be_empty: example == "blank", twice: times == "twice" })
}

fn file_of(line: &str) -> Option<EnvFile> {
    let mut words = line.splitn(5, ' ');
    let kind = match words.next()? {
        "file" => FileKind::File,
        "none" => FileKind::None,
        "link" => FileKind::Link,
        _ => FileKind::Unreadable,
    };
    let git = match words.next()? {
        "ignored" => InGit::Ignored,
        "open" => InGit::Open,
        "tracked" => InGit::Tracked,
        _ => InGit::Unknown,
    };
    let has_template = words.next()? == "template";
    Some(EnvFile { kind, git, has_template, mark: words.next()?.to_string(), name: words.next()?.to_string(), odd_lines: 0, names: Vec::new() })
}

pub(super) fn read_list(lines: &[&str], on: String, secrets: &SecretFolder) -> EnvFiles {
    let mut files: Vec<EnvFile> = Vec::new();
    for line in lines {
        let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (what, files.last_mut()) {
            ("file", _) => files.extend(file_of(rest)),
            ("name", Some(file)) => file.names.extend(name_of(rest, file.has_template)),
            ("odd", Some(file)) => file.odd_lines = rest.parse().unwrap_or(1),
            ("unread", Some(file)) => file.kind = FileKind::Unreadable,
            _ => {}
        }
    }
    let folder_missing = lines.contains(&"folder missing");
    let incomplete = folder_missing || files.is_empty() || files.iter().any(|file| file.kind == FileKind::None);
    let create = secrets.create.as_deref().filter(|_| incomplete).and_then(|path| {
        let path = shell_quote(&format!("./{path}"));
        lines.iter().find_map(|line| match *line {
            "create run" => Some(path.clone()),
            "create bash" => Some(format!("bash {path}")),
            "create read" => Some(format!("sh {path}")),
            _ => None,
        })
    });
    EnvFiles {
        on,
        folder: folder(&secrets.folder).to_string(),
        folder_missing,
        templates_missing: lines.contains(&"templates missing"),
        ignore_line: ignore_line(secrets),
        skipped: lines.contains(&"skipped"),
        create,
        files,
    }
}

impl Files<'_> {
    fn place(&self) -> Place<'_> {
        Place {
            repo: self.executor.path(self.repo),
            folder: folder(&self.secrets.folder),
            templates: self.secrets.templates.as_deref().map(folder).unwrap_or_default(),
        }
    }

    /// Why nothing was done. It is made here and never from the output of a command, which can hold
    /// a line of a file.
    fn why(&self, code: &str, file: &str, name: &str) -> String {
        let folder = folder(&self.secrets.folder);
        let on = self.executor.describe();
        match code {
            "repository" => format!("There is no folder {} on {on}. Correct the repository path in the settings.", self.repo),
            "folder" => format!("There is no folder {folder} in the repository on {on}. Correct `secrets: folder:` in the profile, or make the folder there."),
            "closed" => format!("The user of the app on {on} may not open {folder}"),
            "outside" => format!("{folder} leads out of the repository, so nothing is read or written there"),
            "link" => format!("{file} is a link to another file, so the app does not read or change it"),
            "none" => format!("There is no {file} any more. Look again."),
            "gone" => format!("{name} is not in {file} any more. Look again."),
            "twice" => format!("{name} is in {file} more than once. Remove the wrong line there first."),
            "changed" => format!("{file} was changed meanwhile, so nothing was written. Look again."),
            "filled" => format!("{name} has a value already, so nothing was written. Look again."),
            "tracked" => format!("{file} is in git, so its passwords would be committed. Take it out with `git rm --cached` and add {} to .gitignore. Nothing was written.", ignore_line(self.secrets)),
            "open" => format!("Git does not ignore {file} and new files next to it, so passwords could be committed. Add this line to .gitignore on {on}, and commit it: {}. Nothing was written.", ignore_line(self.secrets)),
            "unknown" => format!("Git does not say whether {file} is ignored, so nothing was written. Run `git status` in {folder} on {on} to see why."),
            "owner" => format!("{file} belongs to another user on {on}, so nothing was written"),
            "cut" => "The value did not arrive whole, so nothing was written. Try again.".to_string(),
            "unreadable" => format!("{file} cannot be read as text by the user of the app on {on}"),
            _ => format!("{file} could not be written on {on}: the folder is not writable, or the disk is full. The old file is unchanged."),
        }
    }

    async fn ask(&self, command: &str) -> Result<String, String> {
        match tokio::time::timeout(WITHIN, self.executor.run(command)).await {
            Ok(output) => Ok(output?.stdout),
            Err(_) => Err(format!("No answer from {} within a minute", self.executor.describe())),
        }
    }

    fn lines<'a>(&self, stdout: &'a str, file: &str, name: &str) -> Result<Vec<&'a str>, String> {
        let lines = answer(stdout).ok_or_else(|| format!("The answer from {} was cut off. Try again.", self.executor.describe()))?;
        match stopped(&lines) {
            Some(code) => Err(self.why(code, file, name)),
            None => Ok(lines),
        }
    }

    pub async fn list(&self) -> Result<EnvFiles, String> {
        let stdout = self.ask(&script::list(&self.place(), self.secrets.create.as_deref().unwrap_or_default())).await?;
        Ok(read_list(&self.lines(&stdout, "", "")?, self.executor.describe(), self.secrets))
    }

    /// The only way for a value to leave the machine.
    pub async fn show(&self, file: &str, name: &str) -> Result<String, String> {
        check_target(file, name)?;
        let stdout = self.ask(&script::show(&self.place(), file, name)).await?;
        let lines = self.lines(&stdout, file, name)?;
        let value = lines.iter().find_map(|line| line.strip_prefix("value ")).ok_or_else(|| self.why("gone", file, name))?;
        if value.contains(char::REPLACEMENT_CHARACTER) {
            return Err(self.why("unreadable", file, name));
        }
        Ok(value.to_string())
    }

    pub async fn places(&self, file: &str, name: &str) -> Result<Places, String> {
        check_target(file, name)?;
        let stdout = self.ask(&script::places(&self.place(), file, name)).await?;
        let lines = self.lines(&stdout, file, name)?;
        let found = lines.iter().filter_map(|line| line.strip_prefix("place ")?.split_once(' '));
        Ok(Places {
            found: found.map(|(file, name)| EnvPlace { file: file.to_string(), name: name.to_string() }).collect(),
            unread: lines.iter().filter_map(|line| line.strip_prefix("unread ")).map(str::to_string).collect(),
        })
    }

    pub async fn put(&self, change: &Change<'_>, value: &str) -> Result<(), String> {
        let Change { file, name, seen, replace } = *change;
        check_target(file, name)?;
        check_value(value, replace)?;
        let part = format!(".deployment-app-{}.env", Uuid::new_v4().simple());
        let command = script::put(&self.place(), file, name, seen, replace, &part);
        let unsure = || format!("The connection to {} ended before it said that {name} is saved. It can be saved or not: look again.", self.executor.describe());
        let output = match tokio::time::timeout(WITHIN, self.executor.run_with_input(&command, format!("{value}\nend\n").as_bytes())).await {
            Ok(output) => output?,
            Err(_) => return Err(unsure()),
        };
        // It is the last thing before the end, so a lost end does not matter.
        if output.stdout.split('\n').any(|line| line == "::saved") {
            return Ok(());
        }
        let lines = answer(&output.stdout).ok_or_else(unsure)?;
        Err(self.why(stopped(&lines).unwrap_or_default(), file, name))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/env_files/service.rs"]
mod tests;
