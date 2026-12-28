import { useNavigate } from "react-router-dom";
import { Button, PageHeader, Select, TextField } from "@/components";
import { Form } from "@/components/Form";
import { fieldHint } from "@/components/TextField";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { CreateSteps } from "@/pages/cluster/create/CreateSteps";
import { CONTROL_COUNTS, recommendedControls, survives } from "@/pages/cluster/create/roles";
import type { NewCluster } from "@/pages/cluster/create/CreateClusterPage";
import type { ChosenServer, Environment, Server } from "@/types";

interface Props {
  servers: Server[];
  cluster: NewCluster;
  chosen: ChosenServer[];
  controls: number;
  onChange: (cluster: NewCluster) => void;
  onCheck: () => void;
}

/** Which servers the cluster is made of, and which of them run Kubernetes itself. */
export function ServersStep({ servers, cluster, chosen, controls, onChange, onCheck }: Props) {
  const navigate = useNavigate();
  const ids = cluster.serverIds;
  const setIds = (serverIds: string[]) => onChange({ ...cluster, serverIds });

  return (
    <div>
      <PageHeader
        title="Create cluster"
        note="Turns servers you already saved into one Kubernetes cluster. Nothing is bought, and nothing is installed before you confirm."
      />
      <CreateSteps current={0} />
      <Form onSubmit={onCheck} className="flex flex-col gap-8">
        <div className="grid gap-4 sm:grid-cols-2">
          <TextField label="Name" required placeholder="shop-eu" value={cluster.name} onChange={(name) => onChange({ ...cluster, name })} />
          <Select
            label="Environment"
            value={cluster.environment}
            onChange={(environment) => onChange({ ...cluster, environment: environment as Environment })}
            options={["local", "staging", "production"].map((name) => ({ value: name, label: name }))}
          />
        </div>

        <section>
          <SectionTitle
            right={
              <Button size="sm" variant="secondary" onClick={() => navigate("/servers/add")}>
                Add another server
              </Button>
            }
          >
            Servers
          </SectionTitle>
          <div className="flex flex-wrap gap-2">
            {servers.map(({ id, name }) => (
              <Button
                key={id}
                variant="secondary"
                active={ids.includes(id)}
                aria-pressed={ids.includes(id)}
                onClick={() => setIds(ids.includes(id) ? ids.filter((other) => other !== id) : [...ids, id])}
              >
                {name}
              </Button>
            ))}
          </div>
          <p className={fieldHint}>
            {servers.length === 0 ? "No servers saved yet. Add them first." : "Choose servers with Debian or Ubuntu, and with nothing else running on them."}
          </p>
        </section>

        {ids.length > 0 && (
          <>
            <section>
              <SectionTitle>How many servers run Kubernetes itself?</SectionTitle>
              <div className="mb-3 flex flex-wrap gap-2">
                {CONTROL_COUNTS.map((count) => (
                  <Button
                    key={count}
                    variant="secondary"
                    active={controls === count}
                    aria-pressed={controls === count}
                    disabled={count > ids.length}
                    onClick={() => onChange({ ...cluster, controls: count })}
                  >
                    {count === recommendedControls(ids.length) ? `${count}, recommended` : count}
                  </Button>
                ))}
              </div>
              <Notice kind={controls === 1 ? "warning" : "info"}>{survives(controls)}</Notice>
              <p className={fieldHint}>2 and 4 are not offered: they survive no more than 1 and 3 do.</p>
            </section>

            <div className="overflow-x-auto">
              <table className="w-full">
                <thead>
                  <tr>
                    <th className={th}>Server</th>
                    <th className={th}>Address</th>
                    <th className={th}>Role</th>
                    <th className={th} />
                  </tr>
                </thead>
                <tbody>
                  {chosen.map(({ server_id, role }) => {
                    const server = servers.find(({ id }) => id === server_id);
                    return (
                      <tr key={server_id} className="border-t border-line">
                        <td className={`${td} font-semibold`}>{server?.name}</td>
                        <td className={td}>{server?.host}</td>
                        <td className={td}>
                          <span className="font-medium">{role === "control" ? "Control server" : "Worker"}</span>
                          <span className="block text-muted">{role === "control" ? "Runs Kubernetes and apps" : "Runs apps"}</span>
                        </td>
                        <td className={`${td} text-right`}>
                          {role === "worker" && (
                            <Button size="sm" variant="secondary" onClick={() => setIds([server_id, ...ids.filter((id) => id !== server_id)])}>
                              Make it a control server
                            </Button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </>
        )}

        <div className="flex flex-wrap gap-3">
          <Button type="submit" disabled={ids.length === 0 || !cluster.name.trim()}>
            Check the servers
          </Button>
          <Button variant="secondary" onClick={() => navigate("/clusters")}>
            Cancel
          </Button>
        </div>
      </Form>
    </div>
  );
}
