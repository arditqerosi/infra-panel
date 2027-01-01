import { ConfirmModal } from "@/components";
import type { Cluster, RunDetail } from "@/types";

interface ConfirmContinueProps {
  detail: RunDetail;
  cluster: Cluster;
  onConfirm: () => void;
  onCancel: () => void;
}

/** Asks before a run goes on, and says what that needs of the steps. */
export function ConfirmContinue({ detail, cluster, onConfirm, onCancel }: ConfirmContinueProps) {
  const first = detail.steps.findIndex((step) => step.step_id === detail.continue_from);
  const open = detail.steps.slice(first);
  const production = cluster.environment === "production";

  return (
    <ConfirmModal
      open
      danger={detail.run.kind === "rollback" || production}
      title={`Continue from ${open[0].name}?`}
      message={
        `These steps run on ${cluster.name} with ${detail.run.version.slice(0, 12)}: ${open.map((step) => step.name).join(", ")}. Those before are not repeated.` +
        ` ${open[0].name} may have run partly and starts from its beginning, so it must be a step that can run twice. If the connection broke, look on the server first whether it still runs.` +
        (production ? " This is PRODUCTION." : "")
      }
      confirmText="Continue"
      onConfirm={onConfirm}
      onCancel={onCancel}
    />
  );
}
