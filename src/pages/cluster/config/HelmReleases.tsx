import { useService } from "@/di";
import { ClusterObjectsService } from "@/services/cluster-objects.service";
import { Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import type { HelmRelease } from "@/types";

function stateColor(state: string): string {
  if (state === "deployed") return "text-fineink";
  if (state === "failed") return "text-badink";
  return "text-warnink";
}

export function HelmReleases({ clusterId }: { clusterId: string }) {
  const clusterObjectsService = useService(ClusterObjectsService);
  const { data, error } = useLoad<HelmRelease[]>(() => clusterObjectsService.listHelmReleases(clusterId), [clusterId]);
  const pages = usePaged(data ?? []);
  if (!data) return <Loading error={error} />;
  return (
    <>
      <p className="mb-3 text-sm text-muted">
        The newest revision of each release. The values and manifests that Helm keeps with it can hold passwords, so they never
        reach this window.
      </p>
      <SearchInput className="w-64 mb-3" placeholder="Search releases" value={pages.search} onChange={pages.setSearch} />
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Release</th>
            <th className={th}>Chart</th>
            <th className={th}>App version</th>
            <th className={th}>Revision</th>
            <th className={th}>State</th>
            <th className={th}>Updated</th>
          </tr>
        </thead>
        <tbody>
          {pages.shown.map((release) => (
            <tr key={`${release.namespace}/${release.name}`} className="border-t border-line">
              <td className={td}>
                <span className="font-medium">{release.name}</span>
                <span className="block text-xs text-muted">{release.namespace}</span>
              </td>
              <td className={td}>
                {release.problem ? (
                  <span className="text-badink">{release.problem}</span>
                ) : (
                  <>
                    {release.chart} <span className="text-muted">{release.chart_version}</span>
                  </>
                )}
              </td>
              <td className={td}>{release.app_version ?? "–"}</td>
              <td className={td}>{release.revision}</td>
              <td className={td}>
                <span className={`font-medium ${stateColor(release.state)}`}>{release.state}</span>
              </td>
              <td className={td}>{formatTime(release.updated)}</td>
            </tr>
          ))}
          {data.length === 0 && (
            <tr>
              <td className={td} colSpan={6}>
                No Helm releases in the shown namespaces.
              </td>
            </tr>
          )}
        </tbody>
      </table>
      <Pagination {...pages.pager} />
    </>
  );
}
