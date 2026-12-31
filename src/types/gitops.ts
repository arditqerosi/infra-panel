export type GitopsTool = "Argo CD" | "Flux";

export type GitopsKind = "Application" | "Kustomization" | "HelmRelease";

export type GitopsState = "fine" | "running" | "waiting" | "differs" | "bad" | "not_known";

export interface GitopsSource {
  kind: string;
  /** Null when its object could not be read. */
  address: string | null;
  path: string | null;
  wanted: string | null;
  problem: string | null;
}

/** An Application, Kustomization or HelmRelease. */
export interface GitopsObject {
  tool: GitopsTool;
  kind: GitopsKind;
  namespace: string;
  name: string;
  state: GitopsState;
  /** In the words of the tool. */
  words: string;
  error: string | null;
  sources: GitopsSource[];
  revision: string | null;
  deployed_at: string | null;
  paused: boolean;
  /** It syncs only when somebody starts it. */
  by_hand: boolean;
  /** A sync deletes what git no longer has. */
  prunes: boolean;
  /** Why it cannot be done here. */
  no_sync: string | null;
  no_pause: string | null;
  /** Another cluster that it writes to. */
  elsewhere: string | null;
  /** The object that writes this one from git. */
  parent: string | null;
  namespaces: string[];
  /** What it reaches outside the shown namespaces. Not empty: it can only be looked at. */
  outside: string[];
}

export interface GitopsOverview {
  tools: GitopsTool[];
  items: GitopsObject[];
  problems: string[];
}

export type GuardedChange =
  | "scale"
  | "restart"
  | "go_back"
  | "edit"
  | "suspend"
  | "auto_sync"
  | "limits"
  | "switch"
  | "update"
  | "remove";

export interface GuardAnswer {
  fate: "undone" | "maybe" | "later" | "kept";
  text: string;
}

/** What Argo CD or Flux does with changes to one object or package. */
export interface Guard {
  tool: GitopsTool | null;
  by: string | null;
  answers: Partial<Record<GuardedChange, GuardAnswer>>;
  /** Why it is not known whether a tool manages this. */
  problem: string | null;
}

export interface ManagedPackage {
  namespace: string;
  name: string;
  tool: GitopsTool;
}
