import { useState } from "react";
import { useService } from "@/di";
import { GitopsService } from "@/services/gitops.service";
import { WorkloadService } from "@/services/workload.service";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { TextField } from "@/components/TextField";
import { FateNotice } from "@/components/infra/FateNotice";
import { LogViewer } from "@/components/infra/LogViewer";
import { WorkloadLogs } from "@/components/infra/WorkloadLogs";
import { WorkloadVersions } from "@/components/infra/WorkloadVersions";
import { WorkloadYaml } from "@/components/infra/WorkloadYaml";
import { Modal } from "@/components/infra/Modal";
import { Notice, StatusBadge } from "@/components/infra/bits";
import { InstancesTable } from "@/components/infra/workload/InstancesTable";
import { ShellModal, type OpenShell } from "@/components/infra/workload/ShellModal";
import { WorkloadActions } from "@/components/infra/workload/WorkloadActions";
import { confirmText, type Pending } from "@/components/infra/workload/confirmText";
import { formatAge } from "@/lib/format";
import { useGuard } from "@/lib/useGuard";
import type { EventInfo, GuardedChange, Instance, InstanceUsage, Scope, Workload } from "@/types";

interface Props {
  scope: Scope;
  workload: Workload;
  usage: Map<string, InstanceUsage>;
  events: EventInfo[];
  readOnly: boolean;
  onClose: () => void;
  /** Called after an action, for a runtime that does not push its changes. */
  onChanged: () => void;
}

export function WorkloadDetail({ scope, workload, usage, events, readOnly, onClose, onChanged }: Props) {
  const workloadService = useService(WorkloadService);
  const gitopsService = useService(GitopsService);
  const [pending, setPending] = useState<Pending | null>(null);
  const [replicas, setReplicas] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [logs, setLogs] = useState<Instance | null>(null);
  const [shell, setShell] = useState<OpenShell | null>(null);
  const [allLogs, setAllLogs] = useState(false);
  const [yaml, setYaml] = useState(false);
  const [versions, setVersions] = useState(false);
  const suspended = workload.status === "suspended";

  const isCluster = scope.kind === "cluster";
  const autoscaler = workload.autoscaler;
  // An autoscaler that is running would undo a manual scale within seconds.
  const scaleMeansPause = !!autoscaler && !autoscaler.paused;
  const holdChange: GuardedChange = autoscaler?.kind === "KEDA" ? "switch" : "limits";
  // Git can have the autoscaler and not the workload, so that one is looked at too.
  const canBeManaged = isCluster && (!!workload.managed_by || !!autoscaler);
  const guarded = useGuard(
    canBeManaged ? () => gitopsService.guardObject(scope.id, workload.kind, workload.namespace, workload.name) : null,
    [scope.id, workload.id, canBeManaged],
  );
  const guardedChange: Partial<Record<Pending["kind"], GuardedChange>> = { restart: "restart", suspend: "suspend", resume: holdChange };
  const asked = pending && guardedChange[pending.kind];

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await action();
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      setPending(null);
      setReplicas(null);
    }
  }

  function confirm() {
    if (!pending) return;
    if (pending.kind === "restart") run(() => workloadService.restart(scope, workload.id));
    if (pending.kind === "rerun") run(() => workloadService.rerunJob(scope.id, workload.id));
    if (pending.kind === "suspend") run(() => workloadService.suspendCronjob(scope.id, workload.id, !suspended));
    if (pending.kind === "resume") run(() => workloadService.resumeAutoscaler(scope.id, workload.id));
    if (pending.kind === "delete-pod") {
      run(() => workloadService.deletePod(scope.id, pending.instance.namespace, pending.instance.name));
    }
  }

  function applyReplicas() {
    const count = Number(replicas);
    if (!Number.isInteger(count) || count < 0) {
      setError("Replicas must be a whole number, 0 or more.");
      return;
    }
    run(() =>
      scaleMeansPause ? workloadService.pauseAutoscaler(scope.id, workload.id, count) : workloadService.scale(scope, workload.id, count),
    );
  }

  return (
    <Modal title={`${workload.kind} · ${workload.namespace ? `${workload.namespace}/` : ""}${workload.name}`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
          <StatusBadge status={workload.status} detail={workload.status_detail} />
          <span className="text-sm text-muted">
            {workload.ready}/{workload.desired} ready
          </span>
          {workload.schedule && <span className="text-sm font-mono text-muted">{workload.schedule}</span>}
          <span className="text-sm text-muted">age {formatAge(workload.created_at)}</span>
          <WorkloadActions
            workload={workload}
            isCluster={isCluster}
            readOnly={readOnly}
            onAllLogs={() => setAllLogs(true)}
            onYaml={() => setYaml(true)}
            onVersions={() => setVersions(true)}
            onScale={() => setReplicas(String(workload.desired))}
            onAsk={setPending}
          />
        </div>

        {workload.status_detail && <Notice kind="warning">{workload.status_detail}</Notice>}
        {error && <Notice kind="error">{error}</Notice>}
        {workload.managed_by && (
          <Notice>
            {`${workload.managed_by} manages this workload${guarded.guard?.by ? ` through ${guarded.guard.by}` : ""}. A change that should last goes into git.`}
          </Notice>
        )}

        {autoscaler && (
          <Notice kind={autoscaler.paused ? "warning" : "info"}>
            <div className="flex items-center gap-3">
              <span>
                {autoscaler.paused
                  ? `Autoscaling is paused (${autoscaler.kind} ${autoscaler.name}): the number of replicas is held by hand.`
                  : `${autoscaler.kind} ${autoscaler.name} sets the replicas: ${autoscaler.min ?? "?"}–${autoscaler.max ?? "?"}, now ${autoscaler.current ?? "?"}. A manual scale pauses it first.`}
              </span>
              {autoscaler.paused && !readOnly && (
                <Button size="sm" className="ml-auto" onClick={() => setPending({ kind: "resume" })}>
                  Resume autoscaling
                </Button>
              )}
            </div>
          </Notice>
        )}

        {replicas !== null && (
          <>
            <div className="flex items-end gap-3">
              <TextField className="w-28" label="Replicas" type="number" min={0} value={replicas} onChange={setReplicas} />
              <Button loading={busy} onClick={applyReplicas}>
                {scaleMeansPause ? "Pause autoscaling and hold" : "Scale"}
              </Button>
              <Button variant="secondary" onClick={() => setReplicas(null)}>
                Cancel
              </Button>
            </div>
            <FateNotice guarded={guarded} change={scaleMeansPause ? holdChange : "scale"} />
          </>
        )}

        <InstancesTable
          instances={workload.instances}
          usage={usage}
          isCluster={isCluster}
          readOnly={readOnly}
          onLogs={setLogs}
          onShell={(instance) => setShell({ instance, container: isCluster ? instance.containers[0]?.name : undefined, sessionId: crypto.randomUUID() })}
          onDelete={(instance) => setPending({ kind: "delete-pod", instance })}
        />

        <div>
          <p className="text-xs text-muted mb-1">Images</p>
          {workload.images.map((image) => (
            <p key={image} className="font-mono text-xs text-ink break-all">
              {image}
            </p>
          ))}
        </div>

        {events.length > 0 && (
          <div>
            <p className="text-xs text-muted mb-1">Events</p>
            {events.slice(0, 15).map((event, index) => (
              <p key={index} className="text-xs text-ink">
                <span className={event.kind === "Warning" ? "text-warnink" : ""}>
                  {formatAge(event.at)} · {event.reason}
                </span>{" "}
                {event.object_name}: {event.message}
              </p>
            ))}
          </div>
        )}
      </div>

      {pending && (
        <ConfirmModal
          open
          {...confirmText(pending, workload)}
          onConfirm={confirm}
          onCancel={() => setPending(null)}
        >
          {asked && <FateNotice guarded={guarded} change={asked} />}
        </ConfirmModal>
      )}

      {logs && (
        <Modal title={`Logs · ${logs.name}`} onClose={() => setLogs(null)} wide>
          <LogViewer
            scope={scope}
            instance={logs.name}
            namespace={logs.namespace || undefined}
            containers={logs.containers.map((c) => c.name)}
          />
        </Modal>
      )}

      {allLogs && (
        <Modal title={`Logs · ${workload.name}`} onClose={() => setAllLogs(false)} wide>
          <WorkloadLogs scope={scope} name={workload.name} instances={workload.instances} />
        </Modal>
      )}

      {versions && (
        <Modal title={`Versions · ${workload.name}`} onClose={() => setVersions(false)} wide>
          <WorkloadVersions clusterId={scope.id} workload={workload} guarded={guarded} readOnly={readOnly} />
        </Modal>
      )}

      {yaml && (
        <Modal title={`YAML · ${workload.name}`} onClose={() => setYaml(false)} wide>
          <WorkloadYaml clusterId={scope.id} workloadId={workload.id} guarded={guarded} readOnly={readOnly} />
        </Modal>
      )}

      {shell && <ShellModal scope={scope} shell={shell} onChange={setShell} onClose={() => setShell(null)} />}
    </Modal>
  );
}
