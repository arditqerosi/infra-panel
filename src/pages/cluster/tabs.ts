/** The screens of a cluster: path under `/clusters/:id`, name. */
export const CLUSTER_TABS = [
  ["", "Overview"],
  ["workloads", "Workloads"],
  ["metrics", "Metrics"],
  ["alerts", "Alerts"],
  ["deploy", "Deploy"],
  ["tunnels", "Tunnels"],
  ["config", "Config"],
  ["data", "Data"],
  ["terminal", "Terminal"],
  ["audit", "Audit"],
] as const;
