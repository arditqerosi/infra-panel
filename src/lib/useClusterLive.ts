import { useEffect, useState } from "react";
import { IBackend, useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { rememberWorkloads } from "@/lib/knownWorkloads";
import type { MetricsSnapshot, Snapshot } from "@/types";

export interface ClusterLive {
  snapshot: Snapshot | null;
  metrics: MetricsSnapshot | null;
  error: string | null;
  reconnect: () => void;
}

/**
 * The cluster's state, kept current by the backend's watch streams: it sends a whole new
 * snapshot when something changes, so nothing here asks on a timer.
 */
export function useClusterLive(clusterId: string): ClusterLive {
  const backend = useService(IBackend);
  const clusterService = useService(ClusterService);
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [metrics, setMetrics] = useState<MetricsSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setSnapshot(null);
    setMetrics(null);
    setError(null);

    const listeners = Promise.all([
      backend.listen<Snapshot>(`workloads:${clusterId}`, (event) => !cancelled && setSnapshot(event.payload)),
      backend.listen<MetricsSnapshot>(`metrics:${clusterId}`, (event) => !cancelled && setMetrics(event.payload)),
    ]);
    listeners
      .then(() => clusterService.watchCluster(clusterId))
      .then(async (first) => {
        if (cancelled) return;
        setSnapshot(first);
        const current = await clusterService.clusterMetrics(clusterId);
        if (!cancelled && current) setMetrics(current);
      })
      .catch((e) => !cancelled && setError(String(e)));

    return () => {
      cancelled = true;
      listeners.then((stops) => stops.forEach((stop) => stop()));
    };
  }, [clusterId, attempt]);

  useEffect(() => {
    if (snapshot) rememberWorkloads(clusterId, snapshot);
  }, [clusterId, snapshot]);

  return { snapshot, metrics, error, reconnect: () => setAttempt((n) => n + 1) };
}
