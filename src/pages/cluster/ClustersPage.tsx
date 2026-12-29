import { useEffect, useRef, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Loading } from "@/components/Loading";
import { IconTile } from "@/components/Icon";
import { Button, Card, PageHeader } from "@/components";
import { EnvironmentTag, Notice, ReadOnlyTag, StatusBadge } from "@/components/infra/bits";
import { ClusterHealthSummary, isDegraded } from "@/pages/cluster/ClusterHealthSummary";
import { OutageLine } from "@/pages/cluster/outage/OutageLine";
import { serious } from "@/pages/cluster/outage/serious";
import { useCachedList } from "@/lib/cachedList";
import { withProjects, worstStatus } from "@/lib/clusterProjects";
import type { Cluster, ClusterHealth, ClusterSetup, ClusterStatus, OutageReport } from "@/types";

type Test = { state: "testing" } | { state: "ok"; status: ClusterStatus } | { state: "failed"; error: string };

const RECHECK_EVERY = 30_000;

export function ClustersPage() {
  const clusterService = useService(ClusterService);
  const navigate = useNavigate();
  const { items: clusters, loaded, error: loadError } = useCachedList(clusterService.clusters);
  /** Clusters that are being created, or stopped on the way. */
  const [unfinished, setUnfinished] = useState<ClusterSetup[]>([]);
  const [tests, setTests] = useState<Record<string, Test>>({});
  const [health, setHealth] = useState<Record<string, ClusterHealth | string>>({});
  const [outages, setOutages] = useState<Record<string, OutageReport>>({});
  const [onlyWeak, setOnlyWeak] = useState(false);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const running = useRef(0);

  // Each card fills in as its cluster answers: a slow one does not hold up the others.
  async function refresh(list: Cluster[]) {
    running.current += 1;
    await Promise.all(
      list.map(({ id }) =>
        clusterService
          .clusterHealth(id)
          .catch((e) => String(e))
          .then((result) => setHealth((old) => ({ ...old, [id]: result }))),
      ),
    );
    running.current -= 1;
  }

  // Not on the timer: what would stop changes with a deploy, not from minute to minute.
  async function checkOutages(list: Cluster[]) {
    await Promise.all(
      list.map(({ id }) =>
        clusterService
          .clusterOutage(id)
          .then((report) => setOutages((old) => ({ ...old, [id]: report })))
          // The card says already when the cluster does not answer.
          .catch(() => {}),
      ),
    );
  }

  async function checkAll(list: Cluster[]) {
    setChecking(true);
    await Promise.all([refresh(list), checkOutages(list.filter(({ part_of }) => !part_of))]);
    setChecking(false);
  }

  useEffect(() => {
    if (loaded) checkAll(clusters);
  }, [clusters, loaded]);

  useEffect(() => {
    clusterService.unfinishedClusters().then(setUnfinished).catch((e) => setError(String(e)));
  }, []);

  // No watch runs for a cluster that was not opened, so the cards ask on a timer.
  useEffect(() => {
    const recheck = () => {
      if (!document.hidden && running.current === 0) refresh(clusters);
    };
    const timer = setInterval(recheck, RECHECK_EVERY);
    window.addEventListener("focus", recheck);
    return () => {
      clearInterval(timer);
      window.removeEventListener("focus", recheck);
    };
  }, [clusters]);

  async function test(id: string) {
    setTests((old) => ({ ...old, [id]: { state: "testing" } }));
    try {
      const status = await clusterService.testCluster(id);
      setTests((old) => ({ ...old, [id]: { state: "ok", status } }));
    } catch (e) {
      setTests((old) => ({ ...old, [id]: { state: "failed", error: String(e) } }));
    }
  }

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!loaded) {
    return loadError ? <Notice kind="error">{loadError}</Notice> : <Loading />;
  }

  const isWeak = ({ id }: Cluster) => outages[id] !== undefined && (outages[id].only_server !== null || serious(outages[id]) > 0);
  const whole = withProjects(clusters);
  const weak = whole.filter(({ cluster }) => isWeak(cluster)).length;
  return (
    <div>
      <PageHeader title="Clusters" note={clusters.length > 0 && "Each shape is a workload. A longer shape runs more pods."}>
        {whole.length > 1 && (weak > 0 || onlyWeak) && (
          <Button variant="secondary" active={onlyWeak} aria-pressed={onlyWeak} onClick={() => setOnlyWeak(!onlyWeak)}>
            Stops if a server dies ({weak})
          </Button>
        )}
        <Button variant="secondary" loading={checking} disabled={clusters.length === 0} onClick={() => checkAll(clusters)}>
          Check all
        </Button>
        <Button variant="secondary" onClick={() => navigate("/clusters/create")}>
          Create cluster
        </Button>
        <Button onClick={() => navigate("/clusters/add")}>Add cluster</Button>
      </PageHeader>
      {clusters.length === 0 && unfinished.length === 0 && (
        <Card className="p-10 text-center">
          <p className="text-muted">
            No clusters yet. Add one from a kubeconfig on this machine, reach one through a server over SSH, or create one from your servers.
          </p>
        </Card>
      )}
      <div>
        {unfinished.map((setup) => (
          <section key={setup.id} className="flex flex-wrap items-center gap-x-4 gap-y-3 border-t border-line py-7">
            <h2 className="text-xl font-semibold tracking-tight text-ink break-words">{setup.name}</h2>
            <EnvironmentTag environment={setup.environment} />
            <StatusBadge status={setup.status === "running" ? "running" : "failed"} />
            <p className="text-sm text-muted">{setup.status === "running" ? `${setup.adds_to ? "Its servers are being changed" : "Is being created"}. ${setup.doing}` : setup.adds_to ? "A change of its servers is not finished." : "Not finished: go on, or take it back."}</p>
            <Button size="sm" className="ml-auto" onClick={() => navigate(`/clusters/setup/${setup.id}`)}>
              Open
            </Button>
          </section>
        ))}
        {whole.filter(({ cluster }) => !onlyWeak || isWeak(cluster)).map(({ cluster, projects }) => {
          const result = tests[cluster.id];
          const state = health[cluster.id];
          return (
            <section key={cluster.id} className="grid gap-x-10 gap-y-5 border-t border-line py-7 xl:grid-cols-[minmax(0,1fr)_minmax(0,3fr)]">
              <div className="flex min-w-0 gap-3.5">
                <IconTile name="clusters" tone={state === undefined ? "idle" : typeof state === "string" || isDegraded(state) ? "bad" : "fine"} />
                <div className="min-w-0">
                  <h2 className="text-xl font-semibold tracking-tight break-words">
                    <Link to={`/clusters/${cluster.id}`} className="text-ink hover:underline">
                      {cluster.name}
                    </Link>
                  </h2>
                  <div className="mt-2 flex flex-wrap gap-2">
                    <EnvironmentTag environment={cluster.environment} />
                    {cluster.read_only && <ReadOnlyTag />}
                  </div>
                  <p className="mt-2 text-sm text-muted break-words">
                    {cluster.access_kind === "ssh_tunnel" ? "Through a server (SSH)" : (cluster.context ?? "Current context")}
                  </p>
                </div>
              </div>
              <div className="min-w-0">
                {state === undefined ? (
                  <p className="text-sm text-muted">Checking…</p>
                ) : typeof state === "string" ? (
                  <Notice kind="error">{state}</Notice>
                ) : (
                  <ClusterHealthSummary health={state} />
                )}
                {outages[cluster.id] && (
                  <div className="mt-3">
                    <OutageLine clusterId={cluster.id} report={outages[cluster.id]} />
                  </div>
                )}
                {projects.length > 0 && (
                  <div className="mt-4 flex flex-wrap items-center gap-x-6 gap-y-2">
                    {projects.map((project) => {
                      const own = health[project.id];
                      return (
                        <span key={project.id} className="inline-flex items-center gap-2 text-sm">
                          <Link to={`/clusters/${project.id}`} className="font-medium text-ink hover:underline">
                            {project.name}
                          </Link>
                          {own !== undefined && <StatusBadge status={typeof own === "string" ? "failed" : worstStatus(own.shapes)} detail={typeof own === "string" ? own : own.problems.join("\n")} />}
                        </span>
                      );
                    })}
                  </div>
                )}
                <div className="mt-4 flex flex-wrap items-center gap-2">
                  <Button size="sm" onClick={() => navigate(`/clusters/${cluster.id}`)}>
                    Open
                  </Button>
                  <Button size="sm" variant="secondary" loading={result?.state === "testing"} onClick={() => test(cluster.id)}>
                    Test
                  </Button>
                  <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/${cluster.id}/edit`)}>
                    Edit
                  </Button>
                  {result?.state === "ok" && (
                    <span className="text-sm text-fineink">
                      Connected, {result.status.version} · {result.status.nodes} node{result.status.nodes === 1 ? "" : "s"}
                    </span>
                  )}
                </div>
                {result?.state === "failed" && (
                  <div className="mt-3">
                    <Notice kind="error">{result.error}</Notice>
                  </div>
                )}
              </div>
            </section>
          );
        })}
      </div>
    </div>
  );
}
