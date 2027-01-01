import { describe, expect, it } from "vitest";
import { CLUSTER_TABS, clusterTabs } from "@/pages/cluster/tabs";
import type { Cluster } from "@/types";

const entry = (id: string, more: Partial<Cluster> = {}) => ({ id, name: id, ...more }) as Cluster;
const EVERY_PAGE = CLUSTER_TABS.map(([path]) => path as string);

/** With everything that can add a page. */
const menu = (cluster: Cluster, clusters: Cluster[]) => clusterTabs(cluster, clusters, ["Flux"], true).map(([path]) => path as string);
const missing = (pages: string[]) => EVERY_PAGE.filter((page) => !pages.includes(page));

describe("menu of a cluster and its projects", () => {
  const alone = entry("laptop");
  const shared = entry("servers");
  const project = entry("shop", { part_of: "servers", repo_path: "/srv/shop" });
  const clusters = [alone, shared, project];

  // The list of .claude/plans/implemented/project-menu.md: a page that is added or left out needs a decision there.
  it("knows the pages that were looked at", () => {
    expect(EVERY_PAGE).toEqual(
      ["", "workloads", "metrics", "volumes", "alerts", "outage", "security", "deploy", "tunnels", "config", "secrets", "packages", "gitops", "previews", "data", "terminal", "audit"],
    );
  });

  it("shows every page, in the same order, for a cluster without projects", () => {
    expect(menu(alone, clusters)).toEqual(EVERY_PAGE);
    expect(menu(entry("laptop", { repo_path: "/srv/shop" }), clusters)).toEqual(EVERY_PAGE);
  });

  it("leaves out only Deploy for a cluster whose projects have the repositories", () => {
    expect(missing(menu(shared, clusters))).toEqual(["deploy"]);
    expect(missing(menu(entry("servers", { repo_path: "" }), clusters))).toEqual(["deploy"]);
    // What is left out is in the menu of the project.
    expect(menu(project, clusters)).toContain("deploy");
  });

  it("keeps every page for a cluster with projects and a repository of its own", () => {
    expect(menu(entry("servers", { repo_path: "/srv/cluster" }), clusters)).toEqual(EVERY_PAGE);
  });

  it("shows every page for a project, Deploy second", () => {
    const pages = menu(project, clusters);
    expect(missing(pages)).toEqual([]);
    expect(pages).toHaveLength(EVERY_PAGE.length);
    expect(pages.slice(0, 3)).toEqual(["", "deploy", "workloads"]);
    expect(menu(entry("shop", { part_of: "servers" }), clusters)).toEqual(pages);
  });

  it("leaves out pages for tools and secrets that are not known to be there", () => {
    const pages = clusterTabs(alone, clusters).map(([path]) => path as string);
    expect(missing(pages)).toEqual(["secrets", "gitops"]);
  });
});
