import { describe, expect, it } from "vitest";
import { whyNotInstalled } from "@/lib/savedPackages";
import type { SavedPackage } from "@/types";

const saved: SavedPackage = {
  namespace: "shop",
  name: "web",
  chart: "web",
  version: "1.0.0",
  source: { source: "https://charts.example.com", chart: "web" },
  source_listed: true,
  needs_passwords: false,
  here: null,
};

describe("whyNotInstalled", () => {
  it("installs only what is complete and not here yet", () => {
    expect(whyNotInstalled(saved)).toBeNull();
    expect(whyNotInstalled({ ...saved, here: "0.9.0" })).toContain("version 0.9.0");
    expect(whyNotInstalled({ ...saved, here: "" })).toContain("not touched");
    expect(whyNotInstalled({ ...saved, source: null })).toContain("came from");
    expect(whyNotInstalled({ ...saved, needs_passwords: true })).toContain("passwords");
    expect(whyNotInstalled({ ...saved, source_listed: false })).toContain("not in your list");
  });
});
