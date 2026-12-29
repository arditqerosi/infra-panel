import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button } from "@/components/Button";
import { Loading } from "@/components/Loading";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { DomainState } from "@/components/vpn/DomainState";
import { useVpnDomains } from "@/components/vpn/useVpnDomains";
import { useAction } from "@/lib/useAction";
import type { VpnGateway } from "@/types";

const MEANINGS = [
  ["VPN only", "Refused from outside, and it answers on the VPN."],
  ["Still public", "The rule is not live yet. Everybody can open the domain."],
  ["Public", "It was VPN only, and now somebody without the VPN gets an answer."],
  ["Unknown", "The test gave no clear answer. It does not count as private."],
];

/** The domains that a gateway leads to. */
export function Domains({ gateway }: { gateway: VpnGateway }) {
  const vpnService = useService(VpnService);
  const navigate = useNavigate();
  const { domains, error, load } = useVpnDomains();
  const { busy, error: failed, run } = useAction();
  const [testing, setTesting] = useState("");
  const own = domains?.filter(({ gateway_id }) => gateway_id === gateway.id);
  const test = (id: string) => {
    setTesting(id);
    run(async () => void (await vpnService.testDomain(id))).then(load);
  };

  return (
    <section>
      <SectionTitle
        right={
          <Button size="sm" onClick={() => navigate(`/vpn/domains/add?gateway=${gateway.id}`)}>
            Make a domain private
          </Button>
        }
      >
        {own ? `${own.length} domain${own.length === 1 ? "" : "s"}` : "Domains"}
      </SectionTitle>
      <div className="flex flex-col gap-4">
        {error && <Notice kind="error">{error}</Notice>}
        {failed && <Notice kind="error">{failed}</Notice>}
        {!own && !error && <Loading />}
        {own?.length === 0 && <p className="text-sm text-muted">No domain is private yet. The VPN alone changes nothing for your visitors.</p>}
        {own && own.length > 0 && (
          <>
            <div className="overflow-x-auto">
              <table className="w-full">
                <thead>
                  <tr>
                    {["Domain", "State", "Last test", ""].map((name) => (
                      <th key={name} className={th}>
                        {name}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {own.map((domain) => (
                    <tr key={domain.id} className="border-t border-line">
                      <td className={`${td} break-all font-semibold`}>{domain.domain}</td>
                      <td className={td}>
                        <DomainState domain={domain} />
                      </td>
                      <td className={td}>{domain.tested_at ? new Date(domain.tested_at).toLocaleString() : "Never"}</td>
                      <td className={td}>
                        <div className="flex flex-wrap justify-end gap-2">
                          <Button size="sm" variant="secondary" loading={busy && testing === domain.id} disabled={busy} onClick={() => test(domain.id)}>
                            Test now
                          </Button>
                          <Button size="sm" variant="secondary" onClick={() => navigate(`/vpn/domains/${domain.id}`)}>
                            Open
                          </Button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <p className="text-xs text-muted">The app tests every 10 minutes, only while it is open.</p>
            <dl className="grid gap-3 text-sm sm:grid-cols-2">
              {MEANINGS.map(([name, text]) => (
                <div key={name}>
                  <dt className="font-semibold text-ink">{name}</dt>
                  <dd className="text-muted">{text}</dd>
                </div>
              ))}
            </dl>
          </>
        )}
      </div>
    </section>
  );
}
