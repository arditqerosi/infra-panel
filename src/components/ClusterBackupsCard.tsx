import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { BackupService } from "@/services/backup.service";
import { ServerService } from "@/services/server.service";
import { BackupTable } from "@/components/BackupTable";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Select } from "@/components/Select";
import { Spinner } from "@/components/Spinner";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { Backup, BackupSchedule, Cluster, ClusterBackups, ClusterBackupSettings, Server } from "@/types";

const HOURS = Array.from({ length: 24 }, (_, hour) => ({ value: String(hour), label: `${String(hour).padStart(2, "0")}:00` }));

export function ClusterBackupsCard({ cluster }: { cluster: Cluster }) {
  const backupService = useService(BackupService);
  const serverService = useService(ServerService);
  const [list, setList] = useState<ClusterBackups | null>(null);
  const [servers, setServers] = useState<Server[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(() => backupService.listClusterBackups(cluster.id).then(setList), [cluster.id]);

  useEffect(() => {
    load().catch((e) => setError(String(e)));
    serverService.listServers().then(setServers).catch(() => {});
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

  function change(settings: Partial<ClusterBackupSettings>) {
    if (!list) return;
    const next = { ...list.settings, ...settings };
    setList({ ...list, settings: next });
    setError(null);
    backupService.setClusterBackupSettings(cluster.id, next).catch((e) => {
      setError(String(e));
      setList(list);
    });
  }

  const restore = (backup: Backup) =>
    run(backup.path, async () => {
      await backupService.restoreClusterBackup(cluster.id, backup.service, backup.database, backup.file);
      return `${backup.database} is back to ${formatTime(backup.at)}. What it held before was backed up first. Restart the app's workloads if they keep old data in memory.`;
    });

  const settings = list?.settings;
  return (
    <Card flat className="flex flex-col gap-4">
      <SectionTitle
        right={
          <div className="flex gap-2">
            <Button size="sm" variant="secondary" onClick={() => backupService.openBackupFolder().catch((e) => setError(String(e)))}>
              Show files
            </Button>
            <Button
              size="sm"
              loading={busy === "backup"}
              disabled={!!busy || !list?.databases.length}
              onClick={() =>
                run("backup", async () => {
                  const count = await backupService.backupClusterNow(cluster.id);
                  return count === 1 ? "1 database backed up." : `${count} databases backed up.`;
                })
              }
            >
              Back up now
            </Button>
          </div>
        }
      >
        Database backups
      </SectionTitle>
      {error && <Notice kind="error">{error}</Notice>}
      {done && <Notice>{done}</Notice>}
      {!list && !error && <Spinner />}
      {list && settings && (
        <>
          <p className="text-sm text-muted">
            {list.databases.length > 0
              ? `Databases: ${list.databases.map((d) => `${d.name} (${d.service})`).join(", ")}.`
              : "PostgreSQL, MySQL, MariaDB, MongoDB, Redis, SQLite, SQL Server and Oracle in the pods of this cluster."}{" "}
            Backups are kept on this computer, not in the cluster: they would be lost with it.
          </p>
          {list.databases_error && <Notice kind="warning">{list.databases_error}</Notice>}
          {!list.databases_error && list.databases.length === 0 && (
            <Notice kind="warning">No database that can be backed up is running in this cluster.</Notice>
          )}
          {list.not_covered.length > 0 && <Notice kind="warning">Not backed up:{"\n"}{list.not_covered.join("\n")}</Notice>}
          {list.copies_error && <Notice kind="warning">The copies cannot be listed: {list.copies_error}</Notice>}
          {list.state?.error && (
            <Notice kind="error">
              The scheduled backup of {formatTime(list.state.tried_at)} failed: {list.state.error}
            </Notice>
          )}

          <div className="grid items-end gap-4 sm:grid-cols-4">
            <Select
              label="Scheduled backup"
              value={settings.schedule ?? ""}
              onChange={(value) => change({ schedule: (value || null) as BackupSchedule | null })}
              options={[
                { value: "", label: "Off" },
                { value: "daily", label: "Every day" },
                { value: "weekly", label: "Every Monday" },
              ]}
            />
            {settings.schedule && (
              <Select label="At" value={String(settings.hour)} onChange={(hour) => change({ hour: Number(hour) })} options={HOURS} />
            )}
            <Select
              label="Copy backups to"
              value={settings.copy_to ?? ""}
              onChange={(value) => change({ copy_to: value || null })}
              options={[{ value: "", label: "Nowhere" }, ...servers.map((server) => ({ value: server.id, label: server.name }))]}
            />
            <Button
              variant="secondary"
              active={settings.before_deploy}
              aria-pressed={settings.before_deploy}
              title="If a backup fails, nothing is deployed"
              onClick={() => change({ before_deploy: !settings.before_deploy })}
            >
              Before a deploy: {settings.before_deploy ? "on" : "off"}
            </Button>
          </div>
          {settings.schedule && (
            <p className="text-sm text-muted">
              Made while this app runs. A time that passed while the computer slept is made up for when it wakes.{" "}
              {list.state?.done_at ? `Last one ${formatTime(list.state.done_at)}.` : "None made yet."}
            </p>
          )}

          <BackupTable
            backups={list.backups}
            busy={busy}
            readOnly={cluster.read_only}
            kept={(backup) => (!backup.on_server ? "copy only" : backup.copied ? "here and copy" : "this computer")}
            onRestore={restore}
            onDelete={(backup) =>
              run("delete", async () => {
                await backupService.deleteClusterBackup(cluster.id, backup.service, backup.database, backup.file);
                return null;
              })
            }
          />
        </>
      )}
    </Card>
  );
}
