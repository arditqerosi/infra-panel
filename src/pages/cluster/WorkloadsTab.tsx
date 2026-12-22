import { WorkloadsPanel } from "@/components/infra/WorkloadsPanel";
import { useCluster } from "@/pages/cluster/ClusterLayout";

export function WorkloadsTab() {
  const { cluster, live } = useCluster();
  return (
    <WorkloadsPanel
      scope={{ kind: "cluster", id: cluster.id }}
      snapshot={live.snapshot!}
      metrics={live.metrics}
      readOnly={cluster.read_only}
    />
  );
}
