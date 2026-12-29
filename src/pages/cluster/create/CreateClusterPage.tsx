import { useState } from "react";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { Loading } from "@/components/Loading";
import { Notice } from "@/components/infra/bits";
import { CheckStep } from "@/pages/cluster/create/CheckStep";
import { ConfirmStep } from "@/pages/cluster/create/ConfirmStep";
import { ServersStep } from "@/pages/cluster/create/ServersStep";
import { recommendedControls, withRoles } from "@/pages/cluster/create/roles";
import { useCachedList } from "@/lib/cachedList";
import type { ClusterCheck, Environment } from "@/types";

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
  const { items: servers, loaded, error } = useCachedList(serverService.servers);
  const [checking, setChecking] = useState(false);
  /** The check that found all servers fit. */
  const [passed, setPassed] = useState<ClusterCheck | null>(null);
  const [cluster, setCluster] = useState<NewCluster>({ name: "", environment: "production", serverIds: [], controls: null });

  if (!loaded) return error ? <Notice kind="error">{error}</Notice> : <Loading />;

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
