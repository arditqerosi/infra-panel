import type { GitopsTool } from "@/types/gitops";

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
  /** The tool that writes it from git. */
  managed_by?: GitopsTool | null;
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
  /** What the chart is, in the words of its maker. */
  about?: string | null;
  /** What Helm, or the person who made this version, wrote about it. */
  description?: string | null;
  /** Why the chart is not known. */
  problem?: string | null;
}

export interface HelmSource {
  /** The address of the chart repository. */
  source: string;
  chart: string;
}

/** The program `helm` where the commands of a cluster run. */
export interface HelmProgram {
  place: string;
  /** Null: it is not there. */
  version: string | null;
  works: boolean;
  /** The version that the app can put there. Null: a person has to do it. */
  offered: string | null;
  hint: string;
}

export interface HelmDetails {
  /** Newest first, and never empty. */
  versions: HelmRelease[];
  /** How many older versions were not read. */
  older: number;
  /** YAML without what looks like a password. Null = none were set, or `settings_problem` says why they are not known. */
  settings: string | null;
  settings_problem: string | null;
  hidden: number;
  source: HelmSource | null;
  source_problem: string | null;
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

export interface ChartVersion {
  version: string;
  app_version: string | null;
  created: string | null;
}

export interface ChartInfo {
  name: string;
  about: string | null;
  home: string | null;
  /** Its maker gave it up. */
  deprecated: boolean;
  newest: ChartVersion;
}

export interface ChartSource {
  id: string;
  /** `https://…` of a chart repository, or `oci://…` of one chart in a registry. */
  address: string;
  username: string | null;
  looked_at: string | null;
  /** Why the last look failed. What was found before is kept. */
  error: string | null;
  newest_at: string | null;
  /** Nothing new for more than a year. */
  quiet: boolean;
  charts: ChartInfo[];
}

export interface PackageNews {
  namespace: string;
  name: string;
  source: HelmSource | null;
  standing: "newest" | "newer" | "source_not_known" | "source_not_listed" | "chart_not_there" | "not_known";
  newest: string | null;
  large_jump: boolean;
  deprecated: boolean;
  home: string | null;
  problem: string | null;
}

/** What to install, or to change a package into. */
export interface WantedPackage {
  namespace: string;
  name: string;
  source: HelmSource;
  version: string;
  /** YAML. `(hidden)` stands for the password that is installed. */
  settings: string;
  /** Fields that somebody else set get the value of the package. */
  overwrite: boolean;
  /** Only a first install: one that is there is not touched. */
  install: boolean;
}

export interface PackageObjectChange {
  kind: string;
  namespace: string | null;
  name: string;
  effect: "added" | "changed" | "removed" | "same";
  before: string;
  after: string;
  hidden_change: boolean;
  /** Somebody else set the same field, so Helm would stop here. */
  conflict: string | null;
  /** The whole object belongs to somebody else. */
  foreign: boolean;
  unchecked: string | null;
}

export interface PackagePreview {
  /** 0 = not installed. */
  revision: number;
  digest: string;
  changes: PackageObjectChange[];
  same: number;
  settings_before: string;
  settings_after: string;
  large_jump: boolean;
  creates_namespace: boolean;
  /** Settings that look like passwords and would be saved readable. */
  readable: string[];
  outdated_types: string[];
  /** Object types that are new in the whole cluster. */
  new_types: string[];
  /** Programs that run once, before or after the change. */
  hooks: string[];
  blocks_going_back: string[];
  overwrites: boolean;
  not_checked: string | null;
}

export interface PackageRemoval {
  revision: number;
  objects: string[];
  kept: string[];
  volumes: { name: string; size: string | null; deleted: boolean }[];
  /** The others in the namespace; perhaps from one of its programs. */
  other_volumes: string[];
  namespaces: string[];
  types: string[];
  shared: boolean;
}

export interface SavedPackage {
  namespace: string;
  name: string;
  chart: string;
  version: string;
  source: HelmSource | null;
  source_listed: boolean;
  needs_passwords: boolean;
  /** The version that is here already. */
  here: string | null;
}

export interface OpenedPackages {
  id: string;
  packages: SavedPackage[];
}
