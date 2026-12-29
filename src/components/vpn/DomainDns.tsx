import { useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { vpnTarget } from "@/lib/vpnDomains";
import { useAction } from "@/lib/useAction";
import type { DnsRecord, VpnDnsPlan, VpnDomain, VpnGateway } from "@/types";

/** For a domain whose DNS is not in the app. */
export function DnsByHand({ domain, target }: { domain: string; target: string }) {
  return (
    <div className="flex flex-col gap-3 text-sm">
      <p className="text-ink">Do this after the rule is live. In the other order the domain looks private while the server still answers everybody.</p>
      <ul className="flex list-disc flex-col gap-1 pl-5 text-ink">
        <li>
          Change the A record of {domain} to <span className="font-mono">{target}</span>. At Cloudflare, also choose "DNS only".
        </li>
        <li>Delete its AAAA record, if it has one.</li>
        <li>Write down the old values, for when you make the domain public again.</li>
      </ul>
      <p className="text-muted">Everybody can look up this address, but only your devices reach it. Changing DNS alone protects nothing.</p>
    </div>
  );
}

function Records({ title, records }: { title: string; records: DnsRecord[] }) {
  return (
    <div>
      <p className="font-semibold text-ink">{title}</p>
      <ul className="font-mono text-ink">
        {records.map(({ record_type, data, proxied }) => (
          <li key={`${record_type} ${data}`} className="break-all">
            {record_type} {data}
            {proxied ? " (through Cloudflare)" : ""}
          </li>
        ))}
        {records.length === 0 && <li>No record</li>}
      </ul>
    </div>
  );
}

interface Props {
  gateway: VpnGateway;
  domain: VpnDomain;
  onChanged: () => void;
}

/** Leads the name to the VPN, or back to the records that the app kept. */
export function DomainDns({ gateway, domain, onChanged }: Props) {
  const vpnService = useService(VpnService);
  const [plans, setPlans] = useState<VpnDnsPlan[] | null>(null);
  const { busy, error, run } = useAction();
  const back = domain.dns_before !== null;
  const live = domain.result?.rule_is_live ?? false;
  const look = () => run(async () => setPlans(await vpnService.domainDns(domain.id)));
  const change = (plan: VpnDnsPlan) =>
    run(async () => {
      try {
        await vpnService.changeDomainDns(domain.id, plan, back);
      } finally {
        // Also after an error: the records may be others now.
        setPlans(null);
      }
    }).then(onChanged);

  return (
    <Card className="p-6">
      <SectionTitle>{back ? "2. DNS, changed by the app" : "2. Lead the name to the VPN"}</SectionTitle>
      <div className="flex flex-col gap-4 text-sm">
        {back ? (
          <>
            <p className="text-ink">The app changed DNS and kept the old records. Put them back when you make the domain public again.</p>
            {domain.result && !domain.result.leads_to_vpn && (
              <Notice kind="warning">The name does not lead to the VPN yet. That can take some hours. If it stays so, the domain uses the name servers of another provider, and the change belongs there.</Notice>
            )}
          </>
        ) : (
          <DnsByHand domain={domain.domain} target={vpnTarget(gateway, domain.in_cluster)} />
        )}
        {error && <Notice kind="error">{error}</Notice>}
        {!plans && (
          <Button className="self-start" variant="secondary" loading={busy} onClick={look}>
            {back ? "Look at the way back" : "Let the app change DNS"}
          </Button>
        )}
        {plans?.length === 0 && <Notice>No DNS provider in the app has this domain. Change it by hand, or add the provider on the DNS page.</Notice>}
        {plans && plans.length > 0 && !back && <Notice kind="warning">Only the provider whose name servers the domain uses decides. A provider can list a domain that another one serves.</Notice>}
        {plans?.map((plan) => (
          <div key={plan.provider_id} className="flex flex-col gap-4 border-t border-line pt-4">
            <p className="text-ink">
              {plan.zone} at {plan.provider_name}
            </p>
            <div className="grid gap-4 sm:grid-cols-2">
              <Records title="Now" records={plan.now} />
              <Records title="Afterwards" records={plan.then} />
            </div>
            {plan.also.map((text) => (
              <Notice key={text} kind="warning">
                {text}
              </Notice>
            ))}
            <Button className="self-start" loading={busy} disabled={!back && !live} onClick={() => change(plan)}>
              {back ? "Put the old records back" : "Change DNS"}
            </Button>
          </div>
        ))}
        {plans && plans.length > 0 && !back && !live && <p className="text-muted">First the rule has to be live. Deploy it, then test again.</p>}
      </div>
    </Card>
  );
}
