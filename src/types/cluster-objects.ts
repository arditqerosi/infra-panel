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
