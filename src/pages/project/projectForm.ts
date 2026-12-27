import type { BackupSchedule, DeployedBy } from "@/types";

/** What the form of a project holds; empty text = not set. */
export const EMPTY_PROJECT = {
  name: "",
  repo_url: "",
  branch: "main",
  deploy_path: "",
  compose_file: "docker-compose.yml",
  pre_deploy: "",
  post_deploy: "",
  environment: "",
  auto_deploy: false,
  backup_before_deploy: false,
  backup_schedule: "" as BackupSchedule | "",
  backup_hour: 3,
  backup_copy_to: "",
  deployed_by: "app" as DeployedBy,
  only_when_ci_passed: false,
};

export type ProjectForm = typeof EMPTY_PROJECT;
