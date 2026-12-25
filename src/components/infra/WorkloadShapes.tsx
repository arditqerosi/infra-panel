import type { WorkloadShape } from "@/types";

/** Beyond this a shape stops growing, so one large workload does not fill the row. */
const MAX_PODS = 10;

function colorOf(status: string): string {
  if (status === "degraded" || status === "failed") return "var(--bad)";
  if (status === "progressing") return "var(--busy)";
  return "var(--fine)";
}

/** Every workload as one shape: longer with more pods, filled as far as they are ready. */
export function WorkloadShapes({ workloads }: { workloads: WorkloadShape[] }) {
  return (
    <ul className="flex flex-wrap gap-2" aria-label="Workloads">
      {workloads.map(({ id, name, desired, ready, status }) => {
        const pods = Math.min(MAX_PODS, Math.max(1, desired));
        // Nothing is meant to run (scaled to zero, a finished job): not a shortage.
        const idle = desired === 0;
        const filled = idle ? 100 : Math.min(100, (100 * ready) / desired);
        const color = idle ? "var(--muted)" : colorOf(status);
        const label = `${name}: ${ready} of ${desired} ready, ${status}`;
        return (
          <li
            key={id}
            title={label}
            aria-label={label}
            className={`h-6 rounded-full ${idle ? "opacity-40" : ""}`}
            style={{
              width: pods * 24 + (pods - 1) * 4,
              background: `linear-gradient(90deg, ${color} ${filled}%, var(--line) ${filled}%)`,
              boxShadow: idle || color === "var(--fine)" ? undefined : `0 0 0 2px var(--sheet), 0 0 0 4px ${color}`,
            }}
          />
        );
      })}
    </ul>
  );
}
