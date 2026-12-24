import { useEffect, useMemo, useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { CodeArea, codeBox, codeColors } from "@/components/CodeArea";
import { Spinner } from "@/components/Spinner";
import { Notice } from "@/components/infra/bits";
import { changedLines, lineDiff } from "@/lib/lineDiff";

interface Props {
  clusterId: string;
  workloadId: string;
  readOnly: boolean;
}

const LINE = {
  same: { sign: "  ", className: "" },
  added: { sign: "+ ", className: "bg-green-500/20 text-green-300" },
  removed: { sign: "- ", className: "bg-red-500/20 text-red-300" },
};

/** Reads a workload's definition. An edit is checked by the server first and shown as a diff. */
export function WorkloadYaml({ clusterId, workloadId, readOnly }: Props) {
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
      setSaved(await api.workloadYaml(clusterId, workloadId));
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
              onClick={() => run(async () => setChecked(await api.replaceWorkloadYaml(clusterId, workloadId, draft, true)))}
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
                  setSaved(await api.replaceWorkloadYaml(clusterId, workloadId, draft, false));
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
      {diff ? (
        <div className={`${codeBox} h-[60vh]`} style={codeColors}>
          {diff.length === 0 && "No changes."}
          {diff.map((line, index) =>
            line ? (
              <div key={index} className={LINE[line.kind].className}>
                {LINE[line.kind].sign}
                {line.text}
              </div>
            ) : (
              <div key={index} className="opacity-50">
                …
              </div>
            ),
          )}
        </div>
      ) : (
        <CodeArea className="h-[60vh]" value={draft ?? saved} onChange={draft === null ? undefined : setDraft} />
      )}
    </div>
  );
}
