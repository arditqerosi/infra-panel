import { describe, expect, it } from "vitest";
import { canGoBackTo, packageState, packageTrouble } from "@/lib/packageState";
import type { HelmRelease } from "@/types";

const release = (state: string, revision = 2): HelmRelease => ({ namespace: "shop", name: "redis", revision, state });

describe("packageState", () => {
  it("offers only what Helm accepts for an unfinished change", () => {
    expect(packageState(release("pending-install", 1)).command).toBe("helm uninstall redis --namespace shop");
    expect(packageState(release("pending-upgrade")).command).toBe("helm rollback redis --namespace shop");
    expect(packageState(release("uninstalling")).command).toBe("helm uninstall redis --namespace shop");
    expect(packageState(release("deployed")).command).toBeUndefined();
  });

  it("tells a failed install from a failed change, and passes on a new word", () => {
    expect(packageState(release("failed", 1)).text).toBe("Install failed");
    expect(packageState(release("failed", 2)).text).toBe("Last change failed");
    expect(packageState(release("something-new"))).toEqual({ text: "something-new", level: "warn" });
  });
});

describe("packageTrouble", () => {
  it("counts what needs attention", () => {
    expect(packageTrouble([release("deployed")])).toBeNull();
    expect(packageTrouble([release("failed"), release("deployed")])).toBe("1 package failed at the last change.");
    expect(packageTrouble([release("failed"), release("failed"), release("pending-upgrade")])).toBe(
      "2 packages failed at the last change, and 1 is not finished.",
    );
  });
});

describe("canGoBackTo", () => {
  it("offers only versions that worked", () => {
    const newest = release("pending-upgrade", 3);
    expect(canGoBackTo(release("deployed", 2), newest)).toBe(true);
    expect(canGoBackTo(release("failed", 2), newest)).toBe(false);
    expect(canGoBackTo(release("deployed", 3), release("deployed", 3))).toBe(false);
    expect(canGoBackTo(release("superseded", 1), release("uninstalling", 3))).toBe(false);
  });
});
