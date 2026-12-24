import { useEffect, useState } from "react";
import { NavLink, Outlet, useLocation, useNavigate, useOutletContext, useParams } from "react-router-dom";
import { api } from "@/api";
import { Button, Card, Select, Spinner } from "@/components";
import { Notice } from "@/components/infra/bits";
import { ClusterLive, useClusterLive } from "@/lib/useClusterLive";
import { ENVIRONMENT_CLASSES } from "@/pages/cluster/ClustersPage";
import { CLUSTER_TABS } from "@/pages/cluster/tabs";
import type { Cluster, LoadedProfile } from "@/types";

export interface ClusterContext {
  cluster: Cluster;
  live: ClusterLive;
  /** The stack's profile; null when the cluster has none (the profile tabs say why). */
  profile: LoadedProfile | null;
  profileError: string | null;
}

export function useCluster(): ClusterContext {
  return useOutletContext<ClusterContext>();
}

export function ClusterLayout() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  // The terminal is most needed when the cluster itself does not answer.
  const onTerminal = useLocation().pathname.endsWith("/terminal");
  const [clusters, setClusters] = useState<Cluster[]>([]);
  const [profile, setProfile] = useState<LoadedProfile | null>(null);
  const [profileError, setProfileError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const live = useClusterLive(id!);
  const cluster = clusters.find((c) => c.id === id);

  useEffect(() => {
    api.listClusters().then(setClusters).catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    setProfile(null);
    setProfileError(null);
    api
      .getProfile(id!)
      .then(setProfile)
      .catch((e) => setProfileError(String(e)));
  }, [id]);

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!cluster) {
    return (
      <Card className="p-12 text-center">
        <Spinner size="lg" />
      </Card>
    );
  }

  const production = cluster.environment === "production";

  return (
    <div>
      {production && (
        <div className="mb-4 rounded-xl bg-red-600 text-white text-center text-sm font-semibold tracking-widest py-1.5">
          PRODUCTION{cluster.read_only ? " · READ-ONLY" : ""}
        </div>
      )}
      <div className="flex gap-6">
        <aside className="w-52 shrink-0">
          <Select
            className="mb-2"
            title="Switch cluster"
            value={cluster.id}
            onChange={(next) => navigate(`/clusters/${next}`)}
            options={clusters.map((c) => ({ value: c.id, label: `${c.name} (${c.environment})` }))}
          />
          <div className="flex items-center gap-2 mb-4">
            <span className={`text-xs px-2 py-0.5 rounded-full ${ENVIRONMENT_CLASSES[cluster.environment]}`}>{cluster.environment}</span>
            {cluster.read_only && <span className="text-xs px-2 py-0.5 rounded-full bg-gray-500 text-white">read-only</span>}
          </div>
          <nav className="flex flex-col gap-1">
            {CLUSTER_TABS.map(([path, name]) => (
              <NavLink
                key={path}
                to={path}
                end={path === ""}
                className={({ isActive }) =>
                  `px-3 py-2 rounded-lg text-sm font-medium transition-colors ${
                    isActive ? "bg-indigo-600 text-white" : "text-gray-100 hover:bg-white/20"
                  }`
                }
              >
                {name}
              </NavLink>
            ))}
          </nav>
          <Button variant="secondary" size="sm" className="mt-4 w-full" onClick={() => navigate(`/clusters/${cluster.id}/edit`)}>
            Settings
          </Button>
        </aside>

        <section className="min-w-0 flex-1">
          {onTerminal ? (
            <Outlet context={{ cluster, live, profile, profileError } satisfies ClusterContext} />
          ) : live.error ? (
            <Notice kind="error">
              <div className="flex items-center gap-3">
                <span>Cannot reach the cluster: {live.error}</span>
                <Button size="sm" className="ml-auto" onClick={live.reconnect}>
                  Try again
                </Button>
              </div>
            </Notice>
          ) : !live.snapshot ? (
            <Card className="p-12 text-center">
              <Spinner size="lg" />
              <p className="mt-4 text-gray-600 dark:text-gray-300">Connecting…</p>
            </Card>
          ) : (
            <>
              {live.snapshot.errors.length > 0 && (
                <div className="mb-4">
                  <Notice kind="warning">{live.snapshot.errors.join("\n")}</Notice>
                </div>
              )}
              <Outlet context={{ cluster, live, profile, profileError } satisfies ClusterContext} />
            </>
          )}
        </section>
      </div>
    </div>
  );
}
