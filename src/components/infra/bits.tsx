import { ReactNode } from "react";

const FINE = { dot: "bg-fine", text: "text-fineink" };
const BUSY = { dot: "bg-busy animate-pulse", text: "text-busyink" };
const BAD = { dot: "bg-bad", text: "text-badink" };
const IDLE = { dot: "bg-muted", text: "text-muted" };

const STATUS_COLORS: Record<string, { dot: string; text: string }> = {
  healthy: FINE,
  success: FINE,
  running: BUSY,
  progressing: BUSY,
  degraded: BAD,
  failed: BAD,
};

const ENVIRONMENT_CLASSES: Record<string, string> = {
  production: "bg-prod text-onprod",
  staging: "bg-warnbg text-warnink",
  local: "bg-tag text-tagink",
};

export function EnvironmentTag({ environment }: { environment: string }) {
  return (
    <span className={`text-xs font-semibold px-2.5 py-1 rounded-full ${ENVIRONMENT_CLASSES[environment] ?? "bg-tag text-tagink"}`}>
      {environment}
    </span>
  );
}

export function ReadOnlyTag() {
  return <span className="text-xs font-semibold px-2.5 py-1 rounded-full bg-well text-muted">read-only</span>;
}

export function StatusBadge({ status, detail }: { status: string; detail?: string | null }) {
  const color = STATUS_COLORS[status] ?? IDLE;
  return (
    <span className="inline-flex items-center gap-1.5 text-sm" title={detail ?? undefined}>
      <span className={`w-2.5 h-2.5 rounded-full ${color.dot}`} />
      <span className={`font-medium ${color.text}`}>{status}</span>
    </span>
  );
}

/** A bar for "used of total". Past 80% it turns orange, past 95% red. */
export function UsageBar({ value, label }: { value: number | null; label: string }) {
  const color = value == null ? "bg-muted" : value > 95 ? "bg-bad" : value > 80 ? "bg-warn" : "bg-fine";
  return (
    <div>
      <div className="h-2.5 rounded-full bg-well overflow-hidden">
        <div className={`h-full rounded-full ${color}`} style={{ width: `${value ?? 0}%` }} />
      </div>
      <p className="mt-1 text-xs text-muted">{label}</p>
    </div>
  );
}

export function Notice({ kind = "info", children }: { kind?: "info" | "success" | "error" | "warning"; children: ReactNode }) {
  const classes = {
    info: "bg-busybg text-busyink",
    success: "bg-finebg text-fineink",
    error: "bg-badbg text-badink",
    warning: "bg-warnbg text-warnink",
  }[kind];
  return <div className={`rounded-2xl px-4 py-3 text-sm whitespace-pre-wrap ${classes}`}>{children}</div>;
}

export function SectionTitle({ children, right }: { children: ReactNode; right?: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 mb-4">
      <h3 className="text-lg font-semibold text-ink">{children}</h3>
      {right}
    </div>
  );
}

export const th = "text-left text-xs font-medium text-muted px-3 py-2";
export const td = "px-3 py-3 text-sm text-ink align-top";
