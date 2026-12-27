/** The screens of a cluster: path under `/clusters/:id`, name. */
export const CLUSTER_TABS = [
  ["", "Overview"],
  ["workloads", "Workloads"],
  ["metrics", "Metrics"],
  ["volumes", "Volumes"],
  ["alerts", "Alerts"],
  ["security", "Security"],
  ["deploy", "Deploy"],
  ["tunnels", "Tunnels"],
  ["config", "Config"],
  ["data", "Data"],
  ["terminal", "Terminal"],
  ["audit", "Audit"],
] as const;
