import { useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { Form } from "@/components/Form";
import { Tag } from "@/components/Tag";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { RemoveGateway } from "@/components/vpn/RemoveGateway";
import { useAction } from "@/lib/useAction";
import type { GatewayState, VpnGateway } from "@/types";

type Row = [part: string, found: string, fine: boolean | null];

function rows(gateway: VpnGateway, state: GatewayState | null): Row[] {
  const since = state?.since ? ` since ${new Date(state.since * 1000).toLocaleString()}` : "";
  const ends = gateway.server_cert_expires_at;
  return [
    ["Service", !state ? "Not known" : state.running ? `Runs${since}` : "Does not run", state && state.running],
    ["Start with the server", !state ? "Not known" : state.at_boot ? "Yes" : "No", state && state.at_boot],
    ["Firewall rules", !state ? "Not known" : state.rules ? "Loaded" : "Not loaded", state && state.rules],
    ["Certificate of the server", ends ? `Valid until ${new Date(ends).toLocaleDateString()}` : "Not known", ends ? new Date(ends).getTime() > Date.now() : null],
  ];
}

interface Props {
  gateway: VpnGateway;
  state: GatewayState | null;
  looking: boolean;
  onLook: () => void;
  onChanged: () => void;
}

/** The state of a gateway, what devices reach on it, and its removal. */
export function GatewaySettings({ gateway, state, looking, onLook, onChanged }: Props) {
  const vpnService = useService(VpnService);
  const { busy, error, run } = useAction();
  const [port, setPort] = useState("");
  const change = (ports: number[]) =>
    run(async () => {
      await vpnService.changePorts(gateway.id, ports);
      setPort("");
      // Also after an error: it may have changed only a part.
    }).then(onChanged);
  const number = Number(port);
  const usable = Number.isInteger(number) && number > 0 && number < 65536;

  return (
    <div className="flex flex-col gap-8">
      <section>
        <SectionTitle
          right={
            <Button size="sm" variant="secondary" loading={looking} onClick={onLook}>
              Look again
            </Button>
          }
        >
          State
        </SectionTitle>
        <div className="overflow-x-auto">
          <table className="w-full">
            <thead>
              <tr>
                {["Part", "Found", "State"].map((name) => (
                  <th key={name} className={th}>
                    {name}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows(gateway, state).map(([part, found, fine]) => (
                <tr key={part} className="border-t border-line">
                  <td className={`${td} font-semibold`}>{part}</td>
                  <td className={td}>{found}</td>
                  <td className={td}>{fine === null ? <Tag tone="idle">Not known</Tag> : fine ? <Tag tone="fine">Fine</Tag> : <Tag tone="bad">Problem</Tag>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      <section>
        <SectionTitle>What a device may reach</SectionTitle>
        <div className="flex flex-col gap-3">
          {error && <Notice kind="error">{error}</Notice>}
          <p className="text-sm text-ink">
            Ports 80 and 443 of {gateway.name}
            {gateway.routes.length > 0 && `, and everything in ${gateway.routes.join(", ")}`}. Devices cannot reach each other.
          </p>
          <ul className="flex flex-col">
            {gateway.open_ports.map((open) => (
              <li key={open} className="flex flex-wrap items-center gap-3 border-t border-line py-3">
                <p className="flex-1 text-sm text-ink">
                  Port {open} of {gateway.name}, for every device
                </p>
                <Button size="sm" variant="danger" disabled={busy} aria-label={`Close port ${open}`} onClick={() => change(gateway.open_ports.filter((other) => other !== open))}>
                  Close
                </Button>
              </li>
            ))}
          </ul>
          <Form className="flex flex-wrap items-end gap-3" onSubmit={() => change([...gateway.open_ports, number])}>
            <TextField className="w-48" label="Another port" type="number" min={1} value={port} onChange={setPort} placeholder="5432" />
            <Button type="submit" variant="secondary" loading={busy} disabled={!usable}>
              Open it for devices
            </Button>
          </Form>
          <p className="text-xs text-muted">Every device can then reach what listens on this port, such as a database. It is not opened for the internet.</p>
        </div>
      </section>

      <section>
        <SectionTitle>Renew the certificate of the server</SectionTitle>
        <div className="flex flex-col items-start gap-3">
          <p className="text-sm text-ink">
            Gives the gateway a new certificate for two more years. Devices are cut off for a moment and connect again by themselves. Their files stay valid.
          </p>
          <Button variant="secondary" loading={busy} onClick={() => run(() => vpnService.renewGateway(gateway.id)).then(onChanged)}>
            Renew
          </Button>
        </div>
      </section>

      <section>
        <SectionTitle>Remove the gateway</SectionTitle>
        <RemoveGateway gateway={gateway} onChanged={onChanged} />
      </section>
    </div>
  );
}
