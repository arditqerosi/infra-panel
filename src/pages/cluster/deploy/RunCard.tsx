import type { RefObject } from "react";
import { Button, Card } from "@/components";
import { StepsLog } from "@/components/StepsLog";
import { Notice, SectionTitle, StatusBadge } from "@/components/infra/bits";
import type { RunDetail } from "@/types";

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
  onContinue: () => void;
}

/** The steps and the log of one run. */
export function RunCard({ detail, running, canWrite, liveLines, openStep, logBox, onOpenStep, onStop, onClose, onRunStep, onContinue }: RunCardProps) {
  const shownLog = (stepId: string) => {
    const step = detail.steps.find((s) => s.step_id === stepId);
    return liveLines[stepId]?.join("\n") ?? step?.log ?? "";
  };

  const steps = detail.steps;
  const next = steps.find((s) => s.step_id === detail.continue_from);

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
      <div className="mt-3">
        <StepsLog steps={steps} openStep={openStep} log={shownLog} logBox={logBox} onOpenStep={onOpenStep}>
          {(shown) =>
            !running &&
            canWrite && (
              <div className="mt-3 flex flex-wrap gap-2">
                {next && (
                  <Button size="sm" onClick={onContinue}>
                    Continue from {next.name}
                  </Button>
                )}
                {shown.status === "failed" && !["checkout", "panel-backup"].includes(shown.step_id) && (
                  <Button size="sm" variant="secondary" onClick={() => onRunStep(shown.step_id)}>
                    Run this step again
                  </Button>
                )}
              </div>
            )
          }
        </StepsLog>
      </div>
    </Card>
  );
}
