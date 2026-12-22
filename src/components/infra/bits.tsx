import { ReactNode } from "react";

const STATUS_COLORS: Record<string, string> = {
  healthy: "bg-green-500",
  running: "bg-green-500",
  success: "bg-green-500",
  completed: "bg-sky-500",
  progressing: "bg-yellow-500 animate-pulse",
  pending: "bg-gray-400",
  degraded: "bg-orange-500",
  failed: "bg-red-500",
  stopped: "bg-gray-400",
  skipped: "bg-gray-400",
};

export function StatusBadge({ status, detail }: { status: string; detail?: string | null }) {
  return (
    <span className="inline-flex items-center gap-1.5 text-sm" title={detail ?? undefined}>
      <span className={`w-2.5 h-2.5 rounded-full ${STATUS_COLORS[status] ?? "bg-gray-400"}`} />
      <span className="text-gray-700 dark:text-gray-200">{status}</span>
    </span>
  );
}

/** A bar for "used of total". Past 80% it turns orange, past 95% red. */
export function UsageBar({ value, label }: { value: number | null; label: string }) {
  const color = value == null ? "bg-gray-400" : value > 95 ? "bg-red-500" : value > 80 ? "bg-orange-500" : "bg-indigo-500";
  return (
    <div>
      <div className="h-2 rounded-full bg-black/10 dark:bg-white/10 overflow-hidden">
        <div className={`h-full ${color}`} style={{ width: `${value ?? 0}%` }} />
      </div>
      <p className="mt-1 text-xs text-gray-500 dark:text-gray-400">{label}</p>
    </div>
  );
}

export function Notice({ kind = "info", children }: { kind?: "info" | "error" | "warning"; children: ReactNode }) {
  const classes = {
    info: "bg-indigo-500/10 text-indigo-700 dark:text-indigo-200",
    error: "bg-red-500/15 text-red-700 dark:text-red-300",
    warning: "bg-amber-500/15 text-amber-800 dark:text-amber-200",
  }[kind];
  return <div className={`rounded-xl px-4 py-3 text-sm whitespace-pre-wrap ${classes}`}>{children}</div>;
}

export function SectionTitle({ children, right }: { children: ReactNode; right?: ReactNode }) {
  return (
    <div className="flex items-center justify-between mb-3">
      <h3 className="text-lg font-semibold text-gray-800 dark:text-white">{children}</h3>
      {right}
    </div>
  );
}

export const th = "text-left text-xs font-medium uppercase tracking-wide text-gray-500 dark:text-gray-400 px-3 py-2";
export const td = "px-3 py-2 text-sm text-gray-700 dark:text-gray-200 align-top";
