import { useState } from "react";
import { Button, Card, PageHeader } from "@/components";
import { FindingList } from "@/components/FindingList";
import { Steps } from "@/components/Steps";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { DnsByHand } from "@/components/vpn/DomainDns";
import { DomainRule } from "@/components/vpn/DomainRule";
import { isMainDomain, vpnTarget } from "@/lib/vpnDomains";
import type { SecurityFinding, VpnGateway, VpnInCluster, VpnProxy } from "@/types";

export const DOMAIN_STEPS = ["Look", "Rule and DNS", "Test"];

interface LookProps {
  domain: string;
  look: { ready: boolean; findings: SecurityFinding[] };
  onContinue: () => void;
}

/** What was found. A main domain has to be typed to go on. */
export function LookResult({ domain, look, onContinue }: LookProps) {
  const [typed, setTyped] = useState("");
  const main = isMainDomain(domain);
  return (
    <Card className="p-6">
      <SectionTitle>{look.ready ? "Read this first" : "Something must be solved first"}</SectionTitle>
      <div className="flex flex-col gap-5">
        {!look.ready && <Notice kind="error">Until then, people could walk around the rule, or your devices would not get in.</Notice>}
        <FindingList findings={look.findings} />
        {main && (
          <>
            <Notice kind="warning">
              {domain} looks like your main domain. Customers and search engines will not reach it any more, and neither will mail programs that look for the server under this name.
            </Notice>
            <TextField label={`Type ${domain} to go on`} value={typed} onChange={setTyped} />
          </>
        )}
        <Button className="self-start" disabled={!look.ready || (main && typed.trim().toLowerCase() !== domain)} onClick={onContinue}>
          Continue
        </Button>
      </div>
    </Card>
  );
}

interface RuleProps {
  gateway: VpnGateway;
  domain: string;
  inCluster: VpnInCluster | null;
  proxy: VpnProxy | null;
  busy: boolean;
  error: string | null;
  onAdd: () => void;
  onBack: () => void;
}

/** The two changes that the person makes. */
export function RuleStep({ gateway, domain, inCluster, proxy, busy, error, onAdd, onBack }: RuleProps) {
  return (
    <div>
      <PageHeader title={domain} note={`Private through the gateway on ${gateway.name}`} />
      <Steps names={DOMAIN_STEPS} current={1} />
      <div className="flex flex-col gap-6">
        <DomainRule gateway={gateway} domain={domain} inCluster={inCluster} proxy={proxy} />
        <Card className="p-6">
          <SectionTitle>2. Lead the name to the VPN</SectionTitle>
          <DnsByHand domain={domain} target={vpnTarget(gateway, inCluster)} />
          <p className="mt-3 text-sm text-ink">If your DNS provider is in the app, it can do this for you on the next page.</p>
        </Card>
        {error && <Notice kind="error">{error}</Notice>}
        <Notice>You can go on before both changes are live. The domain then shows "Still public", and the app tests it again every 10 minutes.</Notice>
        <div className="flex flex-wrap gap-3">
          <Button loading={busy} onClick={onAdd}>
            Put it on the list and test
          </Button>
          <Button variant="secondary" disabled={busy} onClick={onBack}>
            Back
          </Button>
        </div>
      </div>
    </div>
  );
}
