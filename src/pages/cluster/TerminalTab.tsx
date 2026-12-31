import { useLocation } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { TerminalTabs } from "@/components";
import { Notice } from "@/components/infra/bits";
import { useCluster } from "@/pages/cluster/ClusterLayout";

/** What another page passes on: a command to write, not to start. */
export interface TerminalState {
  typed: string;
}

export function TerminalTab() {
  const clusterService = useService(ClusterService);
  const { cluster } = useCluster();
  const typed = (useLocation().state as TerminalState | null)?.typed;
  const remote = cluster.access_kind === "ssh_tunnel";

  if (cluster.read_only) return <Notice>This cluster is read-only in this panel, so it has no terminal.</Notice>;

  return (
    <div className="flex flex-col gap-4">
      <Notice>
        {`Opens on ${remote ? "the cluster's server" : "this machine"}, in ${cluster.repo_path || "the home folder"}.`}
        {!remote && cluster.context ? ` kubectl uses the context ${cluster.context} here.` : ""}
      </Notice>
      <TerminalTabs
        key={cluster.id}
        typed={typed}
        shellFor={(sessionId) => ({
          label: cluster.name,
          start: (cols, rows) => clusterService.clusterTerminalStart(cluster.id, sessionId, cols, rows),
        })}
      />
    </div>
  );
}
