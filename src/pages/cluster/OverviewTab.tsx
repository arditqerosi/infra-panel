import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { SharingService } from "@/services/sharing.service";
import { Button, Card, Pagination } from "@/components";
import { AddServersModal } from "@/pages/cluster/servers/AddServersModal";
import { GoneServerModal } from "@/pages/cluster/servers/GoneServerModal";
import { RemoveServerModal } from "@/pages/cluster/servers/RemoveServerModal";
import { OutageLine } from "@/pages/cluster/outage/OutageLine";
import { DeployKeyCard } from "@/pages/cluster/projects/DeployKeyCard";
import { LimitsCard } from "@/pages/cluster/projects/LimitsCard";
import { ProjectsCard } from "@/pages/cluster/projects/ProjectsCard";
import { SearchInput } from "@/components/SearchInput";
import { Notice, SectionTitle, StatusBadge } from "@/components/infra/bits";
import { Loading, useLoad } from "@/pages/cluster/config/useLoad";
import { NodeCard } from "@/components/infra/NodeCard";
import { WorkloadShapes } from "@/components/infra/WorkloadShapes";
import { formatAge } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import type { ClusterSetup, NodeInfo, OutageReport, Sharing } from "@/types";

export function OverviewTab() {
  const { cluster, projects, live } = useCluster();
  const snapshot = live.snapshot!;
  const metrics = live.metrics;
  const clusterService = useService(ClusterService);
  const sharingService = useService(SharingService);
  const navigate = useNavigate();
  /** Only when this app made the cluster. */
  const [setup, setSetup] = useState<ClusterSetup | null>(null);
  const [change, setChange] = useState<ClusterSetup | null>(null);
  const [outage, setOutage] = useState<OutageReport | null>(null);
  const [adding, setAdding] = useState(false);
  const [gone, setGone] = useState<string | null>(null);
  const [removing, setRemoving] = useState<NodeInfo | null>(null);

  // Without it the servers can only be looked at, which needs no message.
  useEffect(() => {
    Promise.all([clusterService.clusterSetup(cluster.id), clusterService.unfinishedClusters()])
      .then(([made, unfinished]) => {
        setSetup(made);
        setChange(unfinished.find(({ adds_to }) => adds_to === cluster.id) ?? null);
      })
      .catch(() => setSetup(null));
  }, [cluster.id]);
  // Its own page says why when it cannot be checked.
  useEffect(() => {
    setOutage(null);
    clusterService.clusterOutage(cluster.id).then(setOutage).catch(() => {});
  }, [cluster.id]);
  const [limitChanges, setLimitChanges] = useState(0);
  // Only when the cluster is shared.
  const shared = !!cluster.part_of || projects.length > 0;
  const { data: sharing, error: sharingError } = useLoad<Sharing | null>(
    () => (shared ? sharingService.sharing(cluster.id) : Promise.resolve(null)),
    [cluster.id, shared, limitChanges],
  );
  const canChange = setup !== null && change === null && !cluster.read_only;

  const counts: Record<string, number> = {};
  for (const workload of snapshot.workloads) counts[workload.status] = (counts[workload.status] ?? 0) + 1;
  const problems = snapshot.workloads.filter((w) => ["degraded", "failed", "progressing"].includes(w.status));
  const warnings = snapshot.events.filter((e) => e.kind === "Warning");
  const warningPages = usePaged(warnings, 12);

  return (
    <div className="flex flex-col gap-10">
      <Card flat>
        <SectionTitle>Workloads</SectionTitle>
        <WorkloadShapes workloads={snapshot.workloads} />
        <div className="mt-5 flex flex-wrap gap-6">
          {Object.entries(counts).map(([status, count]) => (
            <div key={status} className="flex items-center gap-2">
              <span className="text-2xl font-bold text-ink">{count}</span>
              <StatusBadge status={status} />
            </div>
          ))}
        </div>
        {problems.length > 0 && (
          <div className="mt-4 flex flex-col gap-1">
            {problems.map((workload) => (
              <p key={workload.id} className="text-sm text-ink">
                <StatusBadge status={workload.status} /> <span className="font-medium">{workload.namespace}/{workload.name}</span>{" "}
                {workload.ready}/{workload.desired} ready{workload.status_detail ? ` · ${workload.status_detail}` : ""}
              </p>
            ))}
          </div>
        )}
      </Card>

      {cluster.part_of ? (
        <>
          {sharing ? <LimitsCard cluster={cluster} sharing={sharing} onChanged={() => setLimitChanges((n) => n + 1)} /> : <Loading error={sharingError} />}
          <DeployKeyCard cluster={cluster} />
        </>
      ) : (
        <>
          <ProjectsCard cluster={cluster} projects={projects} snapshot={snapshot} sharing={sharing} />
          {sharingError && <Notice kind="error">{sharingError}</Notice>}
        </>
      )}

      <div>
        <SectionTitle
          right={
            canChange && (
              <Button size="sm" onClick={() => setAdding(true)}>
                Add a server
              </Button>
            )
          }
        >
          Nodes
        </SectionTitle>
        {change && (
          <div className="mb-6 flex flex-wrap items-center gap-3">
            <Notice kind={change.status === "running" ? "info" : "warning"}>
              {change.leaving ? "A server is being removed" : "Servers are being added"}
              {change.status === "running" ? "." : ", and it is not finished."}
            </Notice>
            <Button size="sm" variant="secondary" onClick={() => navigate(`/clusters/setup/${change.id}`)}>
              Open
            </Button>
          </div>
        )}
        {outage && (
          <div className="mb-6">
            <OutageLine clusterId={cluster.id} report={outage} />
          </div>
        )}
        <div className="grid gap-x-10 gap-y-8 xl:grid-cols-2">
          {snapshot.nodes.map((node) => (
            <NodeCard
              key={node.name}
              clusterId={cluster.id}
              node={node}
              usage={metrics?.nodes.find((n) => n.name === node.name)}
              // The servers belong to every project: they are changed on the cluster's own page.
              canWrite={!cluster.read_only && !cluster.part_of}
              onGone={() => setGone(node.name)}
              onRemove={canChange ? () => setRemoving(node) : undefined}
            />
          ))}
        </div>
        {metrics?.error && <p className="mt-4 text-sm text-warnink">Metrics: {metrics.error}</p>}
      </div>

      <Card flat>
        <SectionTitle
          right={
            warnings.length > 0 && (
              <SearchInput className="w-56" placeholder="Search warnings" value={warningPages.search} onChange={warningPages.setSearch} />
            )
          }
        >
          Recent warnings
        </SectionTitle>
        {warnings.length === 0 ? (
          <p className="text-sm text-muted">None.</p>
        ) : (
          warningPages.shown.map((event, index) => (
            <p key={index} className="text-sm text-ink mb-1">
              <span className="text-warnink">
                {formatAge(event.at)} · {event.reason}
                {event.count > 1 ? ` ×${event.count}` : ""}
              </span>{" "}
              {event.namespace}/{event.object_name}: {event.message}
            </p>
          ))
        )}
        <Pagination {...warningPages.pager} />
      </Card>
      {adding && setup && <AddServersModal setup={setup} onClose={() => setAdding(false)} />}
      {gone && <GoneServerModal clusterId={cluster.id} node={gone} onClose={() => setGone(null)} />}
      {removing && <RemoveServerModal clusterId={cluster.id} node={removing} nodes={snapshot.nodes} onClose={() => setRemoving(null)} />}
    </div>
  );
}
