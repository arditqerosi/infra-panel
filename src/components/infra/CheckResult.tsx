import { useState } from "react";
import { Button } from "@/components/Button";
import type { SecurityFinding } from "@/types";

export const count = (findings: SecurityFinding[], level: SecurityFinding["level"]) => findings.filter((f) => f.level === level).length;

/** The worst of what was found about a server. */
export function CheckResult({ findings }: { findings: SecurityFinding[] }) {
  const problems = count(findings, "bad");
  const warnings = count(findings, "warning");
  const [text, look] =
    problems > 0
      ? [`${problems} problem${problems === 1 ? "" : "s"}`, "bg-badbg text-badink"]
      : warnings > 0
        ? [`${warnings} warning${warnings === 1 ? "" : "s"}`, "bg-warnbg text-warnink"]
        : ["Fine", "bg-finebg text-fineink"];
  return <span className={`whitespace-nowrap rounded-full px-2.5 py-1 text-xs font-semibold ${look}`}>{text}</span>;
}

/** Commands to run on the server, all at once. */
export function CopyLines({ finding }: { finding: SecurityFinding }) {
  const [copied, setCopied] = useState(false);
  if (!finding.items.some((item) => item.startsWith("sudo "))) return null;
  return (
    <Button
      size="sm"
      variant="secondary"
      onClick={() => navigator.clipboard.writeText(finding.items.join("\n")).then(() => setCopied(true)).catch(() => setCopied(false))}
    >
      {copied ? "Copied" : "Copy the lines"}
    </Button>
  );
}
