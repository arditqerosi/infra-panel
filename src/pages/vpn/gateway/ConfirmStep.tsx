import { useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button, PageHeader } from "@/components";
import { CommandBlock } from "@/components/CommandBlock";
import { Modal } from "@/components/infra/Modal";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { GatewaySteps } from "@/pages/vpn/gateway/GatewaySteps";
import type { GatewayCheck, Server, WantedGateway } from "@/types";

interface Props {
  server: Server;
  /** With the range that the check found. */
  wanted: WantedGateway;
  check: GatewayCheck;
  onBack: () => void;
  onStarted: (gatewayId: string) => void;
}

function Item({ title, children }: { title: string; children: string }) {
  return (
    <li>
      <p className="text-sm font-medium text-ink">{title}</p>
      <p className="text-sm text-muted">{children}</p>
    </li>
  );
}

/** Everything that will happen, before it does. */
export function ConfirmStep({ server, wanted, check, onBack, onStarted }: Props) {
  const vpnService = useService(VpnService);
  const { busy, error, run } = useAction();
  const [showing, setShowing] = useState(false);
  const routes = wanted.routes.map((route) => route.trim()).filter(Boolean);

  const install = () =>
    run(async () => {
      onStarted((await vpnService.installGateway(wanted)).id);
    });

  return (
    <div>
      <PageHeader title={`Install the gateway on ${server.name}?`} note="This is everything that will happen. Nothing has been changed so far." />
      <GatewaySteps current={2} />
      <div className="flex flex-col gap-8">
        <section>
          <SectionTitle>On this computer</SectionTitle>
          <ul className="flex flex-col gap-3">
            <Item title="Make the signing key">Only this key can let new devices in. It stays in the keychain of this computer and is never sent to the server.</Item>
          </ul>
        </section>
        <section>
          <SectionTitle
            right={
              <Button size="sm" variant="secondary" onClick={() => setShowing(true)}>
                Show the files
              </Button>
            }
          >
            On {server.name}
          </SectionTitle>
          <ul className="flex flex-col gap-3">
            <Item title="Install OpenVPN and nftables">From the packages of its system. Websites and containers keep running.</Item>
            <Item title="Start the VPN with the server">{`As its own service. Devices get addresses in ${wanted.subnet}.`}</Item>
            <Item title="Limit what a device may reach">
              {routes.length > 0
                ? `Ports 80 and 443 of ${server.name}, and everything in ${routes.join(", ")}. The server then passes on traffic between networks. Devices cannot reach each other.`
                : `Only ports 80 and 443 of ${server.name}. Databases stay closed, and devices cannot reach each other.`}
            </Item>
            <Item title={`Open UDP port ${wanted.port}`}>In ufw or firewalld, if one of them is on. SSH and your other ports are not touched.</Item>
          </ul>
        </section>
        <section className="flex flex-col gap-3">
          <SectionTitle>Before you go on</SectionTitle>
          <Notice kind="warning">SSH stays open without the VPN. Still, make sure that you can use the console of your provider.</Notice>
          <Notice kind="warning">
            The signing key is only on this computer, and an export of your settings does not contain it yet. If this computer is lost, the devices go on working, but you can add no more and must set up the gateway again.
          </Notice>
        </section>
        {error && <Notice kind="error">{error}</Notice>}
        <div className="flex flex-wrap gap-3">
          <Button loading={busy} onClick={install}>
            Install the gateway
          </Button>
          <Button variant="secondary" disabled={busy} onClick={onBack}>
            Back
          </Button>
        </div>
      </div>
      {showing && (
        <Modal title={`Files on ${server.name}`} wide onClose={() => setShowing(false)}>
          <div className="flex flex-col gap-5">
            <p className="text-sm text-muted">The certificates and keys are written next to them, readable only by root.</p>
            {check.files.map(({ path, text }) => (
              <div key={path}>
                <p className="mb-2 break-all font-mono text-xs text-ink">{path}</p>
                <CommandBlock>{text}</CommandBlock>
              </div>
            ))}
          </div>
        </Modal>
      )}
    </div>
  );
}
