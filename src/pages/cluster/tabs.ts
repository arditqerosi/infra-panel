/** The screens of a cluster: path under `/clusters/:id`, name. */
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
  ["packages", "Packages"],
  ["previews", "Previews"],
  ["data", "Data"],
  ["terminal", "Terminal"],
  ["audit", "Audit"],
] as const;
