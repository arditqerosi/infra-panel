import { IBackend, Injectable } from "@/di";
import type { DeployPreview, ImageCheck, LockInfo, PipelineRun, PlannedRun, RunDetail, RunKind, RunPage, Version } from "@/types";

/** Deploys of a cluster. */
@Injectable([IBackend])
export class PipelineService {
  constructor(private readonly backend: IBackend) {}

  readonly previewVersion = (clusterId: string, version: string) => this.backend.call<DeployPreview>("preview_version", { clusterId, version });
  readonly plannedRun = (clusterId: string) => this.backend.call<PlannedRun | null>("planned_run", { clusterId });
  readonly planRun = (clusterId: string, version: string, kind: PlannedRun["kind"], at: string) =>
    this.backend.call<void>("plan_run", { clusterId, version, kind, at });
  readonly cancelPlannedRun = (clusterId: string) => this.backend.call<void>("cancel_planned_run", { clusterId });
  readonly listVersions = (clusterId: string) => this.backend.call<Version[]>("list_versions", { clusterId });
  readonly checkVersionImages = (clusterId: string, version: string) =>
    this.backend.call<ImageCheck[]>("check_version_images", { clusterId, version });
  readonly setRegistryCredentials = (clusterId: string, username: string, token: string) =>
    this.backend.call<void>("set_registry_credentials", { clusterId, username, token });
  readonly hasRegistryCredentials = (clusterId: string) =>
    this.backend.call<boolean>("has_registry_credentials", { clusterId });
  readonly startPipeline = (
    clusterId: string,
    version: string,
    kind: RunKind,
    onlyStep?: string,
    skipImageCheck?: boolean,
    runId?: string,
  ) =>
    this.backend.call<PipelineRun>("start_pipeline", { clusterId, version, kind, onlyStep, skipImageCheck, runId });
  /** Runs the steps that a failed or stopped run did not get done. */
  readonly continuePipeline = (run: PipelineRun, runId: string) =>
    this.backend.call<PipelineRun>("start_pipeline", { clusterId: run.cluster_id, version: run.version, kind: run.kind, continueRun: run.id, runId });
  readonly stopPipeline = (runId: string) => this.backend.call<void>("stop_pipeline", { runId });
  readonly listPipelineRuns = (clusterId: string, limit: number, offset: number, search: string) =>
    this.backend.call<RunPage>("list_pipeline_runs", { clusterId, limit, offset, search });
  readonly getPipelineRun = (runId: string) => this.backend.call<RunDetail>("get_pipeline_run", { runId });
  readonly deployLockStatus = (clusterId: string) =>
    this.backend.call<LockInfo | null>("deploy_lock_status", { clusterId });
  readonly forceReleaseDeployLock = (clusterId: string) =>
    this.backend.call<void>("force_release_deploy_lock", { clusterId });
}
