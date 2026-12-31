import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { GitopsService } from "@/services/gitops.service";
import { PackagesService } from "@/services/packages.service";
import { Button, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { newsSummary, newsText } from "@/lib/packageNews";
import { packageTrouble } from "@/lib/packageState";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { SavePackagesModal } from "@/pages/cluster/packages/SavePackagesModal";
import { SourcesCard } from "@/pages/cluster/packages/SourcesCard";
import { StateText } from "@/pages/cluster/packages/StateText";
import { useSources } from "@/pages/cluster/packages/useSources";
import type { HelmRelease, ManagedPackage, PackageNews } from "@/types";

const NEWS_COLORS = { fine: "text-muted", warn: "text-warnink", idle: "text-muted" };

function NewsText({ news }: { news?: PackageNews }) {
  if (!news) return <span className="text-muted">…</span>;
  const { text, level } = newsText(news);
  return <span className={`break-words ${NEWS_COLORS[level]}`}>{text}</span>;
}

export function PackagesTab() {
  const packagesService = useService(PackagesService);
  const gitopsService = useService(GitopsService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const { data, error } = useLoad<HelmRelease[]>(() => packagesService.listPackages(cluster.id), [cluster.id]);
  const { data: managed, error: managedError } = useLoad<ManagedPackage[]>(() => gitopsService.managedPackages(cluster.id), [cluster.id]);
  const { sources, setSources, error: sourcesError } = useSources();
  const [news, setNews] = useState<PackageNews[] | null>(null);
  const [newsError, setNewsError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const pages = usePaged(data ?? []);

  // Compares with what the sources offer, so it waits until they were asked.
  useEffect(() => {
    if (!sources) return;
    let cancelled = false;
    setNewsError(null);
    packagesService
      .news(cluster.id)
      .then((found) => !cancelled && setNews(found))
      .catch((e) => !cancelled && setNewsError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [cluster.id, sources]);

  if (!data) return <Loading error={error} />;
  const trouble = [packageTrouble(data), newsSummary(news ?? [])].filter(Boolean).join(" ");
  const newsOf = (one: HelmRelease) => news?.find((item) => item.namespace === one.namespace && item.name === one.name);
  const toolOf = (one: HelmRelease) => managed?.find((item) => item.namespace === one.namespace && item.name === one.name)?.tool;
  return (
    <div className="flex flex-col gap-10">
      <section>
        <SectionTitle
          right={
            <div className="flex flex-wrap items-center gap-2">
              {data.length > 0 && (
                <SearchInput className="w-56" placeholder="Search packages" value={pages.search} onChange={pages.setSearch} />
              )}
              {data.length > 0 && (
                <Button size="sm" variant="secondary" onClick={() => setSaving(true)}>
                  Save to a file
                </Button>
              )}
              {!cluster.read_only && (
                <>
                  <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/${cluster.id}/packages/file`)}>
                    Install from a file
                  </Button>
                  <Button size="sm" onClick={() => navigate(`/clusters/${cluster.id}/packages/install`)}>
                    Install a package
                  </Button>
                </>
              )}
            </div>
          }
        >
          Packages
        </SectionTitle>
        <p className="mb-4 text-sm text-muted">
          What Helm installed in {cluster.part_of ? "the namespaces of this project" : "this cluster"}. It is read from the cluster, so
          everyone who connects sees the same list.
        </p>
        {trouble && (
          <div className="mb-4">
            <Notice kind="warning">{trouble}</Notice>
          </div>
        )}
        {managedError && (
          <div className="mb-4">
            <Notice kind="warning">{`Whether Argo CD or Flux manages a package is not known. ${managedError}`}</Notice>
          </div>
        )}
        {newsError && (
          <div className="mb-4">
            <Notice kind="error">{`Newer versions are not known. ${newsError}`}</Notice>
          </div>
        )}
        {data.length === 0 ? (
          <p className="text-sm text-muted">Helm installed nothing in the shown namespaces.</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full">
              <thead>
                <tr>
                  <th className={th}>Package</th>
                  <th className={th}>Version</th>
                  <th className={th}>Newer version</th>
                  <th className={th}>State</th>
                  <th className={th}>Last change</th>
                  <th className={th} />
                </tr>
              </thead>
              <tbody>
                {pages.shown.map((one) => (
                  <tr key={`${one.namespace}/${one.name}`} className="border-t border-line">
                    <td className={`${td} max-w-sm`}>
                      <span className="font-medium break-words">{one.name}</span>
                      <span className="block text-xs text-muted">
                        In {one.namespace}
                        {toolOf(one) && `, managed by ${toolOf(one)}`}
                      </span>
                      {one.about && <span className="mt-0.5 text-xs text-muted line-clamp-2">{one.about}</span>}
                    </td>
                    <td className={td}>
                      {one.problem ? (
                        <span className="text-badink">{one.problem}</span>
                      ) : (
                        <>
                          {one.chart_version}
                          <span className="block text-xs text-muted">Chart {one.chart}</span>
                        </>
                      )}
                    </td>
                    <td className={`${td} max-w-xs`}>
                      <NewsText news={newsError ? undefined : newsOf(one)} />
                      {toolOf(one) && <span className="block text-xs text-muted">Change its version in git.</span>}
                    </td>
                    <td className={td}>
                      <StateText version={one} />
                    </td>
                    <td className={`${td} max-w-xs`}>
                      {formatTime(one.updated)}
                      {one.description && <span className="text-xs text-muted break-words line-clamp-2">{one.description}</span>}
                    </td>
                    <td className={`${td} text-right`}>
                      <Button
                        size="sm"
                        variant="secondary"
                        aria-label={`Open ${one.name}`}
                        onClick={() => navigate(`/clusters/${cluster.id}/packages/${one.namespace}/${one.name}`)}
                      >
                        Open
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <Pagination {...pages.pager} />
      </section>
      {sources ? <SourcesCard sources={sources} onChanged={setSources} /> : sourcesError && <Notice kind="error">{sourcesError}</Notice>}
      {saving && <SavePackagesModal clusterId={cluster.id} onClose={() => setSaving(false)} />}
    </div>
  );
}
