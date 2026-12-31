import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { WorkloadService } from "@/services/workload.service";
import { Button } from "@/components/Button";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Spinner } from "@/components/Spinner";
import { FateNotice } from "@/components/infra/FateNotice";
import { Notice, td, th } from "@/components/infra/bits";
import { formatAge, formatTime } from "@/lib/format";
import type { Guarded } from "@/lib/gitops";
import type { Revision, Workload } from "@/types";

interface Props {
  clusterId: string;
  workload: Workload;
  guarded: Guarded;
  readOnly: boolean;
}

/** The versions of a Deployment that Kubernetes still has, and the way back to one. */
export function WorkloadVersions({ clusterId, workload, guarded, readOnly }: Props) {
  const workloadService = useService(WorkloadService);
  const [versions, setVersions] = useState<Revision[] | null>(null);
  const [asked, setAsked] = useState<Revision | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => workloadService.listRevisions(clusterId, workload.id).then(setVersions), [clusterId, workload.id]);

  useEffect(() => {
    load().catch((e) => setError(String(e)));
  }, [load]);

  async function goBack(version: Revision) {
    setAsked(null);
    setBusy(true);
    setDone(false);
    setError(null);
    try {
      await workloadService.goBackToRevision(clusterId, workload.id, version.number);
      setDone(true);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex flex-col gap-4">
      {error && <Notice kind="error">{error}</Notice>}
      {done && <Notice>The pods are being replaced. The next deploy brings back its own version.</Notice>}
      {!versions && !error && <Spinner />}
      {versions && (
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Version</th>
              <th className={th}>Images</th>
              <th className={th}>First rolled out</th>
              <th className={th} />
            </tr>
          </thead>
          <tbody>
            {versions.map((version) => (
              <tr key={version.number} className="border-t border-line">
                <td className={td}>{version.number}</td>
                <td className={`${td} font-mono text-xs break-all`}>{version.images.join(", ")}</td>
                <td className={`${td} whitespace-nowrap`} title={formatTime(version.created_at)}>
                  {formatAge(version.created_at)} ago
                </td>
                <td className={`${td} text-right`}>
                  {version.current ? (
                    <span className="text-sm text-muted">runs now</span>
                  ) : (
                    <Button size="sm" variant="danger" disabled={busy || readOnly} onClick={() => setAsked(version)}>
                      Go back
                    </Button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <ConfirmModal
        open={!!asked}
        danger
        title={`Go back to version ${asked?.number}?`}
        message={`Only ${workload.name} goes back, with the settings it had then. The database and the other workloads stay as they are, so the older code must be able to work with them. The next deploy undoes this.`}
        confirmText="Go back"
        onConfirm={() => asked && goBack(asked)}
        onCancel={() => setAsked(null)}
      >
        {guarded.asked && <FateNotice guarded={guarded} change="go_back" />}
      </ConfirmModal>
    </div>
  );
}
