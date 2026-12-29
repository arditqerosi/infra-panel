import { useCallback, useEffect, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { PageHeader } from "@/components";
import { Loading } from "@/components/Loading";
import { Notice } from "@/components/infra/bits";
import { backPath } from "@/lib/backPath";
import { canConnect } from "@/lib/vpnPrograms";
import { ConnectedStep } from "@/pages/vpn/connect/ConnectedStep";
import { HandOverStep } from "@/pages/vpn/connect/HandOverStep";
import { ProgramStep } from "@/pages/vpn/connect/ProgramStep";
import { WaitStep } from "@/pages/vpn/connect/WaitStep";
import { useConnectionTest } from "@/pages/vpn/connect/useConnectionTest";
import { GatewaySteps } from "@/pages/vpn/gateway/GatewaySteps";
import type { ThisComputer, VpnClient, VpnDevice, VpnGateway } from "@/types";

function Header({ note, connected = false }: { note: string; connected?: boolean }) {
  return (
    <>
      <PageHeader title={connected ? "This computer is connected" : "Connect this computer"} note={note} />
      <GatewaySteps current={connected ? 5 : 4} />
    </>
  );
}

function Connecting({ gateway, device, client, onLater }: { gateway: VpnGateway; device: VpnDevice; client: VpnClient; onLater: () => void }) {
  const { result, asked, error, testing, test } = useConnectionTest(device.id);
  if (result?.connected) {
    return (
      <div>
        <Header connected note={`The gateway on ${gateway.name} is ready. You find it on the page of ${gateway.name}, under VPN.`} />
        <ConnectedStep gateway={gateway} device={device} test={result} />
      </div>
    );
  }
  return (
    <div>
      <Header note={`To the gateway on ${gateway.name}`} />
      <WaitStep gateway={gateway} device={device} client={client} result={result} asked={asked} error={error} testing={testing} onTest={test} onLater={onLater} />
    </div>
  );
}

/** From a running gateway to a connected computer. `?device=` and `?program=` are set once the file is handed over. */
export function ConnectPage() {
  const vpnService = useService(VpnService);
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const gatewayId = params.get("gateway") ?? "";
  const [gateway, setGateway] = useState<VpnGateway | null>(null);
  const [devices, setDevices] = useState<VpnDevice[]>([]);
  const [computer, setComputer] = useState<ThisComputer | null>(null);
  const [looking, setLooking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([vpnService.listGateways(), vpnService.listDevices(gatewayId), vpnService.thisComputer()])
      .then(([gateways, known, found]) => {
        const wanted = gateways.find(({ id }) => id === gatewayId);
        if (!wanted) return setError("This gateway is no longer in the app.");
        if (wanted.status !== "ready") return setError("The gateway is not ready yet. Finish its installation first.");
        setDevices(known);
        setComputer(found);
        setGateway(wanted);
      })
      .catch((e) => setError(String(e)));
  }, [gatewayId]);

  const look = useCallback(() => {
    setLooking(true);
    vpnService
      .thisComputer()
      .then(setComputer)
      .catch((e) => setError(String(e)))
      .finally(() => setLooking(false));
  }, []);

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!gateway || !computer) return <Loading />;

  const later = () => navigate(backPath(params.get("back"), `/servers/${gateway.server_id}?tab=vpn`));
  const usable = computer.clients.filter(({ program, installed }) => installed && canConnect(program));
  const device = devices.find(({ id, removing }) => id === params.get("device") && !removing);
  const client = usable.find(({ program }) => program === params.get("program"));

  if (device && client) return <Connecting gateway={gateway} device={device} client={client} onLater={later} />;
  return (
    <div>
      <Header note={`The gateway on ${gateway.name} runs. Now this computer needs ${usable.length > 0 ? "its own file" : "a program that can connect to it"}.`} />
      {usable.length === 0 ? (
        <ProgramStep clients={computer.clients} looking={looking} onLook={look} onLater={later} />
      ) : (
        <HandOverStep
          gateway={gateway}
          clients={usable}
          devices={devices.filter(({ removing }) => !removing)}
          computer={computer.name}
          onLater={later}
          onAdded={(added, program) => {
            setDevices((before) => [...before.filter(({ id }) => id !== added.id), added]);
            const next = new URLSearchParams(params);
            next.set("device", added.id);
            next.set("program", program);
            setParams(next, { replace: true });
          }}
        />
      )}
    </div>
  );
}
