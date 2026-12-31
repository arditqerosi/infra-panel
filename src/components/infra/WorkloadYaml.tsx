import { useEffect, useMemo, useState } from "react";
import { useService } from "@/di";
import { WorkloadService } from "@/services/workload.service";
import { Button } from "@/components/Button";
import { CodeArea } from "@/components/CodeArea";
import { Spinner } from "@/components/Spinner";
import { DiffLines } from "@/components/infra/DiffLines";
import { FateNotice } from "@/components/infra/FateNotice";
import { Notice } from "@/components/infra/bits";
import type { Guarded } from "@/lib/gitops";
import { changedLines, lineDiff } from "@/lib/lineDiff";

interface Props {
  clusterId: string;
  workloadId: string;
  guarded: Guarded;
  readOnly: boolean;
}

/** Reads a workload's definition. An edit is checked by the server first and shown as a diff. */
export function WorkloadYaml({ clusterId, workloadId, guarded, readOnly }: Props) {
  const workloadService = useService(WorkloadService);
  const [saved, setSaved] = useState<string | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [checked, setChecked] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function load() {
    return run(async () => {
      setSaved(await workloadService.workloadYaml(clusterId, workloadId));
      setDraft(null);
      setChecked(null);
    });
  }

  useEffect(() => {
    load();
  }, [clusterId, workloadId]);

  const diff = useMemo(() => (saved && checked ? changedLines(lineDiff(saved, checked)) : null), [saved, checked]);

  if (saved === null) return error ? <Notice kind="error">{error}</Notice> : <Spinner />;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        {draft === null ? (
          <>
            {!readOnly && (
              <Button size="sm" onClick={() => setDraft(saved)}>
                Edit
              </Button>
            )}
            <Button size="sm" variant="secondary" loading={busy} onClick={load}>
              Reload
            </Button>
          </>
        ) : checked === null ? (
          <>
            <Button
              size="sm"
              loading={busy}
              disabled={draft === saved}
              onClick={() => run(async () => setChecked(await workloadService.replaceWorkloadYaml(clusterId, workloadId, draft, true)))}
            >
              Check and show changes
            </Button>
            <Button size="sm" variant="secondary" onClick={load}>
              Cancel
            </Button>
          </>
        ) : (
          <>
            <Button
              size="sm"
              variant="danger"
              loading={busy}
              disabled={diff?.length === 0}
              onClick={() =>
                run(async () => {
                  setSaved(await workloadService.replaceWorkloadYaml(clusterId, workloadId, draft, false));
                  setDraft(null);
                  setChecked(null);
                })
              }
            >
              Apply to the cluster
            </Button>
            <Button size="sm" variant="secondary" onClick={() => setChecked(null)}>
              Back to the text
            </Button>
          </>
        )}
      </div>
      {error && <Notice kind="error">{error}</Notice>}
      {draft !== null && (
        <Notice kind="warning">The next deploy from the repository can undo this edit. Change it there too.</Notice>
      )}
      {draft !== null && <FateNotice guarded={guarded} change="edit" />}
      {diff ? (
        <DiffLines className="h-[60vh]" lines={diff} />
      ) : (
        <CodeArea className="h-[60vh]" value={draft ?? saved} onChange={draft === null ? undefined : setDraft} />
      )}
    </div>
  );
}
