import { useEffect, useState } from "react";
import { api } from "@/api";
import { ImageScanCard } from "@/components/ImageScanCard";
import { SecurityCheckCard } from "@/components/SecurityCheckCard";
import { Select } from "@/components/Select";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { Server } from "@/types";

export function SecurityTab() {
  const { cluster } = useCluster();
  const [servers, setServers] = useState<Server[]>([]);
  const [serverId, setServerId] = useState(cluster.server_id ?? "");

  useEffect(() => {
    api.listServers().then(setServers).catch(() => {});
  }, []);

  return (
    <div className="flex flex-col gap-4">
      <SecurityCheckCard
        id={cluster.id}
        check={api.clusterSecurity}
        note="Only reads, and changes nothing in the cluster. The parts of Kubernetes itself (kube-system) are left out: they need rights that an application does not."
      />
      <ImageScanCard
        scan={(session) =>
          serverId ? api.scanClusterImages(cluster.id, serverId, session) : Promise.reject("Choose the server that runs the scan")
        }
        where="on one of your servers, not in the cluster, for the images that run in it"
        empty="Nothing runs in this cluster."
      >
        <Select
          className="mb-3 max-w-xs"
          label="Server that runs the scan"
          value={serverId}
          onChange={setServerId}
          options={servers.map((server) => ({ value: server.id, label: server.name }))}
          placeholder={servers.length === 0 ? "No server added yet" : "Choose a server with Docker"}
          hint="It downloads the images and removes them again. For private images it gets the registry login of this cluster while the scan runs."
        />
      </ImageScanCard>
    </div>
  );
}
