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

export interface MetricsSnapshot {
  at: string;
  nodes: NodeUsage[];
  instances: InstanceUsage[];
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

export interface ErrorPage {
  issues: ErrorIssue[];
  /** Cursors for the neighbour pages; null = no such page. */
  next: string | null;
  previous: string | null;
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

export interface SiteState {
  id: string;
  address: string;
  last: { at: number; up: boolean; status: number | null; ms: number | null; error: string | null } | null;
  /** Only on a VPN that this computer is not connected to. */
  out_of_reach: boolean;
  /** Percent; null = not checked in that time. */
  up_day: number | null;
  up_month: number | null;
  speed: Series;
}

export interface ExpiryItem {
  key: string;
  kind: "domain" | "certificate" | "site" | "vpn_gateway" | "vpn_device";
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
