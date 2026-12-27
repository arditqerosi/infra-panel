import { useEffect, useRef, useState } from "react";
import { IBackend, useService } from "@/di";
import { NodeService } from "@/services/node.service";
import { SessionService } from "@/services/session.service";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import type { DrainPlan } from "@/types";

function Pods({ title, names }: { title: string; names: string[] }) {
  if (names.length === 0) return null;
  return (
    <section>
      <h4 className="mb-2 font-semibold text-ink">
        {title} ({names.length})
      </h4>
      <ul className="max-h-40 overflow-auto rounded-2xl bg-well px-4 py-3 font-mono text-xs leading-5 text-ink">
        {names.map((name) => (
          <li key={name} className="break-all">
            {name}
          </li>
        ))}
      </ul>
    </section>
  );
}

/** Empties a node, after showing what that means. */
export function DrainModal({ clusterId, node, onClose }: { clusterId: string; node: string; onClose: () => void }) {
  const backend = useService(IBackend);
  const nodeService = useService(NodeService);
  const sessionService = useService(SessionService);
  const [plan, setPlan] = useState<DrainPlan | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [at, setAt] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  const session = useRef<string | null>(null);

  useEffect(() => {
    nodeService.planDrain(clusterId, node).then(setPlan).catch((e) => setError(String(e)));
  }, [clusterId, node]);

  // Without this window nothing would show that it still goes on.
  useEffect(
    () => () => {
      if (session.current) sessionService.logsStop(session.current).catch(() => {});
    },
    [],
  );

  async function drain() {
    setError(null);
    setAt("Starting…");
    const id = crypto.randomUUID();
    session.current = id;
    const stop = await backend.listen<string>(`drain-${id}`, ({ payload }) => setAt(payload));
    try {
      await nodeService.drainNode(clusterId, node, id);
      setDone(true);
    } catch (e) {
      setError(String(e));
    } finally {
      stop();
      session.current = null;
      setAt(null);
    }
  }

  return (
    <Modal title={`Empty ${node}`} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        {error && <Notice kind="error">{error}</Notice>}
        {done && <Notice>The node is empty and closed for new pods. Open it again when the maintenance is over.</Notice>}
        {!plan && !error && <Spinner />}
        {plan && !done && (
          <>
            {plan.other_nodes === 0 ? (
              <Notice kind="warning">
                No other node takes pods, so everything here would stop. That is why emptying is off. Closing the node for new pods still works.
              </Notice>
            ) : (
              <p className="text-sm text-muted">
                The node is closed for new pods. Then its pods are stopped one after another and start again on another node. A service with only
                one pod is away for that time. Disruption budgets are respected and nothing is forced.
              </p>
            )}
            {plan.loses_data.length > 0 && (
              <Notice kind="warning">{`These keep data in a temporary folder. It is lost:\n${plan.loses_data.join("\n")}`}</Notice>
            )}
            {plan.blocked.length > 0 && (
              <Notice kind="warning">{`A disruption budget does not let these go now. Each is tried for 5 minutes, then left:\n${plan.blocked.join("\n")}`}</Notice>
            )}
            <Pods title="Move to another node" names={plan.moves} />
            <Pods title="Stay, because nothing would start them again" names={plan.stays} />
            <div className="flex items-center gap-3">
              {at ? (
                <>
                  <Spinner />
                  <span className="min-w-0 flex-1 break-all text-sm text-ink">{at}</span>
                  <Button variant="danger" onClick={() => session.current && sessionService.logsStop(session.current).catch(() => {})}>
                    Stop
                  </Button>
                </>
              ) : (
                plan.other_nodes > 0 && (
                  <Button variant="danger" onClick={drain}>
                    Empty the node
                  </Button>
                )
              )}
            </div>
          </>
        )}
      </div>
    </Modal>
  );
}
