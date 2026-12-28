import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Button } from "@/components/Button";
import { FindingList } from "@/components/FindingList";
import { Form } from "@/components/Form";
import { Spinner } from "@/components/Spinner";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { CopiedNotice } from "@/pages/cluster/servers/CopiedNotice";
import { LostVolumes } from "./LostVolumes";
import { formatBytes } from "@/lib/format";
import type { NodeInfo, RemovalPlan } from "@/types";

/** Whether the other servers have room for what the pods of this one asked for. */
function roomText(node: NodeInfo, others: NodeInfo[]): string | null {
  const free = others.filter(({ ready, schedulable }) => ready && schedulable).reduce((sum, { mem_capacity, mem_requested }) => sum + Math.max(0, (mem_capacity ?? 0) - mem_requested), 0);
  if (node.mem_requested <= free) return null;
  return `Its pods asked for ${formatBytes(node.mem_requested)} of memory, and only ${formatBytes(free)} are free on the other servers. Some would not start again.`;
}

interface Props {
  clusterId: string;
  node: NodeInfo;
  nodes: NodeInfo[];
  onClose: () => void;
}

/** Takes a server out of its cluster, after showing what that costs. */
export function RemoveServerModal({ clusterId, node, nodes, onClose }: Props) {
  const clusterService = useService(ClusterService);
  const navigate = useNavigate();
  const [plan, setPlan] = useState<RemovalPlan | null>(null);
  const [typed, setTyped] = useState("");
  const [startEmpty, setStartEmpty] = useState(false);
  const [backingUp, setBackingUp] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    clusterService.planServerRemoval(clusterId, node.name).then(setPlan).catch((e) => setError(String(e)));
  }, [clusterId, node.name]);

  function remove() {
    setBusy(true);
    setError(null);
    clusterService
      .removeClusterServer(clusterId, node.name, typed, startEmpty)
      .then((id) => navigate(`/clusters/setup/${id}`))
      .catch((e) => {
        setError(String(e));
        setBusy(false);
      });
  }

  const room = roomText(node, nodes.filter(({ name }) => name !== node.name));
  return (
    <Modal title={`Remove ${plan?.server ?? node.name} from the cluster`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        {error && <Notice kind="error">{error}</Notice>}
        {!plan && !error && <Spinner />}
        {plan?.refused && <Notice kind="error">{plan.refused}</Notice>}
        {plan && !plan.refused && (
          <Form className="flex flex-col gap-5" onSubmit={remove}>
            <p className="text-sm text-muted">Its pods move to the other servers, then k3s is removed from it. The server itself stays, and stays in your list.</p>
            {plan.volumes.length > 0 && (
              <LostVolumes clusterId={clusterId} server={plan.server} volumes={plan.volumes} startEmpty={startEmpty} onStartEmpty={setStartEmpty} onBusy={setBackingUp} />
            )}
            <CopiedNotice server={plan.server} claims={plan.copied} />
            {plan.warning && <Notice kind="warning">{plan.warning}</Notice>}
            {plan.next && (
              <div className="flex flex-col gap-3">
                <Notice>
                  This app reaches the cluster through {plan.server}. Afterwards it uses {plan.next.server}
                  {plan.next.deploys.length > 0 ? ", and deploys run there:" : "."}
                </Notice>
                {plan.next.deploys.length > 0 && <FindingList findings={plan.next.deploys} />}
              </div>
            )}
            {room && <Notice kind="warning">{room}</Notice>}
            {plan.drain.loses_data.length > 0 && (
              <Notice kind="warning">{`These keep data in a temporary folder. It is lost:\n${plan.drain.loses_data.join("\n")}`}</Notice>
            )}
            {plan.drain.stays.length > 0 && (
              <Notice kind="warning">{`Nothing starts these again. They end with the server:\n${plan.drain.stays.join("\n")}`}</Notice>
            )}
            {plan.drain.blocked.length > 0 && (
              <Notice kind="warning">{`A disruption budget does not let these go now. The removal stops when that lasts longer than 5 minutes:\n${plan.drain.blocked.join("\n")}`}</Notice>
            )}
            <TextField label={`Type ${plan.server} to confirm`} value={typed} onChange={setTyped} placeholder={plan.server} />
            <Button type="submit" variant="danger" className="self-end" loading={busy} disabled={backingUp || typed.trim() !== plan.server}>
              {plan.volumes.length > 0 ? "Delete the data and remove" : "Remove the server"}
            </Button>
          </Form>
        )}
      </div>
    </Modal>
  );
}
