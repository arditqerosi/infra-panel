import { useNavigate } from "react-router-dom";
import { Button, Card, PageHeader } from "@/components";
import { Loading } from "@/components/Loading";
import { Notice } from "@/components/infra/bits";
import { GatewayStatus, leadsTo } from "@/components/vpn/GatewayStatus";
import { useVpnGateways } from "@/components/vpn/useVpnGateways";

const ABOUT = [
  ["A gateway on one of your servers", "The app installs OpenVPN there. You find it on the page of that server, under VPN."],
  ["A file for each device", "Each laptop or phone gets its own. Lost one? Remove that device, and the others stay connected."],
  ["SSH stays reachable without it", "A broken VPN never locks you out, and your normal browsing does not go through it."],
];

/** All gateways. Each is set up and changed on the page of its server. */
export function VpnPage() {
  const navigate = useNavigate();
  const { gateways, error } = useVpnGateways();
  return (
    <div>
      <PageHeader title="VPN" note="A private way to your servers, for the devices you choose">
        <Button onClick={() => navigate("/vpn/add?back=/vpn")}>Add a gateway</Button>
      </PageHeader>
      {error && <Notice kind="error">{error}</Notice>}
      {!gateways && !error && <Loading />}
      {gateways?.length === 0 && (
        <div className="grid gap-4 md:grid-cols-3">
          {ABOUT.map(([title, text]) => (
            <Card key={title} className="p-5">
              <h2 className="font-semibold text-ink">{title}</h2>
              <p className="mt-1 text-sm text-muted">{text}</p>
            </Card>
          ))}
        </div>
      )}
      <ul className="flex flex-col gap-4">
        {gateways?.map((gateway) => (
          <li key={gateway.id}>
            <Card className="flex flex-wrap items-center gap-4 p-5">
              <div className="min-w-0 flex-[1_1_16rem]">
                <div className="flex flex-wrap items-center gap-3">
                  <h2 className="break-words font-semibold text-ink">{gateway.name}</h2>
                  <GatewayStatus status={gateway.status} />
                </div>
                <p className="mt-1 text-sm text-muted">
                  {gateway.endpoint}, UDP port {gateway.port}. {leadsTo(gateway)}
                </p>
              </div>
              <Button variant="secondary" onClick={() => navigate(`/servers/${gateway.server_id}?tab=vpn`)}>
                Open {gateway.name}
              </Button>
            </Card>
          </li>
        ))}
      </ul>
    </div>
  );
}
