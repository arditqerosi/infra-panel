import { useEffect, useState } from "react";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";
import { Chart } from "@/components/infra/Chart";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { ContainerHistory as History } from "@/types";

const RANGES = [
  [360, "6 h"],
  [1440, "24 h"],
  [10080, "7 d"],
] as const;

/** CPU and memory of each container over time. */
export function ContainerHistory({ serverId }: { serverId: string }) {
  const serverService = useService(ServerService);
  const [minutes, setMinutes] = useState<number>(1440);
  const [history, setHistory] = useState<History | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    const load = () =>
      serverService
        .containerHistory(serverId, minutes)
        .then((result) => !cancelled && setHistory(result))
        .catch((e) => !cancelled && setError(String(e)));
    load();
    const timer = setInterval(load, 5 * 60_000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [serverId, minutes]);

  return (
    <section>
      <SectionTitle
        right={
          <div className="flex flex-wrap gap-2">
            {RANGES.map(([value, name]) => (
              <Button key={value} size="sm" variant="secondary" active={minutes === value} onClick={() => setMinutes(value)}>
                {name}
              </Button>
            ))}
          </div>
        }
      >
        Containers over time
      </SectionTitle>
      {error && <Notice kind="error">{error}</Notice>}
      {!history && !error && <Spinner />}
      {history && (
        <div className="grid gap-4 lg:grid-cols-2">
          <Card className="min-w-0 p-4">
            <h4 className="mb-2 text-sm font-semibold text-ink">CPU, 100% = one core</h4>
            <Chart series={history.cpu} unit="percent" legend="name" />
          </Card>
          <Card className="min-w-0 p-4">
            <h4 className="mb-2 text-sm font-semibold text-ink">Memory</h4>
            <Chart series={history.memory} unit="bytes" legend="name" />
          </Card>
        </div>
      )}
      <p className="mt-3 text-xs text-muted">Measured every 5 minutes while the app runs, kept for 7 days.</p>
    </section>
  );
}
