import type { GitopsTool } from "@/types";

/** The screens of a cluster: path under `/clusters/:id`, name. */
const CLUSTER_TABS = [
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

/** Without the page of tools that the cluster does not have, and of secrets that its profile does not name. */
export function clusterTabs(tools: GitopsTool[] = [], hasSecrets = false) {
  return CLUSTER_TABS.filter(([path]) => (path !== "gitops" || tools.length > 0) && (path !== "secrets" || hasSecrets));
}
