/** The most serious first. */
export type Danger = "data" | "stops" | "weaker";

export type OutageHelp = { kind: "add_servers" } | { kind: "backups" } | { kind: "scale"; workload_id: string; replicas: number };

export interface OutageItem {
  key: string;
  name: string;
  note: string | null;
  /** For the project's repository. */
  lines: string | null;
  /** Why it was left as it is. */
  aside: string | null;
}

export interface Weakness {
  danger: Danger;
  title: string;
  detail: string;
  helps: string;
  items: OutageItem[];
  help: OutageHelp | null;
}

/** What happens when this server dies now. */
export interface ServerFate {
  node: string;
  /** null = nothing. */
  danger: Danger | null;
  summary: string;
  /** Away until Kubernetes started them elsewhere. */
  away: string[];
  /** Do not come back by themselves. */
  stays_away: string[];
  /** Lose a copy and go on. */
  weaker: string[];
  data: string[];
  domains: string[];
}

export interface OutageReport {
  /** With one server there is nothing else to say. */
  only_server: string | null;
  fates: ServerFate[];
  weaknesses: Weakness[];
  fine: string[];
  not_known: string[];
}
