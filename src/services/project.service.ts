import { IBackend, Injectable } from "@/di";
import type { CreateProject, DeployPreview, Deployment, DiscoveredProject, GitCommit, PlannedDeploy, Project, UpdateProject } from "@/types";

/** Compose projects and their deploys. */
@Injectable([IBackend])
export class ProjectService {
  constructor(private readonly backend: IBackend) {}

  readonly createProject = (data: CreateProject, discovered = false) => this.backend.call<Project>("create_project", { data, discovered });
  readonly listDeployments = (projectId: string) => this.backend.call<Deployment[]>("list_deployments", { projectId });
  readonly rollbackDeploy = (projectId: string, commit: string) =>
    this.backend.call<Deployment>("rollback_deploy", { projectId, commit });
  /** A deploy with base images that are downloaded and built on anew. */
  readonly rebuildProject = (projectId: string) => this.backend.call<Deployment>("rebuild_project", { projectId });
  readonly listProjectEnv = (projectId: string) => this.backend.call<string[]>("list_project_env", { projectId });
  /** A null value removes the variable. Returns the names that are left. */
  readonly setProjectEnv = (projectId: string, name: string, value: string | null) =>
    this.backend.call<string[]>("set_project_env", { projectId, name, value });
  readonly previewDeploy = (projectId: string) => this.backend.call<DeployPreview>("preview_deploy", { projectId });
  readonly listPlannedDeploys = () => this.backend.call<PlannedDeploy[]>("list_planned_deploys");
  /** A null time drops the plan. */
  readonly planDeploy = (projectId: string, at: string | null) => this.backend.call<void>("plan_deploy", { projectId, at });
  readonly latestCommit = (projectId: string) => this.backend.call<GitCommit | null>("latest_commit", { projectId });
  /** `anyway`: also when CI did not pass. */
  readonly triggerDeploy = (projectId: string, anyway: boolean) => this.backend.call<Deployment>("trigger_deploy", { projectId, anyway });
  readonly deleteProject = (id: string) => this.backend.call<void>("delete_project", { id });
  readonly getProject = (id: string) => this.backend.call<Project | null>("get_project", { id });
  readonly updateProject = (data: UpdateProject) => this.backend.call<void>("update_project", { data });
  readonly listServerProjects = (serverId: string) => this.backend.call<Project[]>("list_server_projects", { serverId });
  readonly discoverProjects = (serverId: string) => this.backend.call<DiscoveredProject[]>("discover_projects", { serverId });
}
