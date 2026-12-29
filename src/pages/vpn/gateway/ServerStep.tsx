import { useNavigate } from "react-router-dom";
import { Button, PageHeader, TextField } from "@/components";
import { Form } from "@/components/Form";
import { Select } from "@/components/Select";
import { Notice } from "@/components/infra/bits";
import { GatewaySteps } from "@/pages/vpn/gateway/GatewaySteps";
import type { Server, WantedGateway } from "@/types";

interface Props {
  servers: Server[];
  wanted: WantedGateway;
  onChange: (wanted: WantedGateway) => void;
  onCheck: () => void;
  onCancel: () => void;
}

/** Which server, and how devices reach it. */
export function ServerStep({ servers, wanted, onChange, onCheck, onCancel }: Props) {
  const navigate = useNavigate();
  const set = (change: Partial<WantedGateway>) => onChange({ ...wanted, ...change });

  function choose(id: string) {
    const server = servers.find((one) => one.id === id);
    // Behind a jump server the saved address is often a private one.
    set({ server_id: id, endpoint: server && !server.jump_server_id ? server.host : "" });
  }

  return (
    <div>
      <PageHeader title="Add a gateway" note="Pick a server that is always on. Nothing is bought, and nothing is installed before you confirm." />
      <GatewaySteps current={0} />
      {servers.length === 0 ? (
        <div className="flex flex-col items-start gap-4">
          <Notice>There is no server without a gateway. Add a server first.</Notice>
          <Button onClick={() => navigate("/servers/add")}>Add a server</Button>
        </div>
      ) : (
        <Form className="flex flex-col gap-6" onSubmit={onCheck}>
          <div className="grid gap-6 md:grid-cols-2">
            <Select
              label="Server"
              value={wanted.server_id}
              onChange={choose}
              options={servers.map(({ id, name, host }) => ({ value: id, label: `${name}, ${host}` }))}
              hint="Debian or Ubuntu"
            />
            <TextField
              label="Public address"
              value={wanted.endpoint}
              onChange={(endpoint) => set({ endpoint })}
              placeholder="203.0.113.24"
              hint="Your devices connect to this. A name works too."
              required
              mono
            />
            <TextField label="UDP port" type="number" min={1} value={wanted.port || ""} onChange={(port) => set({ port: Number(port) })} hint="1194 is the usual one for OpenVPN" required />
            <TextField
              label="Addresses for your devices"
              note="optional"
              value={wanted.subnet}
              onChange={(subnet) => set({ subnet })}
              placeholder="10.8.0.0/24"
              hint="Leave it empty, and the app chooses a range that is free on the server"
              mono
            />
          </div>
          <TextField
            label="Private networks behind the server"
            note="optional"
            rows={2}
            value={wanted.routes.join("\n")}
            onChange={(text) => set({ routes: text.split("\n") })}
            placeholder="10.0.0.0/24"
            hint="For websites that run in a cluster this server can reach, one network in each line. Leave it empty for websites on this server. Devices reach everything in these networks."
            mono
          />
          <div className="flex flex-wrap gap-3">
            <Button type="submit" disabled={!wanted.server_id || !wanted.endpoint.trim() || wanted.port < 1 || wanted.port > 65535}>
              Check the server
            </Button>
            <Button variant="secondary" onClick={onCancel}>
              Cancel
            </Button>
          </div>
        </Form>
      )}
    </div>
  );
}
