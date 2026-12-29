import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { SiteService } from "@/services/site.service";
import { Form } from "@/components/Form";
import { Button, Card, ConfirmModal, PageHeader, Spinner, TextField } from "@/components";
import { Chart } from "@/components/infra/Chart";
import { Notice } from "@/components/infra/bits";
import { formatTime, formatValue } from "@/lib/format";
import type { SiteState } from "@/types";

const RELOAD_EVERY = 60_000;

function uptime(value: number | null): string {
  if (value == null) return "–";
  // 99.99 must not be shown as 100.
  return `${value === 100 ? "100" : (Math.floor(value * 100) / 100).toFixed(2)}%`;
}

function Fact({ name, value }: { name: string; value: string }) {
  return (
    <div>
      <p className="text-xs text-muted">{name}</p>
      <p className="text-sm font-medium text-ink">{value}</p>
    </div>
  );
}

export function WebsitesPage() {
  const siteService = useService(SiteService);
  const [sites, setSites] = useState<SiteState[] | null>(null);
  const [address, setAddress] = useState("");
  const [removing, setRemoving] = useState<SiteState | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (refresh: boolean, before?: () => Promise<unknown>) => {
    setBusy(refresh);
    setError(null);
    try {
      await before?.();
      setSites(await siteService.listSites(refresh));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    load(false);
    const timer = setInterval(() => siteService.listSites(false).then(setSites).catch(() => {}), RELOAD_EVERY);
    return () => clearInterval(timer);
  }, [load]);

  return (
    <div>
      <PageHeader
        title="Websites"
        note="Opened every minute from this computer while the app runs. You get a notification when one fails twice in a row."
      >
        <Button variant="secondary" loading={busy} onClick={() => load(true)}>
          Check now
        </Button>
      </PageHeader>

      <Form
        className="mb-6 flex max-w-2xl flex-wrap items-end gap-3"
        onSubmit={() => {
          load(true, async () => {
            await siteService.addWatchedSite(address);
            setAddress("");
          });
        }}
      >
        <TextField
          className="min-w-56 flex-1"
          label="Add a website"
          mono
          value={address}
          onChange={setAddress}
          placeholder="example.com/health"
          required
        />
        <Button type="submit" loading={busy}>
          Add
        </Button>
      </Form>
      {error && <Notice kind="error">{error}</Notice>}
      {!sites && !error && <Spinner />}
      {sites?.length === 0 && (
        <Card className="p-8 text-center">
          <p className="text-sm text-muted">No websites yet. Each host is watched once, with the page you give. Its certificate shows up under Expiry dates.</p>
        </Card>
      )}
      <div className="mt-4 flex flex-col gap-4">
        {sites?.map((site) => (
          <Card key={site.id} className="p-5">
            <div className="flex flex-wrap items-center gap-x-8 gap-y-3">
              <div className="min-w-0 flex-[1_1_14rem]">
                <p className="flex items-center gap-2 font-semibold text-ink">
                  <span className={`h-2.5 w-2.5 shrink-0 rounded-full ${!site.last || site.out_of_reach ? "bg-muted" : site.last.up ? "bg-fine" : "bg-bad"}`} />
                  <span className="break-all">{site.address}</span>
                </p>
                <p className={`mt-1 text-sm ${site.last && !site.last.up && !site.out_of_reach ? "text-badink" : "text-muted"}`}>
                  {site.out_of_reach ? "Private. Checked only while this computer is on the VPN" : !site.last ? "Not checked yet" : site.last.up ? `Up, checked ${formatTime(new Date(site.last.at * 1000).toISOString())}` : `Down: ${site.last.error}`}
                </p>
              </div>
              <Fact name="Code" value={site.last?.status?.toString() ?? "–"} />
              <Fact name="Answered in" value={site.last?.ms != null ? formatValue(site.last.ms / 1000, "seconds") : "–"} />
              <Fact name="Up, 24 h" value={uptime(site.up_day)} />
              <Fact name="Up, 30 days" value={uptime(site.up_month)} />
              <Button size="sm" variant="danger" disabled={busy} onClick={() => setRemoving(site)}>
                Remove
              </Button>
            </div>
            {site.speed.points.length > 1 && (
              <div className="mt-4">
                <Chart series={[site.speed]} unit="seconds" legend="name" />
              </div>
            )}
          </Card>
        ))}
      </div>
      <ConfirmModal
        open={!!removing}
        danger
        title={`Stop watching ${removing?.address ?? ""}?`}
        message="Its history is deleted, and its certificate is no longer watched under Expiry dates either."
        confirmText="Remove"
        onConfirm={() => {
          const id = removing?.id;
          setRemoving(null);
          if (id) load(false, () => siteService.deleteWatchedSite(id));
        }}
        onCancel={() => setRemoving(null)}
      />
    </div>
  );
}
