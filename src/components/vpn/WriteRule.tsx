import { useState } from "react";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { CommandBlock } from "@/components/CommandBlock";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import type { VpnDomain, VpnRulePlan } from "@/types";

/** The app writes the rule itself, where no deploy would write over it. */
export function WriteRule({ domain, onChanged }: { domain: VpnDomain; onChanged: () => void }) {
  const vpnService = useService(VpnService);
  const [plan, setPlan] = useState<VpnRulePlan | null>(null);
  const { busy, error, run } = useAction();
  const look = () => run(async () => setPlan(await vpnService.domainRule(domain.id)));
  const change = (seen: VpnRulePlan) =>
    run(async () => {
      try {
        await vpnService.changeDomainRule(domain.id, seen);
      } finally {
        // Also after an error: it may be another one now.
        setPlan(null);
      }
    }).then(onChanged);

  return (
    <Card className="p-6">
      <SectionTitle>Let the app write the rule</SectionTitle>
      <div className="flex flex-col gap-4 text-sm">
        <p className="text-ink">
          {domain.in_cluster ? "Possible for an Ingress that somebody made by hand, not by Helm, Argo CD or Flux." : "Possible for an nginx that is installed on the server itself, not for one in a container."} You see the change first.
        </p>
        {error && <Notice kind="error">{error}</Notice>}
        {!plan && (
          <Button className="self-start" variant="secondary" loading={busy} onClick={look}>
            Look at the change
          </Button>
        )}
        {plan && (
          <>
            <Notice kind="warning">
              {plan.on
                ? `The rule is there. Without it, everybody who reaches the server can open ${domain.domain}.`
                : "From then on everybody outside the VPN is refused. Your devices are refused too until the name leads to the VPN."}
            </Notice>
            {plan.changes.map(({ place, before, after }) => (
              <div key={place} className="flex flex-col gap-2">
                <p className="break-all font-semibold text-ink">{place}</p>
                {before && <p className="text-muted">{after ? "Now" : "Goes away"}</p>}
                {before && <CommandBlock>{before}</CommandBlock>}
                {after && <p className="text-muted">{before ? "Afterwards" : "New"}</p>}
                {after && <CommandBlock>{after}</CommandBlock>}
              </div>
            ))}
            {plan.notes.map((note) => (
              <p key={note} className="text-muted">
                {note}
              </p>
            ))}
            <div className="flex gap-3">
              <Button variant={plan.on ? "danger" : undefined} loading={busy} onClick={() => change(plan)}>
                {plan.on ? "Take the rule away" : "Write the rule"}
              </Button>
              <Button variant="secondary" disabled={busy} onClick={() => setPlan(null)}>
                Cancel
              </Button>
            </div>
          </>
        )}
      </div>
    </Card>
  );
}
