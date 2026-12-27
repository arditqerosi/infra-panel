import type { ServiceRef } from "@/types";

export function formatBytes(bytes?: number | null): string {
  if (bytes == null) return "–";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 100 || unit === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}

/** Millicores: `250m` below one core, `1.5` cores above. */
export function formatCpu(millis?: number | null): string {
  if (millis == null) return "–";
  return millis < 1000 ? `${millis}m` : `${(millis / 1000).toFixed(2)}`;
}

export function formatAge(iso?: string | null): string {
  if (!iso) return "–";
  const seconds = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000);
  if (seconds < 60) return `${Math.floor(seconds)}s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h`;
  return `${Math.floor(seconds / 86400)}d`;
}

export function formatTime(iso?: string | null): string {
  if (!iso) return "–";
  return new Date(iso).toLocaleString();
}

export function percent(used?: number | null, total?: number | null): number | null {
  if (used == null || !total) return null;
  return Math.min(100, (used / total) * 100);
}

export function formatValue(value: number, unit?: string | null): string {
  if (unit === "bytes") return formatBytes(value);
  if (unit === "percent") return `${value.toFixed(1)}%`;
  if (unit === "seconds") return value < 1 ? `${(value * 1000).toFixed(0)} ms` : `${value.toFixed(2)} s`;
  if (Math.abs(value) >= 1000) return value.toFixed(0);
  return Number(value.toPrecision(3)).toString();
}

export function fullIn(days: number): string {
  return days < 1 ? "full in less than a day" : `full in about ${Math.floor(days)} ${days < 2 ? "day" : "days"}`;
}

export function serviceRef(ref: ServiceRef): string {
  return `${ref.namespace}/${ref.service}:${ref.port}`;
}
