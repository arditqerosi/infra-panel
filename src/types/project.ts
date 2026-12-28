import type { ScheduleState } from "@/types/cluster";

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

export interface Deployment {
  id: string;
  project_id: string;
  status: "pending" | "running" | "success" | "failed";
  commit_hash?: string;
  log?: string;
  started_at: string;
  finished_at?: string;
}

export interface PlannedDeploy {
  project_id: string;
  at: string;
}

export interface ProjectDatabase {
  service: string;
  name: string;
  kind: "postgres" | "mysql" | "mongo" | "redis" | "sqlite" | "mssql" | "oracle" | "seaweedfs";
}

export interface Backup {
  service: string;
  database: string;
  file: string;
  path: string;
  at: string;
  reason: "manual" | "schedule" | "deploy" | "restore" | "change";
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
