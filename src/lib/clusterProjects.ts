import type { Cluster, Workload } from "@/types";

export function projectsOf(cluster: Cluster, clusters: Cluster[]): Cluster[] {
  return clusters.filter(({ part_of }) => part_of === cluster.id);
}

/** Each cluster with its projects, in the order of the list. */
export function withProjects(clusters: Cluster[]): { cluster: Cluster; projects: Cluster[] }[] {
  return clusters
    .filter(({ part_of }) => !part_of)
    .map((cluster) => ({ cluster, projects: projectsOf(cluster, clusters) }));
}

/**
 * Whether only the projects of the cluster can be deployed: without a repository path it has no profile, and so no
 * versions, steps or history to show. It is what was saved, so it is known without the cluster.
 */
export function deploysInProjects(cluster: Cluster, projects: Cluster[]): boolean {
  return projects.length > 0 && !cluster.repo_path;
}

export function namespacesOf(project: Cluster): string[] {
  return (project.namespaces ?? "").split(",").map((name) => name.trim()).filter(Boolean);
}

/** The state to show for several workloads: the worst one. */
export function worstStatus(workloads: Pick<Workload, "status">[]): string {
  return ["failed", "degraded", "progressing"].find((status) => workloads.some((w) => w.status === status)) ?? "healthy";
}
