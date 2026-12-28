import { useState } from "react";
import { useService } from "@/di";
import { NodeService } from "@/services/node.service";
import { Button } from "@/components/Button";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";
import { StartEmptyChoice } from "@/pages/cluster/servers/StartEmptyChoice";
import type { GonePlan } from "@/types";

interface Props {
  clusterId: string;
  node: string;
  volumes: GonePlan["volumes"];
  /** Its pods were let go before, only its data still holds apps up. */
  freed: boolean;
  /** Databases wait for a new copy. */
  copies: boolean;
  onFreed: (emptied: string[]) => void;
}

/** The person says that the server is off, and its apps are let go. */
export function FreeGoneServer({ clusterId, node, volumes, freed, copies, onFreed }: Props) {
  const nodeService = useService(NodeService);
  const [typed, setTyped] = useState("");
  const [startEmpty, setStartEmpty] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function free() {
    setBusy(true);
    setError(null);
    nodeService
      .freeGone(clusterId, node, typed, startEmpty)
      .then(onFreed)
      .catch((e) => {
        setError(String(e));
        setBusy(false);
      });
  }

  return (
    <Form className="flex flex-col gap-5" onSubmit={free}>
      {volumes.length > 0 && <StartEmptyChoice volumes={volumes} startEmpty={startEmpty} onStartEmpty={setStartEmpty} />}
      {startEmpty && <Notice kind="warning">What was written after the last backup is only in the old files on that server. They are kept there, but no app uses them any more.</Notice>}
      <Notice kind="error">{`Look at your provider: ${node} must be switched off. If it still runs, two copies of a database could write at once, and that destroys data.`}</Notice>
      {error && <Notice kind="error">{error}</Notice>}
      <TextField label={`Type ${node} to confirm that it is off`} value={typed} onChange={setTyped} placeholder={node} />
      <Button type="submit" variant="danger" className="self-end" loading={busy} disabled={typed.trim() !== node || (freed && !copies && !startEmpty)}>
        {startEmpty ? "Start its apps with an empty disk" : "It is off: let its apps go"}
      </Button>
    </Form>
  );
}
