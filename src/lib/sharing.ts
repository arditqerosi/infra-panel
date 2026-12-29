import type { Amounts, Capacity, NamespaceUse } from "@/types";

const GB = 1024 ** 3;

/** What the person types: gigabytes, and empty for no limit. */
export interface LimitsForm {
  kept: string;
  most: string;
  pods: string;
  storage: string;
}

const inGb = (bytes: number | null) => (bytes == null ? "" : String(Math.round((bytes / GB) * 100) / 100));

/** Twice what is used now: during a deploy old and new copies run together. */
export function suggest(now: Amounts): LimitsForm {
  const twice = (bytes: number | null, least: number) => Math.max(least, Math.ceil(((bytes ?? 0) * 2) / GB));
  const kept = twice(now.kept, 1);
  return { kept: String(kept), most: String(Math.max(kept, twice(now.most, 2))), pods: String(Math.max(20, (now.pods ?? 0) * 2)), storage: "" };
}

export function toForm(use: NamespaceUse): LimitsForm {
  if (!use.own) return suggest(use.now);
  const { kept, most, pods, storage } = use.own;
  return { kept: inGb(kept), most: inGb(most), pods: pods == null ? "" : String(pods), storage: inGb(storage) };
}

export function toAmounts(form: LimitsForm): Amounts {
  const bytes = (text: string) => (text.trim() ? Math.round(Number(text) * GB) : null);
  return { kept: bytes(form.kept), most: bytes(form.most), pods: form.pods.trim() ? Math.round(Number(form.pods)) : null, storage: bytes(form.storage) };
}

/** Limits that are already below what runs now: nothing stops, but nothing new starts. */
export function tooLow(amounts: Amounts, now: Amounts): string[] {
  const names: [keyof Amounts, string][] = [["kept", "memory"], ["most", "memory it may grow to"], ["pods", "pods"], ["storage", "storage"]];
  return names.filter(([key]) => amounts[key] != null && amounts[key] < (now[key] ?? 0)).map(([, name]) => name);
}

/** What all namespaces keep when this one gets `amounts`. */
export function keptWith(capacity: Capacity, use: NamespaceUse, amounts: Amounts): number {
  return capacity.kept - use.counted + Math.max(amounts.kept ?? 0, use.now.kept ?? 0);
}

/** One line for several namespaces: used and allowed memory. Null = at least one has no limit. */
export function memoryOf(uses: NamespaceUse[]): { used: number; allowed: number } | null {
  if (uses.length === 0 || uses.some(({ allowed }) => allowed.kept == null)) return null;
  const sum = (pick: (use: NamespaceUse) => number | null) => uses.reduce((all, use) => all + (pick(use) ?? 0), 0);
  return { used: sum(({ now }) => now.kept), allowed: sum(({ allowed }) => allowed.kept) };
}
