import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { SiteService } from "@/services/site.service";
import { Form } from "@/components/Form";
import { Button, Card, PageHeader, Spinner, TextField } from "@/components";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { ExpiryItem, ExpiryList } from "@/types";

const KINDS: Record<ExpiryItem["kind"], string> = {
  domain: "Domain",
  certificate: "Cluster certificate",
  site: "Website",
  vpn_gateway: "VPN gateway certificate",
  vpn_device: "VPN device",
};

function timeLeft(item: ExpiryItem): { text: string; className: string } {
  const now = Date.now();
  const left = new Date(item.expires!).getTime() - now;
  if (left <= 0) return { text: "expired", className: "text-badink font-semibold" };
  const hours = Math.floor(left / 3_600_000);
  const text = hours < 48 ? `${hours} hours` : `${Math.floor(hours / 24)} days`;
  const due = item.warn_from != null && new Date(item.warn_from).getTime() <= now;
  return { text, className: due ? "text-warnink font-semibold" : "text-ink" };
}

export function ExpiryPage() {
  const siteService = useService(SiteService);
  const [list, setList] = useState<ExpiryList | null>(null);
  const [address, setAddress] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (refresh: boolean, before?: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await before?.();
      setList(await siteService.listExpiry(refresh));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    load(false);
  }, [load]);

  return (
    <div className="flex flex-col gap-10">
      <Card flat>
        <PageHeader
          title="Expiry dates"
          note="Checked every hour. You get a notification 14 days before something ends, unless it renews by itself."
        >
          <Button variant="secondary" loading={busy} onClick={() => load(true)}>
            Check now
          </Button>
        </PageHeader>
        {error && <Notice kind="error">{error}</Notice>}
        {!list && !error && <Spinner />}
        {list?.items.length === 0 && (
          <p className="text-sm text-muted">
            Nothing to watch yet. Domains come from your DNS accounts, certificates from the clusters you opened. Add a
            website below.
          </p>
        )}
        {list && list.items.length > 0 && (
          <div className="overflow-x-auto">
            <table className="w-full">
              <thead>
                <tr>
                  <th className={th}>Name</th>
                  <th className={th}>Kind</th>
                  <th className={th}>Ends</th>
                  <th className={th}>Left</th>
                  <th className={th} />
                </tr>
              </thead>
              <tbody>
                {list.items.map((item) => {
                  const left = item.expires ? timeLeft(item) : null;
                  return (
                    <tr key={item.key} className="border-t border-line">
                      <td className={td}>
                        <span className="font-medium">{item.name}</span>
                        {item.kind !== "site" && <span className="text-muted"> ({item.place})</span>}
                      </td>
                      <td className={td}>{KINDS[item.kind]}</td>
                      {left ? (
                        <>
                          <td className={td}>{formatTime(item.expires)}</td>
                          <td className={`${td} ${left.className}`}>
                            {left.text}
                            {item.warn_from == null && <span className="font-normal text-muted">, renews by itself</span>}
                          </td>
                        </>
                      ) : (
                        <td className={`${td} text-badink`} colSpan={2}>
                          {item.error}
                        </td>
                      )}
                      <td className={`${td} text-right`}>
                        {item.site_id && (
                          <Button
                            size="sm"
                            variant="danger"
                            disabled={busy}
                            onClick={() => load(true, () => siteService.deleteWatchedSite(item.site_id!))}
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
        {list?.at && <p className="mt-3 text-xs text-muted">Checked {formatTime(list.at)}</p>}
      </Card>

      <Card flat className="max-w-2xl">
        <SectionTitle>Watch a website</SectionTitle>
        <Form
          className="flex flex-wrap items-end gap-3"
          onSubmit={() => {
            load(true, async () => {
              await siteService.addWatchedSite(address);
              setAddress("");
            });
          }}
        >
          <TextField
            className="min-w-56 flex-1"
            label="Address"
            mono
            value={address}
            onChange={setAddress}
            placeholder="example.com"
            required
          />
          <Button type="submit" loading={busy}>
            Add
          </Button>
        </Form>
      </Card>
    </div>
  );
}
