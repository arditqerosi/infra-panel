import { useEffect, useMemo, useState } from "react";
import { useService } from "@/di";
import { MonitoringService } from "@/services/monitoring.service";
import { Button, Card, Pagination, Spinner } from "@/components";
import { Chart } from "@/components/infra/Chart";
import { SearchInput } from "@/components/SearchInput";
import { ClusterHistory } from "@/components/ClusterHistory";
import { UsageLimits } from "@/components/UsageLimits";
import { Notice, SectionTitle, UsageBar, td, th } from "@/components/infra/bits";
import { formatBytes, formatCpu, percent } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { ProfilePanel, Series } from "@/types";

const RANGES = [
  [60, "1 h"],
  [360, "6 h"],
  [1440, "24 h"],
  [10080, "7 d"],
] as const;

interface Reserved {
  id: string;
  name: string;
  cpu: number;
  memory: number;
  cpuAsked: number;
  memoryAsked: number;
}

function PanelChart({ clusterId, panel, minutes, reload }: { clusterId: string; panel: ProfilePanel; minutes: number; reload: number }) {
  const monitoringService = useService(MonitoringService);
  const [series, setSeries] = useState<Series[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setSeries(null);
    setError(null);
    monitoringService
      .prometheusRange(clusterId, panel.query, minutes)
      .then((result) => !cancelled && setSeries(result))
      .catch((e) => !cancelled && setError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [clusterId, panel.query, minutes, reload]);

  return (
    <Card className="p-4">
      <p className="font-medium text-ink mb-2" title={panel.query}>
        {panel.title}
      </p>
      {error ? <Notice kind="error">{error}</Notice> : series ? <Chart series={series} unit={panel.unit} legend={panel.legend} /> : <div className="py-10 text-center"><Spinner /></div>}
    </Card>
  );
}

export function MetricsTab() {
  const { cluster, live, profile, profileError } = useCluster();
  const [minutes, setMinutes] = useState<number>(60);
  const [reload, setReload] = useState(0);
  const [sort, setSort] = useState<"cpu" | "mem">("cpu");
  const metrics = live.metrics;
  const panels = profile?.profile.monitoring?.panels ?? [];
  const hasPrometheus = !!profile?.profile.monitoring?.prometheus;

  const top = useMemo(
    () =>
      [...(metrics?.instances ?? [])]
        .sort((a, b) => (sort === "cpu" ? b.cpu_m - a.cpu_m : b.mem_bytes - a.mem_bytes)),
    [metrics, sort],
  );
  const pages = usePaged(top, 15);
  const reserved = useMemo(() => {
    const all = new Map<string, Reserved>();
    for (const pod of metrics?.instances ?? []) {
      const id = pod.workload_id ?? `Pod/${pod.namespace}/${pod.name}`;
      const sum = all.get(id) ?? { id, name: id.split("/").slice(1).join("/"), cpu: 0, memory: 0, cpuAsked: 0, memoryAsked: 0 };
      sum.cpu += pod.cpu_m;
      sum.memory += pod.mem_bytes;
      sum.cpuAsked += pod.cpu_request_m ?? 0;
      sum.memoryAsked += pod.mem_request ?? 0;
      all.set(id, sum);
    }
    return [...all.values()].sort((a, b) => b.memoryAsked - a.memoryAsked || b.memory - a.memory);
  }, [metrics]);
  const reservedPages = usePaged(reserved, 10);

  return (
    <div className="flex flex-col gap-10">
      <Card flat className="-m-1 overflow-x-auto p-1">
        <SectionTitle
          right={
            <div className="flex flex-wrap items-center gap-2">
              <SearchInput className="w-56" placeholder="Search pods" value={pages.search} onChange={pages.setSearch} />
              <Button size="sm" variant="secondary" active={sort === "cpu"} onClick={() => setSort("cpu")}>
                By CPU
              </Button>
              <Button size="sm" variant="secondary" active={sort === "mem"} onClick={() => setSort("mem")}>
                By memory
              </Button>
            </div>
          }
        >
          Now
        </SectionTitle>
        {!metrics ? (
          <p className="text-sm text-muted">Waiting for the first measurement…</p>
        ) : metrics.error ? (
          <Notice kind="warning">{metrics.error}</Notice>
        ) : (
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Pod</th>
                <th className={th}>Namespace</th>
                <th className={`${th} w-1/4`}>CPU (of limit)</th>
                <th className={`${th} w-1/4`}>Memory (of limit)</th>
              </tr>
            </thead>
            <tbody>
              {pages.shown.map((instance) => (
                <tr key={`${instance.namespace}/${instance.name}`} className="border-t border-line">
                  <td className={`${td} font-mono text-xs`}>{instance.name}</td>
                  <td className={td}>{instance.namespace}</td>
                  <td className={td}>
                    <UsageBar
                      value={percent(instance.cpu_m, instance.cpu_limit_m)}
                      label={`${formatCpu(instance.cpu_m)}${instance.cpu_limit_m ? ` of ${formatCpu(instance.cpu_limit_m)}` : " (no limit)"}`}
                    />
                  </td>
                  <td className={td}>
                    <UsageBar
                      value={percent(instance.mem_bytes, instance.mem_limit)}
                      label={`${formatBytes(instance.mem_bytes)}${instance.mem_limit ? ` of ${formatBytes(instance.mem_limit)}` : " (no limit)"}`}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <Pagination {...pages.pager} />
        <p className="mt-3 text-xs text-muted">
          From the cluster's metrics API, measured again every 15 seconds (it has no change stream).
        </p>
      </Card>

      {reserved.length > 0 && (
        <Card flat className="-m-1 overflow-x-auto p-1">
          <SectionTitle
            right={<SearchInput className="w-56" placeholder="Search workloads" value={reservedPages.search} onChange={reservedPages.setSearch} />}
          >
            Reserved and used
          </SectionTitle>
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Workload</th>
                <th className={`${th} w-1/4`}>CPU (of reserved)</th>
                <th className={`${th} w-1/4`}>Memory (of reserved)</th>
              </tr>
            </thead>
            <tbody>
              {reservedPages.shown.map((row) => (
                <tr key={row.id} className="border-t border-line">
                  <td className={td}>{row.name}</td>
                  <td className={td}>
                    <UsageBar value={percent(row.cpu, row.cpuAsked)} label={`${formatCpu(row.cpu)}${row.cpuAsked ? ` of ${formatCpu(row.cpuAsked)}` : " (none reserved)"}`} />
                  </td>
                  <td className={td}>
                    <UsageBar
                      value={percent(row.memory, row.memoryAsked)}
                      label={`${formatBytes(row.memory)}${row.memoryAsked ? ` of ${formatBytes(row.memoryAsked)}` : " (none reserved)"}`}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pagination {...reservedPages.pager} />
          <p className="mt-3 text-xs text-muted">
            A node is full when everything on it is reserved, even if little is used. Far below what is reserved: lower the request. Without one, the pod is among the first to go when memory is short.
          </p>
        </Card>
      )}

      <div>
        <SectionTitle
          right={
            hasPrometheus && (
              <div className="flex flex-wrap gap-2">
                {RANGES.map(([value, name]) => (
                  <Button key={value} size="sm" variant="secondary" active={minutes === value} onClick={() => setMinutes(value)}>
                    {name}
                  </Button>
                ))}
                <Button size="sm" variant="secondary" onClick={() => setReload((n) => n + 1)}>
                  Reload
                </Button>
              </div>
            )
          }
        >
          History
        </SectionTitle>
        {profileError ? (
          <Notice kind="warning">History needs the stack's profile: {profileError}</Notice>
        ) : !hasPrometheus ? (
          <Notice>The profile names no Prometheus (monitoring.prometheus), so only what this app measured itself is shown, below.</Notice>
        ) : (
          <div className="grid gap-4 lg:grid-cols-2">
            {panels.map((panel) => (
              <PanelChart key={panel.title} clusterId={cluster.id} panel={panel} minutes={minutes} reload={reload} />
            ))}
          </div>
        )}
      </div>
      <ClusterHistory clusterId={cluster.id} watched={cluster.monitored} />
      <UsageLimits owner="cluster" id={cluster.id} />
    </div>
  );
}
