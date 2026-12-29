import type { Cluster, Workload } from "@/types";

/** Each cluster with its projects, in the order of the list. */
export function withProjects(clusters: Cluster[]): { cluster: Cluster; projects: Cluster[] }[] {
  return clusters
    .filter(({ part_of }) => !part_of)
    .map((cluster) => ({ cluster, projects: clusters.filter(({ part_of }) => part_of === cluster.id) }));
}

export function namespacesOf(project: Cluster): string[] {
  return (project.namespaces ?? "").split(",").map((name) => name.trim()).filter(Boolean);
}

/** The state to show for several workloads: the worst one. */
export function worstStatus(workloads: Pick<Workload, "status">[]): string {
  return ["failed", "degraded", "progressing"].find((status) => workloads.some((w) => w.status === status)) ?? "healthy";
}
