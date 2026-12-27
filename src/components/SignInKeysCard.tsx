import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { ServerUpkeepService } from "@/services/server-upkeep.service";
import { Form } from "@/components/Form";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Spinner } from "@/components/Spinner";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { SignInKey } from "@/types";

/** Whose keys open a server. */
export function SignInKeysCard({ serverId, username }: { serverId: string; username: string }) {
  const serverUpkeepService = useService(ServerUpkeepService);
  const [keys, setKeys] = useState<SignInKey[] | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<SignInKey | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = useCallback(
    async (action?: () => Promise<unknown>) => {
      setBusy(true);
      setError(null);
      try {
        await action?.();
        setKeys(await serverUpkeepService.listSignInKeys(serverId));
      } catch (e) {
        setError(String(e));
      } finally {
        setBusy(false);
      }
    },
    [serverId],
  );

  useEffect(() => {
    run();
  }, [run]);

  return (
    <Card className="p-5">
      <SectionTitle
        right={
          <Button size="sm" variant="secondary" onClick={() => setAdding(adding === null ? "" : null)}>
            {adding === null ? "Add key" : "Cancel"}
          </Button>
        }
      >
        Keys that can sign in as {username}
      </SectionTitle>
      {error && (
        <div className="mb-3">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
      {adding !== null && (
        <Form
          className="mb-4 flex flex-col gap-3"
          onSubmit={() => {
            run(async () => {
              await serverUpkeepService.addSignInKey(serverId, adding);
              setAdding(null);
            });
          }}
        >
          <TextField
            label="Public key"
            mono
            rows={3}
            value={adding}
            onChange={setAdding}
            placeholder="ssh-ed25519 AAAA… name@computer"
            hint={`The content of the file that ends in .pub. Its owner can then do everything on the server that ${username} can.`}
            required
          />
          <Button type="submit" size="sm" loading={busy} className="self-end">
            Add
          </Button>
        </Form>
      )}
      {!keys && !error && <Spinner />}
      {keys?.length === 0 && <p className="text-sm text-muted">No keys: this user signs in with a password only.</p>}
      <ul className="flex flex-col">
        {keys?.map((key, index) => (
          <li key={`${key.fingerprint} ${index}`} className="flex flex-wrap items-center gap-3 border-t border-line py-3 first:border-0">
            <div className="min-w-0 flex-[1_1_16rem]">
              <p className="text-sm font-medium text-ink">{key.comment || "No name"}</p>
              <p className="break-all font-mono text-xs text-muted">
                {key.kind} {key.fingerprint}
              </p>
            </div>
            {key.ours ? (
              <span className="rounded-full bg-busybg px-2.5 py-1 text-xs font-semibold text-busyink">used by this app</span>
            ) : (
              <Button size="sm" variant="danger" disabled={busy} onClick={() => setDeleting(key)}>
                Remove
              </Button>
            )}
          </li>
        ))}
      </ul>
      <ConfirmModal
        open={!!deleting}
        danger
        title={`Remove the key ${deleting?.comment || deleting?.fingerprint || ""}?`}
        message={`Whoever uses this key can no longer sign in as ${username} with it. That can be a colleague, a CI job or a backup. Connections that are open now stay open.`}
        confirmText="Remove"
        onConfirm={() => {
          if (deleting) run(() => serverUpkeepService.deleteSignInKey(serverId, deleting.fingerprint));
          setDeleting(null);
        }}
        onCancel={() => setDeleting(null)}
      />
    </Card>
  );
}
