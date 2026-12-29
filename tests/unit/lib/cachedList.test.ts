import { describe, expect, it, vi } from "vitest";
import { CachedList } from "@/lib/cachedList";

/** A load whose answers the test gives by hand, in any order. */
function manual() {
  const waiting: { resolve: (items: string[]) => void; reject: (reason: string) => void }[] = [];
  const load = vi.fn(() => new Promise<string[]>((resolve, reject) => waiting.push({ resolve, reject })));
  return { list: new CachedList(load), load, waiting };
}

describe("CachedList", () => {
  it("loads once for several screens", async () => {
    const { list, load, waiting } = manual();
    const both = Promise.all([list.ensure(), list.ensure()]);
    waiting[0].resolve(["a"]);
    await both;
    await list.ensure();
    expect(load).toHaveBeenCalledTimes(1);
    expect(list.state.get()).toEqual({ items: ["a"], loaded: true, error: null });
  });

  it("ignores an older load that answers last", async () => {
    const { list, waiting } = manual();
    const older = list.reload();
    const newer = list.reload();
    waiting[1].resolve(["new"]);
    await newer;
    waiting[0].resolve(["old"]);
    await older;
    expect(list.state.get().items).toEqual(["new"]);
  });

  it("keeps the items when a reload fails, and clears the error when the next one works", async () => {
    const load = vi.fn<() => Promise<string[]>>().mockResolvedValueOnce(["a"]).mockRejectedValueOnce("locked").mockResolvedValueOnce(["a"]);
    const list = new CachedList(load);
    await list.reload();
    await list.reload();
    expect(list.state.get()).toEqual({ items: ["a"], loaded: true, error: "locked" });
    await list.reload();
    expect(list.state.get().error).toBeNull();
  });

  it("tries again on the next screen when the first load failed", async () => {
    const load = vi.fn<() => Promise<string[]>>().mockRejectedValueOnce("locked").mockResolvedValueOnce([]);
    const list = new CachedList(load);
    await list.ensure();
    expect(list.state.get().loaded).toBe(false);
    await list.ensure();
    expect(list.state.get().loaded).toBe(true);
  });

  it("keeps the same array when nothing changed", async () => {
    const list = new CachedList(async () => [{ id: "1" }]);
    await list.reload();
    const { items } = list.state.get();
    const listener = vi.fn();
    list.state.subscribe(listener);
    await list.reload();
    expect(list.state.get().items).toBe(items);
    expect(listener).not.toHaveBeenCalled();
  });

  it("loads again after a write, also after one that failed", async () => {
    const load = vi.fn(async () => ["a"]);
    const list = new CachedList(load);
    await expect(list.reloadAfter(Promise.resolve("saved"))).resolves.toBe("saved");
    await expect(list.reloadAfter(Promise.reject("refused"))).rejects.toBe("refused");
    expect(load).toHaveBeenCalledTimes(2);
  });
});
