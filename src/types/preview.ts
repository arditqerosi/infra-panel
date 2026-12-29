import type { Snapshot } from "@/types/cluster";
import type { MetricsSnapshot } from "@/types/monitoring";
import type { ImageCheck } from "@/types/pipeline";

/** `each`: Let's Encrypt, one for each copy. `wildcard`: one for all, with a Cloudflare token. */
export type PreviewCertificate = "each" | "wildcard" | "secret" | "none";

export interface PreviewSettings {
  domain: string;
  /** GB, of all copies together. */
  memory: number;
  copies: number;
  days: number;
  certificate: PreviewCertificate;
  secret: string | null;
  /** The app put the certificate into Traefik's list. Only the backend decides this. */
  added?: boolean;
}

export interface PreviewState {
  ok: boolean;
  text: string;
}

export interface PreviewSetup {
  settings: PreviewSettings | null;
  traefik: { namespace: string; class: string | null; external_names: boolean } | null;
  /** Where visitors reach the cluster, as far as it knows. */
  addresses: string[];
  cert_manager: boolean;
  /** The namespace of Traefik's certificate list. */
  store: string | null;
  gate: PreviewState | null;
  certificate: PreviewState | null;
  free: number | null;
  errors: string[];
}

export interface Preview {
  name: string;
  namespace: string;
  project: string;
  branch: string;
  version: string;
  host: string;
  by: string;
  created: string;
  until: string | null;
  state: "starting" | "running" | "ready" | "failed" | "removing";
  problem: string | null;
  memory: number;
}

export interface PreviewList {
  settings: PreviewSettings | null;
  copies: Preview[];
  all_copies: number;
  all_memory: number;
}

export interface PreviewStep {
  step_id: string;
  name: string;
  status: string;
  started_at: string | null;
  finished_at: string | null;
}

export interface PreviewDetail {
  copy: Preview;
  steps: PreviewStep[];
}

export interface PreviewPrograms {
  snapshot: Snapshot;
  metrics: MetricsSnapshot;
}

export interface PreviewBranch {
  name: string;
  version: string;
  author: string;
  at: string;
  subject: string;
  /** The name a copy would get. */
  suggested: string;
}

/** By `branch version`: the newest version and how many commits newer it is. Null = the branch is gone. */
export type PreviewNews = Record<string, [string, number | null] | null>;

export interface PreviewPlan {
  name: string;
  namespace: string;
  host: string;
  branch: PreviewBranch;
  days: number;
  services: string[];
  memory: number;
  pods: number;
  memory_others: number;
  memory_most: number;
  copies: number;
  copies_most: number;
  free: number | null;
  images: ImageCheck[];
  /** What a copy would be refused. Null = the project's file names no files to look at. */
  files: string[] | null;
  shows_registry_token: boolean;
  problems: string[];
  warnings: string[];
}

export interface PreviewVolume {
  claim: string;
  size: string;
  volume: string | null;
  stays: boolean;
}

export interface PreviewRemoval {
  copy: Preview;
  uid: string;
  programs: string[];
  volumes: PreviewVolume[];
}
