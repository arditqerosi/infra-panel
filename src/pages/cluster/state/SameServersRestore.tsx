import { useEffect, useState } from "react";
import { useService } from "@/di";
import { StateService } from "@/services/state.service";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { Notice } from "@/components/infra/bits";
import { StepList } from "@/pages/cluster/state/StepList";
import type { RestorePlan } from "@/types";

/** On the servers that the cluster has. */
export function SameServersRestore({ clusterId, file }: { clusterId: string; file: string }) {
  const stateService = useService(StateService);
  const [plan, setPlan] = useState<RestorePlan | null>(null);
  const [there, setThere] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    stateService.plan(clusterId, file).then(setPlan).catch((e) => setError(String(e)));
  }, [clusterId, file]);

  function put() {
    setBusy(true);
    setError(null);
    stateService
      .put(clusterId, file)
      .then(() => setThere(true))
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  }

  if (!plan) return error ? <Notice kind="error">{error}</Notice> : <Spinner />;
  if (plan.silent.length > 0) {
    return <Notice kind="warning">{plan.silent.join(", ")} not reached. This way needs all control servers. Start them again, or use a new server.</Notice>;
  }
  return (
    <>
      {error && <Notice kind="error">{error}</Notice>}
      <div className="flex flex-wrap items-center gap-3">
        <Button loading={busy} disabled={there} onClick={put}>
          {there ? `The copy is on ${plan.first}` : `Put the copy on ${plan.first}`}
        </Button>
        <p className="text-sm text-muted">Nothing is restored by this. Only root can read it there.</p>
      </div>
      {there && <StepList steps={plan.steps} />}
    </>
  );
}
