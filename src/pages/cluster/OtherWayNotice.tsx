import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Button } from "@/components/Button";
import { FindingList } from "@/components/FindingList";
import { Spinner } from "@/components/Spinner";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import type { Cluster, SecurityFinding, Snapshot, WayIn } from "@/types";

interface ModalProps {
  cluster: Cluster;
  way: WayIn;
  onClose: () => void;
  onChanged: () => void;
}

function ChangeServerModal({ cluster, way, onClose, onChanged }: ModalProps) {
  const clusterService = useService(ClusterService);
  const [findings, setFindings] = useState<SecurityFinding[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    clusterService.checkDeployServer(cluster.id, way.server_id).then(setFindings).catch((e) => setError(String(e)));
  }, [cluster.id, way.server_id]);

  function change() {
    setBusy(true);
    setError(null);
    clusterService
      .changeDeployServer(cluster.id, way.server_id)
      .then(onChanged)
      .catch((e) => {
        setError(String(e));
        setBusy(false);
      });
  }

  const blocked = findings?.some(({ level }) => level === "bad") ?? true;
  return (
    <Modal title={`Use ${way.server} instead of ${way.first}`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        <p className="text-sm text-muted">
          Deploys, terminals and data actions of this cluster then run on {way.server}. {way.first} stays as another way to the cluster.
        </p>
        {error && <Notice kind="error">{error}</Notice>}
        {!findings && !error && <Spinner />}
        {findings?.length === 0 && <p className="text-sm text-ink">This cluster has no repository, so there is nothing else to prepare.</p>}
        {findings && <FindingList findings={findings} />}
        <Button className="self-end" loading={busy} disabled={blocked} onClick={change}>
          Use {way.server}
        </Button>
      </div>
    </Modal>
  );
}

/** Says when the app had to go through another server than the first choice. */
export function OtherWayNotice({ cluster, snapshot, onChanged }: { cluster: Cluster; snapshot: Snapshot | null; onChanged: () => void }) {
  const clusterService = useService(ClusterService);
  const [way, setWay] = useState<WayIn | null>(null);
  const [changing, setChanging] = useState(false);

  // A new snapshot comes after the connection was made again too.
  useEffect(() => {
    if (cluster.access_kind !== "ssh_tunnel") return;
    clusterService.wayIn(cluster.id).then(setWay).catch(() => setWay(null));
  }, [cluster.id, cluster.access_kind, snapshot]);

  if (!way || way.server === way.first) return null;
  return (
    <div className="mb-6 flex flex-wrap items-center gap-3">
      <Notice kind="warning">
        Connected through {way.server}: {way.first} does not answer. Deploys still run on {way.first}.
      </Notice>
      {!cluster.read_only && (
        <Button size="sm" variant="secondary" onClick={() => setChanging(true)}>
          Use {way.server} for all
        </Button>
      )}
      {changing && (
        <ChangeServerModal
          cluster={cluster}
          way={way}
          onClose={() => setChanging(false)}
          onChanged={() => {
            setChanging(false);
            setWay(null);
            onChanged();
          }}
        />
      )}
    </div>
  );
}
