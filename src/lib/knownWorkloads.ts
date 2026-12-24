import type { Snapshot } from "@/types";

export interface KnownWorkload {
  clusterId: string;
  id: string;
  label: string;
}

const known = new Map<string, KnownWorkload[]>();

/** Keeps the workloads of a cluster that was opened, for the command palette. */
export function rememberWorkloads(clusterId: string, snapshot: Snapshot) {
  known.set(
    clusterId,
    snapshot.workloads.map((w) => ({ clusterId, id: w.id, label: `${w.namespace}/${w.name} (${w.kind})` })),
  );
}

export function knownWorkloads(): KnownWorkload[] {
  return [...known.values()].flat();
}
