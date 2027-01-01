export interface PlannedRun {
  cluster_id: string;
  version: string;
  kind: "deploy" | "rollback";
  at: string;
}

export interface TunnelInfo {
  id: string;
  scope_id: string;
  name: string;
  kind: string;
  target: string;
  local_port: number;
  connections: number;
  last_error?: string | null;
  opened_at: string;
}

export interface LockInfo {
  holder: string;
  since?: string | null;
  expired: boolean;
}

export interface ServiceRef {
  namespace: string;
  service: string;
  port: number;
}

export interface ProfileStep {
  id: string;
  name?: string | null;
  run: string;
  rollback?: string | null;
}

export interface ProfilePanel {
  title: string;
  query: string;
  unit?: string | null;
  legend?: string | null;
}

export interface DataAction {
  id: string;
  name: string;
  description?: string | null;
  kind: string;
  write: boolean;
}

export interface Profile {
  name: string;
  namespaces: string[];
  versions?: { source: string; branch: string; images: string[] } | null;
  pipeline?: {
    checkout: boolean;
    lock?: { namespace: string; name: string } | null;
    steps: ProfileStep[];
  } | null;
  tunnels: { name: string; service: ServiceRef; local_port?: number | null; open?: string | null }[];
  monitoring?: {
    prometheus?: ServiceRef | null;
    alertmanager?: ServiceRef | null;
    errors?: { service: ServiceRef; organization: string } | null;
    panels: ProfilePanel[];
  } | null;
  data: DataAction[];
  previews?: { branches?: string | null } | null;
  secrets?: { folder: string } | null;
}

export interface LoadedProfile {
  profile: Profile;
  source: string;
}

export interface Version {
  id: string;
  label: string;
  subject: string;
  author: string;
  at: string;
  current: boolean;
}

export interface ImageCheck {
  image: string;
  tag: string;
  present: boolean;
  error?: string | null;
}

export type RunKind = "deploy" | "rollback" | "step";

export interface PipelineRun {
  id: string;
  cluster_id: string;
  version: string;
  kind: RunKind;
  status: string;
  started_at: string;
  finished_at?: string | null;
  error?: string | null;
}

export interface PipelineStep {
  run_id: string;
  step_id: string;
  position: number;
  name: string;
  status: string;
  started_at?: string | null;
  finished_at?: string | null;
  log?: string | null;
}

export interface RunDetail {
  run: PipelineRun;
  steps: PipelineStep[];
  /** The step this run can be continued from, when it can be. */
  continue_from?: string | null;
}

export interface PipelineEvent {
  step_id?: string | null;
  status?: string | null;
  line?: string | null;
  done: boolean;
  error?: string | null;
}

export interface ActionOutput {
  ok: boolean;
  output: string;
}

export interface RunPage {
  runs: PipelineRun[];
  total: number;
}

export interface PreviewCommit {
  hash: string;
  author: string;
  at: string;
  subject: string;
}

export interface ChangedFile {
  /** Git's letter: `A`, `M`, `D`, `R` … */
  change: string;
  path: string;
}

export interface DeployPreview {
  commits: PreviewCommit[];
  files: ChangedFile[];
  more_files: number;
  /** On the server, but not on the branch. */
  dropped: PreviewCommit[];
  /** Edited on the server. */
  overwritten: string[];
}
