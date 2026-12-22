import { Card, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { SectionTitle, StatusBadge, UsageBar } from "@/components/infra/bits";
import { formatAge, formatBytes, formatCpu, percent } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";

export function OverviewTab() {
  const { live } = useCluster();
  const snapshot = live.snapshot!;
  const metrics = live.metrics;

  const counts: Record<string, number> = {};
  for (const workload of snapshot.workloads) counts[workload.status] = (counts[workload.status] ?? 0) + 1;
  const problems = snapshot.workloads.filter((w) => ["degraded", "failed", "progressing"].includes(w.status));
  const warnings = snapshot.events.filter((e) => e.kind === "Warning");
  const warningPages = usePaged(warnings, 12);

  return (
    <div className="flex flex-col gap-6">
      <div className="grid gap-4 md:grid-cols-2">
        {snapshot.nodes.map((node) => {
          const usage = metrics?.nodes.find((n) => n.name === node.name);
          return (
            <Card key={node.name} className="p-5 hover:!transform-none">
              <div className="flex items-center gap-3 mb-4">
                <span className={`w-2.5 h-2.5 rounded-full ${node.ready ? "bg-green-500" : "bg-red-500"}`} />
                <h3 className="font-semibold text-gray-800 dark:text-white">{node.name}</h3>
                <span className="text-xs text-gray-500 dark:text-gray-400">
                  {node.roles.join(", ") || "worker"} · {node.version} · {node.pods} pods
                  {node.schedulable ? "" : " · cordoned"}
                </span>
              </div>
              <div className="grid grid-cols-3 gap-4">
                <UsageBar
                  value={percent(usage?.cpu_m, usage?.cpu_capacity_m)}
                  label={`CPU ${formatCpu(usage?.cpu_m)} of ${formatCpu(usage?.cpu_capacity_m ?? node.cpu_capacity_m)} cores`}
                />
                <UsageBar
                  value={percent(usage?.mem_bytes, usage?.mem_capacity)}
                  label={`Memory ${formatBytes(usage?.mem_bytes)} of ${formatBytes(usage?.mem_capacity ?? node.mem_capacity)}`}
                />
                <UsageBar
                  value={percent(usage?.disk_used, usage?.disk_capacity)}
                  label={`Disk ${formatBytes(usage?.disk_used)} of ${formatBytes(usage?.disk_capacity)}`}
                />
              </div>
            </Card>
          );
        })}
      </div>
      {metrics?.error && <p className="text-sm text-amber-100">Metrics: {metrics.error}</p>}

      <Card className="p-5 hover:!transform-none">
        <SectionTitle>Workloads</SectionTitle>
        <div className="flex flex-wrap gap-6">
          {Object.entries(counts).map(([status, count]) => (
            <div key={status} className="flex items-center gap-2">
              <span className="text-2xl font-bold text-gray-800 dark:text-white">{count}</span>
              <StatusBadge status={status} />
            </div>
          ))}
        </div>
        {problems.length > 0 && (
          <div className="mt-4 flex flex-col gap-1">
            {problems.map((workload) => (
              <p key={workload.id} className="text-sm text-gray-700 dark:text-gray-200">
                <StatusBadge status={workload.status} /> <span className="font-medium">{workload.namespace}/{workload.name}</span>{" "}
                {workload.ready}/{workload.desired} ready{workload.status_detail ? ` · ${workload.status_detail}` : ""}
              </p>
            ))}
          </div>
        )}
      </Card>

      <Card className="p-5 hover:!transform-none">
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
          <p className="text-sm text-gray-500 dark:text-gray-400">None.</p>
        ) : (
          warningPages.shown.map((event, index) => (
            <p key={index} className="text-sm text-gray-700 dark:text-gray-200 mb-1">
              <span className="text-orange-600 dark:text-orange-300">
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
