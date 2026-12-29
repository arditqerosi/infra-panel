import { describe, expect, it } from "vitest";
import { namespacesOf, withProjects, worstStatus } from "@/lib/clusterProjects";
import type { Cluster } from "@/types";

const entry = (id: string, part_of?: string, namespaces?: string) => ({ id, name: id, part_of, namespaces }) as Cluster;

describe("projects of a cluster", () => {
  it("puts every project under its cluster", () => {
    const list = withProjects([entry("apps", "servers"), entry("laptop"), entry("servers"), entry("taxi", "servers")]);
    expect(list.map(({ cluster, projects }) => [cluster.id, projects.map((p) => p.id)])).toEqual([
      ["laptop", []],
      ["servers", ["apps", "taxi"]],
    ]);
  });

  it("reads namespaces as they are typed", () => {
    expect(namespacesOf(entry("apps", "servers", "platform, jobs,"))).toEqual(["platform", "jobs"]);
    expect(namespacesOf(entry("servers"))).toEqual([]);
  });

  it("shows the worst state", () => {
    expect(worstStatus([{ status: "healthy" }, { status: "degraded" }, { status: "progressing" }])).toBe("degraded");
    expect(worstStatus([{ status: "healthy" }, { status: "completed" }])).toBe("healthy");
  });
});
