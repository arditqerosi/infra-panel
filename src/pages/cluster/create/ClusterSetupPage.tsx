import { useCallback, useEffect, useRef, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { IBackend, useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Button, PageHeader, TextField } from "@/components";
import { codeBox, codeColors } from "@/components/CodeArea";
import { Form } from "@/components/Form";
import { Loading } from "@/components/Loading";
import { Modal } from "@/components/infra/Modal";
import { EnvironmentTag, Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { inventoryChanged } from "@/lib/inventory";
import { CreateSteps } from "@/pages/cluster/create/CreateSteps";
import type { ClusterSetup, SetupNode } from "@/types";

const STATES: Record<SetupNode["state"], { name: string; className: string }> = {
  waiting: { name: "Waiting", className: "bg-well text-muted" },
  working: { name: "Working", className: "bg-busybg text-busyink" },
  ready: { name: "Ready", className: "bg-finebg text-fineink" },
  failed: { name: "Failed", className: "bg-badbg text-badink" },
};

/** The same page follows a new cluster, and servers that are added to a finished one or leave it. */
function texts({ adds_to, leaving, gone, name, nodes }: ClusterSetup) {
  const changing = nodes.filter(({ member }) => !member).map((node) => node.name).join(", ");
  if (!adds_to) {
    return {
      doing: `Creating ${name}`,
      goOn: "Does what is left. A server that never became ready is emptied and installed again; one that was ready is not touched.",
      back: "Take it back",
      backNote: "Removes what this installation put on the servers, and nothing else. All data in the new cluster is lost.",
      backWarning: `Removes k3s, its settings and the firewall rules that this installation put on ${changing}. All data in the new cluster is deleted, and that cannot be undone. Installed system packages (nftables, curl) stay.`,
    };
  }
  if (leaving) {
    return {
      doing: `Removing ${changing} from ${name}`,
      goOn: "Does what is left. The other servers are not touched.",
      back: "Keep the server",
      backNote: "Only as long as it is still a part of the cluster. It takes new pods again.",
      backWarning: gone ? `${changing} stays in ${name}. It takes apps again once it is back and you allow it on its card.` : `${changing} stays in ${name} and takes new pods again. Pods that moved already stay where they are.`,
    };
  }
  return {
    doing: `Adding ${changing} to ${name}`,
    goOn: "Does what is left. A server that never became ready is emptied and installed again. The servers of the cluster keep their data.",
    back: "Take it back",
    backNote: "Removes the new servers again. The cluster goes on as before.",
    backWarning: `Takes ${changing} out of ${name}, and removes k3s and all data of the cluster from there. That cannot be undone. The other servers of the cluster are not touched.`,
  };
}

function TakeBack({ setup, onTakeBack, onClose }: { setup: ClusterSetup; onTakeBack: (typed: string) => void; onClose: () => void }) {
  const [typed, setTyped] = useState("");
  return (
    <Modal title={`${texts(setup).back}?`} onClose={onClose}>
      <Form className="flex flex-col gap-4 text-sm text-ink" onSubmit={() => onTakeBack(typed)}>
        <p>{texts(setup).backWarning}</p>
        <TextField label={`Type ${setup.name} to confirm`} value={typed} onChange={setTyped} placeholder={setup.name} />
        <Button type="submit" variant={setup.leaving ? "primary" : "danger"} className="self-end" disabled={typed.trim() !== setup.name}>
          {texts(setup).back}
        </Button>
      </Form>
    </Modal>
  );
}

/** How far a new cluster is, and what can be done when it stopped. */
export function ClusterSetupPage() {
  const backend = useService(IBackend);
  const clusterService = useService(ClusterService);
  const navigate = useNavigate();
  const { id = "" } = useParams<{ id: string }>();
  const [setup, setSetup] = useState<ClusterSetup | null>(null);
  /** Where to go when there is nothing left to follow. */
  const home = useRef("/clusters");
  if (setup?.adds_to) home.current = `/clusters/${setup.adds_to}`;
  const [error, setError] = useState<string | null>(null);
  const [stopping, setStopping] = useState(false);
  const [asking, setAsking] = useState(false);

  const load = useCallback(() => {
    clusterService
      .clusterSetup(id)
      .then((found) => (found ? setSetup(found) : navigate(home.current, { replace: true })))
      .catch((e) => setError(String(e)));
  }, [id]);

  useEffect(() => {
    const changes = backend.listen<ClusterSetup>("cluster-setup", ({ payload }) => {
      if (payload.id === id) setSetup(payload);
    });
    const end = backend.listen<string>("cluster-setup-ended", ({ payload }) => {
      if (payload !== id) return;
      setStopping(false);
      inventoryChanged();
      load();
    });
    // Only once somebody listens, or a change in between is lost.
    Promise.all([changes, end]).then(load);
    return () => {
      changes.then((stop) => stop());
      end.then((stop) => stop());
    };
  }, [id, load]);

  function run(work: Promise<void>) {
    setError(null);
    work.catch((e) => setError(String(e)));
  }

  if (!setup) return error ? <Notice kind="error">{error}</Notice> : <Loading />;

  const { status, nodes, adds_to } = setup;
  const text = texts(setup);
  const readyControls = nodes.filter(({ role, state }) => role === "control" && state === "ready").length;
  return (
    <div>
      <PageHeader
        title={status === "done" ? `${setup.name} is ready` : status === "running" ? text.doing : `${text.doing} stopped`}
        tags={<EnvironmentTag environment={setup.environment} />}
        note={
          status === "running" &&
          "You can leave this page. Keep the app open: if it closes, nothing breaks, but you have to press Go on here later."
        }
      >
        {status === "running" && (
          <Button
            variant="secondary"
            loading={stopping}
            onClick={() => {
              setStopping(true);
              run(clusterService.stopClusterSetup(id));
            }}
          >
            {stopping ? "Stops after this step" : "Stop after this step"}
          </Button>
        )}
        {status === "done" && <Button onClick={() => navigate(`/clusters/${adds_to ?? id}`)}>Open the cluster</Button>}
      </PageHeader>
      {!adds_to && <CreateSteps current={status === "done" ? 4 : 3} />}
      <div className="flex flex-col gap-8">
        {error && <Notice kind="error">{error}</Notice>}
        {status === "running" && setup.doing && <Notice>{setup.doing}…</Notice>}
        {status === "done" && <Notice>All servers are ready, and a test app on each of them reached all others.</Notice>}
        {status === "stopped" && setup.message && <Notice kind="error">{setup.message}</Notice>}
        {status === "stopped" && !setup.leaving && readyControls === 2 && (
          <Notice kind="warning">With 2 control servers the cluster is weaker than with 1: it stops when either of them dies. Finish it before you use it.</Notice>
        )}

        <div className="overflow-x-auto">
          <table className="w-full">
            <thead>
              <tr>
                {["Server", "Role", "Step", "State"].map((name) => (
                  <th key={name} className={th}>
                    {name}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {nodes.map((node) => (
                <tr key={node.server_id} className="border-t border-line">
                  <td className={`${td} font-semibold`}>{node.name}</td>
                  <td className={td}>{node.role === "control" ? "Control server" : "Worker"}</td>
                  <td className={`${td} break-words`}>{node.detail.split("\n")[0]}</td>
                  <td className={td}>
                    <span className={`whitespace-nowrap rounded-full px-2.5 py-1 text-xs font-semibold ${STATES[node.state].className}`}>{STATES[node.state].name}</span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>

        {status === "stopped" && (
          <ul>
            <li className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-line py-4">
              <div className="min-w-0 flex-[1_1_16rem]">
                <p className="text-sm font-semibold text-ink">Go on</p>
                <p className="text-sm text-muted">{text.goOn}</p>
              </div>
              <Button onClick={() => run(clusterService.continueClusterSetup(id))}>Go on</Button>
            </li>
            <li className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-line py-4">
              <div className="min-w-0 flex-[1_1_16rem]">
                <p className="text-sm font-semibold text-ink">{text.back}</p>
                <p className="text-sm text-muted">{text.backNote}</p>
              </div>
              <Button variant={setup.leaving ? "secondary" : "danger"} onClick={() => setAsking(true)}>
                {text.back}
              </Button>
            </li>
          </ul>
        )}

        {setup.log && (
          <section>
            <SectionTitle>Log</SectionTitle>
            <pre className={`${codeBox} max-h-96`} style={codeColors}>
              {setup.log}
            </pre>
          </section>
        )}
      </div>
      {asking && (
        <TakeBack
          setup={setup}
          onClose={() => setAsking(false)}
          onTakeBack={(typed) => {
            setAsking(false);
            run(clusterService.takeBackClusterSetup(id, typed));
          }}
        />
      )}
    </div>
  );
}
