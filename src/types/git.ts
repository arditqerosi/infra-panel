export interface GitAccount {
  id: string;
  provider: string;
  name: string;
  login: string;
  /** Of a self-hosted GitLab; empty for the public hosts. */
  address: string;
  created_at: string;
}

export interface GitRepo {
  name: string;
  clone_url: string;
  ssh_url: string;
  default_branch: string;
  private: boolean;
}

export interface GitCommit {
  hash: string;
  subject: string;
  author: string;
  at: string;
}

export type CiState = "passed" | "failed" | "running" | "none";

export interface CiRun {
  id: string;
  name: string;
  number: string;
  /** Of the commit; not every host sends it. */
  title: string;
  commit: string;
  branch: string;
  state: CiState;
  /** The host's own word for the state. */
  detail: string;
  started_at: string | null;
  finished_at: string | null;
  url: string;
  /** GitHub only: the id of its workflow. */
  workflow: string;
  can_rerun: boolean;
  can_cancel: boolean;
}

/** `start`: it waits for a person. */
export type CiJobAction = "rerun" | "start";

export interface CiJob {
  id: string;
  name: string;
  stage: string;
  state: CiState;
  detail: string;
  started_at: string | null;
  finished_at: string | null;
  steps: { name: string; state: CiState; detail: string }[];
  has_log: boolean;
  action: CiJobAction | null;
}

export interface CiLog {
  text: string;
  /** The beginning was left out. */
  cut: boolean;
}

export interface CiWorkflow {
  id: string;
  name: string;
  path: string;
}
