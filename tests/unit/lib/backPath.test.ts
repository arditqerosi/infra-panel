import { describe, expect, it } from "vitest";
import { backPath } from "@/lib/backPath";

describe("backPath", () => {
  it("returns to a page of the app", () => {
    expect(backPath("/servers/s1?tab=vpn", "/vpn")).toBe("/servers/s1?tab=vpn");
  });

  it("refuses an address outside the app", () => {
    for (const wanted of [null, "", "https://example.com", "//example.com", "/\\example.com", "javascript:alert(1)", "servers"]) {
      expect(backPath(wanted, "/vpn")).toBe("/vpn");
    }
  });
});
