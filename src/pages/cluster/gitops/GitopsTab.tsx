import { useEffect, useState } from "react";
import { useService } from "@/di";
import { GitopsService } from "@/services/gitops.service";
import { Button, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { gitopsKey, shortRevision } from "@/lib/gitops";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading } from "@/pages/cluster/config/useLoad";
import { GitopsDetail } from "@/pages/cluster/gitops/GitopsDetail";
import { StateTags } from "@/pages/cluster/gitops/StateTags";
import type { GitopsOverview } from "@/types";

const SOON = 4_000;
const LATER = 30_000;

export function GitopsTab() {
  const gitopsService = useService(GitopsService);
  const { cluster } = useCluster();
  const [overview, setOverview] = useState<GitopsOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [asked, setAsked] = useState(0);
  const [open, setOpen] = useState<string | null>(null);
  const pages = usePaged(overview?.items ?? []);

  useEffect(() => {
    let timer: number | undefined;
    let cancelled = false;
    const load = () =>
      gitopsService
        .list(cluster.id)
        .then((found) => {
          if (cancelled) return;
          setOverview(found);
          setError(null);
          timer = window.setTimeout(load, found.items.some((item) => item.state === "running") ? SOON : LATER);
        })
        .catch((e) => {
          if (cancelled) return;
          setError(String(e));
          timer = window.setTimeout(load, LATER);
        });
    void load();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [cluster.id, asked]);

  if (!overview) return <Loading error={error} />;
  const { items, problems, tools } = overview;
  const chosen = items.find((item) => gitopsKey(item) === open);
  return (
    <section>
      <SectionTitle
        right={
          items.length > 0 && <SearchInput className="w-56" placeholder="Search" value={pages.search} onChange={pages.setSearch} />
        }
      >
        GitOps
      </SectionTitle>
      <p className="mb-4 max-w-3xl text-sm text-muted">
        What {tools.length > 0 ? tools.join(" and ") : "Argo CD or Flux"} can deploy from git into{" "}
        {cluster.namespaces ? "the namespaces shown here" : "this cluster"}. To go back to an older version, undo the commit in git: a
        change made only here can be overwritten.
      </p>
      {[error, ...problems].filter(Boolean).map((text) => (
        <div key={text} className="mb-4">
          <Notice kind="error">{text}</Notice>
        </div>
      ))}
      {items.length > 0 ? (
        <div className="overflow-x-auto">
          <table className="w-full">
            <thead>
              <tr>
                <th className={th}>Name</th>
                <th className={th}>State</th>
                <th className={th}>Comes from</th>
                <th className={th}>Deployed</th>
                <th className={th} />
              </tr>
            </thead>
            <tbody>
              {pages.shown.map((item) => (
                <tr key={gitopsKey(item)} className="border-t border-line">
                  <td className={`${td} max-w-xs`}>
                    <span className="font-medium break-words">{item.name}</span>
                    <span className="block text-xs text-muted break-words">
                      {item.kind} of {item.tool}, in {item.namespace}
                    </span>
                  </td>
                  <td className={`${td} max-w-sm`}>
                    <StateTags item={item} />
                    {item.words && <span className="mt-1 block text-xs text-muted">{item.words}</span>}
                    {item.error && <span className="mt-1 text-xs text-badink break-words line-clamp-2">{item.error}</span>}
                  </td>
                  <td className={`${td} max-w-xs`}>
                    {item.sources.map((source, index) => (
                      <span key={index} className="block break-all">
                        {source.address ?? "Address not known"}
                        <span className="block text-xs text-muted">{[source.path, source.wanted].filter(Boolean).join(" at ")}</span>
                      </span>
                    ))}
                  </td>
                  <td className={td}>
                    <span className="break-words">{item.revision ? shortRevision(item.revision) : "Nothing yet"}</span>
                    {item.deployed_at && <span className="block text-xs text-muted">{formatTime(item.deployed_at)}</span>}
                  </td>
                  <td className={`${td} text-right`}>
                    <Button size="sm" variant="secondary" aria-label={`Open ${item.name}`} onClick={() => setOpen(gitopsKey(item))}>
                      Open
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pagination {...pages.pager} />
        </div>
      ) : (
        problems.length === 0 && (
          <p className="text-sm text-muted">
            {tools.length === 0
              ? "This cluster has neither Argo CD nor Flux. Both are ready choices under Packages, Install a package."
              : cluster.namespaces
                ? `${tools.join(" and ")} ${tools.length > 1 ? "are" : "is"} installed. Nothing is known to deploy into the namespaces shown here.`
                : `${tools.join(" and ")} ${tools.length > 1 ? "are" : "is"} installed, but nothing is set up to deploy from git yet.`}
          </p>
        )
      )}
      {chosen && <GitopsDetail cluster={cluster} item={chosen} onClose={() => setOpen(null)} onChanged={() => setAsked((count) => count + 1)} />}
    </section>
  );
}
