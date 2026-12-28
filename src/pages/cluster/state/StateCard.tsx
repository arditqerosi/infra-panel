import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { StateService } from "@/services/state.service";
import { ServerService } from "@/services/server.service";
import { REASONS } from "@/components/BackupTable";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Pagination } from "@/components/Pagination";
import { ScheduleFields } from "@/components/ScheduleFields";
import { Spinner } from "@/components/Spinner";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { RestoreStateModal } from "@/pages/cluster/state/RestoreStateModal";
import type { Backup, Cluster, Server, StateCopies, StateSettings } from "@/types";

const kept = ({ on_server, copied }: Backup) => (!on_server ? "copy only" : copied ? "here and copy" : "this computer");

/** Copies of the settings and secrets of a cluster that this app created. */
export function StateCard({ cluster }: { cluster: Cluster }) {
  const stateService = useService(StateService);
  const serverService = useService(ServerService);
  const [list, setList] = useState<StateCopies | null>(null);
  const [servers, setServers] = useState<Server[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState<Backup | null>(null);
  const [restoring, setRestoring] = useState<Backup | null>(null);
  const pages = usePaged(list?.copies ?? [], 5);

  const load = useCallback(() => stateService.list(cluster.id).then(setList), [cluster.id]);
  useEffect(() => {
    load().catch((e) => setError(String(e)));
    serverService.listServers().then(setServers).catch(() => {});
  }, [load]);

  async function run(work: Promise<void>) {
    setBusy(true);
    setError(null);
    await work.catch((e) => setError(String(e)));
    // After a failure too: the copy can be here and only not in the second place.
    await load().catch((e) => setError((old) => old ?? String(e)));
    setBusy(false);
  }

  function change(settings: Partial<StateSettings>) {
    if (!list) return;
    const next = { ...list.settings, ...settings };
    setList({ ...list, settings: next });
    setError(null);
    stateService.setSettings(cluster.id, next).catch((e) => {
      setError(String(e));
      setList(list);
    });
  }

  if (!list) return error ? <Notice kind="error">{error}</Notice> : <Spinner />;
  if (!list.possible) return null;
  return (
    <Card flat className="flex flex-col gap-4">
      <SectionTitle
        right={
          <Button size="sm" loading={busy} onClick={() => run(stateService.copyNow(cluster.id))}>
            Copy now
          </Button>
        }
      >
        Cluster state
      </SectionTitle>
      <p className="text-sm text-muted">
        All settings and secrets of the cluster, needed if every control server is lost. Databases and files of your apps are not in it. The copies are encrypted. Their key is in the keychain of this
        computer and in the file of “Move to another computer”: without it they cannot be opened.
      </p>
      {error && <Notice kind="error">{error}</Notice>}
      {list.copies_error && <Notice kind="warning">The second place cannot be read: {list.copies_error}</Notice>}
      {list.state?.error && (
        <Notice kind="error">
          The scheduled copy of {formatTime(list.state.tried_at)} failed: {list.state.error}
        </Notice>
      )}
      <div className="grid items-end gap-4 sm:grid-cols-3">
        <ScheduleFields value={list.settings} servers={servers} labels={{ schedule: "Scheduled copy", copyTo: "Copy also to" }} onChange={change} />
      </div>
      <p className="text-sm text-muted">Made while this app runs, and before servers are added or removed. The last 30 scheduled ones are kept.</p>
      {list.copies.length === 0 ? (
        <p className="text-sm text-muted">No copies yet.</p>
      ) : (
        <>
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Made</th>
                <th className={th}>Size</th>
                <th className={th}>Kept</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {pages.shown.map((copy) => (
                <tr key={copy.file} className="border-t border-line">
                  <td className={td} title={formatTime(copy.at)}>
                    {formatAge(copy.at)} ago, {REASONS[copy.reason]}
                  </td>
                  <td className={td}>{formatBytes(copy.bytes)}</td>
                  <td className={td}>{kept(copy)}</td>
                  <td className={`${td} text-right`}>
                    <div className="flex flex-wrap justify-end gap-1.5">
                      <Button size="sm" variant="secondary" disabled={busy} onClick={() => setRestoring(copy)}>
                        How to restore
                      </Button>
                      <Button size="sm" variant="secondary" disabled={busy} onClick={() => setDeleting(copy)}>
                        Delete
                      </Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pagination {...pages.pager} />
        </>
      )}
      {restoring && <RestoreStateModal cluster={cluster} copy={restoring} servers={servers} onClose={() => setRestoring(null)} />}
      <ConfirmModal
        open={!!deleting}
        danger
        title="Delete this copy?"
        message={deleting ? `The state of ${cluster.name}, copied ${formatTime(deleting.at)}${deleting.copied ? ", also in the second place" : ""}. This cannot be undone.` : ""}
        confirmText="Delete"
        onConfirm={() => {
          if (deleting) run(stateService.delete(cluster.id, deleting.file));
          setDeleting(null);
        }}
        onCancel={() => setDeleting(null)}
      />
    </Card>
  );
}
