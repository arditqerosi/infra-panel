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

/** What a project is opened for most comes first in its menu. */
const FIRST_IN_PROJECT: readonly string[] = ["", "deploy"];

/**
 * The menu of `cluster`, which can be a project. `clusters`: all saved ones. Without the page of tools that the
 * cluster does not have, of secrets that its profile does not name, and of deploys that only its projects have.
 */
export function clusterTabs(cluster: Cluster, clusters: Cluster[], tools: GitopsTool[] = [], hasSecrets = false) {
  const noDeploys = deploysInProjects(cluster, projectsOf(cluster, clusters));
  const tabs = CLUSTER_TABS.filter(
    ([path]) => (path !== "gitops" || tools.length > 0) && (path !== "secrets" || hasSecrets) && (path !== "deploy" || !noDeploys),
  );
  if (!cluster.part_of) return tabs;
  const isFirst = ([path]: (typeof tabs)[number]) => FIRST_IN_PROJECT.includes(path);
  return [...tabs.filter(isFirst), ...tabs.filter((tab) => !isFirst(tab))];
}
