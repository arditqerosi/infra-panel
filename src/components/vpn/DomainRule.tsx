import { useEffect, useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Card } from "@/components/Card";
import { CommandBlock } from "@/components/CommandBlock";
import { Loading } from "@/components/Loading";
import { Tabs } from "@/components/Tabs";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { VpnDomainLines, VpnGateway, VpnInCluster, VpnProxy } from "@/types";

const NAMES: Record<VpnProxy, string> = { nginx: "nginx", traefik: "Traefik", caddy: "Caddy" };

interface Props {
  gateway: VpnGateway;
  domain: string;
  /** The Ingress that serves it. */
  inCluster: VpnInCluster | null;
  /** Found on the server. */
  proxy: VpnProxy | null;
}

/** The rule in the project. The person adds it, because only their repository keeps it. */
export function DomainRule({ gateway, domain, inCluster, proxy }: Props) {
  const vpnService = useService(VpnService);
  const [lines, setLines] = useState<VpnDomainLines[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [shown, setShown] = useState<VpnProxy>(proxy ?? "nginx");

  useEffect(() => {
    vpnService
      .domainLines(gateway.id, domain, inCluster)
      .then(setLines)
      .catch((e) => setError(String(e)));
  }, [gateway.id, domain, inCluster?.target, inCluster?.allow]);

  const chosen = lines?.find((one) => one.proxy === shown) ?? lines?.[0];
  return (
    <Card className="p-6">
      <SectionTitle>1. The rule that refuses everybody else</SectionTitle>
      <div className="flex flex-col gap-4 text-sm">
        <p className="text-ink">Add these lines to your project and deploy. If they were only on the server, your next deploy would remove them.</p>
        {error && <Notice kind="error">{error}</Notice>}
        {!lines && !error && <Loading />}
        {lines && chosen && (
          <>
            <Tabs tabs={lines.map(({ proxy }) => [proxy, NAMES[proxy]] as const)} value={chosen.proxy} onChange={setShown} />
            {!proxy && <p className="text-muted">Choose the proxy that serves {domain}. If it is another one, refuse everybody outside {inCluster?.allow ?? gateway.subnet} there.</p>}
            <p className="font-semibold text-ink">{chosen.place}</p>
            <CommandBlock>{chosen.text}</CommandBlock>
            <p className="text-muted">{chosen.note}</p>
          </>
        )}
      </div>
    </Card>
  );
}
