import { useNavigate } from "react-router-dom";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Tag } from "@/components/Tag";
import { SectionTitle } from "@/components/infra/bits";
import type { ConnectionTest, VpnDevice, VpnGateway } from "@/types";

/** Both ends agree that this computer is connected. */
export function ConnectedStep({ gateway, device, test }: { gateway: VpnGateway; device: VpnDevice; test: ConnectionTest }) {
  const navigate = useNavigate();
  const found = [
    [`${gateway.name} sees this device`, `${device.name}, with the address ${device.address}`],
    [`This device reaches ${gateway.name} through the VPN`, test.ms === null ? "It answers" : `It answers in ${test.ms < 1 ? "less than 1" : Math.round(test.ms)} ms`],
  ];
  return (
    <div className="flex flex-col gap-6">
      <Card className="p-6">
        <ul className="flex flex-col gap-4">
          {found.map(([title, text]) => (
            <li key={title} className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <p className="font-semibold text-ink">{title}</p>
                <p className="text-sm text-muted">{text}</p>
              </div>
              <Tag tone="fine">Fine</Tag>
            </li>
          ))}
        </ul>
      </Card>
      <Card className="p-6">
        <SectionTitle>What next?</SectionTitle>
        <div className="flex flex-col items-start gap-4 text-sm">
          <p className="text-ink">So far no domain is protected. The VPN alone changes nothing for your visitors.</p>
          <p className="text-ink">Export your settings now (Settings, Export). Without the signing key on this computer nobody can add or renew a device.</p>
          <p className="text-muted">Give every other laptop and phone its own file.</p>
          <div className="flex flex-wrap gap-3">
            <Button onClick={() => navigate(`/vpn/domains/add?gateway=${gateway.id}`)}>Make a domain private</Button>
            <Button variant="secondary" onClick={() => navigate(`/servers/${gateway.server_id}?tab=vpn`)}>
              Open the gateway
            </Button>
          </div>
        </div>
      </Card>
    </div>
  );
}
