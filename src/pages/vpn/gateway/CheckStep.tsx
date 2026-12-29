import { useEffect, useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button, PageHeader } from "@/components";
import { FindingList } from "@/components/FindingList";
import { Loading } from "@/components/Loading";
import { Notice } from "@/components/infra/bits";
import { GatewaySteps } from "@/pages/vpn/gateway/GatewaySteps";
import type { GatewayCheck, Server, WantedGateway } from "@/types";

interface Props {
  server: Server;
  wanted: WantedGateway;
  onContinue: (check: GatewayCheck) => void;
  onBack: () => void;
}

/** Looks whether the server can be a gateway. */
export function CheckStep({ server, wanted, onContinue, onBack }: Props) {
  const vpnService = useService(VpnService);
  const [check, setCheck] = useState<GatewayCheck | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  const [busy, setBusy] = useState(true);

  useEffect(() => {
    let current = true;
    setBusy(true);
    setError(null);
    vpnService
      .checkServer(wanted)
      .then((found) => current && setCheck(found))
      .catch((e) => {
        if (!current) return;
        setCheck(null);
        setError(String(e));
      })
      .finally(() => current && setBusy(false));
    return () => {
      current = false;
    };
  }, [round]);

  return (
    <div>
      <PageHeader title={`Check ${server.name}`} note="The check only looks. It changes nothing.">
        <Button variant="secondary" loading={busy} onClick={() => setRound(round + 1)}>
          Check again
        </Button>
      </PageHeader>
      <GatewaySteps current={1} />
      <div className="flex flex-col gap-8">
        {error && <Notice kind="error">{error}</Notice>}
        {!check && !error && <Loading />}
        {check && !check.ready && <Notice kind="error">{server.name} cannot be a gateway yet. Solve the problems below, then check again.</Notice>}
        {check && <FindingList findings={check.findings} />}
        <div className="flex flex-wrap gap-3">
          <Button disabled={busy || !check?.ready} onClick={() => check && onContinue(check)}>
            Continue
          </Button>
          <Button variant="secondary" onClick={onBack}>
            Back
          </Button>
        </div>
      </div>
    </div>
  );
}
