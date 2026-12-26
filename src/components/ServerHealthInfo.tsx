import { Notice, UsageBar } from "@/components/infra/bits";
import { formatBytes, percent } from "@/lib/format";
import type { ServerHealth } from "@/types";

/** What the background check saw of a server: its problems, and how full it is. */
export function ServerHealthInfo({ health }: { health: ServerHealth }) {
  const host = health.host;
  return (
    <div className="flex flex-col gap-3">
      {health.problems.length > 0 && (
        <Notice kind="error">
          {health.problems.join("\n")}
          {health.error && !health.problems.some((problem) => problem.includes(health.error!)) && `\n${health.error}`}
        </Notice>
      )}
      {host && (
        <div className="grid gap-4 sm:grid-cols-3">
          <UsageBar
            value={percent(host.cpu_m, host.cpu_capacity_m)}
            label={`CPU ${percent(host.cpu_m, host.cpu_capacity_m)?.toFixed(0) ?? "–"}% of ${host.cpu_capacity_m ? host.cpu_capacity_m / 1000 : "?"} cores`}
          />
          <UsageBar
            value={percent(host.mem_bytes, host.mem_capacity)}
            label={`Memory ${formatBytes(host.mem_bytes)} of ${formatBytes(host.mem_capacity)}`}
          />
          <UsageBar
            value={percent(host.disk_used, host.disk_capacity)}
            label={`Disk ${formatBytes(host.disk_used)} of ${formatBytes(host.disk_capacity)}`}
          />
        </div>
      )}
    </div>
  );
}
