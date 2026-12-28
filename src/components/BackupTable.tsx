import { useState } from "react";
import { Form } from "@/components/Form";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Pagination } from "@/components/Pagination";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice, td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import type { Backup } from "@/types";

export const REASONS: Record<Backup["reason"], string> = {
  manual: "by hand",
  schedule: "on schedule",
  deploy: "before a deploy",
  restore: "before a restore",
  change: "before servers changed",
};

interface Props {
  backups: Backup[];
  /** What runs now, a backup's path while it is restored; everything else waits for it. */
  busy: string | null;
  /** Where a backup is, in words. */
  kept: (backup: Backup) => string;
  readOnly?: boolean;
  onDownload?: (backup: Backup) => void;
  onRestore: (backup: Backup) => void;
  onDelete: (backup: Backup) => void;
}

/** The backups of a project or a cluster, with the questions before a restore and a delete. */
export function BackupTable({ backups, busy, kept, readOnly, onDownload, onRestore, onDelete }: Props) {
  const [restoring, setRestoring] = useState<Backup | null>(null);
  const [typed, setTyped] = useState("");
  const [deleting, setDeleting] = useState<Backup | null>(null);
  const pages = usePaged(backups, 10);

  function close() {
    setRestoring(null);
    setTyped("");
  }

  if (backups.length === 0) return <p className="text-sm text-muted">No backups yet.</p>;
  return (
    <>
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Name</th>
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
                {kept(backup)}
              </td>
              <td className={`${td} text-right`}>
                <div className="flex flex-wrap justify-end gap-1.5">
                  {onDownload && (
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={!!busy || !backup.on_server}
                      title={backup.on_server ? undefined : "It is no longer on the server. A restore puts it back there first."}
                      onClick={() => onDownload(backup)}
                    >
                      Download
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="danger"
                    loading={busy === backup.path}
                    disabled={!!busy || readOnly}
                    title={readOnly ? "This cluster is read-only" : undefined}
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
      <Pagination {...pages.pager} />

      {restoring && (
        <Modal
          title={`Restore ${restoring.database}?`}
          onClose={close}
        >
          <Form
            className="flex flex-col gap-4"
            onSubmit={() => {
              if (typed === restoring.database) {
                onRestore(restoring);
                close();
              }
            }}
          >
            <Notice kind="warning">
              Everything written to {restoring.database} ({restoring.service}) after {formatTime(restoring.at)} goes away.
              What it holds now is backed up first, so this can be undone. The app may show errors while it runs.
            </Notice>
            <TextField label={`Type ${restoring.database} to continue`} value={typed} onChange={setTyped} mono />
            <Button type="submit" variant="danger" disabled={typed !== restoring.database} className="self-end">
              Restore
            </Button>
          </Form>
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
          if (backup) onDelete(backup);
        }}
        onCancel={() => setDeleting(null)}
      />
    </>
  );
}
