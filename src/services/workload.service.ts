import { IBackend, Injectable } from "@/di";
import type { MetricsSnapshot, Revision, Scope, Snapshot } from "@/types";

/** What runs, in a cluster or on a server. */
@Injectable([IBackend])
export class WorkloadService {
  constructor(private readonly backend: IBackend) {}

  readonly workloads = (scope: Scope) => this.backend.call<Snapshot>("runtime_workloads", { scope });
  readonly metrics = (scope: Scope) => this.backend.call<MetricsSnapshot>("runtime_metrics", { scope });
  readonly restart = (scope: Scope, workloadId: string) =>
    this.backend.call<void>("runtime_restart", { scope, workloadId });
  readonly scale = (scope: Scope, workloadId: string, replicas: number) =>
    this.backend.call<void>("runtime_scale", { scope, workloadId, replicas });
  readonly deletePod = (clusterId: string, namespace: string, name: string) =>
    this.backend.call<void>("delete_pod", { clusterId, namespace, name });
  readonly rerunJob = (clusterId: string, workloadId: string) =>
    this.backend.call<void>("rerun_job", { clusterId, workloadId });
  readonly suspendCronjob = (clusterId: string, workloadId: string, suspend: boolean) =>
    this.backend.call<void>("suspend_cronjob", { clusterId, workloadId, suspend });
  /** Newest first. */
  readonly listRevisions = (clusterId: string, workloadId: string) =>
    this.backend.call<Revision[]>("list_revisions", { clusterId, workloadId });
  readonly goBackToRevision = (clusterId: string, workloadId: string, number: number) =>
    this.backend.call<void>("go_back_to_revision", { clusterId, workloadId, number });
  readonly pauseAutoscaler = (clusterId: string, workloadId: string, replicas: number) =>
    this.backend.call<void>("pause_autoscaler", { clusterId, workloadId, replicas });
  readonly resumeAutoscaler = (clusterId: string, workloadId: string) =>
    this.backend.call<void>("resume_autoscaler", { clusterId, workloadId });
  readonly workloadYaml = (clusterId: string, workloadId: string) =>
    this.backend.call<string>("get_workload_yaml", { clusterId, workloadId });
  readonly replaceWorkloadYaml = (clusterId: string, workloadId: string, yaml: string, dryRun: boolean) =>
    this.backend.call<string>("replace_workload_yaml", { clusterId, workloadId, yaml, dryRun });
}
