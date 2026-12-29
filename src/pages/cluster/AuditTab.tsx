import { AuditLog } from "@/components/AuditLog";
import { useCluster } from "@/pages/cluster/ClusterLayout";

export function AuditTab() {
  const { cluster } = useCluster();
  return <AuditLog scopeId={cluster.id} />;
}
