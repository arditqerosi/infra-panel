import { useEffect, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { useService } from "@/di";
import { ServerService } from "@/services/server.service";
import { VpnService } from "@/services/vpn.service";
import { Loading } from "@/components/Loading";
import { Notice } from "@/components/infra/bits";
import { backPath } from "@/lib/backPath";
import { CheckStep } from "@/pages/vpn/gateway/CheckStep";
import { ConfirmStep } from "@/pages/vpn/gateway/ConfirmStep";
import { InstallStep } from "@/pages/vpn/gateway/InstallStep";
import { ServerStep } from "@/pages/vpn/gateway/ServerStep";
import { useCachedList } from "@/lib/cachedList";
import type { GatewayCheck, VpnGateway, WantedGateway } from "@/types";

type Step = "server" | "check" | "confirm" | "install";

/** From a saved server to a running gateway. `?server=` fills it in, `?back=` is where it leads to. */
export function GatewayWizard() {
  const serverService = useService(ServerService);
  const vpnService = useService(VpnService);
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const { items: saved, loaded, error: loadError } = useCachedList(serverService.servers);
  const [gateways, setGateways] = useState<VpnGateway[] | null>(null);
  const servers = loaded && gateways ? saved.filter(({ id }) => !gateways.some(({ server_id }) => server_id === id)) : null;
  const ready = servers !== null;
  const [error, setError] = useState<string | null>(null);
  const [step, setStep] = useState<Step>("server");
  const [wanted, setWanted] = useState<WantedGateway>({ server_id: "", endpoint: "", port: 1194, subnet: "", routes: [] });
  const [check, setCheck] = useState<GatewayCheck | null>(null);
  const [gatewayId, setGatewayId] = useState("");

  useEffect(() => {
    vpnService.listGateways().then(setGateways).catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    const chosen = servers?.find(({ id }) => id === params.get("server"));
    if (chosen) setWanted((before) => ({ ...before, server_id: chosen.id, endpoint: chosen.jump_server_id ? "" : chosen.host }));
  }, [ready]);

  if (error) return <Notice kind="error">{error}</Notice>;
  if (!servers) return loadError ? <Notice kind="error">{loadError}</Notice> : <Loading />;

  const server = servers.find(({ id }) => id === wanted.server_id);
  const leave = () => navigate(backPath(params.get("back"), "/vpn"));

  if (step === "server" || !server) return <ServerStep servers={servers} wanted={wanted} onChange={setWanted} onCheck={() => setStep("check")} onCancel={leave} />;
  if (step === "check" || !check) {
    return (
      <CheckStep
        server={server}
        wanted={wanted}
        onBack={() => setStep("server")}
        onContinue={(found) => {
          setCheck(found);
          setStep("confirm");
        }}
      />
    );
  }
  // The range that was found free is the one that is installed.
  const checked = { ...wanted, subnet: check.subnet ?? "" };
  if (step === "confirm") {
    return (
      <ConfirmStep
        server={server}
        wanted={checked}
        check={check}
        onBack={() => setStep("check")}
        onStarted={(id) => {
          setGatewayId(id);
          setStep("install");
        }}
      />
    );
  }
  return <InstallStep server={server} gatewayId={gatewayId} onAgain={() => setStep("server")} />;
}
