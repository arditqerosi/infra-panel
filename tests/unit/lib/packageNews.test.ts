import { describe, expect, it } from "vitest";
import { asYaml, secretPlaces } from "@/lib/chartSettings";
import { newsSummary, newsText, sourceTrouble } from "@/lib/packageNews";
import type { ChartSource, PackageNews } from "@/types";

const news = (standing: PackageNews["standing"], more: Partial<PackageNews> = {}): PackageNews => ({
  namespace: "shop",
  name: "web",
  source: { source: "https://charts.example.com", chart: "web" },
  standing,
  newest: "2.0.0",
  large_jump: false,
  deprecated: false,
  home: null,
  problem: null,
  ...more,
});

describe("newsText", () => {
  it("never says newest when nobody could tell", () => {
    expect(newsText(news("not_known", { problem: "It did not answer in time" }))).toEqual({
      text: "Not known: It did not answer in time",
      level: "warn",
    });
    expect(newsText(news("source_not_known")).asksSource).toBe(true);
    expect(newsText(news("newest")).level).toBe("fine");
    expect(newsText(news("newest", { deprecated: true })).level).toBe("warn");
  });

  it("marks a large step", () => {
    expect(newsText(news("newer", { large_jump: true })).text).toBe("2.0.0, a large step");
    expect(newsSummary([news("newest")])).toBeNull();
    expect(newsSummary([news("newer"), news("newer")])).toBe("2 packages have a newer version.");
  });
});

describe("sourceTrouble", () => {
  it("puts a failed look before a quiet source", () => {
    const source = { error: null, quiet: true } as ChartSource;
    expect(sourceTrouble(source)).toContain("more than a year");
    expect(sourceTrouble({ ...source, error: "no answer" })).toBe("no answer");
    expect(sourceTrouble({ ...source, quiet: false })).toBeNull();
  });
});

describe("secretPlaces", () => {
  it("finds settings that take the name of a Secret", () => {
    const defaults = "auth:\n  # existingSecret: no\n  password: ''\n  existingSecret: \"\"\nimage:\n  tag: 1\ngrafana:\n  admin:\n    existingSecret:\nlist:\n  - existingSecret: x\n";
    expect(secretPlaces(defaults)).toEqual(["auth.existingSecret", "grafana.admin.existingSecret"]);
    expect(asYaml("auth.existingSecret", "web-passwords")).toBe("auth:\n  existingSecret: web-passwords");
  });
});
