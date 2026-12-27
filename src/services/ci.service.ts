import { IBackend, Injectable } from "@/di";
import type { CiJob, CiJobAction, CiLog, CiRun, CiState, CiWorkflow } from "@/types";

/** The CI of a project at its Git host. */
@Injectable([IBackend])
export class CiService {
  constructor(private readonly backend: IBackend) {}

  /** By commit, for the first 20 of them. Empty without a git account. */
  readonly ciStates = (projectId: string, commits: string[]) => this.backend.call<Record<string, CiState>>("ci_states", { projectId, commits });
  /** Why a deploy by hand is held back; null = it is not. */
  readonly ciGuard = (projectId: string) => this.backend.call<string | null>("ci_guard", { projectId });
  readonly listCiRuns = (projectId: string, allBranches: boolean) => this.backend.call<CiRun[]>("list_ci_runs", { projectId, allBranches });
  readonly listCiJobs = (projectId: string, runId: string) => this.backend.call<CiJob[]>("list_ci_jobs", { projectId, runId });
  readonly ciJobLog = (projectId: string, runId: string, jobId: string) => this.backend.call<CiLog>("ci_job_log", { projectId, runId, jobId });
  /** Empty: the host starts its whole pipeline. */
  readonly listCiWorkflows = (projectId: string) => this.backend.call<CiWorkflow[]>("list_ci_workflows", { projectId });
  readonly startCiRun = (projectId: string, workflowId?: string) => this.backend.call<void>("start_ci_run", { projectId, workflowId });
  readonly rerunCiRun = (projectId: string, runId: string) => this.backend.call<void>("rerun_ci_run", { projectId, runId });
  readonly cancelCiRun = (projectId: string, runId: string) => this.backend.call<void>("cancel_ci_run", { projectId, runId });
  readonly runCiJob = (projectId: string, runId: string, jobId: string, action: CiJobAction) =>
    this.backend.call<void>("run_ci_job", { projectId, runId, jobId, action });
}
