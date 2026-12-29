import { useState } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Button } from "@/components";
import { Form } from "@/components/Form";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { sourceTrouble } from "@/lib/packageNews";
import { useAction } from "@/lib/useAction";
import type { ChartSource } from "@/types";

interface Props {
  sources: ChartSource[];
  onChanged: (sources: ChartSource[]) => void;
}

function AddSource({ onAdded, onCancel }: { onAdded: (sources: ChartSource[]) => void; onCancel: () => void }) {
  const packagesService = useService(PackagesService);
  const { busy, error, run } = useAction();
  const [address, setAddress] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  return (
    <Form
      className="mt-4 max-w-xl space-y-4"
      error={error}
      submitText="Add source"
      busyText="Asking it…"
      busy={busy}
      onCancel={onCancel}
      onSubmit={() => run(async () => onAdded(await packagesService.addSource(address, username, password)))}
    >
      <TextField
        label="Address"
        placeholder="https://charts.example.com"
        required
        mono
        value={address}
        onChange={setAddress}
        hint="The documentation of a program names it, often after “helm repo add”. For a chart in a registry: oci://ghcr.io/example/chart."
      />
      <div className="flex flex-wrap gap-4">
        <TextField className="flex-1 min-w-40" label="User name" note="optional" value={username} onChange={setUsername} />
        <TextField
          className="flex-1 min-w-40"
          label="Password or token"
          note="optional"
          type="password"
          value={password}
          onChange={setPassword}
          hint="Kept in the keychain of this computer."
        />
      </div>
    </Form>
  );
}

/** Where packages come from. The list is of this app, not of the cluster. */
export function SourcesCard({ sources, onChanged }: Props) {
  const packagesService = useService(PackagesService);
  const { busy, error, run } = useAction();
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);

  const look = () => run(async () => onChanged(await packagesService.listSources(true)));
  const remove = (id: string) =>
    run(async () => {
      await packagesService.removeSource(id);
      setRemoving(null);
      onChanged(sources.filter((source) => source.id !== id));
    });

  return (
    <section>
      <SectionTitle
        right={
          <div className="flex gap-2">
            {sources.length > 0 && (
              <Button size="sm" variant="secondary" loading={busy} onClick={look}>
                Look for newer versions
              </Button>
            )}
            {!adding && (
              <Button size="sm" variant="secondary" onClick={() => setAdding(true)}>
                Add a source
              </Button>
            )}
          </div>
        }
      >
        Where packages come from
      </SectionTitle>
      <p className="text-sm text-muted">The app asks these addresses once a day for newer versions. It never updates by itself.</p>
      {error && (
        <div className="mt-4">
          <Notice kind="error">{error}</Notice>
        </div>
      )}
      {sources.length > 0 && (
        <div className="mt-4 overflow-x-auto">
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Address</th>
                <th className={th}>Charts</th>
                <th className={th}>Newest is from</th>
                <th className={th}>Asked</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {sources.map((source) => {
                const trouble = sourceTrouble(source);
                return (
                  <tr key={source.id} className="border-t border-line">
                    <td className={`${td} max-w-md`}>
                      <span className="break-all">{source.address}</span>
                      {source.username && <span className="block text-xs text-muted">Signed in as {source.username}</span>}
                      {trouble && <span className="block text-xs text-warnink">{trouble}</span>}
                    </td>
                    <td className={td}>{source.charts.length}</td>
                    <td className={td}>{formatTime(source.newest_at)}</td>
                    <td className={td}>{formatTime(source.looked_at)}</td>
                    <td className={`${td} text-right whitespace-nowrap`}>
                      {removing === source.id ? (
                        <>
                          <Button size="sm" variant="danger" loading={busy} onClick={() => remove(source.id)}>
                            Remove from the list
                          </Button>{" "}
                          <Button size="sm" variant="secondary" onClick={() => setRemoving(null)}>
                            Keep
                          </Button>
                        </>
                      ) : (
                        <Button
                          size="sm"
                          variant="secondary"
                          aria-label={`Remove ${source.address}`}
                          onClick={() => setRemoving(source.id)}
                        >
                          Remove
                        </Button>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {adding && (
        <AddSource
          onCancel={() => setAdding(false)}
          onAdded={(all) => {
            setAdding(false);
            onChanged(all);
          }}
        />
      )}
    </section>
  );
}
