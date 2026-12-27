import type { RefObject } from "react";
import { Button, Card } from "@/components";
import { codeColors } from "@/components/CodeArea";
import { Notice, SectionTitle, StatusBadge } from "@/components/infra/bits";
import type { RunDetail } from "@/types";

const STEP_BAR: Record<string, string> = {
  success: "bg-fine",
  running: "bg-busy animate-pulse",
  failed: "bg-bad",
};

interface RunCardProps {
  detail: RunDetail;
  running: boolean;
  canWrite: boolean;
  liveLines: Record<string, string[]>;
  openStep: string | null;
  logBox: RefObject<HTMLPreElement | null>;
  onOpenStep: (stepId: string) => void;
  onStop: () => void;
  onClose: () => void;
  onRunStep: (stepId: string) => void;
}

/** The steps and the log of one run. */
export function RunCard({ detail, running, canWrite, liveLines, openStep, logBox, onOpenStep, onStop, onClose, onRunStep }: RunCardProps) {
  const shownLog = (stepId: string) => {
    const step = detail.steps.find((s) => s.step_id === stepId);
    return liveLines[stepId]?.join("\n") ?? step?.log ?? "";
  };

  const steps = detail.steps;
  // Until a step is chosen: the one that runs, else the one that failed, else the last.
  const shownStep =
    steps.find((s) => s.step_id === openStep) ??
    steps.find((s) => s.status === "running") ??
    steps.find((s) => s.status === "failed") ??
    steps[steps.length - 1];

  return (
    <Card flat>
      <SectionTitle
        right={
          <div className="flex items-center gap-2">
            <StatusBadge status={detail.run.status} />
            {running && canWrite && (
              <Button size="sm" variant="danger" onClick={onStop} title="The step that is running finishes; the next ones are skipped">
                Stop after this step
              </Button>
            )}
            {!running && (
              <Button size="sm" variant="secondary" onClick={onClose}>
                Close
              </Button>
            )}
          </div>
        }
      >
        {detail.run.kind === "rollback" ? "Rollback to" : detail.run.kind === "step" ? "One step on" : "Deploy of"}{" "}
        <span className="font-mono text-base">{detail.run.version.slice(0, 12)}</span>
      </SectionTitle>
      {detail.run.error && <Notice kind="error">{detail.run.error}</Notice>}
      <div className="mt-3 flex flex-wrap gap-2">
        {detail.steps.map((step) => (
          <Button
            key={step.step_id}
            variant="plain"
            aria-pressed={shownStep?.step_id === step.step_id}
            onClick={() => onOpenStep(step.step_id)}
            className={`flex-[1_1_9rem] rounded-3xl p-4 text-left ${shownStep?.step_id === step.step_id ? "bg-soft" : "bg-well hover:bg-soft"}`}
          >
            <span className={`mb-3 block h-2.5 rounded-full ${STEP_BAR[step.status] ?? "bg-line"}`} />
            <span className="mb-1 block text-sm font-medium text-ink">{step.name}</span>
            <StatusBadge status={step.status} />
          </Button>
        ))}
      </div>
      {shownStep && (
        <div className="mt-3">
          <pre
            ref={logBox}
            className="min-h-28 max-h-80 overflow-auto rounded-3xl p-5 font-mono text-xs leading-5 whitespace-pre-wrap break-all"
            style={codeColors}
          >
            {shownLog(shownStep.step_id) ||
              (shownStep.status === "pending" ? "Not started." : shownStep.status === "skipped" ? "Skipped." : "No output.")}
          </pre>
          {shownStep.status === "failed" && !running && canWrite && !["checkout", "panel-backup"].includes(shownStep.step_id) && (
            <Button size="sm" variant="secondary" className="mt-3" onClick={() => onRunStep(shownStep.step_id)}>
              Run this step again
            </Button>
          )}
        </div>
      )}
    </Card>
  );
}
