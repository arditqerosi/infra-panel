import { useState } from "react";
import { useService } from "@/di";
import { SessionService } from "@/services/session.service";
import { WorkloadService } from "@/services/workload.service";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { InteractiveTerminal } from "@/components/InteractiveTerminal";
import { TextField } from "@/components/TextField";
import { LogViewer } from "@/components/infra/LogViewer";
import { WorkloadLogs } from "@/components/infra/WorkloadLogs";
import { WorkloadVersions } from "@/components/infra/WorkloadVersions";
import { WorkloadYaml } from "@/components/infra/WorkloadYaml";
import { Modal } from "@/components/infra/Modal";
import { Notice, StatusBadge, td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, formatCpu } from "@/lib/format";
import type { EventInfo, Instance, InstanceUsage, Scope, Workload } from "@/types";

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

type Pending =
  | { kind: "restart" }
  | { kind: "rerun" }
  | { kind: "suspend" }
  | { kind: "delete-pod"; instance: Instance }
  | { kind: "resume" };

export function WorkloadDetail({ scope, workload, usage, events, readOnly, onClose, onChanged }: Props) {
  const sessionService = useService(SessionService);
  const workloadService = useService(WorkloadService);
  const [pending, setPending] = useState<Pending | null>(null);
  const [replicas, setReplicas] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [logs, setLogs] = useState<Instance | null>(null);
  const [shell, setShell] = useState<{ instance: Instance; container?: string; sessionId: string } | null>(null);
  const [allLogs, setAllLogs] = useState(false);
  const [yaml, setYaml] = useState(false);
  const [versions, setVersions] = useState(false);
  const suspended = workload.status === "suspended";

  const isCluster = scope.kind === "cluster";
  const autoscaler = workload.autoscaler;
  // An autoscaler that is running would undo a manual scale within seconds.
  const scaleMeansPause = !!autoscaler && !autoscaler.paused;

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

  const confirmText: Record<Pending["kind"], { title: string; message: string; danger: boolean }> = {
    restart: {
      title: `Restart ${workload.name}?`,
      message:
        workload.kind === "Deployment" || workload.kind === "StatefulSet" || workload.kind === "DaemonSet"
          ? "Its pods are replaced one after another (a rolling restart)."
          : "The container is stopped and started again.",
      danger: false,
    },
    rerun: {
      title: `Run ${workload.name} now?`,
      message:
        workload.kind === "CronJob"
          ? "A Job is created from the schedule's template and runs once, now."
          : "The finished Job is deleted and created again with the same spec.",
      danger: false,
    },
    suspend: {
      title: suspended ? `Resume ${workload.name}?` : `Pause ${workload.name}?`,
      message: suspended
        ? "It runs again at the next time of its schedule."
        : "It starts nothing until it is resumed. A Job that runs now goes on. The next deploy can resume it.",
      danger: false,
    },
    resume: {
      title: "Resume autoscaling?",
      message: `${autoscaler?.kind ?? "The autoscaler"} sets the number of replicas again.`,
      danger: false,
    },
    "delete-pod": {
      title: "Delete this pod?",
      message: `${pending?.kind === "delete-pod" ? pending.instance.name : ""} is stopped. Its controller starts a new one.`,
      danger: true,
    },
  };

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
          <div className="flex flex-wrap gap-2 sm:ml-auto">
            <Button size="sm" variant="secondary" disabled={workload.instances.length === 0} onClick={() => setAllLogs(true)}>
              All logs
            </Button>
            {isCluster && (
              <Button size="sm" variant="secondary" onClick={() => setYaml(true)}>
                YAML
              </Button>
            )}
            {isCluster && workload.kind === "Deployment" && (
              <Button size="sm" variant="secondary" onClick={() => setVersions(true)}>
                Versions
              </Button>
            )}
            {!readOnly && (
              <>
                {isCluster && workload.kind === "CronJob" && (
                  <Button size="sm" variant="secondary" onClick={() => setPending({ kind: "suspend" })}>
                    {suspended ? "Resume" : "Pause"}
                  </Button>
                )}
                {workload.restartable && (
                  <Button size="sm" variant="secondary" onClick={() => setPending({ kind: "restart" })}>
                    Restart
                  </Button>
                )}
                {workload.scalable && (
                  <Button size="sm" variant="secondary" onClick={() => setReplicas(String(workload.desired))}>
                    Scale
                  </Button>
                )}
                {isCluster && (workload.kind === "Job" || workload.kind === "CronJob") && (
                  <Button size="sm" variant="secondary" onClick={() => setPending({ kind: "rerun" })}>
                    {workload.kind === "CronJob" ? "Run now" : "Run again"}
                  </Button>
                )}
              </>
            )}
          </div>
        </div>

        {workload.status_detail && <Notice kind="warning">{workload.status_detail}</Notice>}
        {error && <Notice kind="error">{error}</Notice>}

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
          <div className="flex items-end gap-3">
            <TextField className="w-28" label="Replicas" type="number" min={0} value={replicas} onChange={setReplicas} />
            <Button loading={busy} onClick={applyReplicas}>
              {scaleMeansPause ? "Pause autoscaling and hold" : "Scale"}
            </Button>
            <Button variant="secondary" onClick={() => setReplicas(null)}>
              Cancel
            </Button>
          </div>
        )}

        <div className="overflow-x-auto">
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>{isCluster ? "Pod" : "Container"}</th>
                <th className={th}>Status</th>
                <th className={th}>Restarts</th>
                <th className={th}>CPU</th>
                <th className={th}>Memory</th>
                <th className={th}>Node</th>
                <th className={th}>Age</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {workload.instances.map((instance) => {
                const used = usage.get(`${instance.namespace}/${instance.name}`);
                return (
                  <tr key={instance.id} className="border-t border-line">
                    <td className={`${td} font-mono text-xs`}>{instance.name}</td>
                    <td className={td}>
                      <span className={instance.ready ? "" : "text-warnink"}>{instance.status}</span>
                    </td>
                    <td className={td}>{instance.restarts}</td>
                    <td className={td}>
                      {used ? `${formatCpu(used.cpu_m)}${used.cpu_limit_m ? ` / ${formatCpu(used.cpu_limit_m)}` : ""}` : "–"}
                    </td>
                    <td className={td}>
                      {used ? `${formatBytes(used.mem_bytes)}${used.mem_limit ? ` / ${formatBytes(used.mem_limit)}` : ""}` : "–"}
                    </td>
                    <td className={td}>{instance.node ?? "–"}</td>
                    <td className={td}>{formatAge(instance.started_at)}</td>
                    <td className={`${td} whitespace-nowrap text-right`}>
                      <Button size="sm" variant="secondary" onClick={() => setLogs(instance)}>
                        Logs
                      </Button>{" "}
                      {!readOnly && (
                        <>
                          <Button
                            size="sm"
                            variant="secondary"
                            disabled={!instance.ready}
                            onClick={() => setShell({ instance, container: isCluster ? instance.containers[0]?.name : undefined, sessionId: crypto.randomUUID() })}
                          >
                            Shell
                          </Button>{" "}
                          {isCluster && (
                            <Button size="sm" variant="danger" onClick={() => setPending({ kind: "delete-pod", instance })}>
                              Delete
                            </Button>
                          )}
                        </>
                      )}
                    </td>
                  </tr>
                );
              })}
              {workload.instances.length === 0 && (
                <tr>
                  <td className={td} colSpan={8}>
                    Nothing is running.
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>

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
          title={confirmText[pending.kind].title}
          message={confirmText[pending.kind].message}
          danger={confirmText[pending.kind].danger}
          onConfirm={confirm}
          onCancel={() => setPending(null)}
        />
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
          <WorkloadVersions clusterId={scope.id} workload={workload} readOnly={readOnly} />
        </Modal>
      )}

      {yaml && (
        <Modal title={`YAML · ${workload.name}`} onClose={() => setYaml(false)} wide>
          <WorkloadYaml clusterId={scope.id} workloadId={workload.id} readOnly={readOnly} />
        </Modal>
      )}

      {shell && (
        <Modal title={`Shell · ${shell.instance.name}`} onClose={() => setShell(null)} wide>
          {isCluster && shell.instance.containers.length > 1 && (
            <div className="flex flex-wrap gap-2 mb-3">
              {shell.instance.containers.map(({ name }) => (
                <Button
                  key={name}
                  size="sm"
                  variant="secondary"
                  active={name === shell.container}
                  onClick={() => setShell({ instance: shell.instance, container: name, sessionId: crypto.randomUUID() })}
                >
                  {name}
                </Button>
              ))}
            </div>
          )}
          <InteractiveTerminal
            key={shell.sessionId}
            sessionId={shell.sessionId}
            shell={{
              label: shell.container ? `${shell.instance.name} / ${shell.container}` : shell.instance.name,
              start: (cols, rows) =>
                sessionService.shellStart(scope, shell.sessionId, {
                  instance: shell.instance.name,
                  namespace: shell.instance.namespace || undefined,
                  container: shell.container,
                  cols,
                  rows,
                }),
            }}
          />
        </Modal>
      )}
    </Modal>
  );
}
