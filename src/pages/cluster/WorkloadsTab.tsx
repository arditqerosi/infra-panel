import { useSearchParams } from "react-router-dom";
import { WorkloadsPanel } from "@/components/infra/WorkloadsPanel";
import { useCluster } from "@/pages/cluster/ClusterLayout";

export function WorkloadsTab() {
  const { cluster, live } = useCluster();
  const open = useSearchParams()[0].get("open");
  return (
    <WorkloadsPanel
      key={open}
      initialOpenId={open}
      scope={{ kind: "cluster", id: cluster.id }}
      snapshot={live.snapshot!}
      metrics={live.metrics}
      readOnly={cluster.read_only}
    />
  );
}
