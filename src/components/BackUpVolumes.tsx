import { useState } from "react";
import { useService } from "@/di";
import { BackupService } from "@/services/backup.service";
import { Button } from "@/components/Button";
import { Notice } from "@/components/infra/bits";
import type { VolumeBackup } from "@/types";

function backedUpText({ claim, databases }: VolumeBackup): string {
  return `${claim}: ${databases.join(", ")}`;
}

interface Props {
  clusterId: string;
  /** `namespace/name` */
  claims: string[];
  onBusy?: (busy: boolean) => void;
}

/** Backs up the databases on these volumes, and says what it could not. */
export function BackUpVolumes({ clusterId, claims, onBusy }: Props) {
  const backupService = useService(BackupService);
  const [backups, setBackups] = useState<VolumeBackup[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function backUp() {
    setBusy(true);
    onBusy?.(true);
    setError(null);
    backupService
      .backupVolumes(clusterId, claims)
      .then(setBackups)
      .catch((e) => setError(String(e)))
      .finally(() => {
        setBusy(false);
        onBusy?.(false);
      });
  }

  const saved = backups?.filter(({ databases }) => databases.length > 0) ?? [];
  const notSaved = backups?.filter(({ problem }) => problem) ?? [];
  return (
    <>
      <div className="flex items-center justify-between gap-4">
        <p className="text-sm text-muted">Saves the databases and stored files on it to this computer. What the apps write after that is not in the backup.</p>
        <Button size="sm" variant="secondary" className="shrink-0" loading={busy} onClick={backUp}>
          {backups ? "Back up again" : "Back up first"}
        </Button>
      </div>
      {error && <Notice kind="error">{error}</Notice>}
      {saved.length > 0 && <Notice>{`Backed up:\n${saved.map(backedUpText).join("\n")}`}</Notice>}
      {notSaved.length > 0 && (
        <Notice kind="warning">{`Not backed up:\n${notSaved.map(({ claim, problem }) => `${claim}: ${problem}`).join("\n")}`}</Notice>
      )}
    </>
  );
}
