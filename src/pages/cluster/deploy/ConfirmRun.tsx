import { ConfirmModal } from "@/components";
import type { Cluster, ProfileStep, RunKind, Version } from "@/types";

export interface Ask {
  version: Version;
  kind: RunKind;
  skipImageCheck: boolean;
}

interface ConfirmRunProps {
  ask: Ask;
  cluster: Cluster;
  steps: ProfileStep[];
  onConfirm: () => void;
  onCancel: () => void;
}

/** Asks before a deploy or a rollback, and says what a rollback does not undo. */
export function ConfirmRun({ ask, cluster, steps, onConfirm, onCancel }: ConfirmRunProps) {
  const keptSteps = steps.filter((s) => s.rollback === "none");

  return (
    <ConfirmModal
      open
      danger={ask.kind === "rollback" || cluster.environment === "production"}
      title={`${ask.kind === "rollback" ? "Roll back" : "Deploy"} ${cluster.name} ${ask.kind === "rollback" ? "to" : "with"} ${ask.version.label}?`}
      message={
        (ask.kind === "rollback"
          ? `The pipeline runs again with the older version. ${
              keptSteps.length > 0
                ? `It does NOT undo: ${keptSteps.map((s) => s.name ?? s.id).join(", ")}. The database keeps the newer schema, so the older code must be able to run on it.`
                : "Steps that change data are not undone."
            }`
          : `${steps.length} steps run in order and stop at the first that fails.`) +
        (cluster.environment === "production" ? " This is PRODUCTION." : "")
      }
      confirmText={ask.kind === "rollback" ? "Roll back" : "Deploy"}
      onConfirm={onConfirm}
      onCancel={onCancel}
    />
  );
}
