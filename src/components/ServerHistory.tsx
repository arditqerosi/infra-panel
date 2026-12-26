import { useEffect, useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";
import { Chart } from "@/components/infra/Chart";
import { Notice } from "@/components/infra/bits";
import { ContainerHistory } from "@/components/ContainerHistory";
import { ServerLimits } from "@/components/ServerLimits";
import type { Series } from "@/types";

const RANGES = [
  [60, "1 h"],
  [1440, "24 h"],
  [10080, "7 d"],
  [43200, "30 d"],
] as const;

/** CPU, memory and disk of a server over time. */
export function ServerHistory({ serverId, monitored }: { serverId: string; monitored: boolean }) {
  const [minutes, setMinutes] = useState<number>(1440);
  const [series, setSeries] = useState<Series[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [daysLeft, setDaysLeft] = useState<number | null>(null);

  useEffect(() => {
    api.diskForecast(serverId).then(setDaysLeft).catch(() => {});
  }, [serverId]);

  useEffect(() => {
    let cancelled = false;
    const load = () =>
      api
        .serverHistory(serverId, minutes)
        .then((result) => {
          if (cancelled) return;
          setSeries(result);
          setError(null);
        })
        .catch((e) => !cancelled && setError(String(e)));
    load();
    // As often as the background check measures.
    const timer = setInterval(load, 60_000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [serverId, minutes]);

  return (
    <div>
      <div className="flex flex-wrap items-center justify-between gap-3 mb-4">
        <h3 className="text-lg font-semibold text-ink">Usage</h3>
        <div className="flex flex-wrap gap-2">
          {RANGES.map(([value, name]) => (
            <Button key={value} size="sm" variant="secondary" active={minutes === value} onClick={() => setMinutes(value)}>
              {name}
            </Button>
          ))}
        </div>
      </div>
      {!monitored && <Notice kind="warning">This server is not watched, so nothing new is measured. Turn on Watch above.</Notice>}
      {error && <Notice kind="error">{error}</Notice>}
      <Card className="mt-3 p-4">
        {series ? <Chart series={series} unit="percent" legend="name" /> : !error && <Spinner />}
      </Card>
      {daysLeft != null && (
        <div className="mt-3">
          <Notice kind={daysLeft < 14 ? "warning" : "info"}>
            {daysLeft < 1 ? "The disk is full in less than a day" : `The disk is full in about ${Math.floor(daysLeft)} ${daysLeft < 2 ? "day" : "days"}`}
            {" if it goes on growing as in the last week."}
          </Notice>
        </div>
      )}
      <p className="mt-3 text-xs text-muted">Measured every minute while the app runs, kept for 30 days. A gap means that it was not measured.</p>
      <div className="mt-8 flex flex-col gap-8">
        <ContainerHistory serverId={serverId} />
        <ServerLimits serverId={serverId} />
      </div>
    </div>
  );
}
