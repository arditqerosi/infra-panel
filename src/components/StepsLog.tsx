import type { ReactNode, RefObject } from "react";
import { Button } from "@/components/Button";
import { codeColors } from "@/components/CodeArea";
import { StatusBadge } from "@/components/infra/bits";
import { shownStep } from "@/lib/shownStep";

const STEP_BAR: Record<string, string> = {
  success: "bg-fine",
  running: "bg-busy animate-pulse",
  failed: "bg-bad",
};

export interface LoggedStep {
  step_id: string;
  name: string;
  status: string;
}

interface Props<T extends LoggedStep> {
  steps: T[];
  openStep: string | null;
  log: (stepId: string) => string;
  logBox?: RefObject<HTMLPreElement | null>;
  onOpenStep: (stepId: string) => void;
  /** Under the log of the shown step. */
  children?: (shown: T) => ReactNode;
}

/** The steps of a run, and the log of one of them. */
export function StepsLog<T extends LoggedStep>({ steps, openStep, log, logBox, onOpenStep, children }: Props<T>) {
  const shown = shownStep(steps, openStep);
  return (
    <>
      <div className="flex flex-wrap gap-2">
        {steps.map((step) => (
          <Button
            key={step.step_id}
            variant="plain"
            aria-pressed={shown?.step_id === step.step_id}
            onClick={() => onOpenStep(step.step_id)}
            className={`flex-[1_1_9rem] rounded-3xl p-4 text-left ${shown?.step_id === step.step_id ? "bg-soft" : "bg-well hover:bg-soft"}`}
          >
            <span className={`mb-3 block h-2.5 rounded-full ${STEP_BAR[step.status] ?? "bg-line"}`} />
            <span className="mb-1 block text-sm font-medium text-ink">{step.name}</span>
            <StatusBadge status={step.status} />
          </Button>
        ))}
      </div>
      {shown && (
        <div className="mt-3">
          <pre
            ref={logBox}
            className="min-h-28 max-h-80 overflow-auto rounded-3xl p-5 font-mono text-xs leading-5 whitespace-pre-wrap break-all"
            style={codeColors}
          >
            {log(shown.step_id) || (shown.status === "pending" ? "Not started." : shown.status === "skipped" ? "Skipped." : "No output.")}
          </pre>
          {children?.(shown)}
        </div>
      )}
    </>
  );
}
