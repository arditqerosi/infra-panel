import { useEffect, useMemo, useState } from "react";
import { api } from "@/api";
import { Button, Card, Pagination, Spinner } from "@/components";
import { Chart } from "@/components/infra/Chart";
import { SearchInput } from "@/components/SearchInput";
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

function PanelChart({ clusterId, panel, minutes, reload }: { clusterId: string; panel: ProfilePanel; minutes: number; reload: number }) {
  const [series, setSeries] = useState<Series[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setSeries(null);
    setError(null);
    api
      .prometheusRange(clusterId, panel.query, minutes)
      .then((result) => !cancelled && setSeries(result))
      .catch((e) => !cancelled && setError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [clusterId, panel.query, minutes, reload]);

  return (
    <Card className="p-4 hover:!transform-none">
      <p className="font-medium text-gray-800 dark:text-white mb-2" title={panel.query}>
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

  return (
    <div className="flex flex-col gap-6">
      <Card className="p-5 hover:!transform-none">
        <SectionTitle
          right={
            <div className="flex items-center gap-2">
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
          <p className="text-sm text-gray-500 dark:text-gray-400">Waiting for the first measurement…</p>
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
                <tr key={`${instance.namespace}/${instance.name}`} className="border-t border-white/10">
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
        <p className="mt-3 text-xs text-gray-500 dark:text-gray-400">
          From the cluster's metrics API, measured again every 15 seconds (it has no change stream).
        </p>
      </Card>

      <div>
        <SectionTitle
          right={
            hasPrometheus && (
              <div className="flex gap-2">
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
          <span className="text-white">History</span>
        </SectionTitle>
        {profileError ? (
          <Notice kind="warning">History needs the stack's profile: {profileError}</Notice>
        ) : !hasPrometheus ? (
          <Notice>The profile names no Prometheus (monitoring.prometheus), so there is no history to show.</Notice>
        ) : (
          <div className="grid gap-4 lg:grid-cols-2">
            {panels.map((panel) => (
              <PanelChart key={panel.title} clusterId={cluster.id} panel={panel} minutes={minutes} reload={reload} />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
