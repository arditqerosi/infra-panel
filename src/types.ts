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

export type BackupSchedule = "daily" | "weekly";
/** With `ci` this app only starts and shows the CI. */
export type DeployedBy = "app" | "ci";

export interface Project {
  id: string;
  server_id: string;
  name: string;
  repo_url?: string;
  branch: string;
  deploy_path: string;
  compose_file: string;
  pre_deploy?: string;
  post_deploy?: string;
  auto_deploy: boolean;
  discovered: boolean;
  environment?: string | null;
  backup_before_deploy: boolean;
  backup_schedule: BackupSchedule | null;
  /** 0–23, this computer's clock */
  backup_hour: number;
  /** `local` or a server's id */
  backup_copy_to: string | null;
  deployed_by: DeployedBy;
  only_when_ci_passed: boolean;
  created_at: string;
}

export interface CreateProject {
  server_id: string;
  name: string;
  repo_url?: string;
  branch?: string;
  deploy_path: string;
  compose_file?: string;
  pre_deploy?: string;
  post_deploy?: string;
  environment?: string;
}

export interface UpdateProject {
  id: string;
  name: string;
  repo_url?: string | null;
  branch?: string | null;
  deploy_path: string;
  compose_file?: string | null;
  pre_deploy?: string | null;
  post_deploy?: string | null;
  environment?: string | null;
  auto_deploy: boolean;
  backup_before_deploy: boolean;
  backup_schedule: BackupSchedule | null;
  backup_hour: number;
  backup_copy_to: string | null;
  deployed_by: DeployedBy;
  only_when_ci_passed: boolean;
}

export interface DiscoveredProject {
  name: string;
  deploy_path: string;
  compose_file: string;
  services: string[];
}

export interface DnsProvider {
  id: string;
  name: string;
  provider: string;
  created_at: string;
}

export interface CreateDnsProvider {
  name: string;
  provider: string;
  api_key: string;
  api_secret: string;
}

export interface Domain {
  name: string;
  status: string;
  expires?: string;
  renew_auto?: boolean;
}

export interface DnsRecord {
  id?: string | null;
  record_type: string;
  name: string;
  data: string;
  ttl?: number;
  priority?: number;
}

export interface Deployment {
  id: string;
  project_id: string;
  status: "pending" | "running" | "success" | "failed";
  commit_hash?: string;
  log?: string;
  started_at: string;
  finished_at?: string;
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

// ---- Infrastructure panel ----

export type AccessKind = "kubeconfig" | "ssh_tunnel";
export type Environment = "production" | "staging" | "local";

export interface Cluster {
  id: string;
  name: string;
  access_kind: AccessKind;
  kubeconfig_path?: string | null;
  context?: string | null;
  server_id?: string | null;
  remote_kubeconfig_path?: string | null;
  environment: Environment;
  read_only: boolean;
  repo_path?: string | null;
  profile_path: string;
  namespaces?: string | null;
  /** Checked in the background from the start of the app. */
  monitored: boolean;
  created_at: string;
}

export interface SaveCluster {
  id?: string;
  name: string;
  access_kind: AccessKind;
  kubeconfig_path?: string | null;
  context?: string | null;
  server_id?: string | null;
  remote_kubeconfig_path?: string | null;
  /** `ssh_tunnel` only: pasted kubeconfig text, kept in the OS keychain. */
  kubeconfig?: string | null;
  environment: Environment;
  read_only: boolean;
  repo_path?: string | null;
  profile_path?: string | null;
  namespaces?: string | null;
  /** Not given: only a production cluster is watched. */
  monitored?: boolean;
}

export interface ClusterStatus {
  version: string;
  nodes: number;
  api_url: string;
}

export interface KubeContext {
  name: string;
  cluster: string;
  current: boolean;
}

/** What a runtime command acts on: a Kubernetes cluster or a Compose server. */
export interface Scope {
  kind: "cluster" | "server";
  id: string;
}

export interface Autoscaler {
  kind: string;
  name: string;
  min?: number | null;
  max?: number | null;
  current?: number | null;
  desired?: number | null;
  paused: boolean;
}

export interface ContainerInfo {
  name: string;
  image: string;
  ready: boolean;
  restarts: number;
  state: string;
  cpu_request_m?: number | null;
  cpu_limit_m?: number | null;
  mem_request?: number | null;
  mem_limit?: number | null;
}

export interface Instance {
  id: string;
  name: string;
  namespace: string;
  status: string;
  ready: boolean;
  restarts: number;
  node?: string | null;
  ip?: string | null;
  started_at?: string | null;
  containers: ContainerInfo[];
}

export interface Workload {
  id: string;
  kind: string;
  namespace: string;
  name: string;
  desired: number;
  ready: number;
  updated: number;
  available: number;
  status: string;
  status_detail?: string | null;
  images: string[];
  restarts: number;
  created_at?: string | null;
  scalable: boolean;
  restartable: boolean;
  schedule?: string | null;
  owner?: string | null;
  autoscaler?: Autoscaler | null;
  instances: Instance[];
}

export interface EventInfo {
  kind: string;
  reason: string;
  message: string;
  object_kind: string;
  object_name: string;
  namespace: string;
  count: number;
  at?: string | null;
}

export interface NodeInfo {
  name: string;
  ready: boolean;
  /** What it is short of: memory, disk, processes. */
  pressure: string[];
  schedulable: boolean;
  roles: string[];
  version: string;
  cpu_capacity_m?: number | null;
  mem_capacity?: number | null;
  /** What its pods asked for. Kubernetes places pods by this, not by what they use. */
  cpu_requested_m: number;
  mem_requested: number;
  taints: string[];
  system: string;
  pods: number;
  created_at?: string | null;
}

export interface DrainPlan {
  moves: string[];
  /** Of those: what they keep in a temporary folder is gone. */
  loses_data: string[];
  blocked: string[];
  stays: string[];
  other_nodes: number;
}

export interface NodeUpdates {
  server: string;
  detail: string;
}

export interface ClusterHistory {
  workload_cpu: Series[];
  workload_memory: Series[];
  node_cpu: Series[];
  node_memory: Series[];
  node_disk: Series[];
  /** In how many days a node's disk is full, for those that fill up. */
  disk_full: Record<string, number>;
}

export interface PlannedRun {
  cluster_id: string;
  version: string;
  kind: "deploy" | "rollback";
  at: string;
}

export interface Snapshot {
  at: string;
  workloads: Workload[];
  events: EventInfo[];
  nodes: NodeInfo[];
  namespaces: string[];
  errors: string[];
}

export interface NodeUsage {
  name: string;
  cpu_m?: number | null;
  cpu_capacity_m?: number | null;
  mem_bytes?: number | null;
  mem_capacity?: number | null;
  disk_used?: number | null;
  disk_capacity?: number | null;
  load?: number | null;
}

export interface InstanceUsage {
  namespace: string;
  name: string;
  workload_id?: string | null;
  cpu_m: number;
  mem_bytes: number;
  cpu_request_m?: number | null;
  cpu_limit_m?: number | null;
  mem_request?: number | null;
  mem_limit?: number | null;
  containers: { name: string; cpu_m: number; mem_bytes: number }[];
}

export interface ClaimInfo {
  namespace: string;
  name: string;
  /** `Bound`, `Pending`, `Lost` or `Terminating` */
  status: string;
  /** Why it is not in use yet, or not gone yet. */
  reason?: string | null;
  size?: number | null;
  class?: string | null;
  access: string[];
  /** Workload ids. */
  used_by: string[];
  used?: number | null;
  capacity?: number | null;
  /** A folder on the node: it is full when the node's disk is. */
  on_node_disk: boolean;
  days_until_full?: number | null;
  created_at?: string | null;
}

/** A volume that no claim holds. */
export interface FreeVolume {
  name: string;
  status: string;
  reason?: string | null;
  size?: number | null;
  class?: string | null;
  last_claim?: string | null;
  created_at?: string | null;
}

export interface Volumes {
  claims: ClaimInfo[];
  free: FreeVolume[];
  /** What could not be read. */
  errors: string[];
}

export interface MetricsSnapshot {
  at: string;
  nodes: NodeUsage[];
  instances: InstanceUsage[];
  error?: string | null;
}

export interface LogBatch {
  lines: string[];
  done: boolean;
  error?: string | null;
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

export interface AuditEntry {
  id: string;
  at: string;
  scope_kind: string;
  scope_id: string;
  action: string;
  target: string;
  detail?: string | null;
  ok: boolean;
  error?: string | null;
}

export interface KeyInfo {
  name: string;
  bytes: number;
}

export interface SecretInfo {
  namespace: string;
  name: string;
  kind: string;
  keys: KeyInfo[];
  created_at?: string | null;
}

export interface ConfigMapInfo {
  namespace: string;
  name: string;
  keys: KeyInfo[];
  created_at?: string | null;
}

export interface ConfigMapContent {
  namespace: string;
  name: string;
  data: Record<string, string>;
  /** Shown by name only, and never changed. */
  binary: KeyInfo[];
  immutable: boolean;
  /** Goes back with a change: a newer one in the cluster refuses it. */
  version: string;
}

export interface ServicePod {
  /** The pod's name, or an address that somebody entered by hand. */
  name: string;
  ready: boolean;
}

export interface ServiceInfo {
  namespace: string;
  name: string;
  kind: string;
  addresses: string[];
  ports: string[];
  selector?: string | null;
  /** Null = not known. */
  pods?: ServicePod[] | null;
  /** It has a selector, and nobody answers. */
  problem?: string | null;
  created_at?: string | null;
}

export interface Services {
  /** The ones with a problem first. */
  services: ServiceInfo[];
  /** What could not be read. */
  errors: string[];
}

export interface QuotaUse {
  resource: string;
  used?: string | null;
  allowed: string;
  percent?: number | null;
  near_full: boolean;
}

export interface QuotaInfo {
  namespace: string;
  name: string;
  scopes: string[];
  uses: QuotaUse[];
}

export interface LimitInfo {
  namespace: string;
  name: string;
  kind: string;
  resource: string;
  min?: string | null;
  max?: string | null;
  default_request?: string | null;
  default_limit?: string | null;
  max_ratio?: string | null;
}

export interface Quotas {
  /** Null = could not be read; `errors` says why. */
  quotas?: QuotaInfo[] | null;
  limits?: LimitInfo[] | null;
  errors: string[];
}

export interface HelmRelease {
  namespace: string;
  name: string;
  revision: number;
  /** `deployed`, `failed`, `pending-upgrade`, … */
  state: string;
  chart?: string | null;
  chart_version?: string | null;
  app_version?: string | null;
  updated?: string | null;
  /** Why the chart is not known. */
  problem?: string | null;
}

export interface PolicyRule {
  namespace: string;
  policy: string;
  target: string;
  direction: string;
  peers: string[];
  ports: string[];
  deny_all: boolean;
}

export interface IngressInfo {
  namespace: string;
  name: string;
  class?: string | null;
  hosts: string[];
  tls_secrets: string[];
  routes: string[];
  addresses: string[];
}

export interface CertificateInfo {
  namespace: string;
  name: string;
  dns_names: string[];
  secret: string;
  issuer: string;
  ready: boolean;
  not_after?: string | null;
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
}

export interface PipelineEvent {
  step_id?: string | null;
  status?: string | null;
  line?: string | null;
  done: boolean;
  error?: string | null;
}

export interface Series {
  labels: Record<string, string>;
  points: [number, number][];
}

export interface Alert {
  fingerprint: string;
  name: string;
  severity: string;
  state: string;
  summary: string;
  description: string;
  labels: Record<string, string>;
  starts_at: string;
}

export interface ErrorIssue {
  id: string;
  title: string;
  culprit: string;
  level: string;
  count: number;
  first_seen: string;
  last_seen: string;
  project: string;
}

export interface ActionOutput {
  ok: boolean;
  output: string;
}

export interface ErrorPage {
  issues: ErrorIssue[];
  /** Cursors for the neighbour pages; null = no such page. */
  next: string | null;
  previous: string | null;
}

export interface AuditPage {
  entries: AuditEntry[];
  total: number;
}

export interface RunPage {
  runs: PipelineRun[];
  total: number;
}

export type WorkloadShape = Pick<Workload, "id" | "name" | "desired" | "ready" | "status">;

export interface ClusterHealth {
  workloads: number;
  shapes: WorkloadShape[];
  nodes: number;
  nodes_ready: number;
  problems: string[];
  /** Names of the alerts that fire; null = no Alertmanager. */
  alerts: string[] | null;
  alerts_error: string | null;
  last_run: PipelineRun | null;
}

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

/** Percent; null = no message. */
export type LimitsOwner = "server" | "cluster";

export interface Limits {
  cpu: number | null;
  memory: number | null;
  disk: number | null;
}

export interface ContainerHistory {
  cpu: Series[];
  memory: Series[];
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

/** An earlier version of a Deployment. */
export interface Revision {
  number: number;
  current: boolean;
  images: string[];
  created_at: string | null;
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
  accepted: { user: string; address: string; method: string; count: number; last: string; new: boolean }[];
  refused: { address: string; count: number; users: string[]; last: string }[];
}

export interface SignInKey {
  fingerprint: string;
  kind: string;
  comment: string;
  /** The key this app signs in with. */
  ours: boolean;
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

export interface PlannedDeploy {
  project_id: string;
  at: string;
}

export interface SiteState {
  id: string;
  address: string;
  last: { at: number; up: boolean; status: number | null; ms: number | null; error: string | null } | null;
  /** Percent; null = not checked in that time. */
  up_day: number | null;
  up_month: number | null;
  speed: Series;
}

export interface LockState {
  /** This computer can ask who it is. */
  available: boolean;
  /** null = the lock is off */
  minutes: number | null;
  locked: boolean;
}

export interface ProjectDatabase {
  service: string;
  name: string;
  kind: "postgres" | "mysql" | "mongo" | "redis" | "sqlite" | "mssql" | "oracle";
}

export interface Backup {
  service: string;
  database: string;
  file: string;
  path: string;
  at: string;
  reason: "manual" | "schedule" | "deploy" | "restore";
  bytes: number;
  /** false = only left as a copy */
  on_server: boolean;
  copied: boolean;
}

export interface BackupList {
  databases: ProjectDatabase[];
  databases_error: string | null;
  /** Data that is there and cannot be backed up, with the reason. */
  not_covered: string[];
  backups: Backup[];
  copies_error: string | null;
  schedule: ScheduleState | null;
}

export interface ScheduleState {
  since: string;
  tried_at: string | null;
  done_at: string | null;
  error: string | null;
}

export interface ClusterBackupSettings {
  schedule: BackupSchedule | null;
  hour: number;
  /** A server's id */
  copy_to: string | null;
  before_deploy: boolean;
}

export interface ClusterBackups {
  /** `service` is `namespace.workload` */
  databases: ProjectDatabase[];
  databases_error: string | null;
  not_covered: string[];
  /** `on_server` = on this computer */
  backups: Backup[];
  copies_error: string | null;
  settings: ClusterBackupSettings;
  state: ScheduleState | null;
}

export interface AppUpdate {
  version: string;
  notes: string | null;
}

export interface ImportResult {
  added: number;
  skipped: number;
  auto_deploy_off: string[];
  errors: string[];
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

export interface ExpiryItem {
  key: string;
  kind: "domain" | "certificate" | "site";
  name: string;
  place: string;
  expires: string | null;
  /** null = it renews by itself */
  warn_from: string | null;
  error: string | null;
  site_id: string | null;
}

export interface ExpiryList {
  at: string | null;
  items: ExpiryItem[];
}
