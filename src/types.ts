export interface Server {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  created_at: string;
}

export interface CreateServer {
  name: string;
  host: string;
  port?: number;
  username: string;
  ssh_private_key: string;
}

export interface Project {
  id: string;
  server_id: string;
  name: string;
  repo_url: string;
  branch: string;
  deploy_path: string;
  compose_file: string;
  pre_deploy?: string;
  post_deploy?: string;
  auto_deploy: boolean;
  created_at: string;
}

export interface CreateProject {
  server_id: string;
  name: string;
  repo_url: string;
  branch?: string;
  deploy_path: string;
  compose_file?: string;
  pre_deploy?: string;
  post_deploy?: string;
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
