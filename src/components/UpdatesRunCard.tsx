import { useEffect, useRef } from "react";
import { Card } from "@/components/Card";
import { codeColors } from "@/components/CodeArea";
import { Notice, SectionTitle, StatusBadge } from "@/components/infra/bits";
import type { UpdatesRun } from "@/types";

/** The log of an installation of updates, while it runs and after it. */
export function UpdatesRunCard({ run }: { run: UpdatesRun }) {
  const output = useRef<HTMLPreElement>(null);
  const running = run.status === "running";

  useEffect(() => {
    if (output.current) output.current.scrollTop = output.current.scrollHeight;
  }, [run.log]);

  return (
    <Card className="p-5">
      <SectionTitle right={<StatusBadge status={run.status} />}>{running ? "Installing updates" : "Last installation of updates"}</SectionTitle>
      <div className="flex flex-col gap-3">
        {run.message && <Notice kind={run.status === "failed" ? "error" : running ? "warning" : "info"}>{run.message}</Notice>}
        <pre ref={output} className="h-80 overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre-wrap" style={codeColors}>
          {run.log || (running ? "Starting…" : "No output.")}
        </pre>
        {running && <p className="text-xs text-muted">It runs on the server itself: you can close this page or the app, and look again later.</p>}
      </div>
    </Card>
  );
}
