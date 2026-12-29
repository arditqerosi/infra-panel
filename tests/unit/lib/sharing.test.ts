import { describe, expect, it } from "vitest";
import { keptWith, memoryOf, suggest, toAmounts, toForm, tooLow } from "@/lib/sharing";
import type { NamespaceUse } from "@/types";

const GB = 1024 ** 3;
const none = { kept: null, most: null, pods: null, storage: null };
const use = (changes: Partial<NamespaceUse> = {}): NamespaceUse => ({
  namespace: "shop",
  exists: true,
  now: { kept: 1.5 * GB, most: 4 * GB, pods: 12, storage: 10 * GB },
  allowed: none,
  own: null,
  others: [],
  no_limit: [],
  refused: [],
  counted: 1.5 * GB,
  almost_full: [],
  ...changes,
});

describe("sharing", () => {
  it("suggests room for a deploy, and something for an empty project", () => {
    expect(suggest(use().now)).toEqual({ kept: "3", most: "8", pods: "24", storage: "" });
    expect(suggest(none)).toEqual({ kept: "1", most: "2", pods: "20", storage: "" });
  });

  it("shows what was set and saves the same again", () => {
    const own = { kept: 2.5 * GB, most: 5 * GB, pods: null, storage: 20 * GB };
    expect(toAmounts(toForm(use({ own })))).toEqual(own);
  });

  it("names limits that are below what runs now", () => {
    expect(tooLow({ kept: GB, most: 8 * GB, pods: 10, storage: null }, use().now)).toEqual(["memory", "pods"]);
  });

  it("counts a namespace once in what all keep", () => {
    const capacity = { total: 20 * GB, one_off: 10 * GB, kept: 8 * GB };
    expect(keptWith(capacity, use(), { ...none, kept: 3 * GB })).toBe(9.5 * GB);
    expect(keptWith(capacity, use({ counted: 4 * GB }), { ...none, kept: 3 * GB })).toBe(7 * GB);
    // What runs already is not less because the limit is.
    expect(keptWith(capacity, use(), { ...none, kept: GB })).toBe(8 * GB);
  });

  it("gives one number for all namespaces only when all have a limit", () => {
    const limited = use({ allowed: { ...none, kept: 4 * GB } });
    expect(memoryOf([limited, limited])).toEqual({ used: 3 * GB, allowed: 8 * GB });
    expect(memoryOf([limited, use()])).toBeNull();
    expect(memoryOf([])).toBeNull();
  });
});
