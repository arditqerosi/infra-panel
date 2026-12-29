import { Notice } from "@/components/infra/bits";
import { formatBytes } from "@/lib/format";
import type { Sharing } from "@/types";

/** Whether all projects fit on the servers. `kept`: another number than now, while a limit is being changed. */
export function CapacityLine({ capacity, kept = capacity?.kept }: { capacity: Sharing["capacity"]; kept?: number }) {
  if (!capacity || kept == null) return null;
  const all = `With every project at its limit, ${formatBytes(kept)} of ${formatBytes(capacity.total)} memory are asked for.`;
  if (kept > capacity.total) return <Notice kind="warning">{all} That does not fit: some pods will not start.</Notice>;
  if (capacity.one_off === 0) return <p className="text-sm text-muted">{all}</p>;
  if (kept > capacity.one_off) {
    return <Notice kind="warning">{`${all} When the biggest server is off, ${formatBytes(capacity.one_off)} are left: some pods may then not start.`}</Notice>;
  }
  return <p className="text-sm text-muted">{`${all} It also fits when the biggest server is off (${formatBytes(capacity.one_off)}).`}</p>;
}

export function SharingNotices({ sharing }: { sharing: Sharing }) {
  return (
    <>
      {sharing.errors.length > 0 && <Notice kind="warning">{sharing.errors.join("\n")}</Notice>}
      {sharing.addresses.length > 0 && (
        <Notice kind="warning">{["Web addresses:", ...sharing.addresses.map(({ text }) => text)].join("\n")}</Notice>
      )}
    </>
  );
}
