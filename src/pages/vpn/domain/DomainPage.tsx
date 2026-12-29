import { useCallback, useEffect, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button, Card, ConfirmModal, PageHeader } from "@/components";
import { Form } from "@/components/Form";
import { Loading } from "@/components/Loading";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle, td, th } from "@/components/infra/bits";
import { DomainDns } from "@/components/vpn/DomainDns";
import { DomainRule } from "@/components/vpn/DomainRule";
import { DomainState } from "@/components/vpn/DomainState";
import { WriteRule } from "@/components/vpn/WriteRule";
import { useVpnDomains } from "@/components/vpn/useVpnDomains";
import { useAction } from "@/lib/useAction";
import { answerText } from "@/lib/vpnDomains";
import type { VpnDomain, VpnGateway } from "@/types";

function Asked({ domain }: { domain: VpnDomain }) {
  const finding = domain.result?.finding;
  if (!finding) return <p className="text-sm text-muted">Not tested yet.</p>;
  const from = { here: "", other_server: ", asked by another server", it_self: ", asked by the server itself" };
  const rows = finding.outside.flatMap(({ address, from: who, https, http, open_ports, unsure_ports, paths }) => [
    [`HTTPS at ${address}${from[who]}`, answerText(https)],
    [`HTTP at ${address}${from[who]}`, answerText(http)],
    ...open_ports.map((port) => [`Port ${port} at ${address}`, "Open"]),
    ...unsure_ports.map((port) => [`Port ${port} at ${address}`, "Open. Not known whether it leads to this domain"]),
    ...paths.flatMap((one) => [
      [`HTTPS ${one.path} at ${address}`, answerText(one.https)],
      [`HTTP ${one.path} at ${address}`, answerText(one.http)],
    ]),
  ]);
  rows.push(["HTTPS on the VPN", finding.inside ? answerText(finding.inside) : "Not asked: this computer was not on the VPN"]);
  return (
    <div className="overflow-x-auto">
      <table className="w-full">
        <thead>
          <tr>
            <th className={th}>Asked</th>
            <th className={th}>Answer</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([asked, answer]) => (
            <tr key={asked} className="border-t border-line">
              <td className={`${td} break-all font-semibold`}>{asked}</td>
              <td className={td}>{answer}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** One private domain: what the last test found, and what has to stay as it is. */
export function DomainPage() {
  const { id } = useParams();
  const vpnService = useService(VpnService);
  const navigate = useNavigate();
  const { domains, error: loadError, load } = useVpnDomains();
  const [gateways, setGateways] = useState<VpnGateway[] | null>(null);
  const [gatewayError, setGatewayError] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const [leaving, setLeaving] = useState(false);
  const { busy, error, run } = useAction();
  const loadGateways = useCallback(() => {
    vpnService
      .listGateways()
      .then(setGateways)
      .catch((e) => setGatewayError(String(e)));
  }, []);
  useEffect(loadGateways, [loadGateways]);

  if (loadError || gatewayError) return <Notice kind="error">{loadError ?? gatewayError}</Notice>;
  if (!domains || !gateways) return <Loading />;
  const domain = domains.find((one) => one.id === id);
  const gateway = gateways.find((one) => one.id === domain?.gateway_id);
  if (!domain || !gateway) return <Notice kind="error">This domain is no longer in the list.</Notice>;

  const { result } = domain;
  const back = `/servers/${gateway.server_id}?tab=vpn&vpn=domains`;
  const unsure = [...new Set(result?.finding.outside.flatMap(({ unsure_ports }) => unsure_ports))];
  const savePaths = (paths: string[]) =>
    run(async () => {
      await vpnService.setDomainPaths(domain.id, paths);
      setPath("");
    }).then(load);

  return (
    <div>
      <PageHeader title={domain.domain} tags={<DomainState domain={domain} />} note={`Through the gateway on ${gateway.name}${domain.in_cluster ? `, Ingress ${domain.in_cluster.namespace}/${domain.in_cluster.ingress}` : ""}`}>
        <Button variant="secondary" onClick={() => navigate(back)}>
          All domains of {gateway.name}
        </Button>
        <Button loading={busy} onClick={() => run(async () => void (await vpnService.testDomain(domain.id))).then(load)}>
          Test now
        </Button>
      </PageHeader>
      <div className="flex flex-col gap-6">
        {error && <Notice kind="error">{error}</Notice>}
        {domain.why && <Notice kind={domain.state === "vpn_only" ? "info" : domain.state === "public" && domain.was_private ? "error" : "warning"}>{domain.why}</Notice>}
        {result && domain.state === "vpn_only" && !result.leads_to_vpn && (
          <Notice kind="warning">
            The rule is live, but the name does not lead to the VPN yet{result.leads_to.length > 0 ? `: it leads to ${result.leads_to.join(", ")}` : ", or your network hides it"}. Your devices are refused too until DNS is changed.
          </Notice>
        )}
        {unsure.length > 0 && (
          <Card className="p-6">
            <SectionTitle>Do these ports lead to {domain.domain}?</SectionTitle>
            <div className="flex flex-col items-start gap-3 text-sm">
              <p className="text-ink">Open for everybody: {unsure.join(", ")}. If one of them shows the same website, close it: people would walk around the rule.</p>
              <Button variant="secondary" loading={busy} onClick={() => run(async () => void (await vpnService.setDomainFinePorts(domain.id, [...domain.fine_ports, ...unsure]))).then(load)}>
                None of them leads to it
              </Button>
            </div>
          </Card>
        )}
        <Card className="p-6">
          <SectionTitle>Last test{domain.tested_at ? `, ${new Date(domain.tested_at).toLocaleString()}` : ""}</SectionTitle>
          <Asked domain={domain} />
        </Card>
        <Card className="p-6">
          <SectionTitle>Also test these paths</SectionTitle>
          <div className="flex flex-col gap-4 text-sm">
            <p className="text-muted">A proxy can answer a single path without asking the rule, for example a health check in nginx.</p>
            {domain.found_paths.length > 0 && <p className="break-all text-ink">From the Ingresses, always tested: {domain.found_paths.join(", ")}</p>}
            <ul className="flex flex-col">
              {domain.paths.map((one) => (
                <li key={one} className="flex items-center justify-between gap-3 border-t border-line py-2">
                  <span className="break-all font-mono text-ink">{one}</span>
                  <Button size="sm" variant="secondary" disabled={busy} aria-label={`Remove ${one}`} onClick={() => savePaths(domain.paths.filter((other) => other !== one))}>
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
            <Form className="flex flex-wrap items-end gap-3" onSubmit={() => savePaths([...domain.paths, path])}>
              <TextField className="w-64" label="Path" value={path} onChange={setPath} placeholder="/health" />
              <Button type="submit" variant="secondary" loading={busy} disabled={!path.trim()}>
                Add and test
              </Button>
            </Form>
          </div>
        </Card>
        <DomainRule gateway={gateway} domain={domain.domain} inCluster={domain.in_cluster} proxy={null} />
        <WriteRule domain={domain} onChanged={load} />
        <DomainDns gateway={gateway} domain={domain} onChanged={load} />
        <Card className="p-6">
          <SectionTitle>Keep it safe</SectionTitle>
          <ul className="flex list-disc flex-col gap-1 pl-5 text-sm text-ink">
            <li>Keep the lines in your repository for as long as the domain is private. An older version without them would open it again.</li>
            <li>Keep the sign-in of the website. The VPN is a second door, not a replacement for passwords.</li>
            <li>Use no real customer data on a staging website: everybody with a device on this gateway can open it.</li>
          </ul>
        </Card>
        <Card className="p-6">
          <SectionTitle>Make it public again</SectionTitle>
          <div className="flex flex-col items-start gap-3 text-sm">
            <p className="text-ink">Put the old DNS records back (step 2), then remove the lines from your project and deploy, or let the app take its rule away. Then take the domain off this list, or the app tells you that it is public.</p>
            <Button variant="danger" disabled={busy} onClick={() => setLeaving(true)}>
              Take it off the list
            </Button>
          </div>
        </Card>
      </div>
      <ConfirmModal
        open={leaving}
        title={`Take ${domain.domain} off the list?`}
        message={`The app stops testing it. The rule and DNS stay as they are, also a rule that the app wrote: take that away first if the domain should open again.${
          domain.dns_before ? ` The app also forgets the old DNS records: ${domain.dns_before.records.map(({ record_type, data }) => `${record_type} ${data}`).join(", ") || "none"}.` : ""
        }`}
        confirmText="Take it off"
        onConfirm={() => {
          setLeaving(false);
          run(async () => {
            await vpnService.forgetDomain(domain.id, domain.dns_before !== null);
            navigate(back, { replace: true });
          });
        }}
        onCancel={() => setLeaving(false)}
      />
    </div>
  );
}
