use serde::Serialize;

/// What the page shows. It holds names and states, never a value.
#[derive(Debug, Serialize, PartialEq)]
pub struct EnvFiles {
    /// `user@host`, or this machine.
    pub on: String,
    pub folder: String,
    pub folder_missing: bool,
    /// The profile names a folder with examples that is not there, or not in the repository.
    pub templates_missing: bool,
    /// The line for `.gitignore` that covers every file of the folder.
    pub ignore_line: String,
    /// There are files with a name that the app does not take.
    pub skipped: bool,
    /// The project's own script as a command for the terminal, while files are missing.
    pub create: Option<String>,
    pub files: Vec<EnvFile>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct EnvFile {
    pub name: String,
    pub kind: FileKind,
    pub git: InGit,
    pub has_template: bool,
    /// Changes when the file does. A write names the one that the person looked at.
    pub mark: String,
    /// Lines that `kubectl` refuses, or fills from the environment of the deploy.
    pub odd_lines: u32,
    pub names: Vec<EnvName>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    File,
    None,
    Link,
    Unreadable,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum InGit {
    Ignored,
    /// Not ignored: the next commit could take it.
    Open,
    Tracked,
    Unknown,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct EnvName {
    pub name: String,
    pub state: NameState,
    /// The template leaves it empty too.
    pub may_be_empty: bool,
    pub twice: bool,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NameState {
    Set,
    Same,
    Empty,
    Missing,
    /// In the file, not in its template, with a value.
    Extra,
    ExtraEmpty,
}

/// Where the old value of a name is also found.
#[derive(Debug, Serialize, PartialEq)]
pub struct Places {
    pub found: Vec<EnvPlace>,
    /// Files that could not be looked at.
    pub unread: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct EnvPlace {
    pub file: String,
    pub name: String,
}
