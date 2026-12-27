import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { LogSearchPanel } from "@/components/LogSearchPanel";
import { Select } from "@/components/Select";
import { WorkloadsPanel } from "@/components/infra/WorkloadsPanel";
import { useCluster } from "@/pages/cluster/ClusterLayout";

export function WorkloadsTab() {
  const clusterService = useService(ClusterService);
  const { cluster, live } = useCluster();
  const open = useSearchParams()[0].get("open");
  const [namespace, setNamespace] = useState("");
  const snapshot = live.snapshot!;
  return (
    <div className="flex flex-col gap-10">
      <WorkloadsPanel
        key={open}
        initialOpenId={open}
        scope={{ kind: "cluster", id: cluster.id }}
        snapshot={snapshot}
        metrics={live.metrics}
        readOnly={cluster.read_only}
      />
      <LogSearchPanel search={(text, minutes) => clusterService.searchClusterLogs(cluster.id, text, minutes, namespace || undefined)}>
        <Select
          className="w-48"
          label="Namespace"
          value={namespace}
          onChange={setNamespace}
          options={[{ value: "", label: "All" }, ...snapshot.namespaces.map((name) => ({ value: name, label: name }))]}
        />
      </LogSearchPanel>
    </div>
  );
}
