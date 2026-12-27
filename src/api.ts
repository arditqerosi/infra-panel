import { invoke } from "@tauri-apps/api/core";
import type {
  ClusterHistory,
  DrainPlan,
  NodeUpdates,
  PlannedRun,
  ActionOutput,
  Alert,
  AppUpdate,
  AuditPage,
  BackupList,
  CiJob,
  CiJobAction,
  CiLog,
  CiRun,
  CiState,
  CiWorkflow,
  ClusterBackups,
  ClusterBackupSettings,
  CertificateInfo,
  Cluster,
  ClusterHealth,
  ClusterStatus,
  ConfigMapContent,
  ConfigMapInfo,
  ContainerHistory,
  CreateProject,
  DeployPreview,
  Deployment,
  ErrorPage,
  ExpiryList,
  GitAccount,
  GitCommit,
  GitRepo,
  HelmRelease,
  ImageCheck,
  ImageCleanUp,
  ImageScan,
  ImageSpace,
  ImportResult,
  IngressInfo,
  KubeContext,
  Limits,
  LimitsOwner,
  LoadedProfile,
  LockInfo,
  LockState,
  LogHits,
  MetricsSnapshot,
  PipelineRun,
  PlannedDeploy,
  PolicyRule,
  Project,
  Quotas,
  RemoteFolder,
  RestartPlan,
  RestartRun,
  Revision,
  RunDetail,
  RunKind,
  RunPage,
  SaveCluster,
  SaveCommand,
  SavedCommand,
  Scope,
  SecretInfo,
  SecurityFinding,
  Series,
  Server,
  ServerHealth,
  ServiceRef,
  Services,
  SignInKey,
  SignIns,
  SiteState,
  Snapshot,
  TunnelInfo,
  UpdatesPlan,
  UpdatesRun,
  Version,
  Volumes,
} from "@/types";

/** One place for the infrastructure panel's backend calls, so a renamed argument breaks here. */
export const api = {
  listClusters: () => invoke<Cluster[]>("list_clusters"),
  getCluster: (id: string) => invoke<Cluster>("get_cluster", { id }),
  saveCluster: (data: SaveCluster) => invoke<Cluster>("save_cluster", { data }),
  deleteCluster: (id: string) => invoke<void>("delete_cluster", { id }),
  disconnectCluster: (id: string) => invoke<void>("disconnect_cluster", { id }),
  testCluster: (id: string) => invoke<ClusterStatus>("test_cluster", { id }),
  listKubeContexts: (path?: string) => invoke<KubeContext[]>("list_kube_contexts", { path }),
  secretStoreAvailable: () => invoke<boolean>("secret_store_available"),

  watchCluster: (clusterId: string) => invoke<Snapshot>("watch_cluster", { clusterId }),
  clusterMetrics: (clusterId: string) =>
    invoke<MetricsSnapshot | null>("cluster_metrics", { clusterId }),
  workloads: (scope: Scope) => invoke<Snapshot>("runtime_workloads", { scope }),
  metrics: (scope: Scope) => invoke<MetricsSnapshot>("runtime_metrics", { scope }),

  restart: (scope: Scope, workloadId: string) =>
    invoke<void>("runtime_restart", { scope, workloadId }),
  scale: (scope: Scope, workloadId: string, replicas: number) =>
    invoke<void>("runtime_scale", { scope, workloadId, replicas }),
  deletePod: (clusterId: string, namespace: string, name: string) =>
    invoke<void>("delete_pod", { clusterId, namespace, name }),
  rerunJob: (clusterId: string, workloadId: string) =>
    invoke<void>("rerun_job", { clusterId, workloadId }),
  cordonNode: (clusterId: string, node: string, closed: boolean) => invoke<void>("cordon_node", { clusterId, node, closed }),
  planDrain: (clusterId: string, node: string) => invoke<DrainPlan>("plan_drain", { clusterId, node }),
  /** The pod it is at arrives as `drain-<sessionId>`; `logsStop` stops it. */
  drainNode: (clusterId: string, node: string, sessionId: string) => invoke<void>("drain_node", { clusterId, node, sessionId }),
  /** `null`: the node is not one of the saved servers. */
  nodeUpdates: (clusterId: string, node: string) => invoke<NodeUpdates | null>("node_updates", { clusterId, node }),
  clusterHistory: (clusterId: string, minutes: number) => invoke<ClusterHistory>("cluster_history", { clusterId, minutes }),
  previewVersion: (clusterId: string, version: string) => invoke<DeployPreview>("preview_version", { clusterId, version }),
  plannedRun: (clusterId: string) => invoke<PlannedRun | null>("planned_run", { clusterId }),
  planRun: (clusterId: string, version: string, kind: PlannedRun["kind"], at: string) =>
    invoke<void>("plan_run", { clusterId, version, kind, at }),
  cancelPlannedRun: (clusterId: string) => invoke<void>("cancel_planned_run", { clusterId }),
  suspendCronjob: (clusterId: string, workloadId: string, suspend: boolean) =>
    invoke<void>("suspend_cronjob", { clusterId, workloadId, suspend }),
  /** Newest first. */
  listRevisions: (clusterId: string, workloadId: string) =>
    invoke<Revision[]>("list_revisions", { clusterId, workloadId }),
  goBackToRevision: (clusterId: string, workloadId: string, number: number) =>
    invoke<void>("go_back_to_revision", { clusterId, workloadId, number }),
  /** Without a namespace: in all of them. */
  searchClusterLogs: (clusterId: string, text: string, minutes: number, namespace?: string) =>
    invoke<LogHits>("search_cluster_logs", { clusterId, text, minutes, namespace }),
  pauseAutoscaler: (clusterId: string, workloadId: string, replicas: number) =>
    invoke<void>("pause_autoscaler", { clusterId, workloadId, replicas }),
  resumeAutoscaler: (clusterId: string, workloadId: string) =>
    invoke<void>("resume_autoscaler", { clusterId, workloadId }),

  logsStart: (
    scope: Scope,
    sessionId: string,
    target: { instance: string; namespace?: string; container?: string; tail?: number; previous: boolean },
  ) => invoke<void>("runtime_logs_start", { scope, sessionId, target }),
  logsStop: (sessionId: string) => invoke<void>("runtime_logs_stop", { sessionId }),
  shellStart: (
    scope: Scope,
    sessionId: string,
    target: { instance: string; namespace?: string; container?: string; cols: number; rows: number },
  ) => invoke<void>("runtime_shell_start", { scope, sessionId, target }),

  clusterTerminalStart: (clusterId: string, sessionId: string, cols: number, rows: number) =>
    invoke<void>("cluster_terminal_start", { clusterId, sessionId, cols, rows }),
  workloadYaml: (clusterId: string, workloadId: string) =>
    invoke<string>("get_workload_yaml", { clusterId, workloadId }),
  replaceWorkloadYaml: (clusterId: string, workloadId: string, yaml: string, dryRun: boolean) =>
    invoke<string>("replace_workload_yaml", { clusterId, workloadId, yaml, dryRun }),
  /** Asks where to save; false = the dialog was closed. */
  saveTextFile: (suggestedName: string, contents: string) =>
    invoke<boolean>("save_text_file", { suggestedName, contents }),
  listDeployments: (projectId: string) => invoke<Deployment[]>("list_deployments", { projectId }),
  rollbackDeploy: (projectId: string, commit: string) =>
    invoke<Deployment>("rollback_deploy", { projectId, commit }),
  /** A deploy with base images that are downloaded and built on anew. */
  rebuildProject: (projectId: string) => invoke<Deployment>("rebuild_project", { projectId }),
  createProject: (data: CreateProject) => invoke<Project>("create_project", { data, discovered: false }),
  listProjectEnv: (projectId: string) => invoke<string[]>("list_project_env", { projectId }),
  /** A null value removes the variable. Returns the names that are left. */
  setProjectEnv: (projectId: string, name: string, value: string | null) =>
    invoke<string[]>("set_project_env", { projectId, name, value }),

  listServers: () => invoke<Server[]>("list_servers"),
  serverHealth: () => invoke<Record<string, ServerHealth>>("server_health"),
  setServerMonitored: (serverId: string, monitored: boolean) =>
    invoke<void>("set_server_monitored", { serverId, monitored }),

  serverHistory: (serverId: string, minutes: number) =>
    invoke<Series[]>("server_history", { serverId, minutes }),

  /** In how many days the disk is full; null = it does not grow, or too little is known. */
  diskForecast: (serverId: string) => invoke<number | null>("disk_forecast", { serverId }),
  containerHistory: (serverId: string, minutes: number) =>
    invoke<ContainerHistory>("container_history", { serverId, minutes }),
  limits: (owner: LimitsOwner, id: string) => invoke<Limits>("get_limits", { owner, id }),
  setLimits: (owner: LimitsOwner, id: string, limits: Limits) => invoke<void>("set_limits", { owner, id, limits }),
  searchLogs: (serverId: string, text: string, minutes: number) =>
    invoke<LogHits>("search_logs", { serverId, text, minutes }),
  imageSpace: (serverId: string) => invoke<ImageSpace>("image_space", { serverId }),
  /** Returns how much space it freed. */
  cleanImages: (serverId: string, what: ImageCleanUp) => invoke<string>("clean_images", { serverId, what }),
  /** The image it is at arrives as `scan-<sessionId>`; `logsStop` stops it. */
  scanImages: (serverId: string, sessionId: string) => invoke<ImageScan[]>("scan_images", { serverId, sessionId }),
  securityCheck: (serverId: string) => invoke<SecurityFinding[]>("security_check", { serverId }),
  /** Asks the package sources first, so it takes a while. */
  planUpdates: (serverId: string) => invoke<UpdatesPlan>("plan_updates", { serverId }),
  /** Every change of the run arrives as `updates-run`. */
  installUpdates: (serverId: string) => invoke<void>("install_updates", { serverId }),
  updatesRun: (serverId: string) => invoke<UpdatesRun | null>("updates_run", { serverId }),
  planRestart: (serverId: string) => invoke<RestartPlan>("plan_restart", { serverId }),
  /** `name` as the person typed it. Every step arrives as `server-restart`. */
  restartServer: (serverId: string, name: string) => invoke<void>("restart_server", { serverId, name }),
  restartRun: (serverId: string) => invoke<RestartRun | null>("restart_run", { serverId }),
  listSignIns: (serverId: string) => invoke<SignIns>("list_sign_ins", { serverId }),
  listSignInKeys: (serverId: string) => invoke<SignInKey[]>("list_sign_in_keys", { serverId }),
  addSignInKey: (serverId: string, key: string) => invoke<void>("add_sign_in_key", { serverId, key }),
  deleteSignInKey: (serverId: string, fingerprint: string) =>
    invoke<void>("delete_sign_in_key", { serverId, fingerprint }),
  /** Output arrives as `command-output-<sessionId>`; `logsStop` stops it. */
  runCommand: (serverId: string, command: string, sessionId: string) =>
    invoke<void>("run_command", { serverId, command, sessionId }),

  previewDeploy: (projectId: string) => invoke<DeployPreview>("preview_deploy", { projectId }),
  listPlannedDeploys: () => invoke<PlannedDeploy[]>("list_planned_deploys"),
  /** A null time drops the plan. */
  planDeploy: (projectId: string, at: string | null) => invoke<void>("plan_deploy", { projectId, at }),

  listSites: (refresh: boolean) => invoke<SiteState[]>("list_sites", { refresh }),

  lockState: () => invoke<LockState>("lock_state"),
  unlockApp: () => invoke<void>("unlock_app"),
  lockActivity: () => invoke<void>("lock_activity"),
  lockApp: () => invoke<void>("lock_app"),
  /** Null turns the lock off. */
  setAppLock: (minutes: number | null) => invoke<void>("set_app_lock", { minutes }),

  listBackups: (projectId: string) => invoke<BackupList>("list_backups", { projectId }),
  /** Returns how many databases were backed up. */
  backupNow: (projectId: string) => invoke<number>("backup_now", { projectId }),
  /** Returns the backup that was made of the database just before. */
  restoreBackup: (projectId: string, service: string, database: string, file: string) =>
    invoke<string>("restore_backup", { projectId, service, database, file }),
  deleteBackup: (projectId: string, service: string, database: string, file: string) =>
    invoke<void>("delete_backup", { projectId, service, database, file }),

  listClusterBackups: (clusterId: string) => invoke<ClusterBackups>("list_cluster_backups", { clusterId }),
  /** Returns how many databases were backed up. */
  backupClusterNow: (clusterId: string) => invoke<number>("backup_cluster_now", { clusterId }),
  /** Returns the backup that was made of the database just before. */
  restoreClusterBackup: (clusterId: string, service: string, database: string, file: string) =>
    invoke<string>("restore_cluster_backup", { clusterId, service, database, file }),
  deleteClusterBackup: (clusterId: string, service: string, database: string, file: string) =>
    invoke<void>("delete_cluster_backup", { clusterId, service, database, file }),
  setClusterBackupSettings: (clusterId: string, settings: ClusterBackupSettings) =>
    invoke<void>("set_cluster_backup_settings", { clusterId, settings }),

  openBackupFolder: () => invoke<void>("open_backup_folder"),

  /** Of one server, or of all without one. */
  listSavedCommands: (serverId?: string) => invoke<SavedCommand[]>("list_saved_commands", { serverId }),
  saveCommand: (data: SaveCommand) => invoke<SavedCommand>("save_command", { data }),
  deleteSavedCommand: (id: string) => invoke<void>("delete_saved_command", { id }),
  /** `logsStop` with the same session id stops it. */
  runSavedCommand: (id: string, sessionId: string) => invoke<void>("run_saved_command", { id, sessionId }),

  listExpiry: (refresh: boolean) => invoke<ExpiryList>("list_expiry", { refresh }),
  addWatchedSite: (address: string) => invoke<void>("add_watched_site", { address }),
  deleteWatchedSite: (id: string) => invoke<void>("delete_watched_site", { id }),

  listFiles: (serverId: string, path: string) => invoke<RemoteFolder>("list_files", { serverId, path }),
  readTextFile: (serverId: string, path: string) => invoke<string>("read_text_file", { serverId, path }),
  writeTextFile: (serverId: string, path: string, original: string, contents: string) =>
    invoke<void>("write_text_file", { serverId, path, original, contents }),
  downloadFile: (serverId: string, path: string) => invoke<boolean>("download_file", { serverId, path }),
  uploadFile: (serverId: string, folder: string, overwrite: boolean) =>
    invoke<string | null>("upload_file", { serverId, folder, overwrite }),

  createFolder: (serverId: string, folder: string, name: string) =>
    invoke<void>("create_folder", { serverId, folder, name }),
  renameFile: (serverId: string, path: string, name: string) =>
    invoke<void>("rename_file", { serverId, path, name }),
  /** A file or an empty folder. */
  deleteFile: (serverId: string, path: string) => invoke<void>("delete_file", { serverId, path }),

  appVersion: () => invoke<string>("app_version"),
  /** null = this is the newest version. */
  checkUpdate: () => invoke<AppUpdate | null>("check_update"),
  /** The app starts again when it is done. */
  installUpdate: () => invoke<void>("install_update"),
  /** Asks where to save; false = the dialog was closed. */
  exportSettings: (passphrase: string) => invoke<boolean>("export_settings", { passphrase }),
  /** Asks for the file; null = the dialog was closed. */
  importSettings: (passphrase: string) => invoke<ImportResult | null>("import_settings", { passphrase }),

  listGitAccounts: () => invoke<GitAccount[]>("list_git_accounts"),
  addGitAccount: (provider: string, login: string, address: string, token: string) =>
    invoke<GitAccount>("add_git_account", { provider, login, address, token }),
  deleteGitAccount: (id: string) => invoke<void>("delete_git_account", { id }),
  listGitRepos: (accountId: string) => invoke<GitRepo[]>("list_git_repos", { accountId }),
  latestCommit: (projectId: string) => invoke<GitCommit | null>("latest_commit", { projectId }),

  /** `anyway`: also when CI did not pass. */
  triggerDeploy: (projectId: string, anyway: boolean) => invoke<Deployment>("trigger_deploy", { projectId, anyway }),
  /** By commit, for the first 20 of them. Empty without a git account. */
  ciStates: (projectId: string, commits: string[]) => invoke<Record<string, CiState>>("ci_states", { projectId, commits }),
  /** Why a deploy by hand is held back; null = it is not. */
  ciGuard: (projectId: string) => invoke<string | null>("ci_guard", { projectId }),
  listCiRuns: (projectId: string, allBranches: boolean) => invoke<CiRun[]>("list_ci_runs", { projectId, allBranches }),
  listCiJobs: (projectId: string, runId: string) => invoke<CiJob[]>("list_ci_jobs", { projectId, runId }),
  ciJobLog: (projectId: string, runId: string, jobId: string) => invoke<CiLog>("ci_job_log", { projectId, runId, jobId }),
  /** Empty: the host starts its whole pipeline. */
  listCiWorkflows: (projectId: string) => invoke<CiWorkflow[]>("list_ci_workflows", { projectId }),
  startCiRun: (projectId: string, workflowId?: string) => invoke<void>("start_ci_run", { projectId, workflowId }),
  rerunCiRun: (projectId: string, runId: string) => invoke<void>("rerun_ci_run", { projectId, runId }),
  cancelCiRun: (projectId: string, runId: string) => invoke<void>("cancel_ci_run", { projectId, runId }),
  runCiJob: (projectId: string, runId: string, jobId: string, action: CiJobAction) =>
    invoke<void>("run_ci_job", { projectId, runId, jobId, action }),

  setClusterMonitored: (clusterId: string, monitored: boolean) =>
    invoke<void>("set_cluster_monitored", { clusterId, monitored }),
  clusterHealth: (clusterId: string) => invoke<ClusterHealth>("cluster_health", { clusterId }),

  clusterSecurity: (clusterId: string) => invoke<SecurityFinding[]>("cluster_security", { clusterId }),
  /** With Docker on a server. Progress and stop as for `scanImages`. */
  scanClusterImages: (clusterId: string, serverId: string, sessionId: string) =>
    invoke<ImageScan[]>("scan_cluster_images", { clusterId, serverId, sessionId }),
  listVolumes: (clusterId: string) => invoke<Volumes>("list_volumes", { clusterId }),
  listSecrets: (clusterId: string) => invoke<SecretInfo[]>("list_secrets", { clusterId }),
  listConfigMaps: (clusterId: string) => invoke<ConfigMapInfo[]>("list_configmaps", { clusterId }),
  configMap: (clusterId: string, namespace: string, name: string) =>
    invoke<ConfigMapContent>("get_configmap", { clusterId, namespace, name }),
  /** `changes`: the new value of each changed key, null removes it. With `dryRun` the cluster only checks it. */
  changeConfigMap: (clusterId: string, map: ConfigMapContent, changes: Record<string, string | null>, dryRun: boolean) =>
    invoke<ConfigMapContent>("change_configmap", {
      clusterId,
      namespace: map.namespace,
      name: map.name,
      version: map.version,
      changes,
      dryRun,
    }),
  listServices: (clusterId: string) => invoke<Services>("list_services", { clusterId }),
  listQuotas: (clusterId: string) => invoke<Quotas>("list_quotas", { clusterId }),
  listHelmReleases: (clusterId: string) => invoke<HelmRelease[]>("list_helm_releases", { clusterId }),
  listNetworkPolicies: (clusterId: string) =>
    invoke<PolicyRule[]>("list_network_policies", { clusterId }),
  listIngresses: (clusterId: string) => invoke<IngressInfo[]>("list_ingresses", { clusterId }),
  listCertificates: (clusterId: string) =>
    invoke<CertificateInfo[]>("list_certificates", { clusterId }),

  openTunnel: (clusterId: string, name: string, service: string, localPort?: number) =>
    invoke<TunnelInfo>("open_tunnel", { clusterId, name, service, localPort }),
  listTunnels: (scopeId?: string) => invoke<TunnelInfo[]>("list_tunnels", { scopeId }),
  closeTunnel: (id: string) => invoke<void>("close_tunnel", { id }),

  getProfile: (clusterId: string, version?: string) =>
    invoke<LoadedProfile>("get_profile", { clusterId, version }),
  listVersions: (clusterId: string) => invoke<Version[]>("list_versions", { clusterId }),
  checkVersionImages: (clusterId: string, version: string) =>
    invoke<ImageCheck[]>("check_version_images", { clusterId, version }),
  setRegistryCredentials: (clusterId: string, username: string, token: string) =>
    invoke<void>("set_registry_credentials", { clusterId, username, token }),
  hasRegistryCredentials: (clusterId: string) =>
    invoke<boolean>("has_registry_credentials", { clusterId }),
  startPipeline: (
    clusterId: string,
    version: string,
    kind: RunKind,
    onlyStep?: string,
    skipImageCheck?: boolean,
    runId?: string,
  ) =>
    invoke<PipelineRun>("start_pipeline", { clusterId, version, kind, onlyStep, skipImageCheck, runId }),
  stopPipeline: (runId: string) => invoke<void>("stop_pipeline", { runId }),
  listPipelineRuns: (clusterId: string, limit: number, offset: number, search: string) =>
    invoke<RunPage>("list_pipeline_runs", { clusterId, limit, offset, search }),
  getPipelineRun: (runId: string) => invoke<RunDetail>("get_pipeline_run", { runId }),
  deployLockStatus: (clusterId: string) =>
    invoke<LockInfo | null>("deploy_lock_status", { clusterId }),
  forceReleaseDeployLock: (clusterId: string) =>
    invoke<void>("force_release_deploy_lock", { clusterId }),

  prometheusRange: (clusterId: string, query: string, minutes: number) =>
    invoke<Series[]>("prometheus_range", { clusterId, query, minutes }),
  listAlerts: (clusterId: string) => invoke<Alert[]>("list_alerts", { clusterId }),
  silenceAlert: (clusterId: string, labels: Record<string, string>, minutes: number, comment: string) =>
    invoke<string>("silence_alert", { clusterId, labels, minutes, comment }),
  setErrorsToken: (clusterId: string, token: string) =>
    invoke<void>("set_errors_token", { clusterId, token }),
  hasErrorsToken: (clusterId: string) => invoke<boolean>("has_errors_token", { clusterId }),
  listErrors: (clusterId: string, cursor: string | undefined, search: string) =>
    invoke<ErrorPage>("list_errors", { clusterId, cursor, search }),

  runDataAction: (clusterId: string, actionId: string) =>
    invoke<ActionOutput>("run_data_action", { clusterId, actionId }),
  listAudit: (scopeId: string, limit: number, offset: number, search: string) =>
    invoke<AuditPage>("list_audit", { scopeId, limit, offset, search }),
};

export function serviceRef(ref: ServiceRef): string {
  return `${ref.namespace}/${ref.service}:${ref.port}`;
}
