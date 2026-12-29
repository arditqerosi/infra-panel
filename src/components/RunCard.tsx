import { useEffect, useRef } from "react";
import { Card } from "@/components/Card";
import { codeColors } from "@/components/CodeArea";
import { Notice, SectionTitle, StatusBadge } from "@/components/infra/bits";

interface Run {
  status: "running" | "success" | "failed";
  log: string;
  /** How it ended, or what is wrong with the connection while it runs. */
  message: string | null;
}

/** The log of work that a server does by itself, while it runs and after it. */
export function RunCard({ title, run, note = "It runs on the server itself: you can close this page or the app, and look again later." }: { title: string; run: Run; note?: string }) {
  const output = useRef<HTMLPreElement>(null);
  const running = run.status === "running";

  useEffect(() => {
    if (output.current) output.current.scrollTop = output.current.scrollHeight;
  }, [run.log]);

  return (
    <Card className="p-5">
      <SectionTitle right={<StatusBadge status={run.status} />}>{title}</SectionTitle>
      <div className="flex flex-col gap-3">
        {run.message && <Notice kind={run.status === "failed" ? "error" : running ? "warning" : "info"}>{run.message}</Notice>}
        <pre ref={output} className="h-80 overflow-auto rounded-2xl p-4 font-mono text-xs leading-5 whitespace-pre-wrap" style={codeColors}>
          {run.log || (running ? "Starting…" : "No output.")}
        </pre>
        {running && <p className="text-xs text-muted">{note}</p>}
      </div>
    </Card>
  );
}
