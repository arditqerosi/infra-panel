import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { Loading } from "@/components/Loading";
import { Notice } from "@/components/infra/bits";
import { CheckStep } from "@/pages/cluster/create/CheckStep";
import { ConfirmStep } from "@/pages/cluster/create/ConfirmStep";
import { ServersStep } from "@/pages/cluster/create/ServersStep";
import { recommendedControls, withRoles } from "@/pages/cluster/create/roles";
import type { ClusterCheck, Environment, Server } from "@/types";

export interface NewCluster {
  name: string;
  environment: Environment;
  /** In the order they were chosen: the first ones are the control servers. */
  serverIds: string[];
  /** null: as many as recommended. */
  controls: number | null;
}

export function CreateClusterPage() {
  const serverService = useService(ServerService);
  const [servers, setServers] = useState<Server[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  /** The check that found all servers fit. */
  const [passed, setPassed] = useState<ClusterCheck | null>(null);
  const [cluster, setCluster] = useState<NewCluster>({ name: "", environment: "production", serverIds: [], controls: null });

  useEffect(() => {
    serverService.listServers().then(setServers).catch((e) => setError(String(e)));
  }, []);

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!servers) return <Loading />;

  const count = cluster.serverIds.length;
  const controls = cluster.controls !== null && cluster.controls <= count ? cluster.controls : recommendedControls(count);
  const chosen = withRoles(cluster.serverIds, controls);

  if (passed) return <ConfirmStep cluster={cluster} chosen={chosen} check={passed} onBack={() => setPassed(null)} />;
  if (checking) {
    return (
      <CheckStep
        cluster={cluster}
        chosen={chosen}
        onLeaveOut={(id) => setCluster({ ...cluster, serverIds: cluster.serverIds.filter((other) => other !== id) })}
        onContinue={setPassed}
        onBack={() => setChecking(false)}
      />
    );
  }
  return <ServersStep servers={servers} cluster={cluster} chosen={chosen} controls={controls} onChange={setCluster} onCheck={() => setChecking(true)} />;
}
