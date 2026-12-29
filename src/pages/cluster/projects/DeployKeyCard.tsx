import { useState } from "react";
import { useService } from "@/di";
import { SharingService } from "@/services/sharing.service";
import { Button, Card, ConfirmModal, Select } from "@/components";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import type { Cluster } from "@/types";

const DAYS = [30, 90, 365].map((days) => ({ value: String(days), label: `${days} days` }));

/** A kubeconfig for deploys outside this app, such as from CI, that reaches this project only. */
export function DeployKeyCard({ cluster }: { cluster: Cluster }) {
  const sharingService = useService(SharingService);
  const [changes, setChanges] = useState(0);
  const { data: key, error: loadError } = useLoad(() => sharingService.key(cluster.id), [cluster.id, changes]);
  const [days, setDays] = useState("30");
  const [busy, setBusy] = useState(false);
  const [ending, setEnding] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    action()
      .then(() => setChanges((n) => n + 1))
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  }

  return (
    <Card flat>
      <SectionTitle>Deploy key</SectionTitle>
      <div className="flex flex-col gap-4">
        <p className="text-sm text-muted">
          A kubeconfig file for deploys from somewhere else, such as CI. It works only in the namespaces of this project, but there it can read every password. Keep it like one, and never put it in git. The app itself does not need it.
        </p>
        {!key ? (
          <Loading error={loadError} />
        ) : (
          <>
            {key.open.length > 0 && (
              <Notice kind="warning">
                {`In ${key.open.join(", ")} a pod may take over its server. Whoever has a key could reach the other projects that way. To close it, check first that your pods allow it:\n${key.open
                  .map((name) => `kubectl label --dry-run=server --overwrite namespace ${name} pod-security.kubernetes.io/enforce=baseline`)
                  .join("\n")}\nIf it names no pod, run it again without --dry-run=server.`}
              </Notice>
            )}
            <p className="text-sm text-ink">{!key.until ? "There is no key." : new Date(key.until) > new Date() ? `The newest key works until ${formatTime(key.until)}.` : `The newest key ended on ${formatTime(key.until)}.`}</p>
            {!cluster.read_only && (
              <div className="flex flex-wrap items-end gap-3">
                <Select label="Works for" value={days} onChange={setDays} options={DAYS} />
                <Button loading={busy} onClick={() => run(() => sharingService.createKey(cluster.id, Number(days)))}>
                  Make a key
                </Button>
                {key.until && (
                  <Button variant="danger" disabled={busy} onClick={() => setEnding(true)}>
                    End all keys
                  </Button>
                )}
              </div>
            )}
          </>
        )}
        {error && <Notice kind="error">{error}</Notice>}
      </div>
      <ConfirmModal
        open={ending}
        danger
        title={`End all deploy keys of ${cluster.name}?`}
        message="Every key made here stops working at once. Deploys that use one fail until they get a new key. What runs goes on."
        confirmText="End all keys"
        onConfirm={() => {
          setEnding(false);
          run(() => sharingService.endKeys(cluster.id));
        }}
        onCancel={() => setEnding(false)}
      />
    </Card>
  );
}
