export type EnvNameState = "set" | "same" | "empty" | "missing" | "extra" | "extra_empty";

/** A name in an env file of a project. The value is not part of it. */
export interface EnvName {
  name: string;
  state: EnvNameState;
  /** The template leaves it empty too. */
  may_be_empty: boolean;
  twice: boolean;
}

export interface EnvFile {
  name: string;
  kind: "file" | "none" | "link" | "unreadable";
  /** `open`: not ignored, so the next commit could take it. */
  git: "ignored" | "open" | "tracked" | "unknown";
  has_template: boolean;
  /** Changes when the file does. A write names the one that was looked at. */
  mark: string;
  odd_lines: number;
  names: EnvName[];
}

export interface EnvFiles {
  /** The machine that has them. */
  on: string;
  folder: string;
  folder_missing: boolean;
  templates_missing: boolean;
  /** The line for `.gitignore`. */
  ignore_line: string;
  skipped: boolean;
  /** The project's own script, as a command for the terminal, while files are missing. */
  create: string | null;
  files: EnvFile[];
}

/** Where the old value of a name is also found. */
export interface EnvPlaces {
  found: { file: string; name: string }[];
  unread: string[];
}
