import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { api } from "@/api";
import { Button, Card, Spinner } from "@/components";
import { Notice } from "@/components/infra/bits";
import { ClusterHealthSummary } from "@/pages/cluster/ClusterHealthSummary";
import type { Cluster, ClusterHealth, ClusterStatus } from "@/types";

type Test = { state: "testing" } | { state: "ok"; status: ClusterStatus } | { state: "failed"; error: string };

export const ENVIRONMENT_CLASSES: Record<string, string> = {
  production: "bg-red-600 text-white",
  staging: "bg-amber-500 text-white",
  local: "bg-emerald-600 text-white",
};

const RECHECK_EVERY = 30_000;

export function ClustersPage() {
  const navigate = useNavigate();
  const [clusters, setClusters] = useState<Cluster[] | null>(null);
  const [tests, setTests] = useState<Record<string, Test>>({});
  const [health, setHealth] = useState<Record<string, ClusterHealth | string>>({});
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const running = useRef(0);

  // Each card fills in as its cluster answers: a slow one does not hold up the others.
  async function refresh(list: Cluster[]) {
    running.current += 1;
    await Promise.all(
      list.map(({ id }) =>
        api
          .clusterHealth(id)
          .catch((e) => String(e))
          .then((result) => setHealth((old) => ({ ...old, [id]: result }))),
      ),
    );
    running.current -= 1;
  }

  async function checkAll(list: Cluster[]) {
    setChecking(true);
    await refresh(list);
    setChecking(false);
  }

  useEffect(() => {
    api
      .listClusters()
      .then((list) => {
        setClusters(list);
        checkAll(list);
      })
      .catch((e) => setError(String(e)));
  }, []);

  // No watch runs for a cluster that was not opened, so the cards ask on a timer.
  useEffect(() => {
    if (!clusters) return;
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
      const status = await api.testCluster(id);
      setTests((old) => ({ ...old, [id]: { state: "ok", status } }));
    } catch (e) {
      setTests((old) => ({ ...old, [id]: { state: "failed", error: String(e) } }));
    }
  }

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!clusters) {
    return (
      <Card className="p-12 text-center">
        <Spinner size="lg" />
      </Card>
    );
  }

  return (
    <div>
      <div className="flex justify-end gap-3 mb-6">
        <Button variant="secondary" loading={checking} disabled={clusters.length === 0} onClick={() => checkAll(clusters)}>
          Check all
        </Button>
        <Button onClick={() => navigate("/clusters/add")} className="px-5 py-2.5">
          + Add Cluster
        </Button>
      </div>
      {clusters.length === 0 && (
        <Card className="p-10 text-center">
          <p className="text-gray-600 dark:text-gray-300">
            No clusters yet. Add one from a kubeconfig on this machine, or reach one through a server over SSH.
          </p>
        </Card>
      )}
      <div className="grid gap-4 md:grid-cols-2">
        {clusters.map((cluster) => {
          const result = tests[cluster.id];
          const state = health[cluster.id];
          return (
            <Card key={cluster.id} className="p-5" onClick={() => navigate(`/clusters/${cluster.id}`)}>
              <div className="flex items-center gap-3">
                <h3 className="text-lg font-semibold text-gray-800 dark:text-white">{cluster.name}</h3>
                <span className={`text-xs px-2 py-0.5 rounded-full ${ENVIRONMENT_CLASSES[cluster.environment]}`}>
                  {cluster.environment}
                </span>
                {cluster.read_only && (
                  <span className="text-xs px-2 py-0.5 rounded-full bg-gray-500 text-white">read-only</span>
                )}
              </div>
              <p className="mt-1 text-sm text-gray-500 dark:text-gray-400 font-mono">
                {cluster.access_kind === "ssh_tunnel" ? "through a server (SSH)" : (cluster.context ?? "current context")}
              </p>
              {state === undefined ? (
                <p className="mt-3 text-sm text-gray-500 dark:text-gray-400">Checking…</p>
              ) : typeof state === "string" ? (
                <div className="mt-3">
                  <Notice kind="error">{state}</Notice>
                </div>
              ) : (
                <ClusterHealthSummary health={state} />
              )}
              <div className="mt-4 flex items-center gap-2" onClick={(e) => e.stopPropagation()}>
                <Button size="sm" variant="secondary" loading={result?.state === "testing"} onClick={() => test(cluster.id)}>
                  Test
                </Button>
                <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/${cluster.id}/edit`)}>
                  Edit
                </Button>
                {result?.state === "ok" && (
                  <span className="text-sm text-green-700 dark:text-green-300">
                    {result.status.version} · {result.status.nodes} node{result.status.nodes === 1 ? "" : "s"}
                  </span>
                )}
              </div>
              {result?.state === "failed" && (
                <div className="mt-3">
                  <Notice kind="error">{result.error}</Notice>
                </div>
              )}
            </Card>
          );
        })}
      </div>
    </div>
  );
}
