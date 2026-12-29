import { useEffect } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Loading } from "@/components/Loading";
import { RunCard } from "@/components/RunCard";
import { Tabs } from "@/components/Tabs";
import { Tag } from "@/components/Tag";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { Devices } from "@/components/vpn/Devices";
import { Domains } from "@/components/vpn/Domains";
import { GatewaySettings } from "@/components/vpn/GatewaySettings";
import { GatewayStatus, leadsTo } from "@/components/vpn/GatewayStatus";
import { RemoveGateway } from "@/components/vpn/RemoveGateway";
import { useGatewayState } from "@/components/vpn/useGatewayState";
import { useVpnGateways } from "@/components/vpn/useVpnGateways";
import { useAction } from "@/lib/useAction";
import { useServerRun } from "@/lib/useServerRun";
import { useUrlView } from "@/lib/useUrlView";
import type { GatewayRun, VpnGateway } from "@/types";

const VIEWS = [
  ["devices", "Devices"],
  ["domains", "Domains"],
  ["gateway", "Gateway"],
] as const;

/** Unlike an update, the app goes through the steps itself. */
export const KEEP_OPEN = "You can leave this page. Keep the app open: if it closes, nothing breaks, but you have to go on here later.";

export function runTitle({ removes, renews, status }: GatewayRun): string {
  if (renews) return status === "running" ? "Renewing the certificate" : "Renewal of the certificate";
  if (status === "running") return removes ? "Removing the gateway" : "Installing the gateway";
  return removes ? "Removal of the gateway" : "Installation of the gateway";
}

function Empty({ serverId, serverName, projects }: { serverId: string; serverName: string; projects: number }) {
  const navigate = useNavigate();
  const back = encodeURIComponent(`/servers/${serverId}?tab=vpn`);
  return (
    <Card className="p-6">
      <SectionTitle>No VPN gateway on this server</SectionTitle>
      <div className="flex flex-col gap-3 text-sm text-ink">
        <p>With a gateway here, the devices you choose get a private way to {serverName}.</p>
        <ul className="flex list-disc flex-col gap-1 pl-5">
          <li>{projects > 0 ? `It can lead to the websites of the ${projects} project${projects === 1 ? "" : "s"} on ${serverName}.` : `It can lead to the websites on ${serverName}.`}</li>
          <li>Or to a private network behind it, for a cluster that {serverName} can reach.</li>
        </ul>
        <p className="text-muted">SSH stays reachable without the VPN, and your normal browsing does not go through it. The gateway alone changes nothing for your visitors.</p>
        <Button className="mt-2 self-start" onClick={() => navigate(`/vpn/add?server=${serverId}&back=${back}`)}>
          Set up a gateway here
        </Button>
      </div>
    </Card>
  );
}

function Unfinished({ gateway, onChanged }: { gateway: VpnGateway; onChanged: () => void }) {
  const vpnService = useService(VpnService);
  const { busy, error, run } = useAction();
  return (
    <Card className="p-6">
      <SectionTitle right={<GatewayStatus status={gateway.status} />}>VPN gateway</SectionTitle>
      <div className="flex flex-col gap-4">
        {gateway.message && <Notice kind="error">{gateway.message}</Notice>}
        {error && <Notice kind="error">{error}</Notice>}
        <div>
          <Button loading={busy} onClick={() => run(() => vpnService.continueGateway(gateway.id)).then(onChanged)}>
            Go on with the installation
          </Button>
          <p className="mt-2 text-xs text-muted">Does all steps again. The devices and the signing key are kept, also when it fails.</p>
        </div>
        <RemoveGateway gateway={gateway} mayForget onChanged={onChanged} />
      </div>
    </Card>
  );
}

function Ready({ gateway, onChanged }: { gateway: VpnGateway; onChanged: () => void }) {
  const navigate = useNavigate();
  const [view, setView] = useUrlView("vpn", VIEWS);
  const { state, error, looking, look } = useGatewayState(gateway.id);
  const works = state && state.running && state.rules;
  const vpnService = useService(VpnService);
  const start = useAction();
  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <div className="flex flex-wrap items-center gap-3">
            <h3 className="text-lg font-semibold text-ink">VPN gateway</h3>
            {works ? <Tag tone="fine">Running</Tag> : state ? <Tag tone="bad">Problem</Tag> : <Tag tone="idle">{looking ? "Looking" : "Not known"}</Tag>}
          </div>
          <p className="mt-1 text-sm text-muted">
            {gateway.endpoint}, UDP port {gateway.port}. {leadsTo(gateway)}
          </p>
        </div>
        <Button size="sm" variant="secondary" onClick={() => navigate("/vpn")}>
          All gateways
        </Button>
      </div>
      {error && <Notice kind="warning">The gateway could not be looked at, so it is not known who is connected. {error}</Notice>}
      {start.error && <Notice kind="error">{start.error}</Notice>}
      {state && !works && !state.gone && (
        <div className="flex flex-col items-start gap-3">
          <Notice kind="error">
            {state.running
              ? "The firewall rules of the VPN are not loaded, so devices may reach every port of the server."
              : "The VPN does not run, so nobody can connect. It also stops when another program empties the firewall rules."}
          </Notice>
          <Button loading={start.busy} onClick={() => start.run(() => vpnService.startGateway(gateway.id)).then(look)}>
            Start it again
          </Button>
        </div>
      )}
      {state?.gone && (
        <Notice kind="error">The gateway is no longer on {gateway.name}, for example because the server was installed again. Remove it here, then set it up again.</Notice>
      )}
      <div>
        <Tabs tabs={VIEWS} value={view} onChange={setView} />
      </div>
      {view === "devices" ? (
        <Devices gateway={gateway} state={state} />
      ) : view === "domains" ? (
        <Domains gateway={gateway} />
      ) : (
        <GatewaySettings gateway={gateway} state={state} looking={looking} onLook={look} onChanged={onChanged} />
      )}
    </div>
  );
}

/** The VPN tab of a server. */
export function VpnPanel({ serverId, serverName, projects }: { serverId: string; serverName: string; projects: number }) {
  const vpnService = useService(VpnService);
  const { gateways, error, reload } = useVpnGateways();
  const [run] = useServerRun("vpn-run", serverId, vpnService.run);
  const gateway = gateways?.find(({ server_id }) => server_id === serverId);

  useEffect(reload, [run?.status, reload]);

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!gateways) return <Loading />;
  if (run?.status === "running") return <RunCard title={runTitle(run)} run={run} note={KEEP_OPEN} />;
  return (
    <div className="flex flex-col gap-6">
      {run?.status === "failed" && <RunCard title={runTitle(run)} run={run} />}
      {run?.status === "success" && run.removes && !gateway && <Notice>{run.message}</Notice>}
      {!gateway ? (
        <Empty serverId={serverId} serverName={serverName} projects={projects} />
      ) : gateway.status === "ready" ? (
        <Ready gateway={gateway} onChanged={reload} />
      ) : (
        <Unfinished gateway={gateway} onChanged={reload} />
      )}
    </div>
  );
}
