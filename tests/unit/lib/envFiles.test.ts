import { describe, expect, it } from "vitest";
import { isFilled, isOpen, searchFiles, whyNotWritable } from "@/lib/envFiles";
import type { EnvFile, EnvFiles, EnvName, EnvNameState } from "@/types";

const name = (state: EnvNameState, may_be_empty = false): EnvName => ({ name: "DB_PASSWORD", state, may_be_empty, twice: false });
const file: EnvFile = { name: "app.env", kind: "file", git: "ignored", has_template: true, mark: "1", odd_lines: 0, names: [name("set")] };
const all: EnvFiles = {
  on: "this machine",
  folder: "infra/secrets",
  folder_missing: false,
  templates_missing: false,
  ignore_line: "infra/secrets/*.env",
  skipped: false,
  create: null,
  files: [file],
};

describe("env files", () => {
  it("knows what is still open", () => {
    expect([name("missing"), name("missing", true), name("empty")].every(isOpen)).toBe(true);
    expect([name("empty", true), name("set"), name("same"), name("extra"), name("extra_empty")].some(isOpen)).toBe(false);
  });

  it("asks before every value that is lost", () => {
    expect([name("set"), name("same"), name("extra")].every(isFilled)).toBe(true);
    expect([name("empty"), name("missing"), name("extra_empty")].some(isFilled)).toBe(false);
  });

  it("writes only where git ignores the file", () => {
    expect(whyNotWritable(file, all)).toBeNull();
    expect(whyNotWritable({ ...file, git: "open" }, all)).toContain("infra/secrets/*.env");
    expect(whyNotWritable({ ...file, git: "tracked" }, all)).toContain("new passwords");
    expect(whyNotWritable({ ...file, git: "unknown" }, all)).not.toBeNull();
    expect(whyNotWritable({ ...file, kind: "link" }, all)).toContain("link");
  });

  it("searches files and names", () => {
    expect(searchFiles([file], "db_pass")).toHaveLength(1);
    expect(searchFiles([file], "APP")).toHaveLength(1);
    expect(searchFiles([file], "mail")).toHaveLength(0);
  });
});
