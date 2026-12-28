import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Button } from "@/components/Button";
import { Loading } from "@/components/Loading";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { PostgresGuide } from "@/pages/cluster/outage/PostgresGuide";
import { formatAge } from "@/lib/format";
import type { KeepAlive } from "@/types";

const SERVERS_NEEDED = 3;

function serversText({ servers }: KeepAlive): string {
  return `Needs ${SERVERS_NEEDED} servers that take apps. You have ${servers}.`;
}

function backupText({ backup, schedule }: KeepAlive): string {
  const last = backup ? `The last backup is ${formatAge(backup)} old.` : "There is no backup by this app.";
  return schedule ? last : `${last} No schedule is set.`;
}

function Way({ title, tag, children }: { title: string; tag?: string; children: string[] }) {
  return (
    <li className="border-t border-line py-3">
      <p className="font-semibold text-ink">
        {title}
        {tag && <span className="ml-2 text-sm font-medium text-fineink">{tag}</span>}
      </p>
      {children.map((text) => (
        <p key={text} className="mt-1 text-sm text-muted">
          {text}
        </p>
      ))}
    </li>
  );
}

interface Props {
  clusterId: string;
  /** The key of the finding. */
  item: string;
  onClose: () => void;
}

/** What helps data that is on one server only. The app changes nothing here. */
export function KeepAliveModal({ clusterId, item, onClose }: Props) {
  const clusterService = useService(ClusterService);
  const [guide, setGuide] = useState<KeepAlive | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    setBusy(true);
    setError(null);
    clusterService
      .keepAliveGuide(clusterId, item)
      .then(setGuide)
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  }, [clusterId, item]);
  useEffect(load, [load]);

  const postgres = guide?.kind === "postgres";
  return (
    <Modal title={guide ? `Keep ${guide.name} alive` : "Keep it alive"} onClose={onClose} wide>
      <div className="flex flex-col gap-5">
        {error && <Notice kind="error">{error}</Notice>}
        {!guide && !error && <Loading />}
        {guide && (
          <>
            <ul>
              {postgres && (
                <Way title="The database copies itself" tag="Recommended">
                  {[
                    "Three copies on three servers. When the main one dies, another takes over by itself. CloudNativePG does this, and it is free.",
                    `${serversText(guide)} It takes three times the disk space.`,
                  ]}
                </Way>
              )}
              <Way title="Storage that copies itself">
                {[
                  postgres
                    ? "Longhorn keeps each volume on several servers. It is slower than a local disk, and not advised for PostgreSQL."
                    : "Longhorn keeps each volume on several servers, and is free. It is slower than a local disk. This app does not install it.",
                  `${serversText(guide)} Each with 4 CPUs and 4 GB of memory${guide.small.length > 0 ? `. Too small: ${guide.small.join(", ")}.` : "."}`,
                ]}
              </Way>
              <Way title="Backups only" tag={guide.schedule ? "Today" : undefined}>
                {["After a loss you put the newest backup back by hand. What was written since then is gone.", backupText(guide)]}
              </Way>
            </ul>
            {guide.kind && !postgres && (
              <Notice>It can be set up to keep copies on other servers, but this app has no tested steps for that. Keep a schedule for its backups.</Notice>
            )}
            {!guide.kind && <Notice>This app found no database or file store in it that it can back up. Copy its files yourself.</Notice>}
            {guide.postgres_error && <Notice kind="error">{`The database could not be read, so there are no steps:\n${guide.postgres_error}`}</Notice>}
            {guide.postgres && <PostgresGuide clusterId={clusterId} claims={guide.claims} steps={guide.postgres} />}
          </>
        )}
        <Button size="sm" variant="secondary" className="self-start" loading={busy && guide !== null} onClick={load}>
          Check again
        </Button>
      </div>
    </Modal>
  );
}
