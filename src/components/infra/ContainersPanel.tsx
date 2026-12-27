import { useEffect, useState } from "react";
import { useService } from "@/di";
import { WorkloadService } from "@/services/workload.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";
import { ImagesPanel } from "@/components/ImagesPanel";
import { WorkloadsPanel } from "@/components/infra/WorkloadsPanel";
import { Notice, UsageBar } from "@/components/infra/bits";
import { formatBytes, percent } from "@/lib/format";
import type { MetricsSnapshot, Scope, Snapshot } from "@/types";

/**
 * The containers of a Compose server and what they use. Docker has no change stream over SSH,
 * so this is loaded when opened and again on "Reload" (no timer).
 */
export function ContainersPanel({ serverId }: { serverId: string }) {
  const workloadService = useService(WorkloadService);
  const scope: Scope = { kind: "server", id: serverId };
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [metrics, setMetrics] = useState<MetricsSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function load() {
    setLoading(true);
    setError(null);
    try {
      setSnapshot(await workloadService.workloads(scope));
      setMetrics(await workloadService.metrics(scope));
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    load();
  }, [serverId]);

  const host = metrics?.nodes[0];

  return (
    <div>
      <div className="flex items-center justify-between mb-4">
        <h3 className="text-lg font-semibold text-ink">Containers</h3>
        <Button size="sm" variant="secondary" loading={loading} onClick={load}>
          Reload
        </Button>
      </div>
      {error && <Notice kind="error">{error}</Notice>}
      {!snapshot && !error && (
        <Card className="p-8 text-center">
          <Spinner />
        </Card>
      )}
      {host && (
        <Card className="p-5 mb-4">
          <div className="grid gap-4 sm:grid-cols-3">
            <UsageBar
              value={host.load != null && host.cpu_capacity_m ? Math.min(100, (host.load * 100000) / host.cpu_capacity_m) : null}
              label={`Load ${host.load?.toFixed(2) ?? "–"} on ${host.cpu_capacity_m ? host.cpu_capacity_m / 1000 : "?"} cores`}
            />
            <UsageBar
              value={percent(host.mem_bytes, host.mem_capacity)}
              label={`Memory ${formatBytes(host.mem_bytes)} of ${formatBytes(host.mem_capacity)}`}
            />
            <UsageBar
              value={percent(host.disk_used, host.disk_capacity)}
              label={`Disk ${formatBytes(host.disk_used)} of ${formatBytes(host.disk_capacity)}`}
            />
          </div>
        </Card>
      )}
      {snapshot &&
        (snapshot.workloads.length === 0 ? (
          <Card className="p-8 text-center">
            <p className="text-muted">No containers on this server.</p>
          </Card>
        ) : (
          <WorkloadsPanel scope={scope} snapshot={snapshot} metrics={metrics} readOnly={false} onChanged={load} />
        ))}
      <ImagesPanel serverId={serverId} />
    </div>
  );
}
