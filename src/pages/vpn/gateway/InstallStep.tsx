import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button, PageHeader } from "@/components";
import { Loading } from "@/components/Loading";
import { RunCard } from "@/components/RunCard";
import { KEEP_OPEN, runTitle } from "@/components/vpn/VpnPanel";
import { useServerRun } from "@/lib/useServerRun";
import { GatewaySteps } from "@/pages/vpn/gateway/GatewaySteps";
import type { Server } from "@/types";

/** Follows the installation. The VPN tab of the server shows the same when this page is left. */
export function InstallStep({ server, gatewayId, onAgain }: { server: Server; gatewayId: string; onAgain: () => void }) {
  const vpnService = useService(VpnService);
  const navigate = useNavigate();
  const [run] = useServerRun("vpn-run", server.id, vpnService.run);
  const tab = `/servers/${server.id}?tab=vpn`;
  const open = () => navigate(tab, { replace: true });

  if (!run) return <Loading />;
  const { status } = run;
  return (
    <div>
      <PageHeader
        title={status === "running" ? `Installing on ${server.name}` : status === "success" ? "The gateway is ready" : "The gateway was not installed"}
      />
      <GatewaySteps current={status === "success" ? 4 : 3} />
      <div className="flex flex-col gap-6">
        <RunCard title={runTitle(run)} run={run} note={KEEP_OPEN} />
        <div className="flex flex-wrap gap-3">
          {status === "success" && (
            <>
              <Button onClick={() => navigate(`/vpn/connect?gateway=${gatewayId}&back=${encodeURIComponent(tab)}`, { replace: true })}>Connect this computer</Button>
              <Button variant="secondary" onClick={open}>
                Add another device
              </Button>
            </>
          )}
          {status === "failed" && <Button onClick={onAgain}>Change the settings</Button>}
          {status !== "success" && (
            <Button variant="secondary" onClick={open}>
              Open the VPN tab of {server.name}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}
