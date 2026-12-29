import { useEffect, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { useService } from "@/di";
import { VpnService } from "@/services/vpn.service";
import { Button, Card, PageHeader } from "@/components";
import { Form } from "@/components/Form";
import { Loading } from "@/components/Loading";
import { Select } from "@/components/Select";
import { Steps } from "@/components/Steps";
import { TextField } from "@/components/TextField";
import { Notice } from "@/components/infra/bits";
import { useAction } from "@/lib/useAction";
import { DOMAIN_STEPS, LookResult, RuleStep } from "@/pages/vpn/domain/DomainSteps";
import type { VpnGateway, VpnIngressLook } from "@/types";

/** The same as `DomainAddPage`, for an Ingress of a cluster. The app changes nothing in the cluster. */
export function IngressAddPage() {
  const vpnService = useService(VpnService);
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const [clusterId, namespace, ingress] = ["cluster", "namespace", "ingress"].map((name) => params.get(name) ?? "");
  // A pattern such as *.example.com is not a name that can be asked.
  const hosts = params.getAll("host").filter((host) => !host.includes("*"));
  const [gateways, setGateways] = useState<VpnGateway[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [gatewayId, setGatewayId] = useState("");
  const [domain, setDomain] = useState(hosts[0] ?? "");
  const [look, setLook] = useState<VpnIngressLook | null>(null);
  const [target, setTarget] = useState("");
  const [showRule, setShowRule] = useState(false);
  const { busy, error, run } = useAction();

  useEffect(() => {
    vpnService
      .listGateways()
      .then((all) => {
        const ready = all.filter(({ status }) => status === "ready");
        setGateways(ready);
        // One with a private network is the likely way into a cluster.
        setGatewayId((ready.find(({ routes }) => routes.length > 0) ?? ready[0])?.id ?? "");
      })
      .catch((e) => setLoadError(String(e)));
  }, []);

  if (loadError) return <Notice kind="error">{loadError}</Notice>;
  if (!gateways) return <Loading />;
  const gateway = gateways.find(({ id }) => id === gatewayId);
  const back = () => navigate(`/clusters/${clusterId}/config?view=ingress`);
  if (!gateway) {
    return (
      <div>
        <PageHeader title="Make a domain private" note={`Ingress ${namespace}/${ingress}`} />
        <div className="flex flex-col items-start gap-4">
          <Notice>There is no VPN gateway yet. Install one on a server in the private network of the cluster, and enter that network in its settings.</Notice>
          <Button onClick={() => navigate("/vpn")}>Open VPN</Button>
        </div>
      </div>
    );
  }

  const name = domain.trim().replace(/\.$/, "").toLowerCase();
  const change = (set: (value: string) => void) => (value: string) => {
    set(value);
    setLook(null);
  };
  const lookNow = () =>
    run(async () => {
      const found = await vpnService.lookAtIngress(gateway.id, clusterId, namespace, ingress, name);
      setLook(found);
      setTarget(found.ways[0]?.target ?? "");
    });
  const way = look?.ways.find((one) => one.target === target);
  const inCluster = way ? { cluster_id: clusterId, namespace, ingress, ...way } : null;
  if (look && inCluster && showRule) {
    const add = () => run(async () => navigate(`/vpn/domains/${(await vpnService.addDomain(gateway.id, name, null, inCluster)).id}`, { replace: true }));
    return <RuleStep gateway={gateway} domain={name} inCluster={inCluster} proxy={look.proxy} busy={busy} error={error} onAdd={add} onBack={() => setShowRule(false)} />;
  }
  return (
    <div>
      <PageHeader title="Make a domain private" note={`Ingress ${namespace}/${ingress}. First the app looks at what leads to it. This changes nothing.`} />
      <Steps names={DOMAIN_STEPS} current={0} />
      <div className="flex flex-col gap-6">
        <Card className="p-6">
          <Form className="flex flex-col gap-5" onSubmit={lookNow} error={error}>
            {hosts.length > 0 ? (
              <Select label="Domain" value={domain} onChange={change(setDomain)} options={hosts.map((host) => ({ value: host, label: host }))} />
            ) : (
              <TextField label="Domain" value={domain} onChange={change(setDomain)} placeholder="staging.example.com" required />
            )}
            <Select
              label="Gateway"
              value={gatewayId}
              onChange={change(setGatewayId)}
              options={gateways.map(({ id, name, routes }) => ({ value: id, label: routes.length > 0 ? `${name}, leads to ${routes.join(", ")}` : `${name}, only its own websites` }))}
              hint="It must be in the private network of the cluster"
            />
            <div className="flex flex-wrap gap-3">
              <Button type="submit" loading={busy} disabled={!name}>
                {look ? "Look again" : "Look"}
              </Button>
              <Button variant="secondary" onClick={back}>
                Cancel
              </Button>
            </div>
          </Form>
        </Card>
        {look && look.ways.length > 1 && (
          <Card className="p-6">
            <Select
              label="Address of the cluster for your devices"
              value={target}
              onChange={setTarget}
              options={look.ways.map((one) => ({ value: one.target, label: one.target }))}
              hint="The domain will lead there. If this machine stops, the domain does not answer"
            />
          </Card>
        )}
        {look && <LookResult key={name} domain={name} look={look} onContinue={() => setShowRule(true)} />}
      </div>
    </div>
  );
}
