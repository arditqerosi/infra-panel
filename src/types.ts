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

export interface DnsProvider {
  id: string;
  name: string;
  provider: string;
  api_key: string;
  api_secret: string;
  created_at: string;
}

export interface CreateDnsProvider {
  name: string;
  provider: string;
  api_key: string;
  api_secret: string;
}

export interface Domain {
  name: string;
  status: string;
  expires?: string;
  renew_auto?: boolean;
}

export interface DnsRecord {
  record_type: string;
  name: string;
  data: string;
  ttl?: number;
  priority?: number;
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

export interface CronJob {
  id: number;
  schedule: string;
  command: string;
  enabled: boolean;
}

export interface CreateCronJob {
  schedule: string;
  command: string;
}

export interface UpdateCronJob {
  id: number;
  schedule: string;
  command: string;
}
