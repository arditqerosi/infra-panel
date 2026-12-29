import { ReactNode } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { CommandBlock } from "@/components/CommandBlock";
import { Tag } from "@/components/Tag";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { PROGRAMS, whyNotConnected } from "@/lib/vpnPrograms";
import type { ConnectionTest, VpnClient, VpnDevice, VpnGateway } from "@/types";

interface Props {
  gateway: VpnGateway;
  device: VpnDevice;
  client: VpnClient;
  /** What the last test found. */
  result: ConnectionTest | null;
  /** The person pressed the button, so "not connected yet" is worth saying. */
  asked: boolean;
  error: string | null;
  testing: boolean;
  onTest: () => void;
  onLater: () => void;
}

function Part({ title, tag, children }: { title: string; tag: ReactNode; children: ReactNode }) {
  return (
    <section className="flex flex-col items-start gap-3 border-t border-line py-5 first:border-t-0 first:pt-0 last:pb-0">
      <div className="flex w-full flex-wrap items-center justify-between gap-3">
        <h4 className="font-semibold text-ink">{title}</h4>
        {tag}
      </div>
      {children}
    </section>
  );
}

/** The file is handed over. The person presses Connect, and the app tests. */
export function WaitStep({ gateway, device, client, result, asked, error, testing, onTest, onLater }: Props) {
  const vpnService = useService(VpnService);
  const { busy, error: failed, run } = useAction();
  const { program, takes_file } = client;
  const app = PROGRAMS[program].name;
  const why = result && (asked || result.address) ? whyNotConnected(result, device, gateway) : null;
  const reasons = [
    ["The firewall of your provider", `UDP port ${gateway.port} must be open there. This is the most common reason.`],
    ["The network you are in", "Some offices and hotels block VPNs. Try the hotspot of your phone."],
    ["Another VPN", `Switch it off if it uses ${gateway.subnet} too.`],
    ["The same file on two devices", "They throw each other out. Each device needs its own."],
  ];

  return (
    <div className="flex flex-col gap-6">
      {failed && <Notice kind="error">{failed}</Notice>}
      <Card className="p-6">
        <SectionTitle>Three steps</SectionTitle>
        <Part title="1. Hand over the file" tag={<Tag tone="fine">Done</Tag>}>
          <p className="text-sm text-muted">
            {takes_file ? `The app made a key for “${device.name}” and gave its file to ${app}. Confirm the import there.` : `The file of “${device.name}” is saved where you chose.`}
          </p>
          {takes_file && (
            <Button size="sm" variant="secondary" loading={busy} onClick={() => run(() => vpnService.handOverFile(device.id, program))}>
              Make a new file
            </Button>
          )}
        </Part>
        <Part title={program === "openvpn" ? "2. Connect" : `2. Press Connect in ${app}`} tag={<Tag tone="busy">Your turn</Tag>}>
          {program === "openvpn" ? (
            <>
              <p className="text-sm text-muted">Run this in a terminal, with the path of your file. It stays connected until you stop it.</p>
              <CommandBlock>sudo openvpn --config /path/to/file.ovpn</CommandBlock>
            </>
          ) : (
            <p className="text-sm text-muted">{takes_file ? "macOS may ask you to allow a VPN connection. That is expected." : `Import the file in ${app} first.`}</p>
          )}
          {takes_file && (
            <Button size="sm" variant="secondary" disabled={busy} onClick={() => run(() => vpnService.openProgram(program))}>
              Open {app}
            </Button>
          )}
        </Part>
        <Part title="3. The app tests the connection" tag={<Tag tone="idle">Waiting</Tag>}>
          <p className="text-sm text-muted">
            {gateway.name} must see this device, and this device must reach {gateway.name} through the VPN. The app notices it by itself.
          </p>
          {error && <Notice kind="error">{error}</Notice>}
          {why && <Notice kind="warning">{why}</Notice>}
        </Part>
      </Card>
      <Card className="p-6">
        <SectionTitle>It does not connect?</SectionTitle>
        <ul className="flex flex-col gap-4 text-sm">
          {reasons.map(([title, text]) => (
            <li key={title}>
              <p className="font-semibold text-ink">{title}</p>
              <p className="text-muted">{text}</p>
            </li>
          ))}
        </ul>
      </Card>
      <div className="flex flex-wrap gap-3">
        <Button loading={testing} onClick={onTest}>
          Test the connection
        </Button>
        <Button variant="secondary" onClick={onLater}>
          Do this later
        </Button>
      </div>
    </div>
  );
}
