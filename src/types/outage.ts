/** The most serious first. */
export type Danger = "data" | "stops" | "weaker";

export type OutageHelp = { kind: "add_servers" } | { kind: "backups" } | { kind: "keep_alive" } | { kind: "scale"; workload_id: string; replicas: number };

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

/** Data that is on several servers, or meant to be. */
export interface CopiedData {
  way: "postgres" | "longhorn";
  namespace: string;
  name: string;
  /** The server of the copy that is written to. */
  main: string | null;
  on: string[];
  ready: number;
  wanted: number;
  waits: boolean;
  /** What the operator says when not all is well. */
  state: string | null;
}

export interface PostgresSteps {
  problems: string[];
  changes: string[];
  notes: string[];
  operator: { namespace: string; copies: number } | null;
  install: string;
  scale: string;
  lines: string;
  host: string;
  secret: string;
  /** The new database, once it is there. */
  now: CopiedData | null;
}

/** How data that is on one server can survive that server. */
export interface KeepAlive {
  name: string;
  claims: string[];
  kind: string | null;
  backup: string | null;
  schedule: string | null;
  servers: number;
  /** Too small for storage that copies itself. */
  small: string[];
  postgres: PostgresSteps | null;
  postgres_error: string | null;
}
