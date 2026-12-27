import { Card, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { SectionTitle, StatusBadge } from "@/components/infra/bits";
import { NodeCard } from "@/components/infra/NodeCard";
import { WorkloadShapes } from "@/components/infra/WorkloadShapes";
import { formatAge } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";

export function OverviewTab() {
  const { cluster, live } = useCluster();
  const snapshot = live.snapshot!;
  const metrics = live.metrics;

  const counts: Record<string, number> = {};
  for (const workload of snapshot.workloads) counts[workload.status] = (counts[workload.status] ?? 0) + 1;
  const problems = snapshot.workloads.filter((w) => ["degraded", "failed", "progressing"].includes(w.status));
  const warnings = snapshot.events.filter((e) => e.kind === "Warning");
  const warningPages = usePaged(warnings, 12);

  return (
    <div className="flex flex-col gap-10">
      <Card flat>
        <SectionTitle>Workloads</SectionTitle>
        <WorkloadShapes workloads={snapshot.workloads} />
        <div className="mt-5 flex flex-wrap gap-6">
          {Object.entries(counts).map(([status, count]) => (
            <div key={status} className="flex items-center gap-2">
              <span className="text-2xl font-bold text-ink">{count}</span>
              <StatusBadge status={status} />
            </div>
          ))}
        </div>
        {problems.length > 0 && (
          <div className="mt-4 flex flex-col gap-1">
            {problems.map((workload) => (
              <p key={workload.id} className="text-sm text-ink">
                <StatusBadge status={workload.status} /> <span className="font-medium">{workload.namespace}/{workload.name}</span>{" "}
                {workload.ready}/{workload.desired} ready{workload.status_detail ? ` · ${workload.status_detail}` : ""}
              </p>
            ))}
          </div>
        )}
      </Card>

      <div>
        <SectionTitle>Nodes</SectionTitle>
        <div className="grid gap-x-10 gap-y-8 xl:grid-cols-2">
          {snapshot.nodes.map((node) => (
            <NodeCard
              key={node.name}
              clusterId={cluster.id}
              node={node}
              usage={metrics?.nodes.find((n) => n.name === node.name)}
              canWrite={!cluster.read_only}
            />
          ))}
        </div>
        {metrics?.error && <p className="mt-4 text-sm text-warnink">Metrics: {metrics.error}</p>}
      </div>

      <Card flat>
        <SectionTitle
          right={
            warnings.length > 0 && (
              <SearchInput className="w-56" placeholder="Search warnings" value={warningPages.search} onChange={warningPages.setSearch} />
            )
          }
        >
          Recent warnings
        </SectionTitle>
        {warnings.length === 0 ? (
          <p className="text-sm text-muted">None.</p>
        ) : (
          warningPages.shown.map((event, index) => (
            <p key={index} className="text-sm text-ink mb-1">
              <span className="text-warnink">
                {formatAge(event.at)} · {event.reason}
                {event.count > 1 ? ` ×${event.count}` : ""}
              </span>{" "}
              {event.namespace}/{event.object_name}: {event.message}
            </p>
          ))
        )}
        <Pagination {...warningPages.pager} />
      </Card>
    </div>
  );
}
