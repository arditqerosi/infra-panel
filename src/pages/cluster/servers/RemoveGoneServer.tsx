import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { NodeService } from "@/services/node.service";
import { Button } from "@/components/Button";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { GonePlan } from "@/types";

interface Props {
  clusterId: string;
  node: string;
  removal: NonNullable<GonePlan["removal"]>;
}

/** The server never comes back: the cluster forgets it. */
export function RemoveGoneServer({ clusterId, node, removal }: Props) {
  const nodeService = useService(NodeService);
  const navigate = useNavigate();
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function remove() {
    setBusy(true);
    setError(null);
    nodeService
      .removeGone(clusterId, node, typed)
      .then((id) => navigate(`/clusters/setup/${id}`))
      .catch((e) => {
        setError(String(e));
        setBusy(false);
      });
  }

  const uninstall = removal.role === "control" ? "k3s-uninstall.sh" : "k3s-agent-uninstall.sh";
  return (
    <section>
      <SectionTitle>If it never comes back</SectionTitle>
      {removal.refused ? (
        <Notice kind="warning">{removal.refused}</Notice>
      ) : (
        <Form className="flex flex-col gap-5" onSubmit={remove}>
          <p className="text-sm text-muted">
            Takes {node} out of the cluster, and out of the firewall of the other servers. Then you can add a new one. Nothing is done on {node} itself: if it is ever switched on again,
            run <code>sudo /usr/local/bin/{uninstall}</code> there. It still holds keys and data of this cluster.
          </p>
          {removal.warning && <Notice kind="warning">{removal.warning}</Notice>}
          {error && <Notice kind="error">{error}</Notice>}
          <TextField label={`Type ${node} to remove it`} value={typed} onChange={setTyped} placeholder={node} />
          <Button type="submit" variant="danger" className="self-end" loading={busy} disabled={typed.trim() !== node}>
            Remove it from the cluster
          </Button>
        </Form>
      )}
    </section>
  );
}
