import { describe, expect, it } from "vitest";
import { branchNews, endsIn, newsWords, took } from "@/lib/previews";
import { shownStep } from "@/lib/shownStep";

const now = Date.parse("2026-12-29T10:00:00Z");

describe("endsIn", () => {
  it("says how long a copy stays", () => {
    expect(endsIn("2027-01-03T10:00:00+00:00", now)).toBe("In 5 days");
    expect(endsIn("2026-12-30T11:00:00Z", now)).toBe("In 1 day");
    expect(endsIn("2026-12-29T20:00:00Z", now)).toBe("Within a day");
    expect(endsIn("2026-12-29T09:00:00Z", now)).toBe("Time is over");
    expect(endsIn(null, now)).toBe("No end date");
    expect(endsIn("tomorrow", now)).toBe("No end date");
  });
});

describe("branchNews", () => {
  const copy = { branch: "login-fix", version: "old" };
  it("tells a branch that is gone from one that is not known", () => {
    expect(newsWords(branchNews(copy, null))).toBe("");
    expect(newsWords(branchNews(copy, {}))).toBe("");
    expect(newsWords(branchNews(copy, { "login-fix old": null }))).toBe("The branch is gone");
    expect(newsWords(branchNews(copy, { "login-fix old": ["old", 0] }))).toBe("Newest version");
    expect(newsWords(branchNews(copy, { "login-fix old": ["new", 2] }))).toBe("2 commits newer");
    expect(newsWords(branchNews(copy, { "login-fix old": ["new", null] }))).toBe("The branch has another version");
  });
});

describe("steps", () => {
  const steps = ["success", "failed", "skipped"].map((status, index) => ({ step_id: `${index}`, status }));
  it("shows the step that matters until one is chosen", () => {
    expect(shownStep(steps, null)?.step_id).toBe("1");
    expect(shownStep(steps, "0")?.step_id).toBe("0");
    expect(shownStep([], null)).toBeUndefined();
  });
  it("says how long one took", () => {
    expect(took("2026-12-29T10:00:00Z", "2026-12-29T10:01:05Z")).toBe("1 min 5 s");
    expect(took("2026-12-29T10:00:00Z", null)).toBe("");
  });
});
