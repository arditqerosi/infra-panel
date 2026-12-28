import { useState } from "react";
import { useService } from "@/di";
import { BackupService } from "@/services/backup.service";
import { Button } from "@/components/Button";
import { Notice } from "@/components/infra/bits";
import { formatBytes } from "@/lib/format";
import type { LostVolume, VolumeBackup } from "@/types";

function backedUpText({ claim, databases }: VolumeBackup): string {
  return `${claim}: ${databases.join(", ")}`;
}

interface Props {
  clusterId: string;
  server: string;
  volumes: LostVolume[];
  startEmpty: boolean;
  onStartEmpty: (startEmpty: boolean) => void;
  onBusy: (busy: boolean) => void;
}

/** The data that goes with a server: saving it first, and what its apps do afterwards. */
export function LostVolumes({ clusterId, server, volumes, startEmpty, onStartEmpty, onBusy }: Props) {
  const backupService = useService(BackupService);
  const [backups, setBackups] = useState<VolumeBackup[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function backUp() {
    setBusy(true);
    onBusy(true);
    setError(null);
    backupService
      .backupVolumes(clusterId, volumes.map(({ claim }) => claim))
      .then(setBackups)
      .catch((e) => setError(String(e)))
      .finally(() => {
        setBusy(false);
        onBusy(false);
      });
  }

  const saved = backups?.filter(({ databases }) => databases.length > 0) ?? [];
  const notSaved = backups?.filter(({ problem }) => problem) ?? [];
  const managed = volumes.filter(({ managed_by }) => managed_by);
  return (
    <>
      <Notice kind="error">
        {`This data is only on ${server} and is deleted:\n${volumes.map(({ claim, size }) => `${claim}, up to ${formatBytes(size)}`).join("\n")}`}
      </Notice>
      <div className="flex items-center justify-between gap-4">
        <p className="text-sm text-muted">Saves the databases on it to this computer. What the apps write after that is not in the backup.</p>
        <Button size="sm" variant="secondary" className="shrink-0" loading={busy} onClick={backUp}>
          {backups ? "Back up again" : "Back up first"}
        </Button>
      </div>
      {error && <Notice kind="error">{error}</Notice>}
      {saved.length > 0 && <Notice>{`Backed up:\n${saved.map(backedUpText).join("\n")}`}</Notice>}
      {notSaved.length > 0 && (
        <Notice kind="warning">{`Not backed up:\n${notSaved.map(({ claim, problem }) => `${claim}: ${problem}`).join("\n")}`}</Notice>
      )}
      <div className="flex flex-col gap-2">
        <p className="text-sm">What should the apps that use this data do afterwards?</p>
        <div className="flex flex-wrap gap-2">
          <Button variant="secondary" active={!startEmpty} aria-pressed={!startEmpty} onClick={() => onStartEmpty(false)}>
            Stay stopped
          </Button>
          <Button variant="secondary" active={startEmpty} aria-pressed={startEmpty} onClick={() => onStartEmpty(true)}>
            Start again with an empty disk
          </Button>
        </div>
        <p className="text-xs text-muted">
          {startEmpty
            ? "They start on another server without their data. Put a backup back under Data."
            : "They wait until you delete their storage claims yourself."}
        </p>
      </div>
      {startEmpty && managed.length > 0 && (
        <Notice kind="warning">{`These are left alone, because something else looks after them:\n${managed.map(({ claim, managed_by }) => `${claim} (${managed_by})`).join("\n")}`}</Notice>
      )}
    </>
  );
}
