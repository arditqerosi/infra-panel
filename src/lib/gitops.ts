import type { GitopsObject, GitopsState, Guard, GuardedChange } from "@/types";

export const GITOPS_STATES: Record<GitopsState, { text: string; tone: "fine" | "busy" | "warn" | "bad" | "idle" }> = {
  fine: { text: "synced", tone: "fine" },
  running: { text: "syncing", tone: "busy" },
  waiting: { text: "waiting", tone: "idle" },
  differs: { text: "differs from git", tone: "warn" },
  bad: { text: "failed", tone: "bad" },
  not_known: { text: "not known", tone: "idle" },
};

/** `main@sha1:5e20c613…` and bare commits are cut to what people compare. A version stays whole. */
export function shortRevision(revision: string): string {
  return revision
    .replace(/(^|@)sha\d+:/g, (_, before: string) => (before ? " " : ""))
    .replace(/\b([0-9a-f]{8})[0-9a-f]{32,}\b/g, "$1");
}

export const gitopsKey = ({ kind, namespace, name }: GitopsObject) => `${kind}/${namespace}/${name}`;

/** What is known about an object while its guard is read, and after. */
export interface Guarded {
  /** The object can be managed by a tool, so the answer matters. */
  asked: boolean;
  guard: Guard | null;
  error: string | null;
}

export const NOT_GUARDED: Guarded = { asked: false, guard: null, error: null };

/** What to say before `change`. Null: no tool has anything to do with it. */
export function fateText({ asked, guard, error }: Guarded, change: GuardedChange): { kind: "info" | "warning"; text: string } | null {
  if (!asked) return null;
  if (error) return { kind: "warning", text: `Whether Argo CD or Flux undoes this is not known. ${error}` };
  if (!guard) return { kind: "info", text: "Looking whether Argo CD or Flux undoes this…" };
  const answer = guard.answers[change];
  if (answer) return { kind: answer.fate === "kept" ? "info" : "warning", text: answer.text };
  return guard.problem ? { kind: "warning", text: guard.problem } : null;
}
