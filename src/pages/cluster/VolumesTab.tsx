import { useCallback, useEffect, useState } from "react";
import { useService } from "@/di";
import { ClusterObjectsService } from "@/services/cluster-objects.service";
import { Button, Card, Pagination, Spinner } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, UsageBar, td, th } from "@/components/infra/bits";
import { formatAge, formatBytes, fullIn, percent } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { ClaimInfo, Volumes } from "@/types";

const STATUS_CLASSES: Record<string, string> = { Bound: "text-fineink", Lost: "text-badink", Failed: "text-badink" };

/** `Deployment/shop/api`: the namespace is that of the claim. */
function workloadName(id: string): string {
  const [kind, , name] = id.split("/");
  return `${name} (${kind})`;
}

function Status({ status, reason }: { status: string; reason?: string | null }) {
  return (
    <>
      <span className={`font-medium ${STATUS_CLASSES[status] ?? "text-warnink"}`}>{status}</span>
      {reason && <span className="block text-xs text-muted">{reason}</span>}
    </>
  );
}

function Use({ claim }: { claim: ClaimInfo }) {
  if (claim.on_node_disk) return <span className="text-muted">Shares the node's disk</span>;
  if (claim.used == null) {
    const why = claim.used_by.length === 0 ? "Only measured while a pod uses it" : "Not measured";
    return <span className="text-muted">{why}</span>;
  }
  return (
    <>
      <UsageBar
        value={percent(claim.used, claim.capacity)}
        label={`${formatBytes(claim.used)} of ${formatBytes(claim.capacity)}`}
      />
      {claim.days_until_full != null && (
        <span className="text-xs font-medium text-warnink">Grows: {fullIn(claim.days_until_full)}</span>
      )}
    </>
  );
}

export function VolumesTab() {
  const clusterObjectsService = useService(ClusterObjectsService);
  const { cluster } = useCluster();
  const [volumes, setVolumes] = useState<Volumes | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const claims = usePaged(volumes?.claims ?? []);
  const free = usePaged(volumes?.free ?? []);

  const load = useCallback(() => {
    setLoading(true);
    clusterObjectsService
      .listVolumes(cluster.id)
      .then((result) => {
        setVolumes(result);
        setError(null);
      })
      .catch((e) => setError(String(e)))
      .finally(() => setLoading(false));
  }, [cluster.id]);

  useEffect(load, [load]);

  if (!volumes) return error ? <Notice kind="error">{error}</Notice> : <Spinner />;

  return (
    <div className="flex flex-col gap-10">
      {(error || volumes.errors.length > 0) && <Notice kind="warning">{error ?? volumes.errors.join("\n")}</Notice>}
      <Card flat className="-m-1 overflow-x-auto p-1">
        <SectionTitle
          right={
            <div className="flex flex-wrap items-center gap-2">
              <SearchInput className="w-56" placeholder="Search claims" value={claims.search} onChange={claims.setSearch} />
              <Button size="sm" variant="secondary" onClick={load} disabled={loading}>
                Refresh
              </Button>
            </div>
          }
        >
          Claims
        </SectionTitle>
        {volumes.claims.length === 0 ? (
          <p className="text-sm text-muted">Nothing in this cluster asks for a volume.</p>
        ) : (
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Claim</th>
                <th className={th}>State</th>
                <th className={th}>Size</th>
                <th className={`${th} w-56`}>In use</th>
                <th className={th}>Used by</th>
                <th className={th}>Age</th>
              </tr>
            </thead>
            <tbody>
              {claims.shown.map((claim) => (
                <tr key={`${claim.namespace}/${claim.name}`} className="border-t border-line">
                  <td className={td}>
                    <span className="font-medium">{claim.name}</span>
                    <span className="block text-xs text-muted">
                      {[claim.namespace, claim.class, ...claim.access].filter(Boolean).join(" · ")}
                    </span>
                  </td>
                  <td className={td}>
                    <Status status={claim.status} reason={claim.reason} />
                  </td>
                  <td className={`${td} whitespace-nowrap`}>{formatBytes(claim.size)}</td>
                  <td className={td}>
                    <Use claim={claim} />
                  </td>
                  <td className={td}>
                    {claim.used_by.length === 0 ? (
                      <span className="text-muted">Nothing</span>
                    ) : (
                      claim.used_by.map((id) => (
                        <span key={id} className="block">
                          {workloadName(id)}
                        </span>
                      ))
                    )}
                  </td>
                  <td className={td}>{formatAge(claim.created_at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <Pagination {...claims.pager} />
      </Card>

      {volumes.free.length > 0 && (
        <Card flat className="-m-1 overflow-x-auto p-1">
          <SectionTitle
            right={<SearchInput className="w-56" placeholder="Search volumes" value={free.search} onChange={free.setSearch} />}
          >
            Volumes without a claim
          </SectionTitle>
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Volume</th>
                <th className={th}>State</th>
                <th className={th}>Size</th>
                <th className={th}>Last claim</th>
                <th className={th}>Age</th>
              </tr>
            </thead>
            <tbody>
              {free.shown.map((volume) => (
                <tr key={volume.name} className="border-t border-line">
                  <td className={td}>
                    <span className="font-medium">{volume.name}</span>
                    <span className="block text-xs text-muted">{volume.class ?? "no storage class"}</span>
                  </td>
                  <td className={td}>
                    <Status status={volume.status} reason={volume.reason} />
                  </td>
                  <td className={`${td} whitespace-nowrap`}>{formatBytes(volume.size)}</td>
                  <td className={td}>{volume.last_claim ?? "–"}</td>
                  <td className={td}>{formatAge(volume.created_at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pagination {...free.pager} />
        </Card>
      )}
      <p className="text-xs text-muted">
        This app never deletes a claim or a volume. With Watch on, you are notified when a volume passes the disk limit under Metrics.
      </p>
    </div>
  );
}
