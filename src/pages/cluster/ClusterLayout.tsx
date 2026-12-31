import { useEffect, useState } from "react";
import { Link, Outlet, useLocation, useNavigate, useOutletContext, useParams } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { EnvFilesService } from "@/services/env-files.service";
import { GitopsService } from "@/services/gitops.service";
import { Loading } from "@/components/Loading";
import { Button, Card, PageHeader, Spinner } from "@/components";
import { EnvironmentTag, Notice, ReadOnlyTag } from "@/components/infra/bits";
import { useCachedList } from "@/lib/cachedList";
import { ClusterLive, useClusterLive } from "@/lib/useClusterLive";
import { OtherWayNotice } from "@/pages/cluster/OtherWayNotice";
import { StateCard } from "@/pages/cluster/state/StateCard";
import type { Cluster, LoadedProfile } from "@/types";

const LOOK_AGAIN = 30_000;

export interface ClusterContext {
  cluster: Cluster;
  /** Its projects, when several share it. */
  projects: Cluster[];
  live: ClusterLive;
  /** The stack's profile; null when the cluster has none (the profile tabs say why). */
  profile: LoadedProfile | null;
  profileError: string | null;
}

export function useCluster(): ClusterContext {
  return useOutletContext<ClusterContext>();
}

export function ClusterLayout() {
  const clusterService = useService(ClusterService);
  const gitopsService = useService(GitopsService);
  const envFilesService = useService(EnvFilesService);
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  // The terminal is most needed when the cluster itself does not answer.
  const onTerminal = useLocation().pathname.endsWith("/terminal");
  const { items: clusters, error: loadError } = useCachedList(clusterService.clusters);
  const [profile, setProfile] = useState<LoadedProfile | null>(null);
  const [profileError, setProfileError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const live = useClusterLive(id!);
  const cluster = clusters.find((c) => c.id === id);
  const owner = clusters.find((c) => c.id === cluster?.part_of);
  const projects = clusters.filter((c) => c.part_of === id);

  useEffect(() => {
    setProfile(null);
    setProfileError(null);
    clusterService
      .getProfile(id!)
      .then((loaded) => {
        setProfile(loaded);
        envFilesService.know(id!, !!loaded.profile.secrets);
      })
      .catch((e) => setProfileError(String(e)));
  }, [id]);

  const connected = !!live.snapshot;
  useEffect(() => {
    if (!connected) return;
    let timer: number | undefined;
    // Its page stays away until the cluster says that it has one of the tools.
    const look = () => gitopsService.lookForTools(id!).catch(() => (timer = window.setTimeout(look, LOOK_AGAIN)));
    void look();
    return () => window.clearTimeout(timer);
  }, [id, connected]);

  function toggleMonitored() {
    if (!cluster) return;
    clusterService.setClusterMonitored(cluster.id, !cluster.monitored).catch((e) => setError(String(e)));
  }

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!cluster) {
    return loadError ? <Notice kind="error">{loadError}</Notice> : <Loading />;
  }

  return (
    <div>
      <PageHeader
        title={cluster.name}
        tags={
          <>
            <EnvironmentTag environment={cluster.environment} />
            {cluster.read_only && <ReadOnlyTag />}
          </>
        }
        note={
          owner && (
            <>
              A project of{" "}
              <Link to={`/clusters/${owner.id}`} className="text-ink underline">
                {owner.name}
              </Link>
              , which watches it too.
            </>
          )
        }
      >
        {!owner && (
          <Button
            variant="secondary"
            aria-pressed={cluster.monitored}
            title="Checks this cluster every minute, also with the window closed, and notifies you when it does not answer, a workload or a node is in trouble, or an alert fires"
            onClick={toggleMonitored}
          >
            Watch: {cluster.monitored ? "on" : "off"}
          </Button>
        )}
        <Button variant="secondary" onClick={() => navigate(`/clusters/${cluster.id}/edit`)}>
          Settings
        </Button>
      </PageHeader>
      <OtherWayNotice
        cluster={cluster}
        snapshot={live.snapshot}
        onChanged={live.reconnect}
      />
      <section className="min-w-0">
        {onTerminal ? (
          <Outlet context={{ cluster, projects, live, profile, profileError } satisfies ClusterContext} />
        ) : live.error ? (
          <div className="flex flex-col gap-10">
            <Notice kind="error">
              <div className="flex flex-wrap items-center gap-3">
                <span>Cannot reach the cluster: {live.error}</span>
                <Button size="sm" className="ml-auto" onClick={live.reconnect}>
                  Try again
                </Button>
              </div>
            </Notice>
            {/* When its control servers are lost, a copy of its state brings it back. */}
            {!owner && <StateCard cluster={cluster} />}
          </div>
        ) : !live.snapshot ? (
          <Card className="p-12 text-center">
            <Spinner size="lg" />
            <p className="mt-4 text-muted">Connecting…</p>
          </Card>
        ) : (
          <>
            {live.snapshot.errors.length > 0 && (
              <div className="mb-4">
                <Notice kind="warning">{live.snapshot.errors.join("\n")}</Notice>
              </div>
            )}
            <Outlet context={{ cluster, projects, live, profile, profileError } satisfies ClusterContext} />
          </>
        )}
      </section>
    </div>
  );
}
