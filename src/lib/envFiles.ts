import type { EnvFile, EnvFiles, EnvName } from "@/types";

/** There is a value, so a new one replaces it. */
export function isFilled(name: EnvName): boolean {
  return name.state === "set" || name.state === "same" || name.state === "extra";
}

/** Somebody still has to give it a value. */
export function isOpen(name: EnvName): boolean {
  return name.state === "missing" || (name.state === "empty" && !name.may_be_empty);
}

export function openNames(file: EnvFile): EnvName[] {
  return file.names.filter(isOpen);
}

/** Why the app does not write to a file; null when it does. The backend decides again. */
export function whyNotWritable(file: EnvFile, { folder, folder_missing, ignore_line }: EnvFiles): string | null {
  if (folder_missing) return null;
  if (file.kind === "link") return "It is a link to another file, so the app does not read or change it.";
  if (file.kind === "unreadable") return "The user of the app cannot read it as text.";
  switch (file.git) {
    case "ignored":
      return null;
    case "open":
      return `Git does not ignore it, so its passwords could be committed. Add this line to .gitignore, commit it, and bring it to this machine:\n${ignore_line}`;
    case "tracked":
      return `It is in git, so its passwords can be read there. Take it out with git rm --cached ${folder}/${file.name}, ignore it with the line ${ignore_line}, and use new passwords: the old ones stay in the history.`;
    case "unknown":
      return `Git does not say whether it is ignored. Run git status in ${folder} to see why.`;
  }
}

/** The files whose name, or one of whose names, contains the text. */
export function searchFiles(files: EnvFile[], text: string): EnvFile[] {
  const wanted = text.trim().toLowerCase();
  const has = (name: string) => name.toLowerCase().includes(wanted);
  return files.filter((file) => has(file.name) || file.names.some((name) => has(name.name)));
}
