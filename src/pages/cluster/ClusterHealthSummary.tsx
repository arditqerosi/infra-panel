import { Notice, StatusBadge } from "@/components/infra/bits";
import { WorkloadShapes } from "@/components/infra/WorkloadShapes";
import { formatAge } from "@/lib/format";
import type { ClusterHealth } from "@/types";

const SHOWN = 3;

function List({ title, items }: { title: string; items: string[] }) {
  if (items.length === 0) return null;
  return (
    <Notice kind="warning">
      {title}
      {items.slice(0, SHOWN).map((item, index) => (
        <span key={index} className="block truncate" title={item}>
          {item}
        </span>
      ))}
      {items.length > SHOWN && <span className="block">and {items.length - SHOWN} more</span>}
    </Notice>
  );
}

export function isDegraded(health: ClusterHealth): boolean {
  return health.problems.length > 0 || (health.alerts ?? []).length > 0 || health.nodes_ready < health.nodes;
}

export function ClusterHealthSummary({ health }: { health: ClusterHealth }) {
  const alerts = health.alerts ?? [];
  return (
    <div className="flex flex-col gap-3 text-sm text-muted">
      <WorkloadShapes workloads={health.shapes} />
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
        <StatusBadge status={isDegraded(health) ? "degraded" : "healthy"} />
        <span className={health.nodes_ready < health.nodes ? "font-medium text-badink" : ""}>
          {health.nodes_ready}/{health.nodes} nodes
        </span>
        <span>{health.workloads} workloads</span>
        {health.alerts && <span className={alerts.length > 0 ? "font-medium text-warnink" : ""}>{alerts.length} alerts</span>}
        {health.alerts_error && <span title={health.alerts_error}>alerts unknown</span>}
      </div>
      <List title="Problems" items={health.problems} />
      <List title="Alerts" items={alerts} />
      {health.last_run && (
        <span className="flex items-center gap-2">
          <StatusBadge status={health.last_run.status} detail={health.last_run.error} />
          {health.last_run.kind} {health.last_run.version.slice(0, 12)} · {formatAge(health.last_run.started_at)} ago
        </span>
      )}
    </div>
  );
}
