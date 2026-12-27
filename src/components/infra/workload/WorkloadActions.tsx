import { Button } from "@/components/Button";
import type { Pending } from "@/components/infra/workload/confirmText";
import type { Workload } from "@/types";

interface WorkloadActionsProps {
  workload: Workload;
  isCluster: boolean;
  readOnly: boolean;
  onAllLogs: () => void;
  onYaml: () => void;
  onVersions: () => void;
  onScale: () => void;
  /** Asks before it is done. */
  onAsk: (action: Pending) => void;
}

/** What can be opened for a workload and done with it. */
export function WorkloadActions({ workload, isCluster, readOnly, onAllLogs, onYaml, onVersions, onScale, onAsk }: WorkloadActionsProps) {
  return (
    <div className="flex flex-wrap gap-2 sm:ml-auto">
      <Button size="sm" variant="secondary" disabled={workload.instances.length === 0} onClick={onAllLogs}>
        All logs
      </Button>
      {isCluster && (
        <Button size="sm" variant="secondary" onClick={onYaml}>
          YAML
        </Button>
      )}
      {isCluster && workload.kind === "Deployment" && (
        <Button size="sm" variant="secondary" onClick={onVersions}>
          Versions
        </Button>
      )}
      {!readOnly && (
        <>
          {isCluster && workload.kind === "CronJob" && (
            <Button size="sm" variant="secondary" onClick={() => onAsk({ kind: "suspend" })}>
              {workload.status === "suspended" ? "Resume" : "Pause"}
            </Button>
          )}
          {workload.restartable && (
            <Button size="sm" variant="secondary" onClick={() => onAsk({ kind: "restart" })}>
              Restart
            </Button>
          )}
          {workload.scalable && (
            <Button size="sm" variant="secondary" onClick={onScale}>
              Scale
            </Button>
          )}
          {isCluster && (workload.kind === "Job" || workload.kind === "CronJob") && (
            <Button size="sm" variant="secondary" onClick={() => onAsk({ kind: "rerun" })}>
              {workload.kind === "CronJob" ? "Run now" : "Run again"}
            </Button>
          )}
        </>
      )}
    </div>
  );
}
