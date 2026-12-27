import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";
import { Chart } from "@/components/infra/Chart";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { fullIn } from "@/lib/format";
import type { ClusterHistory as History } from "@/types";

const RANGES = [
  [360, "6 h"],
  [1440, "24 h"],
  [10080, "7 d"],
] as const;

const CHARTS = [
  ["workload_cpu", "CPU of the workloads, in cores", "cores"],
  ["workload_memory", "Memory of the workloads", "bytes"],
  ["node_cpu", "CPU of the nodes", "percent"],
  ["node_memory", "Memory of the nodes", "percent"],
  ["node_disk", "Disk of the nodes", "percent"],
] as const;

/** Use over time as this app measured it, for a cluster without Prometheus too. */
export function ClusterHistory({ clusterId, watched }: { clusterId: string; watched: boolean }) {
  const clusterService = useService(ClusterService);
  const [minutes, setMinutes] = useState<number>(1440);
  const [history, setHistory] = useState<History | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    const load = () =>
      clusterService
        .clusterHistory(clusterId, minutes)
        .then((result) => !cancelled && setHistory(result))
        .catch((e) => !cancelled && setError(String(e)));
    load();
    const timer = setInterval(load, 5 * 60_000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [clusterId, minutes]);

  return (
    <section>
      <SectionTitle
        right={
          <div className="flex flex-wrap gap-2">
            {RANGES.map(([value, name]) => (
              <Button key={value} size="sm" variant="secondary" active={minutes === value} onClick={() => setMinutes(value)}>
                {name}
              </Button>
            ))}
          </div>
        }
      >
        Measured by this app
      </SectionTitle>
      {!watched && (
        <div className="mb-3">
          <Notice kind="warning">This cluster is not watched, so nothing new is measured. Turn on Watch above.</Notice>
        </div>
      )}
      {error && <Notice kind="error">{error}</Notice>}
      {!history && !error && <Spinner />}
      {history &&
        Object.entries(history.disk_full).map(([node, days]) => (
          <div key={node} className="mb-3">
            <Notice kind={days < 14 ? "warning" : "info"}>
              The disk of {node} is {fullIn(days)}
              {" if it goes on growing as in the last week."}
            </Notice>
          </div>
        ))}
      {history && (
        <div className="grid gap-4 lg:grid-cols-2">
          {CHARTS.map(([key, title, unit]) => (
            <Card key={key} className="min-w-0 p-4">
              <h4 className="mb-2 text-sm font-semibold text-ink">{title}</h4>
              <Chart series={history[key]} unit={unit} legend="name" />
            </Card>
          ))}
        </div>
      )}
      <p className="mt-3 text-xs text-muted">Measured every 5 minutes while the app runs, kept for 7 days. A gap means that it was not measured.</p>
    </section>
  );
}
