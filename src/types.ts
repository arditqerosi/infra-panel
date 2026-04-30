export type AuthType = "key" | "password";

export interface Server {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  auth_type: AuthType;
  created_at: string;
}

export interface CreateServer {
  name: string;
  host: string;
  port?: number;
  username: string;
  auth_type: AuthType;
  ssh_private_key?: string;
  key_passphrase?: string;
  password?: string;
}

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
}

export interface UpdateProject {
  id: string;
  name: string;
  repo_url?: string;
  branch?: string;
  deploy_path: string;
  compose_file?: string;
  pre_deploy?: string;
  post_deploy?: string;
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
