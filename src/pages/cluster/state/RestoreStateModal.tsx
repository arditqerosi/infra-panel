import { useState } from "react";
import { Button } from "@/components/Button";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { NewServerRestore } from "@/pages/cluster/state/NewServerRestore";
import { SameServersRestore } from "@/pages/cluster/state/SameServersRestore";
import type { Backup, Cluster, Server } from "@/types";

interface Props {
  cluster: Cluster;
  copy: Backup;
  servers: Server[];
  onClose: () => void;
}

/** How to go back to a copy. The app prepares it, the person runs it. */
export function RestoreStateModal({ cluster, copy, servers, onClose }: Props) {
  const [lost, setLost] = useState(false);
  return (
    <Modal title={`Restore ${cluster.name}`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        <Notice kind="warning">
          Everything changed in the cluster after {formatTime(copy.at)} is undone: deploys, settings and secrets. Data on the disks of your apps stays as it is. A restore stops the whole cluster for some
          minutes, so this app does not run it: it gives you the commands.
        </Notice>
        {cluster.read_only ? (
          <Notice>This cluster is read-only in this app. Change that in its settings first.</Notice>
        ) : (
          <>
            <div className="flex flex-wrap gap-2">
              <Button variant="secondary" active={!lost} aria-pressed={!lost} onClick={() => setLost(false)}>
                Its control servers still exist
              </Button>
              <Button variant="secondary" active={lost} aria-pressed={lost} onClick={() => setLost(true)}>
                They are lost: use a new server
              </Button>
            </div>
            {lost ? <NewServerRestore cluster={cluster} file={copy.file} servers={servers} onDone={onClose} /> : <SameServersRestore clusterId={cluster.id} file={copy.file} />}
          </>
        )}
      </div>
    </Modal>
  );
}
