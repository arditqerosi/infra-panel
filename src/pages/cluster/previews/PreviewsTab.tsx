import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { PreviewsService } from "@/services/previews.service";
import { Button, Pagination } from "@/components";
import { SearchInput } from "@/components/SearchInput";
import { Tag } from "@/components/Tag";
import { Notice, SectionTitle, UsageBar, td, th } from "@/components/infra/bits";
import { formatBytes, percent } from "@/lib/format";
import { branchNews, endsIn, isMoving, newsWords, PREVIEW_STATES } from "@/lib/previews";
import { useAction } from "@/lib/useAction";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { Loading } from "@/pages/cluster/config/useLoad";
import { useOpenPreview } from "@/pages/cluster/previews/useOpenPreview";
import type { Preview, PreviewList, PreviewNews } from "@/types";

const SOON = 4_000;
const LATER = 30_000;
const GB = 1024 ** 3;

export function PreviewsTab() {
  const previewsService = useService(PreviewsService);
  const navigate = useNavigate();
  const { cluster, projects, profile } = useCluster();
  const [list, setList] = useState<PreviewList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [news, setNews] = useState<PreviewNews | null>(null);
  const [newsError, setNewsError] = useState<string | null>(null);
  const [asked, setAsked] = useState(0);
  const pages = usePaged(list?.copies ?? []);
  const open = useOpenPreview();
  const { busy, error: keepError, run } = useAction();
  const versions = list?.copies.map((copy) => `${copy.branch} ${copy.version}`).join("\n") ?? "";

  useEffect(() => {
    let timer: number | undefined;
    let cancelled = false;
    const load = () =>
      previewsService
        .list(cluster.id)
        .then((found) => {
          if (cancelled) return;
          setList(found);
          setError(null);
          timer = window.setTimeout(load, found.copies.some((copy) => isMoving(copy.state)) ? SOON : LATER);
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

  // Asks the repository, so only when the copies changed.
  useEffect(() => {
    if (!versions || !cluster.repo_path) return;
    let cancelled = false;
    setNewsError(null);
    previewsService
      .news(cluster.id)
      .then((found) => !cancelled && setNews(found))
      .catch((e) => !cancelled && setNewsError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [cluster.id, versions]);

  if (!list) return <Loading error={error} />;
  const { settings } = list;
  const canWrite = !cluster.read_only;
  const page = (path: string) => navigate(`/clusters/${cluster.id}/previews/${path}`);
  const setUpButton = (text: string) => (
    <Button size="sm" variant="secondary" onClick={() => page("setup")}>
      {text}
    </Button>
  );

  if (!settings) {
    return (
      <div className="flex flex-col items-start gap-4">
        <SectionTitle>Preview environments</SectionTitle>
        <p className="max-w-2xl text-sm text-ink">
          A preview environment is a temporary copy of a project for one branch, at its own address, with test data. It is deleted after some
          days. Production is never touched: the cluster refuses it.
        </p>
        <p className="max-w-2xl text-sm text-muted">This cluster has to be prepared once: an address for copies, a certificate and a limit.</p>
        {canWrite ? setUpButton("Set up") : <Notice>This cluster is read-only here, so it cannot be set up.</Notice>}
      </div>
    );
  }

  const newsOf = (copy: Preview) => branchNews(copy, news);
  return (
    <div className="flex flex-col gap-10">
      <section>
        <SectionTitle
          right={
            <div className="flex flex-wrap items-center gap-2">
              {list.copies.length > 0 && (
                <SearchInput className="w-56" placeholder="Search copies" value={pages.search} onChange={pages.setSearch} />
              )}
              {setUpButton(canWrite ? "Change the setup" : "Setup")}
              {canWrite && (
                <Button size="sm" onClick={() => page("new")}>
                  New environment
                </Button>
              )}
            </div>
          }
        >
          Preview environments
        </SectionTitle>
        <p className="mb-4 text-sm text-muted">
          Temporary copies {cluster.part_of ? "of this project" : "of the projects in this cluster"}, one for each branch, with test data. They
          are read from the cluster, so everyone who connects sees the same list.
        </p>
        {profile && !profile.profile.previews && projects.length === 0 && (
          <div className="mb-4">
            <Notice>
              The project's file has no part "previews" yet, which says how a copy is made. A branch that has it can have a copy already.
            </Notice>
          </div>
        )}
        {[error, open.error, keepError].filter(Boolean).map((text) => (
          <div key={text} className="mb-4">
            <Notice kind="error">{text}</Notice>
          </div>
        ))}
        {newsError && (
          <div className="mb-4">
            <Notice kind="warning">{`Newer versions are not known. ${newsError}`}</Notice>
          </div>
        )}
        <div className="mb-6 grid gap-4 sm:grid-cols-2">
          <div>
            <p className="mb-1 text-sm text-ink">Memory that all copies may use</p>
            <UsageBar
              value={percent(list.all_memory, settings.memory * GB)}
              label={`${formatBytes(list.all_memory)} of ${formatBytes(settings.memory * GB)}`}
            />
          </div>
          <div>
            <p className="mb-1 text-sm text-ink">Copies</p>
            <UsageBar value={percent(list.all_copies, settings.copies)} label={`${list.all_copies} of ${settings.copies}`} />
          </div>
        </div>
        {list.copies.length === 0 ? (
          <p className="text-sm text-muted">No copies now.</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full">
              <thead>
                <tr>
                  <th className={th}>Environment</th>
                  <th className={th}>Branch</th>
                  <th className={th}>State</th>
                  <th className={th}>Ends</th>
                  <th className={th} />
                </tr>
              </thead>
              <tbody>
                {pages.shown.map((copy) => (
                  <tr key={copy.namespace} className="border-t border-line">
                    <td className={`${td} max-w-xs break-words`}>
                      <span className="font-medium">{copy.name}</span>
                      <span className="block text-xs text-muted">{copy.host}</span>
                      {!cluster.part_of && projects.length > 0 && <span className="block text-xs text-muted">Of {copy.project}</span>}
                    </td>
                    <td className={`${td} max-w-xs break-words`}>
                      {copy.branch}
                      <span className="block text-xs text-muted">{newsWords(newsOf(copy))}</span>
                    </td>
                    <td className={`${td} max-w-xs`}>
                      <Tag tone={PREVIEW_STATES[copy.state].tone}>{PREVIEW_STATES[copy.state].text}</Tag>
                      {copy.problem && <span className="mt-1 block text-xs text-muted break-words line-clamp-2">{copy.problem}</span>}
                    </td>
                    <td className={`${td} whitespace-nowrap`}>
                      {endsIn(copy.until)}
                      <span className="block text-xs text-muted">{copy.by && `By ${copy.by}`}</span>
                    </td>
                    <td className={td}>
                      <div className="flex flex-wrap justify-end gap-2">
                        {copy.state === "ready" && (
                          <Button size="sm" aria-label={`Open ${copy.name}`} disabled={open.busy} onClick={() => open.run(copy.namespace)}>
                            Open
                          </Button>
                        )}
                        {canWrite && copy.state !== "removing" && newsOf(copy) === "gone" && (
                          <Button
                            size="sm"
                            variant="secondary"
                            disabled={busy}
                            aria-label={`Keep ${copy.name} 3 days longer`}
                            onClick={() =>
                              run(async () => {
                                await previewsService.keep(cluster.id, copy.namespace, 3);
                                setAsked((n) => n + 1);
                              })
                            }
                          >
                            Keep 3 days longer
                          </Button>
                        )}
                        <Button size="sm" variant="secondary" aria-label={`Details of ${copy.name}`} onClick={() => page(`copy/${copy.namespace}`)}>
                          {copy.state === "failed" ? "Show why" : "Details"}
                        </Button>
                        {canWrite && (
                          <Button size="sm" variant="danger" aria-label={`Remove ${copy.name}`} onClick={() => page(`copy/${copy.namespace}/remove`)}>
                            Remove
                          </Button>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <Pagination {...pages.pager} />
        <p className="mt-4 text-sm text-muted">
          Each copy has its own password. Open takes you in without typing it. Copies whose time is over are removed while this app is open and
          connected to the cluster.
        </p>
      </section>
    </div>
  );
}
