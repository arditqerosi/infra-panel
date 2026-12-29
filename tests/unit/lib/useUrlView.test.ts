import { describe, expect, it } from "vitest";
import { viewFrom } from "@/lib/useUrlView";

const VIEWS = [
  ["projects", "Projects"],
  ["logs", "Logs"],
] as const;

describe("viewFrom", () => {
  it("opens the named view, and the first one for a missing or unknown name", () => {
    expect(viewFrom(VIEWS, "logs")).toBe("logs");
    expect(viewFrom(VIEWS, null)).toBe("projects");
    expect(viewFrom(VIEWS, "gone")).toBe("projects");
  });
});
