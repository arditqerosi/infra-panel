import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { WorkloadService } from "@/services/workload.service";
import { Button, Card } from "@/components";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Spinner } from "@/components/Spinner";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { AddServersModal } from "@/pages/cluster/servers/AddServersModal";
import { KeepAliveModal } from "@/pages/cluster/outage/KeepAliveModal";
import { ServerFates } from "@/pages/cluster/outage/ServerFates";
import { WeaknessCard } from "@/pages/cluster/outage/WeaknessCard";
import { seriousText } from "@/pages/cluster/outage/serious";
import type { ClusterSetup, OutageHelp, OutageReport } from "@/types";

/** What stops when one server dies, and what can be done about it now. */
export function OutageTab() {
  const clusterService = useService(ClusterService);
  const workloadService = useService(WorkloadService);
  const navigate = useNavigate();
  const { cluster } = useCluster();
  const [report, setReport] = useState<OutageReport | null>(null);
  /** Only when this app made the cluster: only then can it add servers. */
  const [setup, setSetup] = useState<ClusterSetup | null>(null);
  const [scaling, setScaling] = useState<Extract<OutageHelp, { kind: "scale" }> | null>(null);
  const [adding, setAdding] = useState(false);
  /** The key of the data that the guide is about. */
  const [guide, setGuide] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      setReport(await clusterService.clusterOutage(cluster.id));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, [cluster.id]);

  useEffect(() => {
    load();
    clusterService.clusterSetup(cluster.id).then(setSetup).catch(() => setSetup(null));
  }, [load]);

  async function putAside(key: string, reason: string | null) {
    await clusterService.putOutageAside(cluster.id, key, reason);
    await load();
  }

  function scale({ workload_id, replicas }: Extract<OutageHelp, { kind: "scale" }>) {
    setScaling(null);
    setError(null);
    workloadService
      .scale({ kind: "cluster", id: cluster.id }, workload_id, replicas)
      .then(() => setDone(`${replicas} copies are starting. Check again in a minute.`))
      .catch((e) => setError(String(e)));
  }

  function action(help: OutageHelp | null) {
    if (help?.kind === "backups") {
      return (
        <Button size="sm" onClick={() => navigate(`/clusters/${cluster.id}/data`)}>
          Set up backups
        </Button>
      );
    }
    if (help?.kind === "add_servers" && setup && !cluster.read_only) {
      return (
        <Button size="sm" onClick={() => setAdding(true)}>
          Add servers
        </Button>
      );
    }
    if (help?.kind === "scale" && !cluster.read_only) {
      return (
        <Button size="sm" onClick={() => setScaling(help)}>
          Run {help.replicas} copies
        </Button>
      );
    }
    return null;
  }

  return (
    <div className="flex flex-col gap-10">
      <Card flat>
        <SectionTitle
          right={
            <Button size="sm" variant="secondary" loading={busy} onClick={load}>
              Check again
            </Button>
          }
        >
          If a server dies
        </SectionTitle>
        <div className="flex flex-col gap-4">
          {error && <Notice kind="error">{error}</Notice>}
          {done && <Notice>{done}</Notice>}
          {!report && !error && <Spinner />}
          {report?.only_server && <Notice kind="warning">{`${seriousText(report)} With more servers, apps can go on without it.`}</Notice>}
          {report && report.fates.length > 0 && <ServerFates fates={report.fates} />}
        </div>
      </Card>
      {report && !report.only_server && (
        <Card flat>
          <SectionTitle>To improve</SectionTitle>
          {report.weaknesses.length === 0 && <p className="text-sm text-muted">Nothing found.</p>}
          {report.weaknesses.map((weakness) => (
            <WeaknessCard
              key={weakness.title}
              weakness={weakness}
              action={action(weakness.help)}
              onGuide={weakness.help?.kind === "keep_alive" ? setGuide : undefined}
              onAside={putAside}
            />
          ))}
        </Card>
      )}
      {report && report.fine.length > 0 && (
        <Card flat>
          <SectionTitle>Fine</SectionTitle>
          {report.fine.map((text) => (
            <p key={text} className="break-words text-sm text-ink">
              {text}
            </p>
          ))}
        </Card>
      )}
      {report && report.not_known.length > 0 && <Notice kind="warning">{`Not known:\n${report.not_known.join("\n")}`}</Notice>}
      <p className="text-xs text-muted">
        This reads settings, it is no guarantee. It changes nothing by itself. With Watch on, you get a message when something new would stop.
      </p>
      {adding && setup && <AddServersModal setup={setup} onClose={() => setAdding(false)} />}
      {guide && <KeepAliveModal clusterId={cluster.id} item={guide} onClose={() => setGuide(null)} />}
      {scaling && (
        <ConfirmModal
          open
          title={`Run ${scaling.replicas} copies of the name lookup`}
          message="More copies of CoreDNS start on other servers. The one that runs now stays."
          confirmText="Start them"
          onConfirm={() => scale(scaling)}
          onCancel={() => setScaling(null)}
        />
      )}
    </div>
  );
}
