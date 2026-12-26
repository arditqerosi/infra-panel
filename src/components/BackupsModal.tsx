import { useCallback, useEffect, useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Pagination } from "@/components/Pagination";
import { Spinner } from "@/components/Spinner";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice, td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import type { Backup, BackupList, Project } from "@/types";

const REASONS: Record<Backup["reason"], string> = {
  manual: "by hand",
  schedule: "on schedule",
  deploy: "before a deploy",
  restore: "before a restore",
};

interface Props {
  project: Project;
  onClose: () => void;
}

export function BackupsModal({ project, onClose }: Props) {
  const [list, setList] = useState<BackupList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  /** What runs now; everything else waits for it. */
  const [busy, setBusy] = useState<string | null>(null);
  const [restoring, setRestoring] = useState<Backup | null>(null);
  const [typed, setTyped] = useState("");
  const [deleting, setDeleting] = useState<Backup | null>(null);
  const pages = usePaged(list?.backups ?? [], 10);

  const load = useCallback(() => api.listBackups(project.id).then(setList), [project.id]);

  useEffect(() => {
    load().catch((e) => setError(String(e)));
  }, [load]);

  async function run(name: string, action: () => Promise<string | null>) {
    setBusy(name);
    setError(null);
    setDone(null);
    try {
      setDone(await action());
    } catch (e) {
      setError(String(e));
    }
    // After a failure too: a failed restore still made a backup.
    await load().catch((e) => setError((old) => old ?? String(e)));
    setBusy(null);
  }

  function restore(backup: Backup) {
    setRestoring(null);
    setTyped("");
    run(backup.path, async () => {
      await api.restoreBackup(project.id, backup.service, backup.database, backup.file);
      return `${backup.database} is back to ${formatTime(backup.at)}. What it held before was backed up first. Restart the app's containers if they keep old data in memory.`;
    });
  }

  return (
    <Modal title={`Backups · ${project.name}`} onClose={onClose} wide>
      <div className="flex flex-col gap-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <p className="text-sm text-muted">
            {list && list.databases.length > 0
              ? `Databases: ${list.databases.map((d) => `${d.name} (${d.service})`).join(", ")}.`
              : "PostgreSQL, MySQL and MariaDB containers of this project."}{" "}
            {project.backup_copy_to
              ? "Backups made by hand or on schedule are also copied to a second place."
              : "Backups are kept on the same server only. Set a place for copies on the project's Edit page."}
          </p>
          <div className="flex flex-wrap gap-2">
            {project.backup_copy_to === "local" && (
              <Button size="sm" variant="secondary" onClick={() => api.openBackupFolder().catch((e) => setError(String(e)))}>
                Show copies
              </Button>
            )}
            <Button
              size="sm"
              loading={busy === "backup"}
              disabled={!!busy || !list?.databases.length}
              onClick={() =>
                run("backup", async () => {
                  const count = await api.backupNow(project.id);
                  return count === 1 ? "1 database backed up." : `${count} databases backed up.`;
                })
              }
            >
              Back up now
            </Button>
          </div>
        </div>

        {error && <Notice kind="error">{error}</Notice>}
        {done && <Notice>{done}</Notice>}
        {project.backup_schedule && (
          <p className="text-sm text-muted">
            Scheduled {project.backup_schedule === "daily" ? "every day" : "every Monday"} at{" "}
            {String(project.backup_hour).padStart(2, "0")}:00.{" "}
            {list?.schedule?.done_at ? `Last one ${formatTime(list.schedule.done_at)}.` : "None made yet."}
          </p>
        )}
        {list?.schedule?.error && (
          <Notice kind="error">
            The scheduled backup of {formatTime(list.schedule.tried_at)} failed: {list.schedule.error}
          </Notice>
        )}
        {list?.copies_error && <Notice kind="warning">The copies cannot be listed: {list.copies_error}</Notice>}
        {list?.databases_error && <Notice kind="warning">{list.databases_error}</Notice>}
        {list && !list.databases_error && list.databases.length === 0 && (
          <Notice kind="warning">No running database container was found in this project.</Notice>
        )}

        {!list && !error && <Spinner />}
        {list?.backups.length === 0 && <p className="text-sm text-muted">No backups yet.</p>}
        {list && list.backups.length > 0 && (
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Database</th>
                <th className={th}>Made</th>
                <th className={th}>Size</th>
                <th className={th}>Kept</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {pages.shown.map((backup) => (
                <tr key={backup.path} className="border-t border-line">
                  <td className={td}>
                    {backup.database} <span className="text-muted">({backup.service})</span>
                  </td>
                  <td className={td} title={formatTime(backup.at)}>
                    {formatAge(backup.at)} ago, {REASONS[backup.reason]}
                  </td>
                  <td className={td}>{formatBytes(backup.bytes)}</td>
                  <td className={td}>
                    {!backup.on_server ? "copy only" : backup.copied ? "server and copy" : "server"}
                  </td>
                  <td className={`${td} text-right`}>
                    <div className="flex flex-wrap justify-end gap-1.5">
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={!!busy || !backup.on_server}
                        title={backup.on_server ? undefined : "It is no longer on the server. A restore puts it back there first."}
                        onClick={() =>
                          run("download", async () =>
                            (await api.downloadFile(project.server_id, backup.path)) ? "Downloaded." : null,
                          )
                        }
                      >
                        Download
                      </Button>
                      <Button
                        size="sm"
                        variant="danger"
                        loading={busy === backup.path}
                        disabled={!!busy}
                        onClick={() => setRestoring(backup)}
                      >
                        Restore
                      </Button>
                      <Button size="sm" variant="secondary" disabled={!!busy} onClick={() => setDeleting(backup)}>
                        Delete
                      </Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <Pagination {...pages.pager} />
      </div>

      {restoring && (
        <Modal
          title={`Restore ${restoring.database}?`}
          onClose={() => {
            setRestoring(null);
            setTyped("");
          }}
        >
          <form
            className="flex flex-col gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              if (typed === restoring.database) restore(restoring);
            }}
          >
            <Notice kind="warning">
              Everything written to {restoring.database} ({restoring.service}) after {formatTime(restoring.at)} goes away.
              The database is backed up first, so this can be undone. The app may show errors while it runs.
            </Notice>
            <TextField label={`Type ${restoring.database} to continue`} value={typed} onChange={setTyped} mono />
            <Button type="submit" variant="danger" disabled={typed !== restoring.database} className="self-end">
              Restore
            </Button>
          </form>
        </Modal>
      )}

      <ConfirmModal
        open={!!deleting}
        danger
        title="Delete this backup?"
        message={deleting ? `${deleting.database} (${deleting.service}), made ${formatTime(deleting.at)}${deleting.copied ? ", with its copy" : ""}. This cannot be undone.` : ""}
        confirmText="Delete"
        onConfirm={() => {
          const backup = deleting;
          setDeleting(null);
          if (backup) {
            run("delete", async () => {
              await api.deleteBackup(project.id, backup.service, backup.database, backup.file);
              return null;
            });
          }
        }}
        onCancel={() => setDeleting(null)}
      />
    </Modal>
  );
}
