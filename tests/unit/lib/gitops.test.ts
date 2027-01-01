import { describe, expect, it } from "vitest";
import { fateText, NOT_GUARDED, shortRevision } from "@/lib/gitops";
import { clusterTabs } from "@/pages/cluster/tabs";
import type { Cluster, Guard } from "@/types";

const COMMIT = "5e20c613965c127efd6a53ee26a00d8ee1e677a7";
const guard: Guard = { tool: "Flux", by: "Kustomization a/b", answers: { scale: { fate: "undone", text: "comes back" }, restart: { fate: "kept", text: "stays" } }, problem: null };

describe("shortRevision", () => {
  it("cuts commits and keeps versions", () => {
    expect(shortRevision(COMMIT)).toBe("5e20c613");
    expect(shortRevision(`main@sha1:${COMMIT}`)).toBe("main 5e20c613");
    expect(shortRevision(`${COMMIT}, ${COMMIT}`)).toBe("5e20c613, 5e20c613");
    expect(shortRevision("1.4.0")).toBe("1.4.0");
  });
});

describe("fateText", () => {
  it("says nothing where no tool is involved", () => {
    expect(fateText(NOT_GUARDED, "scale")).toBeNull();
    expect(fateText({ asked: true, guard: { ...guard, answers: {} }, error: null }, "scale")).toBeNull();
  });
  it("warns only when the change does not stay", () => {
    expect(fateText({ asked: true, guard, error: null }, "scale")).toEqual({ kind: "warning", text: "comes back" });
    expect(fateText({ asked: true, guard, error: null }, "restart")?.kind).toBe("info");
  });
  it("never takes a failure for an answer", () => {
    expect(fateText({ asked: true, guard: null, error: "no right" }, "scale")).toEqual({ kind: "warning", text: expect.stringContaining("not known. no right") });
    expect(fateText({ asked: true, guard: { ...guard, answers: {}, problem: "may not list" }, error: null }, "update")?.text).toBe("may not list");
  });
});

describe("clusterTabs", () => {
  it("has the page only with one of the tools", () => {
    const cluster = { id: "c1", name: "c1" } as Cluster;
    const has = (tabs: ReturnType<typeof clusterTabs>) => tabs.some(([path]) => path === "gitops");
    expect(has(clusterTabs(cluster, [cluster]))).toBe(false);
    expect(has(clusterTabs(cluster, [cluster], ["Flux"]))).toBe(true);
  });
});
