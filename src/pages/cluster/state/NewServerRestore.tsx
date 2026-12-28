import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { StateService } from "@/services/state.service";
import { Button } from "@/components/Button";
import { FindingList } from "@/components/FindingList";
import { Select } from "@/components/Select";
import { Notice } from "@/components/infra/bits";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { StepList } from "@/pages/cluster/state/StepList";
import type { Cluster, PreparedServer, Server } from "@/types";

interface Props {
  cluster: Cluster;
  file: string;
  servers: Server[];
  onDone: () => void;
}

/** On a server that takes the place of all control servers. */
export function NewServerRestore({ cluster, file, servers, onDone }: Props) {
  const clusterService = useService(ClusterService);
  const stateService = useService(StateService);
  const { live } = useCluster();
  const [members, setMembers] = useState<string[]>([]);
  const [serverId, setServerId] = useState("");
  const [prepared, setPrepared] = useState<PreparedServer | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    clusterService
      .clusterSetup(cluster.id)
      .then((setup) => setMembers(setup?.nodes.map(({ server_id }) => server_id) ?? []))
      .catch((e) => setError(String(e)));
  }, [cluster.id]);

  function run(work: Promise<void>) {
    setBusy(true);
    setError(null);
    work.catch((e) => setError(String(e))).finally(() => setBusy(false));
  }

  const name = servers.find(({ id }) => id === serverId)?.name ?? "";
  const ready = prepared !== null && prepared.steps.length > 0;
  return (
    <>
      <p className="text-sm text-muted">
        Only when no control server can come back. Choose a saved server with nothing on it. The app installs k3s there without starting it, puts the copy there, and tells the workers where it is. If an
        old control server starts later, it must not join again: keep it switched off.
      </p>
      <Select
        label="New control server"
        placeholder="Choose a server"
        value={serverId}
        onChange={(id) => {
          setServerId(id);
          setPrepared(null);
        }}
        options={servers.filter(({ id }) => !members.includes(id)).map(({ id, name }) => ({ value: id, label: name }))}
      />
      {error && <Notice kind="error">{error}</Notice>}
      {prepared && prepared.findings.length > 0 && <FindingList findings={prepared.findings} />}
      {!ready && (
        <Button className="self-start" disabled={!serverId} loading={busy} onClick={() => run(stateService.prepareServer(cluster.id, file, serverId).then(setPrepared))}>
          Prepare {name || "the server"}
        </Button>
      )}
      {ready && (
        <>
          {prepared.silent.length > 0 && <Notice kind="warning">Not reached: {prepared.silent.join(", ")}. A worker among them does not find the new server by itself.</Notice>}
          <StepList steps={prepared.steps} />
          <Button
            className="self-start"
            loading={busy}
            onClick={() =>
              run(
                stateService.useServer(cluster.id, file, serverId).then(() => {
                  live.reconnect();
                  onDone();
                }),
              )
            }
          >
            I ran them: use {name} from now on
          </Button>
        </>
      )}
    </>
  );
}
