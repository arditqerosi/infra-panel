import type { Series } from "@/types/monitoring";
import type { PipelineRun } from "@/types/pipeline";
import type { Backup, BackupSchedule, ProjectDatabase } from "@/types/project";
import type { SecurityFinding } from "@/types/server";
import type { Workload, WorkloadShape } from "@/types/workload";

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
  /** Server ids, comma-separated: used when `server_id` does not answer. */
  more_servers?: string | null;
  profile_path: string;
  namespaces?: string | null;
  /** Checked in the background from the start of the app. */
  monitored: boolean;
  /** The cluster this is a project of: it is reached in the same way. */
  part_of?: string | null;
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
  /** Server ids, comma-separated: used when `server_id` does not answer. */
  more_servers?: string | null;
  profile_path?: string | null;
  namespaces?: string | null;
  /** Not given: only a production cluster is watched. */
  monitored?: boolean;
  /** Only for a new one: a project of this cluster. How to reach it is then not asked. */
  part_of?: string | null;
}

export interface ClusterStatus {
  version: string;
  nodes: number;
  api_url: string;
}

/** A control server runs Kubernetes itself, and apps too. */
export type NodeRole = "control" | "worker";

export interface ChosenServer {
  server_id: string;
  role: NodeRole;
}

export interface CheckedServer extends ChosenServer {
  name: string;
  /** This and what follows is null when the app could not look at the server. */
  system: string | null;
  cores: number | null;
  memory: number | null;
  free_disk: number | null;
  /** Where the other servers reach it. */
  address: string | null;
  /** A `bad` one stops the installation. */
  findings: SecurityFinding[];
}

export interface ClusterCheck {
  servers: CheckedServer[];
  /** null with one server. */
  network: "private" | "public" | null;
  slowest_ms: number | null;
  /** About all servers together. */
  findings: SecurityFinding[];
  ready: boolean;
}

/** What will be written on the servers, without the key to join. */
export interface ClusterPreview {
  version: string;
  configs: { server: string; text: string }[];
  firewall: string;
}

export interface NewClusterRequest {
  name: string;
  environment: Environment;
  chosen: ChosenServer[];
  /** The name again, as the person typed it. */
  typed: string;
}

export interface SetupNode extends ChosenServer {
  name: string;
  address: string;
  state: "waiting" | "working" | "ready" | "failed";
  detail: string;
  /** Belonged to the cluster before this change of its servers. */
  member: boolean;
}

/** A cluster that is being created. The finished cluster has the same id. */
export interface ClusterSetup {
  id: string;
  name: string;
  environment: Environment;
  /** `stopped`: failed, or stopped by the person. It can go on or be taken back. */
  status: "running" | "stopped" | "done";
  /** Why it stopped. */
  message: string | null;
  doing: string;
  log: string;
  /** Instead of a new cluster: servers are added to this finished one. */
  adds_to: string | null;
  /** The servers that are not `member` leave `adds_to`. */
  leaving: boolean;
  /** They are dead: only the cluster changes, not they. */
  gone: boolean;
  nodes: SetupNode[];
}

/** What removing a server from its cluster means. */
export interface RemovalPlan {
  server: string;
  role: NodeRole;
  /** Why it cannot leave. */
  refused: string | null;
  warning: string | null;
  drain: DrainPlan;
  /** Only on this server, so deleted with it. */
  volumes: LostVolume[];
  /** Claims of databases that have complete copies on other servers, and get a new one. */
  copied: string[];
  /** Set when the app and its deploys go through this server: the one that takes over. */
  next: { server: string; deploys: SecurityFinding[] } | null;
}

export interface WayIn {
  server_id: string;
  server: string;
  /** The first choice. It does not answer when it is another one. */
  first: string;
}

export interface LostVolume {
  /** `namespace/name` */
  claim: string;
  size: number | null;
  /** What made the claim. Only that can replace it. */
  managed_by: string | null;
}

/** What is known about a server of a cluster that does not answer. */
export interface GonePlan {
  /** Claims of databases that go on with their other copies, and get a new one. */
  copied: string[];
  since: string | null;
  /** Why nothing can be done now. */
  refused: string | null;
  /** Pods that Kubernetes does not start elsewhere by itself. */
  stuck: string[];
  /** Data that is only there. `backup`: when the newest one was made. */
  volumes: (LostVolume & { backup: string | null })[];
  /** They point only there. */
  domains: string[];
  domains_error: string | null;
  /** It was given up already. */
  freed: boolean;
  /** `null`: this app did not make the cluster. */
  removal: { role: NodeRole; refused: string | null; warning: string | null } | null;
}

export interface VolumeBackup {
  claim: string;
  databases: string[];
  /** Why what is on it is not, or not all, backed up. */
  problem: string | null;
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

export interface Snapshot {
  at: string;
  workloads: Workload[];
  events: EventInfo[];
  nodes: NodeInfo[];
  namespaces: string[];
  errors: string[];
}

export interface LogBatch {
  lines: string[];
  done: boolean;
  error?: string | null;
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

export interface AuditPage {
  entries: AuditEntry[];
  total: number;
}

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

/** Bytes, and a number of pods. Null = no limit. */
export interface Amounts {
  /** All memory requests together. */
  kept: number | null;
  /** What it may grow to. */
  most: number | null;
  pods: number | null;
  storage: number | null;
}

export interface NamespaceUse {
  namespace: string;
  exists: boolean;
  now: Amounts;
  /** The strictest of all quotas. */
  allowed: Amounts;
  /** What this app set. */
  own: Amounts | null;
  /** Quotas and limit ranges from somewhere else. */
  others: string[];
  /** Workloads with a container that names no memory limit. */
  no_limit: string[];
  /** Those of them that could not start again with the limit they would get. */
  refused: string[];
  /** Its part of `Capacity.kept`. */
  counted: number;
  /** `memory`, `pods`, `storage` */
  almost_full: string[];
}

/** Memory for pods, in bytes. */
export interface Capacity {
  total: number;
  /** When the biggest server is off. */
  one_off: number;
  /** Asked for by every namespace: its limit, or without one what it uses now. */
  kept: number;
}

export interface AddressProblem {
  namespaces: string[];
  text: string;
}

export interface Sharing {
  namespaces: NamespaceUse[];
  capacity: Capacity | null;
  addresses: AddressProblem[];
  errors: string[];
}

export interface KeyState {
  /** When the newest key ends; null = there is none. */
  until: string | null;
  /** Namespaces where a pod may take over its server. */
  open: string[];
}
