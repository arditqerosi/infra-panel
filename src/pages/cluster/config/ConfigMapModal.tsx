import { useEffect, useMemo, useState } from "react";
import { useService } from "@/di";
import { ClusterObjectsService } from "@/services/cluster-objects.service";
import { GitopsService } from "@/services/gitops.service";
import { Button, Spinner } from "@/components";
import { CodeArea } from "@/components/CodeArea";
import { TextField } from "@/components/TextField";
import { FateNotice } from "@/components/infra/FateNotice";
import { DiffLines } from "@/components/infra/DiffLines";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { formatBytes } from "@/lib/format";
import { changedLines, lineDiff, type DiffLine } from "@/lib/lineDiff";
import { useGuard } from "@/lib/useGuard";
import type { ConfigMapContent } from "@/types";

type Data = Record<string, string>;

interface Props {
  clusterId: string;
  namespace: string;
  name: string;
  firstKey?: string;
  /** Argo CD or Flux writes it from git. */
  managed: boolean;
  readOnly: boolean;
  /** `changed`: something was saved. */
  onClose: (changed: boolean) => void;
}

function changesOf(before: Data, after: Data): Record<string, string | null> {
  const keys = [...new Set([...Object.keys(before), ...Object.keys(after)])].sort();
  return Object.fromEntries(keys.filter((key) => before[key] !== after[key]).map((key) => [key, after[key] ?? null]));
}

function keyDiff(before: string | undefined, after: string | undefined): (DiffLine | null)[] {
  const all = (kind: DiffLine["kind"], text: string) => text.split("\n").map((line) => ({ kind, text: line }));
  if (before === undefined) return all("added", after ?? "");
  if (after === undefined) return all("removed", before);
  return changedLines(lineDiff(before, after));
}

/** A text field turns Windows line ends into plain ones, which would change every line. */
function withLineEndsOf(original: string | undefined, text: string): string {
  return original?.includes("\r\n") ? text.replace(/\r?\n/g, "\r\n") : text;
}

function Differences({ before, after }: { before: Data; after: Data }) {
  const changed = useMemo(
    () => Object.keys(changesOf(before, after)).map((key) => ({ key, lines: keyDiff(before[key], after[key]) })),
    [before, after],
  );
  if (changed.length === 0) return <p className="text-sm text-muted">No changes.</p>;
  return changed.map(({ key, lines }) => (
    <section key={key}>
      <h4 className="mb-2 font-mono text-sm font-semibold text-ink">
        {key}
        {before[key] === undefined && <span className="text-fineink"> (new key)</span>}
        {after[key] === undefined && <span className="text-badink"> (key is removed)</span>}
      </h4>
      <DiffLines className="max-h-[50vh]" lines={lines} />
    </section>
  ));
}

/** Reads a ConfigMap. An edit is checked by the cluster first and shown as a difference. */
export function ConfigMapModal({ clusterId, namespace, name, firstKey, managed, readOnly, onClose }: Props) {
  const clusterObjectsService = useService(ClusterObjectsService);
  const gitopsService = useService(GitopsService);
  const guarded = useGuard(managed ? () => gitopsService.guardObject(clusterId, "ConfigMap", namespace, name) : null, [
    clusterId,
    namespace,
    name,
    managed,
  ]);
  const [map, setMap] = useState<ConfigMapContent | null>(null);
  const [draft, setDraft] = useState<Data | null>(null);
  const [checked, setChecked] = useState<Data | null>(null);
  const [selected, setSelected] = useState(firstKey ?? "");
  const [newKey, setNewKey] = useState("");
  const [saved, setSaved] = useState(false);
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

  function show(content: ConfigMapContent) {
    setMap(content);
    setDraft(null);
    setChecked(null);
    setNewKey("");
  }

  function load() {
    return run(async () => show(await clusterObjectsService.configMap(clusterId, namespace, name)));
  }

  useEffect(() => {
    load();
  }, [clusterId, namespace, name]);

  const data = draft ?? map?.data ?? {};
  const keys = Object.keys(data).sort();
  const current = keys.includes(selected) ? selected : keys[0];
  const changes = map && draft ? changesOf(map.data, draft) : {};
  const wanted = newKey.trim();
  const taken = wanted in data || map?.binary.some((key) => key.name === wanted);

  function check() {
    return run(async () => setChecked((await clusterObjectsService.changeConfigMap(clusterId, map!, changes, true)).data));
  }

  function save() {
    return run(async () => {
      show(await clusterObjectsService.changeConfigMap(clusterId, map!, changes, false));
      setSaved(true);
    });
  }

  function addKey() {
    setDraft({ ...data, [wanted]: "" });
    setSelected(wanted);
    setNewKey("");
  }

  function removeKey() {
    const { [current]: _, ...rest } = data;
    setDraft(rest);
  }

  return (
    <Modal title={`${namespace} / ${name}`} onClose={() => onClose(saved)} wide>
      {!map ? (
        error ? <Notice kind="error">{error}</Notice> : <Spinner />
      ) : (
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-2">
            {draft === null ? (
              <>
                {!readOnly && !map.immutable && (
                  <Button size="sm" onClick={() => setDraft(map.data)}>
                    Edit
                  </Button>
                )}
                <Button size="sm" variant="secondary" loading={busy} onClick={load}>
                  Reload
                </Button>
              </>
            ) : checked === null ? (
              <>
                <Button size="sm" loading={busy} disabled={Object.keys(changes).length === 0} onClick={check}>
                  Check and show changes
                </Button>
                <Button size="sm" variant="secondary" disabled={busy} onClick={load}>
                  Cancel
                </Button>
              </>
            ) : (
              <>
                <Button size="sm" variant="danger" loading={busy} onClick={save}>
                  Save to the cluster
                </Button>
                <Button size="sm" variant="secondary" disabled={busy} onClick={() => setChecked(null)}>
                  Back to the text
                </Button>
              </>
            )}
          </div>
          {error && <Notice kind="error">{error}</Notice>}
          {map.immutable && <Notice>This ConfigMap is immutable: it can only be read, or replaced by a new one.</Notice>}
          {draft !== null && (
            <Notice kind="warning">
              The next deploy from the repository can undo this edit. Change it there too. Pods usually need a restart to see the
              new values.
            </Notice>
          )}
          {draft !== null && <FateNotice guarded={guarded} change="edit" />}
          {saved && draft === null && (
            <Notice>Saved. Restart the workloads that use it (Workloads tab), or they may keep the old values.</Notice>
          )}
          {checked ? (
            <Differences before={map.data} after={checked} />
          ) : (
            <>
              <div className="flex flex-wrap items-center gap-2">
                {keys.map((key) => (
                  <Button
                    key={key}
                    size="sm"
                    variant="secondary"
                    className="font-mono"
                    active={key === current}
                    onClick={() => setSelected(key)}
                  >
                    {key}
                    {key in changes && " *"}
                  </Button>
                ))}
                {map.binary.map((key) => (
                  <span key={key.name} className="font-mono text-xs text-muted">
                    {key.name} ({formatBytes(key.bytes)}, binary: not shown and not changed)
                  </span>
                ))}
              </div>
              {current === undefined ? (
                <p className="text-sm text-muted">It has no keys with text.</p>
              ) : (
                <CodeArea
                  className="h-[55vh]"
                  value={data[current]}
                  onChange={
                    draft === null
                      ? undefined
                      : (text) => setDraft({ ...draft, [current]: withLineEndsOf(map.data[current], text) })
                  }
                />
              )}
              {draft !== null && (
                <div className="flex flex-wrap items-center gap-2">
                  <TextField className="w-64" mono placeholder="Name of a new key" value={newKey} onChange={setNewKey} />
                  <Button size="sm" variant="secondary" disabled={!wanted || taken} onClick={addKey}>
                    Add key
                  </Button>
                  {current !== undefined && (
                    <Button size="sm" variant="secondary" className="ml-auto" onClick={removeKey}>
                      Remove {current}
                    </Button>
                  )}
                </div>
              )}
            </>
          )}
        </div>
      )}
    </Modal>
  );
}
