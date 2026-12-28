import type { NodeUsage } from "@/types/monitoring";

export type AuthType = "key" | "password";

export interface Server {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  auth_type: AuthType;
  /** Checked in the background. */
  monitored: boolean;
  /** The server this one is reached through. */
  jump_server_id: string | null;
  created_at: string;
}

export interface CreateServer {
  name: string;
  host: string;
  port?: number;
  username: string;
  auth_type: AuthType;
  ssh_private_key?: string;
  key_passphrase?: string;
  password?: string;
  jump_server_id?: string;
}

/** A secret that is empty or left out stays as it is. */
export interface UpdateServer {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  auth_type: AuthType;
  ssh_private_key?: string | null;
  key_passphrase?: string | null;
  password?: string | null;
  jump_server_id?: string | null;
}

export interface CronJob {
  id: number;
  schedule: string;
  command: string;
  enabled: boolean;
}

export interface CreateCronJob {
  schedule: string;
  command: string;
}

export interface UpdateCronJob {
  id: number;
  schedule: string;
  command: string;
}

export interface FileEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  /** Unix seconds */
  modified: number | null;
  permissions: number | null;
}

export interface RemoteFolder {
  path: string;
  entries: FileEntry[];
}

/** What the background check last saw of a server. */
export interface ServerHealth {
  at: string;
  reachable: boolean;
  error: string | null;
  host: NodeUsage | null;
  /** null = no Docker there */
  containers: number | null;
  problems: string[];
}

export interface LogHits {
  /** Newest first. */
  hits: { container: string; at: string; line: string }[];
  containers: number;
  /** Containers with more matches than are shown. */
  cut: string[];
  /** Logs that could not be read, with the reason. */
  unread: string[];
}

export interface ImageSpace {
  space: { kind: string; size: string; reclaimable: string }[];
  /** A null name = left over from a build or a pull. */
  unused: { name: string | null; size: string; age: string }[];
}

export type ImageCleanUp = "leftovers" | "unused" | "cache";

export interface ImageScan {
  image: string;
  vulnerabilities: {
    severity: "CRITICAL" | "HIGH";
    id: string;
    package: string;
    installed: string;
    /** Empty = there is no fix yet. */
    fixed: string;
    title: string;
  }[];
  error: string | null;
}

export interface SecurityFinding {
  level: "bad" | "warning" | "unknown" | "fine";
  title: string;
  detail: string;
  /** What it is about, one by one. */
  items: string[];
}

export interface DockerState {
  /** Whether Docker starts with the server. */
  at_boot: "yes" | "no" | "unknown";
  running: { name: string; policy: string; comes_back: boolean }[];
  /** Stopped now, and started by Docker the next time it starts. */
  starts: string[];
}

export interface UpdatesPlan {
  /** `from` null = it is new on the server. */
  packages: { name: string; from: string | null; to: string; security: boolean }[];
  held_back: string[];
  /** The program that installs packages at this moment. */
  waits_for: string | null;
  half_installed: string[];
  no_space: string | null;
  warning: string | null;
  /** Only when Docker itself is among the updates. */
  docker: DockerState | null;
  refused: string | null;
}

export interface UpdatesRun {
  server_id: string;
  status: "running" | "success" | "failed";
  log: string;
  /** How it ended, or what is wrong with the connection while it runs. */
  message: string | null;
}

export interface RestartPlan {
  docker: DockerState | null;
  servers_behind: string[];
  clusters_behind: string[];
  refused: string | null;
}

export interface RestartRun {
  server_id: string;
  status: "running" | "success" | "failed";
  text: string;
  containers: { back: string[]; missing: { name: string; why: string }[] };
}

export interface SignIns {
  /** `country`: two letters, null when it is not known. */
  accepted: { user: string; address: string; country: string | null; method: string; count: number; last: string; new: boolean }[];
  refused: { address: string; country: string | null; count: number; users: string[]; last: string }[];
}

export interface SignInKey {
  fingerprint: string;
  kind: string;
  comment: string;
  /** The key this app signs in with. */
  ours: boolean;
}

export interface SavedCommand {
  id: string;
  server_id: string;
  name: string;
  command: string;
  confirm: boolean;
}

export type SaveCommand = Omit<SavedCommand, "id"> & { id?: string };

export interface CommandOutput {
  text: string;
  done: boolean;
  status: number | null;
  error: string | null;
}
