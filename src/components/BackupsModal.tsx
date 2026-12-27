import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { BackupService } from "@/services/backup.service";
import { FileService } from "@/services/file.service";
import { BackupTable } from "@/components/BackupTable";
import { Button } from "@/components/Button";
import { Spinner } from "@/components/Spinner";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { Backup, BackupList, Project } from "@/types";

interface Props {
  project: Project;
  onClose: () => void;
}

export function BackupsModal({ project, onClose }: Props) {
  const backupService = useService(BackupService);
  const fileService = useService(FileService);
  const [list, setList] = useState<BackupList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  /** What runs now; everything else waits for it. */
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(() => backupService.listBackups(project.id).then(setList), [project.id]);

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
    run(backup.path, async () => {
      await backupService.restoreBackup(project.id, backup.service, backup.database, backup.file);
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
              : "PostgreSQL, MySQL, MariaDB, MongoDB, Redis, SQLite, SQL Server and Oracle in the containers of this project."}{" "}
            {project.backup_copy_to
              ? "Backups made by hand or on schedule are also copied to a second place."
              : "Backups are kept on the same server only. Set a place for copies on the project's Edit page."}
          </p>
          <div className="flex flex-wrap gap-2">
            {project.backup_copy_to === "local" && (
              <Button size="sm" variant="secondary" onClick={() => backupService.openBackupFolder().catch((e) => setError(String(e)))}>
                Show copies
              </Button>
            )}
            <Button
              size="sm"
              loading={busy === "backup"}
              disabled={!!busy || !list?.databases.length}
              onClick={() =>
                run("backup", async () => {
                  const count = await backupService.backupNow(project.id);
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
          <Notice kind="warning">No database that can be backed up is running in this project.</Notice>
        )}

        {list && list.not_covered.length > 0 && <Notice kind="warning">Not backed up:{"\n"}{list.not_covered.join("\n")}</Notice>}
        {!list && !error && <Spinner />}
        {list && (
          <BackupTable
            backups={list.backups}
            busy={busy}
            kept={(backup) => (!backup.on_server ? "copy only" : backup.copied ? "server and copy" : "server")}
            onDownload={(backup) =>
              run("download", async () => ((await fileService.downloadFile(project.server_id, backup.path)) ? "Downloaded." : null))
            }
            onRestore={restore}
            onDelete={(backup) =>
              run("delete", async () => {
                await backupService.deleteBackup(project.id, backup.service, backup.database, backup.file);
                return null;
              })
            }
          />
        )}
      </div>
    </Modal>
  );
}
