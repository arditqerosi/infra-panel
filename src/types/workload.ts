import type { GitopsTool } from "@/types/gitops";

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
  /** The tool that writes it from git. */
  managed_by?: GitopsTool | null;
  instances: Instance[];
}

export type WorkloadShape = Pick<Workload, "id" | "name" | "desired" | "ready" | "status">;

/** An earlier version of a Deployment. */
export interface Revision {
  number: number;
  current: boolean;
  images: string[];
  created_at: string | null;
}
