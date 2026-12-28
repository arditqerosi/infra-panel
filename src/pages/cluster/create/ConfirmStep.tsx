import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { ClusterService } from "@/services/cluster.service";
import { Button, PageHeader, TextField } from "@/components";
import { CodeArea } from "@/components/CodeArea";
import { Form } from "@/components/Form";
import { Modal } from "@/components/infra/Modal";
import { EnvironmentTag, Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { CreateSteps } from "@/pages/cluster/create/CreateSteps";
import type { NewCluster } from "@/pages/cluster/create/CreateClusterPage";
import type { ChosenServer, ClusterCheck, ClusterPreview } from "@/types";

interface Props {
  cluster: NewCluster;
  chosen: ChosenServer[];
  check: ClusterCheck;
  onBack: () => void;
}

/** Everything that will happen, before anything is changed. */
export function ConfirmStep({ cluster, chosen, check, onBack }: Props) {
  const clusterService = useService(ClusterService);
  const navigate = useNavigate();
  const [preview, setPreview] = useState<ClusterPreview | null>(null);
  const [shown, setShown] = useState<"rules" | "files" | null>(null);
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const name = cluster.name.trim();
  const servers = check.servers.length;
  const controls = check.servers.filter(({ role }) => role === "control").length;

  useEffect(() => {
    clusterService.previewCluster(check).then(setPreview).catch((e) => setError(String(e)));
  }, [check]);

  async function create() {
    setBusy(true);
    setError(null);
    try {
      const id = await clusterService.createCluster({ name, environment: cluster.environment, chosen, typed });
      navigate(`/clusters/setup/${id}`, { replace: true });
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  }

  const onEach = [
    {
      title: `Install k3s ${preview?.version ?? ""}`,
      text: "The free Kubernetes this version of the app was tested with. It is downloaded from its makers, and its checksum is compared before it runs. nftables and curl are installed where they are missing.",
    },
    {
      title: "Close the ports of the cluster to everyone else",
      text: servers === 1 ? "Only the server itself may use them. SSH and your other ports are not touched." : `Only these ${servers} servers may use them. SSH and your other ports are not touched.`,
      show: "rules" as const,
    },
    {
      title: "Write the settings of k3s",
      text: "The secrets of the cluster are stored encrypted. The key to join it is also kept in the keychain of this computer.",
      show: "files" as const,
    },
  ];

  return (
    <div>
      <PageHeader title={`Create ${name}?`} tags={<EnvironmentTag environment={cluster.environment} />} note="This is everything that will happen. Nothing has been changed so far." />
      <CreateSteps current={2} />
      <Form onSubmit={create} className="flex flex-col gap-8">
        <section>
          <SectionTitle>Servers</SectionTitle>
          <div className="overflow-x-auto">
            <table className="w-full">
              <thead>
                <tr>
                  {["Server", "Becomes", "Address"].map((title) => (
                    <th key={title} className={th}>
                      {title}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {check.servers.map((server, index) => (
                  <tr key={server.server_id} className="border-t border-line">
                    <td className={`${td} font-semibold`}>{server.name}</td>
                    <td className={td}>
                      {server.role === "worker" ? "Worker" : index === 0 ? "Control server, installed first. The app reaches the cluster through it" : "Control server"}
                    </td>
                    <td className={td}>{server.address}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        <section>
          <SectionTitle>On each server</SectionTitle>
          <ul>
            {onEach.map(({ title, text, show }) => (
              <li key={title} className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-line py-4">
                <div className="min-w-0 flex-[1_1_16rem]">
                  <p className="text-sm font-semibold text-ink">{title}</p>
                  <p className="text-sm text-muted">{text}</p>
                </div>
                {show && (
                  <Button size="sm" variant="secondary" disabled={!preview} onClick={() => setShown(show)}>
                    Show the {show}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        </section>

        <section>
          <SectionTitle>What this protects</SectionTitle>
          <div className="flex flex-col gap-3">
            {controls > 1 ? (
              <Notice>Goes on when a server dies: the cluster itself, and every app that has a copy on another server.</Notice>
            ) : (
              <Notice kind="warning">With one control server, the cluster cannot be managed any more when that server dies.</Notice>
            )}
            <Notice kind="warning">Does not go on by itself: databases that keep their data on one server, and domains that point to one server only.</Notice>
          </div>
        </section>

        {error && <Notice kind="error">{error}</Notice>}
        <TextField label={`Type ${name} to continue`} value={typed} onChange={setTyped} placeholder={name} />
        <div className="flex flex-wrap gap-3">
          <Button type="submit" loading={busy} disabled={typed.trim() !== name}>
            Create the cluster
          </Button>
          <Button variant="secondary" disabled={busy} onClick={onBack}>
            Back
          </Button>
        </div>
      </Form>
      {preview && shown === "rules" && (
        <Modal title="Firewall rules on each server" onClose={() => setShown(null)} wide>
          <CodeArea className="h-96" value={preview.firewall} />
        </Modal>
      )}
      {preview && shown === "files" && (
        <Modal title="/etc/rancher/k3s/config.yaml" onClose={() => setShown(null)} wide>
          <CodeArea className="h-96" value={preview.configs.map(({ server, text }) => `# ${server}\n${text}`).join("\n")} />
        </Modal>
      )}
    </div>
  );
}
