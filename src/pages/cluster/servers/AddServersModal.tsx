import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { ServerService } from "@/services/server.service";
import { Button } from "@/components/Button";
import { FindingList } from "@/components/FindingList";
import { fieldHint } from "@/components/TextField";
import { CheckResult, CopyLines } from "@/components/infra/CheckResult";
import { Modal } from "@/components/infra/Modal";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { controlsToAdd, recommendedToAdd, survives, withRoles } from "@/pages/cluster/create/roles";
import type { ClusterCheck, ClusterSetup, Server } from "@/types";

/** Adds saved servers to a cluster this app made. */
export function AddServersModal({ setup, onClose }: { setup: ClusterSetup; onClose: () => void }) {
  const clusterService = useService(ClusterService);
  const serverService = useService(ServerService);
  const navigate = useNavigate();
  const [servers, setServers] = useState<Server[]>([]);
  const [ids, setIds] = useState<string[]>([]);
  const [wanted, setWanted] = useState<number | null>(null);
  const [check, setCheck] = useState<ClusterCheck | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const members = setup.nodes.map(({ server_id }) => server_id);
    serverService
      .listServers()
      .then((all) => setServers(all.filter(({ id }) => !members.includes(id))))
      .catch((e) => setError(String(e)));
  }, [setup]);

  const now = setup.nodes.filter(({ role }) => role === "control").length;
  const possible = controlsToAdd(now, ids.length);
  const controls = wanted !== null && possible.includes(wanted) ? wanted : recommendedToAdd(now, ids.length);
  const chosen = withRoles(ids, controls);

  function change(update: () => void) {
    update();
    setCheck(null);
    setError(null);
  }

  function run(work: Promise<void>) {
    setBusy(true);
    setError(null);
    work.catch((e) => setError(String(e))).finally(() => setBusy(false));
  }

  const withFindings = check?.servers.filter(({ findings }) => findings.length > 0) ?? [];
  return (
    <Modal title={`Add servers to ${setup.name}`} onClose={onClose} wide>
      <div className="flex flex-col gap-6">
        {error && <Notice kind="error">{error}</Notice>}
        <section>
          <SectionTitle>Servers</SectionTitle>
          <div className="flex flex-wrap gap-2">
            {servers.map(({ id, name }) => (
              <Button
                key={id}
                variant="secondary"
                active={ids.includes(id)}
                aria-pressed={ids.includes(id)}
                disabled={busy}
                onClick={() => change(() => setIds(ids.includes(id) ? ids.filter((other) => other !== id) : [...ids, id]))}
              >
                {name}
              </Button>
            ))}
          </div>
          <p className={fieldHint}>
            {servers.length === 0 ? "All saved servers belong to this cluster. Save another one first." : "Choose servers with Debian or Ubuntu, and with nothing else running on them."}
          </p>
        </section>

        {possible.length > 1 && (
          <section>
            <SectionTitle>How many of them run Kubernetes itself?</SectionTitle>
            <div className="mb-3 flex flex-wrap gap-2">
              {possible.map((count) => (
                <Button key={count} variant="secondary" active={controls === count} aria-pressed={controls === count} disabled={busy} onClick={() => change(() => setWanted(count))}>
                  {count === 0 ? "None, only apps" : count}
                </Button>
              ))}
            </div>
            <Notice kind={now + controls === 1 ? "warning" : "info"}>{survives(now + controls)}</Notice>
          </section>
        )}

        {check && (
          <>
            {check.ready ? <Notice>All servers can be used.</Notice> : <Notice kind="error">Solve the problems below, then check again.</Notice>}
            <div className="overflow-x-auto">
              <table className="w-full">
                <thead>
                  <tr>
                    {["Server", "Role", "Address", "Check"].map((name) => (
                      <th key={name} className={th}>
                        {name}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {check.servers.map((server) => (
                    <tr key={server.server_id} className="border-t border-line">
                      <td className={`${td} font-semibold`}>{server.name}</td>
                      <td className={td}>
                        {server.role === "control" ? "Control server" : "Worker"}
                        {!ids.includes(server.server_id) && <span className="block text-muted">In the cluster already</span>}
                      </td>
                      <td className={td}>{server.address ?? "–"}</td>
                      <td className={td}>
                        <CheckResult findings={server.findings} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {check.findings.length > 0 && <FindingList findings={check.findings} />}
            {withFindings.map((server) => (
              <section key={server.server_id}>
                <SectionTitle>{server.name}</SectionTitle>
                <FindingList findings={server.findings} action={(finding) => <CopyLines finding={finding} />} />
              </section>
            ))}
            {check.ready && (
              <p className="text-sm text-muted">
                The servers of the cluster let the new ones through their firewall. Then k3s is installed on the new ones, and they join one after another. Apps go on
                running. At the end a test app checks that all servers reach each other.
              </p>
            )}
          </>
        )}

        <div className="flex flex-wrap justify-end gap-3">
          <Button
            variant="secondary"
            loading={busy && !check?.ready}
            disabled={busy || ids.length === 0}
            onClick={() => run(clusterService.checkAddedServers(setup.id, chosen).then(setCheck))}
          >
            {check ? "Check again" : "Check the servers"}
          </Button>
          {check?.ready && (
            <Button loading={busy} onClick={() => run(clusterService.addClusterServers(setup.id, chosen).then((id) => navigate(`/clusters/setup/${id}`)))}>
              {ids.length === 1 ? "Add the server" : `Add ${ids.length} servers`}
            </Button>
          )}
        </div>
      </div>
    </Modal>
  );
}
