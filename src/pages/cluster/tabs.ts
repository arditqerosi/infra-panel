import { deploysInProjects, projectsOf } from "@/lib/clusterProjects";
import type { Cluster, GitopsTool } from "@/types";

/** The screens of a cluster or a project: path under `/clusters/:id`, name. */
export const CLUSTER_TABS = [
  ["", "Overview"],
  ["workloads", "Workloads"],
  ["metrics", "Metrics"],
  ["volumes", "Volumes"],
  ["alerts", "Alerts"],
  ["outage", "If a server dies"],
  ["security", "Security"],
  ["deploy", "Deploy"],
  ["tunnels", "Tunnels"],
  ["config", "Config"],
  ["secrets", "Secrets"],
  ["packages", "Packages"],
  ["gitops", "GitOps"],
  ["previews", "Previews"],
  ["data", "Data"],
  ["terminal", "Terminal"],
  ["audit", "Audit"],
] as const;

/** What each is opened for most, in this order. The other pages are under More in the sidebar. */
const MAIN_IN_SHARED_CLUSTER: readonly string[] = ["", "deploy", "alerts", "outage", "security", "packages", "data"];
const MAIN_IN_PROJECT: readonly string[] = ["", "deploy", "workloads", "data", "tunnels", "alerts", "secrets"];

/**
 * The pages of `cluster`, which can be a project. `clusters`: all saved ones. Without the page of tools that the
 * cluster does not have, of secrets that its profile does not name, and of deploys that only its projects have.
 */
export function clusterTabs(cluster: Cluster, clusters: Cluster[], tools: GitopsTool[] = [], hasSecrets = false) {
  const noDeploys = deploysInProjects(cluster, projectsOf(cluster, clusters));
  return CLUSTER_TABS.filter(
    ([path]) => (path !== "gitops" || tools.length > 0) && (path !== "secrets" || hasSecrets) && (path !== "deploy" || !noDeploys),
  );
}

/** Those pages for the sidebar. A cluster without projects has all of them as main pages: there the cluster is the project. */
export function clusterMenu(cluster: Cluster, clusters: Cluster[], tools: GitopsTool[] = [], hasSecrets = false) {
  const tabs = clusterTabs(cluster, clusters, tools, hasSecrets);
  if (!cluster.part_of && projectsOf(cluster, clusters).length === 0) return { main: tabs, more: [] };
  const first = cluster.part_of ? MAIN_IN_PROJECT : MAIN_IN_SHARED_CLUSTER;
  return {
    main: first.flatMap((path) => tabs.filter((tab) => tab[0] === path)),
    more: tabs.filter(([path]) => !first.includes(path)),
  };
}
