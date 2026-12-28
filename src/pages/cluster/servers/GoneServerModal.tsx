import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { NodeService } from "@/services/node.service";
import { Button } from "@/components/Button";
import { Loading } from "@/components/Loading";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { CopiedNotice } from "@/pages/cluster/servers/CopiedNotice";
import { FreeGoneServer } from "@/pages/cluster/servers/FreeGoneServer";
import { RemoveGoneServer } from "@/pages/cluster/servers/RemoveGoneServer";
import { formatAge, formatBytes } from "@/lib/format";
import type { GonePlan } from "@/types";

function volumeText({ claim, size, backup }: GonePlan["volumes"][number]): string {
  return `${claim}, up to ${formatBytes(size)}: ${backup ? `last backup ${formatAge(backup)} ago` : "no backup by this app"}`;
}

interface Props {
  clusterId: string;
  node: string;
  onClose: () => void;
}

/** A server died: what waits for it, and how the cluster goes on without it. */
export function GoneServerModal({ clusterId, node, onClose }: Props) {
  const nodeService = useService(NodeService);
  const navigate = useNavigate();
  const [plan, setPlan] = useState<GonePlan | null>(null);
  /** Claims that just got an empty volume. */
  const [emptied, setEmptied] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    setPlan(null);
    setError(null);
    nodeService.planGone(clusterId, node).then(setPlan).catch((e) => setError(String(e)));
  }, [clusterId, node]);
  useEffect(load, [load]);

  const waits = plan !== null && (!plan.freed || plan.volumes.length > 0 || plan.copied.length > 0);
  return (
    <Modal title={`${node} does not answer`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        {error && <Notice kind="error">{error}</Notice>}
        {!plan && !error && <Loading />}
        {plan && (
          <>
            {plan.since && <p className="text-sm text-muted">{`Away for ${formatAge(plan.since)}. Kubernetes starts apps without data of their own on other servers by itself, about 5 minutes after it went away.`}</p>}
            {plan.refused && <Notice kind="warning">{plan.refused}</Notice>}
            {plan.stuck.length > 0 && <Notice kind="warning">{`These wait, because the old copy could still be writing:\n${plan.stuck.join("\n")}`}</Notice>}
            {plan.volumes.length > 0 && <Notice kind="error">{`This data is only on ${node}:\n${plan.volumes.map(volumeText).join("\n")}`}</Notice>}
            <CopiedNotice server={node} claims={plan.copied} />
            {plan.domains.length > 0 && (
              <Notice kind="warning">{`These domains point only to ${node}. Change their DNS record to the address of another server:\n${plan.domains.join("\n")}`}</Notice>
            )}
            {plan.domains_error && <Notice>Whether a domain points only there is not known: {plan.domains_error}</Notice>}
            {plan.freed && (
              <Notice>
                {`${node} was given up, and its files are kept. If it comes back, its card has a button to let it take apps again.`}
              </Notice>
            )}
            {emptied.length > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-3">
                <p className="min-w-0 flex-1 text-sm whitespace-pre-line">{`These start again with an empty disk:\n${emptied.join("\n")}`}</p>
                <Button size="sm" onClick={() => navigate(`/clusters/${clusterId}/data`)}>
                  Put a backup back
                </Button>
              </div>
            )}
            {!plan.refused && waits && (
              <FreeGoneServer
                clusterId={clusterId}
                node={node}
                volumes={plan.volumes}
                freed={plan.freed}
                copies={plan.copied.length > 0}
                onFreed={(claims) => {
                  setEmptied(claims);
                  load();
                }}
              />
            )}
            {!plan.refused && plan.freed && plan.removal && <RemoveGoneServer clusterId={clusterId} node={node} removal={plan.removal} />}
            <Button size="sm" variant="secondary" className="self-start" onClick={load}>
              Check again
            </Button>
          </>
        )}
      </div>
    </Modal>
  );
}
