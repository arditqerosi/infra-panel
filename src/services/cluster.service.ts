import { IBackend, Injectable } from "@/di";
import { CachedList } from "@/lib/cachedList";
import type { ActionOutput, ChosenServer, Cluster, ClusterCheck, ClusterHealth, ClusterHistory, ClusterPreview, ClusterSetup, ClusterStatus, ImageScan, KeepAlive, KubeContext, LoadedProfile, LogHits, MetricsSnapshot, NewClusterRequest, OutageReport, RemovalPlan, SaveCluster, SecurityFinding, Snapshot, WayIn } from "@/types";

/** Saved clusters, what they report and how safe they are. */
@Injectable([IBackend])
export class ClusterService {
  constructor(private readonly backend: IBackend) {}

  /** Clusters and their projects. */
  readonly clusters = new CachedList(() => this.backend.call<Cluster[]>("list_clusters"));
  readonly getCluster = (id: string) => this.backend.call<Cluster>("get_cluster", { id });
  readonly saveCluster = (data: SaveCluster) => this.clusters.reloadAfter(this.backend.call<Cluster>("save_cluster", { data }));
  readonly deleteCluster = (id: string) => this.clusters.reloadAfter(this.backend.call<void>("delete_cluster", { id }));
  readonly disconnectCluster = (id: string) => this.backend.call<void>("disconnect_cluster", { id });
  readonly testCluster = (id: string) => this.backend.call<ClusterStatus>("test_cluster", { id });
  /** Only looks at the servers a new cluster would be made of. */
  readonly checkClusterServers = (chosen: ChosenServer[]) => this.backend.call<ClusterCheck>("check_cluster_servers", { chosen });
  readonly previewCluster = ({ servers, network }: ClusterCheck) =>
    this.backend.call<ClusterPreview>("preview_cluster", { servers: servers.map(({ name, role, address }) => ({ name, role, address })), network });
  /** Returns the id. Each change arrives as `cluster-setup`, and `cluster-setup-ended` with the id at the end. */
  readonly createCluster = (data: NewClusterRequest) => this.backend.call<string>("create_cluster", { data });
  /** null once it was taken back. */
  readonly clusterSetup = (id: string) => this.backend.call<ClusterSetup | null>("cluster_setup", { id });
  readonly unfinishedClusters = () => this.backend.call<ClusterSetup[]>("unfinished_clusters");
  /** `chosen`: only the new servers. The answer lists those of the cluster too. */
  readonly checkAddedServers = (clusterId: string, chosen: ChosenServer[]) => this.backend.call<ClusterCheck>("check_added_servers", { clusterId, chosen });
  /** Returns the id of the change. It is followed like the creation of a cluster. */
  readonly addClusterServers = (clusterId: string, chosen: ChosenServer[]) => this.backend.call<string>("add_cluster_servers", { clusterId, chosen });
  readonly planServerRemoval = (clusterId: string, node: string) => this.backend.call<RemovalPlan>("plan_server_removal", { clusterId, node });
  /**
   * `typed`: the name of the server, as the person typed it. `startEmpty`: the apps whose data goes
   * with it get an empty volume elsewhere. Returns the id of the change.
   */
  readonly removeClusterServer = (clusterId: string, node: string, typed: string, startEmpty: boolean) =>
    this.backend.call<string>("remove_cluster_server", { clusterId, node, typed, startEmpty });
  readonly continueClusterSetup = (id: string) => this.backend.call<void>("continue_cluster_setup", { id });
  /** After the step that runs now. */
  readonly stopClusterSetup = (id: string) => this.backend.call<void>("stop_cluster_setup", { id });
  /** `typed`: the name of the cluster, as the person typed it. */
  readonly takeBackClusterSetup = (id: string, typed: string) => this.backend.call<void>("take_back_cluster_setup", { id, typed });
  readonly listKubeContexts = (path?: string) => this.backend.call<KubeContext[]>("list_kube_contexts", { path });
  readonly secretStoreAvailable = () => this.backend.call<boolean>("secret_store_available");
  /** Through which server the app reaches the cluster now. null without a tunnel. */
  readonly wayIn = (clusterId: string) => this.backend.call<WayIn | null>("cluster_way_in", { clusterId });
  /** Whether deploys would work from this server. Empty without a repository. */
  readonly checkDeployServer = (clusterId: string, serverId: string) =>
    this.backend.call<SecurityFinding[]>("check_deploy_server", { clusterId, serverId });
  readonly changeDeployServer = (clusterId: string, serverId: string) =>
    this.clusters.reloadAfter(this.backend.call<void>("change_deploy_server", { clusterId, serverId }));
  readonly watchCluster = (clusterId: string) => this.backend.call<Snapshot>("watch_cluster", { clusterId });
  readonly clusterMetrics = (clusterId: string) =>
    this.backend.call<MetricsSnapshot | null>("cluster_metrics", { clusterId });
  readonly clusterHistory = (clusterId: string, minutes: number) => this.backend.call<ClusterHistory>("cluster_history", { clusterId, minutes });
  /** Without a namespace: in all of them. */
  readonly searchClusterLogs = (clusterId: string, text: string, minutes: number, namespace?: string) =>
    this.backend.call<LogHits>("search_cluster_logs", { clusterId, text, minutes, namespace });
  readonly clusterTerminalStart = (clusterId: string, sessionId: string, cols: number, rows: number) =>
    this.backend.call<void>("cluster_terminal_start", { clusterId, sessionId, cols, rows });
  readonly setClusterMonitored = (clusterId: string, monitored: boolean) =>
    this.clusters.reloadAfter(this.backend.call<void>("set_cluster_monitored", { clusterId, monitored }));
  readonly clusterHealth = (clusterId: string) => this.backend.call<ClusterHealth>("cluster_health", { clusterId });
  readonly clusterSecurity = (clusterId: string) => this.backend.call<SecurityFinding[]>("cluster_security", { clusterId });
  /** What stops when one server dies. */
  readonly clusterOutage = (clusterId: string) => this.backend.call<OutageReport>("cluster_outage", { clusterId });
  /** `key`: of the finding about the data. It only reads. */
  readonly keepAliveGuide = (clusterId: string, key: string) => this.backend.call<KeepAlive>("keep_alive_guide", { clusterId, key });
  /** Without a reason it counts again. */
  readonly putOutageAside = (clusterId: string, key: string, reason: string | null) =>
    this.backend.call<void>("put_outage_aside", { clusterId, key, reason });
  /** With Docker on a server. Progress and stop as for `scanImages`. */
  readonly scanClusterImages = (clusterId: string, serverId: string, sessionId: string) =>
    this.backend.call<ImageScan[]>("scan_cluster_images", { clusterId, serverId, sessionId });
  readonly getProfile = (clusterId: string, version?: string) =>
    this.backend.call<LoadedProfile>("get_profile", { clusterId, version });
  readonly runDataAction = (clusterId: string, actionId: string) =>
    this.backend.call<ActionOutput>("run_data_action", { clusterId, actionId });
}
