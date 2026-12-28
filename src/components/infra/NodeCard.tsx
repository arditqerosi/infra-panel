import { useState } from "react";
import { useService } from "@/di";
import { NodeService } from "@/services/node.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { ConfirmModal } from "@/components/ConfirmModal";
import { DrainModal } from "@/components/infra/DrainModal";
import { Notice, UsageBar } from "@/components/infra/bits";
import { formatBytes, formatCpu, percent } from "@/lib/format";
import type { NodeInfo, NodeUsage } from "@/types";

/** Set when somebody said that the server is off. */
const GIVEN_UP = "node.kubernetes.io/out-of-service";

interface Props {
  clusterId: string;
  node: NodeInfo;
  usage?: NodeUsage;
  canWrite: boolean;
  /** Only for a cluster this app made: takes the server out of it. */
  onRemove?: () => void;
  /** It does not answer: what to do then. */
  onGone: () => void;
}

export function NodeCard({ clusterId, node, usage, canWrite, onRemove, onGone }: Props) {
  const nodeService = useService(NodeService);
  const [ask, setAsk] = useState(false);
  const [draining, setDraining] = useState(false);
  const [busy, setBusy] = useState(false);
  const [updates, setUpdates] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const isBack = node.ready && node.taints.some((taint) => taint.startsWith(GIVEN_UP));
  const cpu = usage?.cpu_capacity_m ?? node.cpu_capacity_m;
  const memory = usage?.mem_capacity ?? node.mem_capacity;

  function run(work: Promise<void>) {
    setBusy(true);
    setError(null);
    work.catch((e) => setError(String(e))).finally(() => setBusy(false));
  }

  return (
    <Card flat>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 mb-4">
        <span className={`w-2.5 h-2.5 rounded-full ${node.ready ? "bg-fine" : "bg-bad"}`} />
        <h3 className="font-semibold text-ink">{node.name}</h3>
        <span className="text-xs text-muted">
          {node.roles.join(", ") || "worker"} · {node.version} · {node.pods} pods
          {node.schedulable ? "" : " · closed for new pods"}
          {node.pressure.length > 0 && <span className="font-medium text-badink"> · short of {node.pressure.join(" and ")}</span>}
        </span>
      </div>
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
        <UsageBar value={percent(usage?.cpu_m, cpu)} label={`CPU ${formatCpu(usage?.cpu_m)} of ${formatCpu(cpu)} cores`} />
        <UsageBar value={percent(usage?.mem_bytes, memory)} label={`Memory ${formatBytes(usage?.mem_bytes)} of ${formatBytes(memory)}`} />
        <UsageBar
          value={percent(usage?.disk_used, usage?.disk_capacity)}
          label={`Disk ${formatBytes(usage?.disk_used)} of ${formatBytes(usage?.disk_capacity)}`}
        />
        <UsageBar value={percent(node.cpu_requested_m, cpu)} label={`Reserved ${formatCpu(node.cpu_requested_m)} cores`} />
        <UsageBar value={percent(node.mem_requested, memory)} label={`Reserved ${formatBytes(node.mem_requested)}`} />
      </div>
      <p className="mt-3 text-xs text-muted">{node.system}</p>
      {node.taints.length > 0 && <p className="mt-1 text-xs text-muted">Only for pods that tolerate: {node.taints.join(", ")}</p>}
      {updates && <p className="mt-2 text-sm text-ink">{updates}</p>}
      {error && (
        <div className="mt-3">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
      {isBack && (
        <div className="mt-3">
          <Notice kind="warning">It was given up while it was away, and is back. Until you allow it, no app starts here.</Notice>
        </div>
      )}
      <div className="mt-4 flex flex-wrap gap-2">
        {canWrite && !node.ready && (
          <Button size="sm" variant="danger" disabled={busy} onClick={onGone}>
            This server is gone
          </Button>
        )}
        {canWrite && isBack && (
          <Button size="sm" disabled={busy} onClick={() => run(nodeService.takeBackGone(clusterId, node.name))}>
            Let it take apps again
          </Button>
        )}
        {canWrite && (
          <>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => (node.schedulable ? setAsk(true) : run(nodeService.cordonNode(clusterId, node.name, false)))}
            >
              {node.schedulable ? "Close for new pods" : "Open again"}
            </Button>
            <Button size="sm" variant="secondary" disabled={busy} onClick={() => setDraining(true)}>
              Empty
            </Button>
          </>
        )}
        <Button
          size="sm"
          variant="secondary"
          disabled={busy}
          onClick={() =>
            run(
              nodeService.nodeUpdates(clusterId, node.name).then((found) =>
                setUpdates(found ? `${found.server}: ${found.detail}` : "None of the saved servers has the address of this node, so its updates are not known."),
              ),
            )
          }
        >
          System updates
        </Button>
        {canWrite && node.ready && onRemove && (
          <Button size="sm" variant="danger" disabled={busy} onClick={onRemove}>
            Remove
          </Button>
        )}
      </div>
      <ConfirmModal
        open={ask}
        title={`Close ${node.name} for new pods?`}
        message="What runs there goes on. Pods that start from now on need another node; without one they wait."
        confirmText="Close"
        onConfirm={() => {
          setAsk(false);
          run(nodeService.cordonNode(clusterId, node.name, true));
        }}
        onCancel={() => setAsk(false)}
      />
      {draining && <DrainModal clusterId={clusterId} node={node.name} onClose={() => setDraining(false)} />}
    </Card>
  );
}
